use crate::{bridge, win};
use anyhow::{anyhow, bail, ensure, Result};
use desk_impulse_core::{
    engine::{Control, Platform},
    geometry::{self, Rect},
    *,
};
use std::{collections::BTreeMap, path::Path, process::Command, time::Duration};

#[derive(Default)]
pub struct Windows {
    undo: Option<UndoBatch>,
}
struct UndoBatch {
    displays: Vec<Display>,
    entries: Vec<UndoEntry>,
}
enum UndoEntry {
    Native(Box<NativeUndo>),
    Browser(Box<BrowserUndo>),
}
struct NativeUndo {
    original: Window,
    applied: Option<Window>,
    // Only a move whose geometry/state was independently confirmed may
    // authorize reacquisition of the exact planned state.
    confirmed_guard: Option<Window>,
}

enum NativeTransition {
    Rejected,
    Observed { matched: bool, actual: Window },
    Unknown { confirmed: bool },
}

fn same_native_state(a: &Window, b: &Window) -> bool {
    a.id == b.id
        && a.rect == b.rect
        && a.display == b.display
        && a.minimized == b.minimized
        && a.maximized == b.maximized
}
fn native_observation(id: &WindowId) -> Option<Window> {
    win::window(id.handle as win::Hwnd).filter(|w| &w.id == id && win::valid(id))
}
fn native_transition(
    expected: &Window,
    mut observe: impl FnMut(&WindowId) -> Option<Window>,
    mutate: impl FnOnce(&Window) -> (bool, bool),
) -> NativeTransition {
    let Some(before) = observe(&expected.id) else {
        return NativeTransition::Rejected;
    };
    if !same_native_state(expected, &before) {
        return NativeTransition::Rejected;
    }
    let (matched, issued) = mutate(&before);
    if !issued {
        return NativeTransition::Rejected;
    }
    match observe(&expected.id).filter(|after| after.id == before.id) {
        Some(actual) if matched || !same_native_state(&before, &actual) => {
            NativeTransition::Observed { matched, actual }
        }
        // An accepted asynchronous move can complete after the observation.
        _ => NativeTransition::Unknown { confirmed: matched },
    }
}
impl NativeUndo {
    fn from_change(original: Window, applied: Window) -> Option<Self> {
        if original.id != applied.id || same_native_state(&original, &applied) {
            return None;
        }
        Some(Self {
            original,
            applied: Some(applied),
            confirmed_guard: None,
        })
    }

    fn unknown(original: Window, confirmed_guard: Option<Window>) -> Self {
        Self {
            original,
            applied: None,
            confirmed_guard,
        }
    }

    fn observe_restore(&mut self, matched: bool, actual: Window) -> (bool, bool) {
        let progress = self
            .applied
            .as_ref()
            .is_some_and(|applied| !same_native_state(&actual, applied));
        let complete = matched && same_native_state(&actual, &self.original);
        self.applied = Some(actual);
        self.confirmed_guard = None;
        (complete, progress)
    }

    fn restore_with(
        &mut self,
        mut observe: impl FnMut(&WindowId) -> Option<Window>,
        mutate: impl FnOnce(&Window, &Window) -> (bool, bool),
    ) -> (bool, bool) {
        let Some(current) = observe(&self.original.id).filter(|w| w.id == self.original.id) else {
            return (false, false);
        };
        // Do not discard an unconfirmed asynchronous operation merely because
        // its original geometry is still visible; it could complete later.
        let has_confirmed_state = self.applied.is_some() || self.confirmed_guard.is_some();
        if has_confirmed_state && same_native_state(&current, &self.original) {
            return (true, false);
        }
        if self.applied.is_none()
            && self
                .confirmed_guard
                .as_ref()
                .is_some_and(|guard| same_native_state(guard, &current))
        {
            self.applied = Some(current);
            self.confirmed_guard = None;
        }
        let Some(expected) = self.applied.as_ref() else {
            return (false, false);
        };
        match native_transition(expected, observe, |before| mutate(before, &self.original)) {
            NativeTransition::Observed { matched, actual } => self.observe_restore(matched, actual),
            NativeTransition::Unknown { confirmed } => {
                self.applied = None;
                self.confirmed_guard = confirmed.then(|| self.original.clone());
                (false, false)
            }
            NativeTransition::Rejected => (false, false),
        }
    }
}

fn verified_native_geometry(actual: &Window, rect: Rect, displays: &[Display]) -> bool {
    if !rect.valid() {
        return false;
    }
    let center = [rect.x + rect.w / 2, rect.y + rect.h / 2];
    let mut targets = displays.iter().filter(|d| d.area.contains(center));
    targets.next().is_some_and(|d| d.id == actual.display)
        && targets.next().is_none()
        && win::placement_matches(actual.rect, rect, actual.resizable)
}
fn native_move(
    original: &Window,
    rect: Rect,
    displays: &[Display],
    preserve: bool,
    c: &Control<'_>,
) -> (bool, Option<NativeUndo>) {
    let result = native_transition(original, native_observation, |before| {
        let outer_geometry = preserve && (before.minimized || before.maximized);
        let (placed, issued) = win::place_tracked(&before.id, rect, outer_geometry, c);
        let matched = placed.is_ok() && (!preserve || win::restore_state(before, c).is_ok());
        (matched, issued)
    });
    let (matched, actual) = match result {
        NativeTransition::Rejected => return (false, None),
        NativeTransition::Observed { matched, actual } => (matched, actual),
        NativeTransition::Unknown { confirmed } => {
            let guard = if confirmed && rect.valid() {
                let center = [rect.x + rect.w / 2, rect.y + rect.h / 2];
                let mut targets = displays.iter().filter(|d| d.area.contains(center));
                targets
                    .next()
                    .filter(|_| targets.next().is_none())
                    .map(|d| {
                        let mut expected = original.clone();
                        expected.rect = rect;
                        expected.display = d.id.clone();
                        if !preserve {
                            expected.minimized = false;
                            expected.maximized = false;
                        }
                        expected
                    })
            } else {
                None
            };
            return (false, Some(NativeUndo::unknown(original.clone(), guard)));
        }
    };
    let expected_state = if preserve {
        actual.minimized == original.minimized && actual.maximized == original.maximized
    } else {
        !actual.minimized && !actual.maximized
    };
    let geometry_matches = verified_native_geometry(&actual, rect, displays)
        && win::displays().is_ok_and(|current| same_display_topology(displays, &current));
    (
        matched && expected_state && geometry_matches,
        NativeUndo::from_change(original.clone(), actual),
    )
}
struct BrowserUndo {
    tab: TabId,
    original: bridge::BrowserLayoutSnapshot,
    applied: Option<Rect>,
    // A known planned or previous guard may be reacquired by exact observation.
    // Unknown transport outcomes have no authorization to move arbitrary bounds.
    retry_guard: Option<Rect>,
}
impl BrowserUndo {
    fn from_change(
        tab: TabId,
        original: bridge::BrowserLayoutSnapshot,
        change: &bridge::BrowserLayoutChange,
    ) -> Option<Self> {
        if change.bounds == original.bounds {
            return None;
        }
        Some(Self {
            tab,
            original,
            applied: Some(change.bounds),
            retry_guard: None,
        })
    }
    fn unknown(
        tab: TabId,
        original: bridge::BrowserLayoutSnapshot,
        retry_guard: Option<Rect>,
    ) -> Self {
        Self {
            tab,
            original,
            applied: None,
            retry_guard,
        }
    }
    fn reconcile(&mut self, snapshot: &bridge::BrowserLayoutSnapshot) -> bool {
        if snapshot.bounds == self.original.bounds
            && snapshot.display == self.original.display
            && snapshot.work == self.original.work
        {
            return true;
        }
        if self.retry_guard == Some(snapshot.bounds) {
            self.applied = Some(snapshot.bounds);
            self.retry_guard = None;
        }
        false
    }
    fn restore(&mut self, displays: &[Display], c: &Control<'_>) -> (bool, bool) {
        let Ok(endpoint) = bridge::layout_endpoint(&self.tab, c) else {
            return (false, false);
        };
        let Ok(snapshot) = bridge::layout_snapshot(&endpoint, &self.tab, displays, c) else {
            return (false, false);
        };
        if self.reconcile(&snapshot) {
            return (true, false);
        }
        let Some(expected) = self.applied else {
            return (false, false);
        };
        if !win::displays().is_ok_and(|current| same_display_topology(displays, &current)) {
            return (false, false);
        }
        match bridge::layout_set(
            &endpoint,
            &self.tab,
            bridge::BrowserLayoutMutation {
                displays,
                target: &self.original.display,
                expected,
                cell: None,
                restore: Some(&self.original),
            },
            c,
        ) {
            Ok(bridge::BrowserLayoutResult::Observed(actual)) => {
                let progress = actual.bounds != expected;
                self.applied = Some(actual.bounds);
                (actual.matched, progress)
            }
            Ok(bridge::BrowserLayoutResult::Rejected) => (false, false),
            Ok(bridge::BrowserLayoutResult::Unknown(_)) | Err(_) => {
                self.applied = None;
                self.retry_guard = Some(expected);
                (false, false)
            }
        }
    }
}
enum PreparedLayout {
    Native(Window),
    Browser(Box<PreparedBrowserLayout>),
}
struct PreparedBrowserLayout {
    tab: TabId,
    endpoint: bridge::Endpoint,
    original: bridge::BrowserLayoutSnapshot,
}
fn interrupted(c: &Control<'_>) -> Result<()> {
    c.check().map_err(|s| anyhow!("{s:?}"))
}
fn named(displays: &[Display], id: &str) -> Result<Display> {
    let mut ds = displays.iter().filter(|d| d.id == id);
    let d = ds
        .next()
        .ok_or_else(|| anyhow!("Target display is disconnected"))?;
    ensure!(ds.next().is_none(), "Display identity is ambiguous");
    Ok(d.clone())
}
fn captured_target(displays: &[Display], captured: Option<&Display>) -> Result<Display> {
    let captured = captured.ok_or_else(|| anyhow!("Captured display unavailable or changed"))?;
    let current = named(displays, &captured.id)?;
    ensure!(
        &current == captured,
        "Captured display changed before action"
    );
    Ok(current)
}
fn target(
    displays: &[Display],
    t: &DisplayTarget,
    ctx: &InvocationContext,
    w: Option<&Window>,
) -> Result<Display> {
    match t {
        DisplayTarget::Named(id) => named(displays, id),
        DisplayTarget::Cursor => captured_target(displays, ctx.cursor_display.as_ref()),
        DisplayTarget::Foreground => captured_target(displays, ctx.foreground_display.as_ref()),
        DisplayTarget::Existing => named(
            displays,
            &w.ok_or_else(|| anyhow!("Existing window required"))?
                .display,
        ),
        DisplayTarget::Primary => displays
            .iter()
            .find(|d| d.primary)
            .cloned()
            .ok_or_else(|| anyhow!("Primary display missing")),
    }
}
fn durable_matches(w: &Window, executable: &str, title: &str, elevated: Option<bool>) -> bool {
    !executable.is_empty()
        && win::same_file_path(Path::new(&w.executable), Path::new(executable))
        && w.title == title
        && w.elevated == elevated
}
fn selected(
    t: &WindowTarget,
    ctx: &InvocationContext,
    outputs: &BTreeMap<String, Output>,
) -> Result<Window> {
    if let WindowTarget::Durable {
        executable,
        title,
        elevated,
    } = t
    {
        let mut matches = win::windows()?
            .into_iter()
            .filter(|w| durable_matches(w, executable, title, *elevated));
        let w = matches
            .next()
            .ok_or_else(|| anyhow!("Durable window match missing"))?;
        ensure!(matches.next().is_none(), "Durable window match ambiguous");
        return Ok(w);
    }
    let id = match t {
        WindowTarget::Durable { .. } => None,
        WindowTarget::Foreground => ctx.foreground.as_ref(),
        WindowTarget::Exact(id) => Some(id),
        WindowTarget::Output(id) => match outputs.get(id) {
            Some(Output::Window(w))
            | Some(Output::Browser {
                window: Some(w), ..
            }) => Some(w),
            _ => None,
        },
    }
    .ok_or_else(|| anyhow!("Window target missing"))?;
    win::window(id.handle as win::Hwnd)
        .filter(|w| &w.id == id)
        .ok_or_else(|| anyhow!("Window closed, inaccessible or changed"))
}
fn group_snapshot(
    snapshot: Vec<Window>,
    anchor: &Window,
    include_minimized: bool,
) -> Result<Vec<Window>> {
    ensure!(
        snapshot
            .iter()
            .filter(|current| current.id == anchor.id && current.display == anchor.display)
            .count()
            == 1,
        "Group anchor moved or disappeared before selection"
    );
    Ok(snapshot
        .into_iter()
        .filter(|w| w.display == anchor.display && (include_minimized || !w.minimized))
        .collect())
}

fn basename(s: &str) -> String {
    Path::new(s)
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .to_lowercase()
}
fn exact_image_path(a: &Path, b: &Path) -> bool {
    win::same_file_path(a, b)
}
fn matches_resolved(w: &Window, path: &Path, elevated: bool) -> bool {
    w.elevated == Some(elevated) && exact_image_path(Path::new(&w.executable), path)
}
fn layout_status(confirmed: usize, failures: usize) -> Status {
    if failures == 0 {
        Status::Success
    } else if confirmed > 0 {
        Status::Partial
    } else {
        Status::Failed
    }
}
fn clipboard_outcome(effect: win::ClipboardEffect) -> Outcome {
    match effect {
        win::ClipboardEffect::Copied => Outcome::success("Snippet copied"),
        win::ClipboardEffect::ClearedButCopyFailed => {
            Outcome::new(Status::Partial, "Clipboard cleared; copy failed")
                .with_diagnostic(DiagnosticCode::ClipboardCleared)
        }
        win::ClipboardEffect::CopiedButCloseFailed => {
            Outcome::new(Status::Partial, "Text copied; clipboard close failed")
                .with_diagnostic(DiagnosticCode::ClipboardCopiedCloseFailed)
        }
        win::ClipboardEffect::ClearedButCloseFailed => {
            Outcome::new(Status::Partial, "Clipboard cleared; copy and close failed")
                .with_diagnostic(DiagnosticCode::ClipboardClearedCloseFailed)
        }
    }
}
fn existing_placement(
    placement: Option<&Placement>,
    effect: win::FocusEffect,
) -> Option<&Placement> {
    placement.filter(|p| p.move_existing && effect == win::FocusEffect::Activated)
}
fn focus_partial(w: &Window, code: DiagnosticCode) -> Outcome {
    let mut out = Outcome::new(
        Status::Partial,
        "Window restored but foreground activation not verified",
    )
    .with_diagnostic(code);
    if win::valid(&w.id) {
        out = out.with_output(Output::Window(w.id.clone()));
    }
    out
}
fn window_placement_partial(w: &Window) -> Outcome {
    let mut out = Outcome::new(
        Status::Partial,
        "Window selected or launched; placement not verified",
    )
    .with_diagnostic(DiagnosticCode::WindowPlacementUnverified);
    if win::valid(&w.id) {
        out = out.with_output(Output::Window(w.id.clone()));
    }
    out
}
fn placement_cursor(ctx: &InvocationContext, area: Rect) -> [i32; 2] {
    if ctx.cursor_display.is_some() && area.contains(ctx.cursor) {
        ctx.cursor
    } else {
        [area.x + area.w / 2, area.y + area.h / 2]
    }
}
fn move_near(w: &Window, p: &Placement, ctx: &InvocationContext, c: &Control<'_>) -> Result<()> {
    let displays = win::displays()?;
    let d = target(&displays, &p.display, ctx, Some(w))?;
    let size = p.size.unwrap_or([w.rect.w, w.rect.h]);
    let cursor = placement_cursor(ctx, d.work);
    ensure!(
        same_display_topology(&displays, &win::displays()?),
        "Placement display topology changed"
    );
    let rect = geometry::near_cursor(d.work, cursor, size, p.center);
    win::place(&w.id, rect, c)?;
    let actual =
        native_observation(&w.id).ok_or_else(|| anyhow!("Placed window identity changed"))?;
    ensure!(
        smart_placement_verified(&actual, rect, &d, &displays, &win::displays()?),
        "Smart placement could not be verified"
    );
    interrupted(c)
}
fn smart_placement_verified(
    actual: &Window,
    rect: Rect,
    target: &Display,
    before: &[Display],
    after: &[Display],
) -> bool {
    !actual.minimized
        && !actual.maximized
        && actual.display == target.id
        && actual.rect.valid()
        && target.work.contains([actual.rect.x, actual.rect.y])
        && target.work.contains([
            actual.rect.x + actual.rect.w - 1,
            actual.rect.y + actual.rect.h - 1,
        ])
        && verified_native_geometry(actual, rect, before)
        && same_display_topology(before, after)
}
fn launch(exe: &str, args: &[String], cwd: &str, elevated: bool) -> Result<Option<Launched>> {
    win::validate_command_line(exe, args)?;
    if elevated {
        return Ok(win::shell(exe, args, cwd, true)?.map(Launched::Shell));
    }
    let executable = win::resolve_executable(exe)?;
    let resolved = executable
        .to_str()
        .ok_or_else(|| anyhow!("Executable path is not representable"))?;
    win::validate_command_line(resolved, args)?;
    let mut cmd = Command::new(executable);
    cmd.args(args);
    if !cwd.is_empty() {
        cmd.current_dir(cwd);
    }
    Ok(Some(Launched::Child(cmd.spawn()?)))
}
fn unobserved_command_launch() -> Outcome {
    Outcome::new(
        Status::Partial,
        "Windows accepted command; completion is unverified",
    )
    .with_diagnostic(DiagnosticCode::CommandUnverified)
}
enum Launched {
    Child(std::process::Child),
    Shell(win::Owned),
}
impl Launched {
    fn pid(&self) -> u32 {
        match self {
            Self::Child(p) => p.id(),
            Self::Shell(p) => win::pid(p),
        }
    }
    fn handle(&self) -> win::Handle {
        use std::os::windows::io::AsRawHandle;
        match self {
            Self::Child(p) => p.as_raw_handle() as win::Handle,
            Self::Shell(p) => p.0,
        }
    }
    fn wait_interval(&self, timeout: Duration) -> Result<bool> {
        win::wait_process(self.handle(), timeout)
    }
    fn exit(&mut self) -> Result<Option<i32>> {
        match self {
            Self::Child(p) => Ok(p.try_wait()?.map(|s| s.code().unwrap_or(-1))),
            Self::Shell(p) => win::exit_code(p),
        }
    }
}
fn unique_launched_window(
    before: &[Window],
    candidates: Vec<Window>,
    process: (u32, u64),
    exe: &str,
    elevated: bool,
    live: impl Fn(&WindowId) -> bool,
) -> Result<Option<Window>> {
    let (pid, started) = process;
    let mut candidates = candidates.into_iter().filter(|w| {
        w.id.pid == pid
            && w.id.started == started
            && matches_resolved(w, Path::new(exe), elevated)
            && !before.iter().any(|b| b.id == w.id)
            && live(&w.id)
    });
    let candidate = candidates.next();
    ensure!(
        candidates.next().is_none(),
        "Multiple new windows; cannot identify target"
    );
    Ok(candidate)
}
fn correlate(
    before: &[Window],
    p: &Launched,
    exe: &str,
    elevated: bool,
    c: &Control<'_>,
) -> Result<Window> {
    let deadline = (std::time::Instant::now() + Duration::from_secs(12)).min(c.deadline);
    let pid = p.pid();
    ensure!(pid != 0, "Launched process identity unavailable");
    let started = win::process_birth(p.handle())
        .ok_or_else(|| anyhow!("Launched process start time unavailable"))?;
    let _watch = win::WindowWatch::start(pid)?;
    while std::time::Instant::now() < deadline {
        interrupted(c)?;
        let epoch = win::window_change_epoch();
        if let Some(w) = unique_launched_window(
            before,
            win::windows_for_pid(pid)?,
            (pid, started),
            exe,
            elevated,
            win::valid,
        )? {
            return Ok(w);
        }
        if p.wait_interval(Duration::ZERO)? {
            bail!("Spawned process exited before a matching window appeared; delegated launch cannot be correlated");
        }
        if !win::wait_window_change(epoch, deadline, Some(p.handle()), c)? {
            break;
        }
    }
    bail!("No unambiguous new window from launched process")
}
pub(crate) fn same_display_topology(expected: &[Display], actual: &[Display]) -> bool {
    expected.len() == actual.len()
        && expected
            .iter()
            .all(|d| actual.iter().filter(|other| *other == d).count() == 1)
        && actual
            .iter()
            .all(|d| expected.iter().filter(|other| *other == d).count() == 1)
}
fn prepare_workflow_outputs<T>(
    selection: &WindowSelection,
    outputs: &BTreeMap<String, Output>,
    mut prepare: impl FnMut(LayoutWindow) -> Result<Option<T>>,
) -> Result<Vec<T>> {
    let mut result = Vec::new();
    let mut seen = Vec::new();
    for id in &selection.outputs {
        if result.len() >= selection.count {
            break;
        }
        let targets = match outputs.get(id) {
            Some(Output::Window(w)) => vec![LayoutWindow::Native(w.clone())],
            Some(Output::Browser { tab, .. }) => vec![LayoutWindow::Browser(tab.clone())],
            Some(Output::Windows(ws)) => ws.iter().cloned().map(LayoutWindow::Native).collect(),
            Some(Output::Layout(ws)) => ws.clone(),
            _ => bail!("Required workflow window output missing"),
        };
        for target in targets {
            if result.len() >= selection.count {
                break;
            }
            let duplicate = seen.iter().any(|existing| match (existing, &target) {
                (LayoutWindow::Native(a), LayoutWindow::Native(b)) => a == b,
                (LayoutWindow::Browser(a), LayoutWindow::Browser(b)) => {
                    a.profile == b.profile && a.session == b.session && a.window == b.window
                }
                _ => false,
            });
            if !duplicate {
                seen.push(target.clone());
                if let Some(value) = prepare(target)? {
                    result.push(value);
                }
            }
        }
    }
    Ok(result)
}

fn browser_layout_eligible(
    state: bridge::BrowserWindowState,
    include_minimized: bool,
) -> Result<bool> {
    match state {
        bridge::BrowserWindowState::Normal => Ok(true),
        bridge::BrowserWindowState::Minimized if !include_minimized => Ok(false),
        _ => bail!("Browser workflow layout requires normal windows; restore the selected browser window first"),
    }
}

impl Windows {
    fn commit_undo(&mut self, displays: Vec<Display>, entries: Vec<UndoEntry>) {
        if !entries.is_empty() {
            self.undo = Some(UndoBatch { displays, entries });
        }
    }
    fn apply(
        &mut self,
        displays: Vec<Display>,
        moves: Vec<(Window, Rect)>,
        preserve: bool,
        c: &Control<'_>,
    ) -> Outcome {
        if moves.is_empty() {
            return Outcome::new(Status::Failed, "No eligible windows");
        }
        let mut undo = Vec::new();
        let mut verified = Vec::new();
        let mut fail = 0;
        for (w, r) in &moves {
            if c.check().is_err() {
                break;
            }
            if !win::displays().is_ok_and(|current| same_display_topology(&displays, &current)) {
                fail += 1;
                break;
            }
            let (matched, entry) = native_move(w, *r, &displays, preserve, c);
            if matched {
                verified.push(w.id.clone());
            } else {
                fail += 1;
            }
            if let Some(entry) = entry {
                undo.push(UndoEntry::Native(Box::new(entry)));
            }
        }
        let unknown = undo
            .iter()
            .filter(|entry| matches!(entry, UndoEntry::Native(entry) if entry.applied.is_none()))
            .count();
        let changed = undo.len().saturating_sub(unknown);
        let status = c.check().err().unwrap_or(if unknown > 0 {
            Status::Partial
        } else {
            layout_status(verified.len().max(changed), fail)
        });
        self.commit_undo(displays, undo);
        let mut outcome = Outcome::new(
            status,
            format!(
                "{} verified; {changed} changed; {fail} failed",
                verified.len()
            ),
        )
        .with_layout(LayoutSummary {
            verified: verified.len(),
            changed,
            failed: fail,
            remaining: 0,
            unknown,
        })
        .with_output(Output::Windows(verified));
        if unknown > 0 {
            outcome = outcome.with_diagnostic(DiagnosticCode::LayoutOutcomeUnknown);
        }
        outcome
    }
    fn arrange_outputs(
        &mut self,
        selection: &WindowSelection,
        layout: &Layout,
        spacing: (i32, i32),
        target: (Display, Vec<Display>),
        outputs: &BTreeMap<String, Output>,
        c: &Control<'_>,
    ) -> Result<Outcome> {
        let (display, displays) = target;
        let live = win::windows()?;
        let needle = selection.executable_filter.to_lowercase();
        let prepared = prepare_workflow_outputs(selection, outputs, |id| {
            interrupted(c)?;
            match id {
                LayoutWindow::Native(id) => {
                    let w = live
                        .iter()
                        .find(|w| w.id == id)
                        .ok_or_else(|| anyhow!("Workflow output window is no longer live"))?;
                    Ok(((selection.include_minimized || !w.minimized)
                        && (needle.is_empty() || w.executable.to_lowercase().contains(&needle)))
                    .then(|| PreparedLayout::Native(w.clone())))
                }
                LayoutWindow::Browser(tab) => {
                    if !needle.is_empty() && !"chrome.exe".contains(&needle) {
                        return Ok(None);
                    }
                    let endpoint = bridge::layout_endpoint(&tab, c)?;
                    let state = bridge::layout_state(&endpoint, &tab, c)?;
                    if !browser_layout_eligible(state, selection.include_minimized)? {
                        return Ok(None);
                    }
                    let original = bridge::layout_snapshot(&endpoint, &tab, &displays, c)?;
                    Ok(Some(PreparedLayout::Browser(Box::new(
                        PreparedBrowserLayout {
                            tab,
                            endpoint,
                            original,
                        },
                    ))))
                }
            }
        })?;
        let mixed = prepared
            .iter()
            .any(|w| matches!(w, PreparedLayout::Browser(_)));
        if mixed {
            ensure!(
                prepared.iter().all(|w| match w {
                    PreparedLayout::Native(w) => {
                        !w.executable.is_empty() && basename(&w.executable) != "chrome.exe"
                    }
                    PreparedLayout::Browser(_) => true,
                }),
                "Native Chrome output cannot be mixed with browser window IDs"
            );
        }
        ensure!(
            displays.iter().any(|d| d == &display)
                && same_display_topology(&displays, &win::displays()?),
            "Layout displays changed during preparation"
        );
        let count = prepared.len();
        let cells = geometry::cells(display.work, layout, count, spacing.0, spacing.1)?;
        if prepared
            .iter()
            .all(|window| matches!(window, PreparedLayout::Native(_)))
        {
            let moves = prepared
                .into_iter()
                .zip(cells)
                .filter_map(|(window, cell)| match window {
                    PreparedLayout::Native(w) => Some((w, cell)),
                    PreparedLayout::Browser(_) => None,
                })
                .collect();
            let mut outcome = self.apply(displays, moves, false, c);
            if count < selection.count && outcome.status == Status::Success {
                outcome.status = Status::Partial;
            }
            return Ok(outcome);
        }
        let mut undo = Vec::new();
        let mut verified = Vec::new();
        let mut failed = 0;
        let mut unknown = 0;
        for (window, cell) in prepared.into_iter().zip(cells) {
            if c.check().is_err() {
                break;
            }
            if !win::displays().is_ok_and(|current| same_display_topology(&displays, &current)) {
                failed += 1;
                break;
            }
            match window {
                PreparedLayout::Native(w) => {
                    let (matched, entry) = native_move(&w, cell, &displays, false, c);
                    if matched {
                        verified.push(LayoutWindow::Native(w.id.clone()));
                    } else {
                        failed += 1;
                    }
                    if let Some(entry) = entry {
                        if entry.applied.is_none() {
                            unknown += 1;
                        }
                        undo.push(UndoEntry::Native(Box::new(entry)));
                    }
                }
                PreparedLayout::Browser(browser) => {
                    let PreparedBrowserLayout {
                        tab,
                        endpoint,
                        original,
                    } = *browser;
                    let result = bridge::layout_set(
                        &endpoint,
                        &tab,
                        bridge::BrowserLayoutMutation {
                            displays: &displays,
                            target: &display.id,
                            expected: original.bounds,
                            cell: Some(cell),
                            restore: None,
                        },
                        c,
                    );
                    match result {
                        Ok(bridge::BrowserLayoutResult::Observed(applied)) => {
                            if applied.matched
                                && win::displays()
                                    .is_ok_and(|current| same_display_topology(&displays, &current))
                            {
                                verified.push(LayoutWindow::Browser(tab.clone()));
                            } else {
                                failed += 1;
                            }
                            if let Some(entry) = BrowserUndo::from_change(tab, original, &applied) {
                                undo.push(UndoEntry::Browser(Box::new(entry)));
                            }
                        }
                        Ok(bridge::BrowserLayoutResult::Rejected) => failed += 1,
                        uncertain => {
                            let guard = match uncertain {
                                Ok(bridge::BrowserLayoutResult::Unknown(guard)) => guard,
                                _ => None,
                            };
                            let mut entry = BrowserUndo::unknown(tab, original, guard);
                            // A fresh exact snapshot is safe; another mutation is not.
                            let resolved =
                                bridge::layout_snapshot(&endpoint, &entry.tab, &displays, c)
                                    .ok()
                                    .filter(|_| {
                                        win::displays().is_ok_and(|current| {
                                            same_display_topology(&displays, &current)
                                        })
                                    })
                                    .is_some_and(|snapshot| entry.reconcile(&snapshot));
                            if !resolved {
                                if entry.applied.is_none() {
                                    unknown += 1;
                                }
                                undo.push(UndoEntry::Browser(Box::new(entry)));
                            }
                            failed += 1;
                        }
                    }
                }
            }
        }
        let status = c.check().err().unwrap_or({
            if verified.is_empty() && undo.is_empty() {
                Status::Failed
            } else if failed > 0 || count < selection.count {
                Status::Partial
            } else {
                Status::Success
            }
        });
        let changed = undo.len().saturating_sub(unknown);
        self.commit_undo(displays, undo);
        let mut outcome = Outcome::new(
            status,
            format!(
                "{} verified; {changed} changed; {failed} failed; {unknown} unverified effects retained for Undo",
                verified.len()
            ),
        ).with_layout(LayoutSummary { verified: verified.len(), changed, failed, remaining: 0, unknown })
        .with_output(Output::Layout(verified));
        if unknown > 0 {
            outcome = outcome.with_diagnostic(DiagnosticCode::LayoutOutcomeUnknown);
        }
        Ok(outcome)
    }
    fn perform(
        &mut self,
        a: &Action,
        s: &Settings,
        ctx: &InvocationContext,
        o: &BTreeMap<String, Output>,
        c: &Control<'_>,
    ) -> Result<Outcome> {
        interrupted(c)?;
        match a {
            Action::CopySnippet { snippet } => {
                let text = &s
                    .snippets
                    .iter()
                    .find(|s| &s.id == snippet)
                    .ok_or_else(|| anyhow!("Snippet missing"))?
                    .text;
                Ok(clipboard_outcome(win::clipboard(text, c)?))
            }
            Action::Focus {
                window,
                toggle,
                placement,
            } => {
                let w = selected(window, ctx, o)?;
                let effect = win::focus(&w.id, *toggle, c)?;
                if effect == win::FocusEffect::RestoredWithoutActivation {
                    interrupted(c)?;
                    return Ok(focus_partial(
                        &w,
                        DiagnosticCode::WindowRestoredFocusUnverified,
                    ));
                }
                if let Some(p) = existing_placement(placement.as_ref(), effect) {
                    if move_near(&w, p, ctx, c).is_err() {
                        interrupted(c)?;
                        return Ok(window_placement_partial(&w));
                    }
                }
                Ok(Outcome::success("Window action completed").with_output(Output::Window(w.id)))
            }
            Action::Launch {
                executable,
                args,
                cwd,
                mode,
                elevated,
                placement,
            } => {
                // Custom argument lists are preserved, but reuse still needs
                // the same exact package identity as a default launch.
                let recipe = crate::terminal_recipe::Recipe::resolve(executable, &[]);
                let bare_alias =
                    matches!(executable.to_ascii_lowercase().as_str(), "wt" | "wt.exe");
                ensure!(
                    !bare_alias || recipe.is_some(),
                    "Windows Terminal alias could not be verified"
                );
                // Unpackaged Terminal is a direct launch, not a cooperative
                // registered recipe. Never guess a host from a bare basename.
                let direct_terminal =
                    recipe.is_none() && basename(executable) == "windowsterminal.exe";
                let direct_path = if recipe.is_none() {
                    win::resolve_application_image(executable)?
                } else {
                    None
                };
                ensure!(
                    recipe
                        .as_ref()
                        .is_none_or(|recipe| recipe.alias_unchanged()),
                    "Terminal alias changed before inventory"
                );
                let before = win::windows()?;
                if *mode != LaunchMode::AlwaysNew {
                    let mru = win::recent_from(&before);
                    let found = mru.iter().chain(before.iter()).find(|w| match &recipe {
                        Some(recipe) => {
                            w.elevated == Some(*elevated) && recipe.matches_host(&w.executable)
                        }
                        None => direct_path
                            .as_ref()
                            .is_some_and(|path| matches_resolved(w, path, *elevated)),
                    });
                    if let Some(w) = found {
                        ensure!(
                            recipe
                                .as_ref()
                                .is_none_or(|recipe| recipe.alias_unchanged()),
                            "Terminal alias changed before reuse"
                        );
                        let effect = win::focus(&w.id, *mode == LaunchMode::Toggle, c)?;
                        if effect == win::FocusEffect::RestoredWithoutActivation {
                            interrupted(c)?;
                            return Ok(focus_partial(
                                w,
                                DiagnosticCode::WindowRestoredFocusUnverified,
                            ));
                        }
                        if let Some(p) = existing_placement(placement.as_ref(), effect) {
                            if move_near(w, p, ctx, c).is_err() {
                                interrupted(c)?;
                                return Ok(window_placement_partial(w));
                            }
                        }
                        return Ok(Outcome::success("Existing window selected")
                            .with_output(Output::Window(w.id.clone())));
                    }
                    ensure!(
                        *mode != LaunchMode::FocusOnly,
                        "No matching application window"
                    );
                }
                interrupted(c)?;
                let probe = if let Some(recipe) = recipe.as_ref().filter(|_| args.is_empty()) {
                    if !recipe.privilege_compatible(*elevated)? {
                        return Ok(Outcome::new(Status::Failed, "Terminal default profile requests elevation; select an elevated launch explicitly")
                            .with_diagnostic(DiagnosticCode::TerminalElevationConflict));
                    }
                    Some(crate::terminal::Probe::prepare(cwd)?)
                } else {
                    None
                };
                interrupted(c)?;
                let launch_args = probe
                    .as_ref()
                    .map_or(args.as_slice(), |probe| probe.args.as_slice());
                let resolved_launch = direct_path
                    .as_ref()
                    .map(|path| {
                        path.to_str()
                            .ok_or_else(|| anyhow!("Resolved executable path is not representable"))
                    })
                    .transpose()?;
                let launch_executable = recipe.as_ref().map_or_else(
                    || resolved_launch.unwrap_or(executable.as_str()),
                    |recipe| recipe.executable.as_str(),
                );
                ensure!(
                    recipe
                        .as_ref()
                        .is_none_or(|recipe| recipe.alias_unchanged()),
                    "Terminal alias changed before launch"
                );
                let process = launch(launch_executable, launch_args, cwd, *elevated)?;
                let result = match (probe, process) {
                    (Some(probe), _process) => probe.wait(*elevated, c).and_then(|window| {
                        ensure!(
                            recipe
                                .as_ref()
                                .is_some_and(|recipe| recipe.matches_host(&window.executable)),
                            "Terminal delegated to a different package or executable"
                        );
                        Ok(window)
                    }),
                    (None, Some(process)) => (|| -> Result<Window> {
                        let actual_image = win::process_image(process.handle());
                        let expected = match recipe.as_ref() {
                            Some(recipe) => recipe.host_image().to_owned(),
                            None => {
                                let actual = actual_image.as_ref().ok_or_else(|| {
                                    anyhow!("Direct process image could not be verified")
                                })?;
                                ensure!(
                                    actual.is_absolute(),
                                    "Direct process image is not absolute"
                                );
                                if let Some(resolved) = &direct_path {
                                    ensure!(
                                        exact_image_path(actual, resolved),
                                        "Launched image differs from selected executable"
                                    );
                                }
                                if direct_terminal {
                                    ensure!(
                                        basename(&actual.to_string_lossy())
                                            == "windowsterminal.exe",
                                        "Direct Terminal process image could not be verified"
                                    );
                                }
                                actual
                                    .to_str()
                                    .ok_or_else(|| anyhow!("Process path is not representable"))?
                                    .to_owned()
                            }
                        };
                        correlate(&before, &process, &expected, *elevated, c).and_then(|window| {
                            ensure!(
                                recipe
                                    .as_ref()
                                    .is_none_or(|recipe| recipe.matches_host(&window.executable)),
                                "Terminal direct launch returned a different package"
                            );
                            Ok(window)
                        })
                    })(),
                    (None, None) => Err(anyhow!("Application launched without observable process")),
                };
                let w = match result {
                    Ok(w) => w,
                    Err(e) => {
                        interrupted(c)?;
                        return Ok(Outcome::new(
                            Status::Partial,
                            format!("Windows accepted launch but window was not verified: {e}"),
                        )
                        .with_diagnostic(DiagnosticCode::LaunchUnverified));
                    }
                };
                if let Some(p) = placement {
                    if move_near(&w, p, ctx, c).is_err() {
                        interrupted(c)?;
                        return Ok(window_placement_partial(&w));
                    }
                }
                if !matches!(win::focus(&w.id, false, c), Ok(win::FocusEffect::Activated)) {
                    interrupted(c)?;
                    let mut out = Outcome::new(
                        Status::Partial,
                        "Application launched but focus not verified",
                    )
                    .with_diagnostic(DiagnosticCode::LaunchFocusUnverified);
                    if win::valid(&w.id) {
                        out = out.with_output(Output::Window(w.id));
                    }
                    return Ok(out);
                }
                Ok(Outcome::success("New application window verified")
                    .with_output(Output::Window(w.id)))
            }
            Action::Command {
                executable,
                args,
                cwd,
                elevated,
            } => {
                interrupted(c)?;
                let Some(mut p) = launch(executable, args, cwd, *elevated)? else {
                    return Ok(unobserved_command_launch());
                };
                loop {
                    if let Err(status) = c.check() {
                        let mut terminated = false;
                        if let Launched::Child(child) = &mut p {
                            if child.kill().is_ok() {
                                let until = std::time::Instant::now() + Duration::from_millis(250);
                                while std::time::Instant::now() < until {
                                    match child.try_wait() {
                                        Ok(None) => std::thread::sleep(Duration::from_millis(10)),
                                        Ok(Some(_)) => {
                                            terminated = true;
                                            break;
                                        }
                                        Err(_) => break,
                                    }
                                }
                            }
                        }
                        return Ok(Outcome::new(
                            status,
                            if terminated {
                                "Command interrupted and process exited"
                            } else {
                                "Command interrupted; process may still be running"
                            },
                        ));
                    }
                    if let Some(code) = p.exit()? {
                        return Ok(Outcome::new(
                            if code == 0 {
                                Status::Success
                            } else {
                                Status::Failed
                            },
                            format!("Process exit code: {code}"),
                        )
                        .with_output(Output::ExitCode(code)));
                    }
                    let _ = p.wait_interval(
                        c.deadline
                            .saturating_duration_since(std::time::Instant::now())
                            .min(Duration::from_millis(100)),
                    )?;
                }
            }
            Action::Browser {
                url,
                profile,
                mode,
                fallback,
                system,
                selected,
                placement,
            } => {
                if *system {
                    ensure!(
                        *mode == BrowserMode::NewTab
                            && selected.is_none()
                            && profile.is_none()
                            && placement.is_none(),
                        "Default handler only supports basic URL opening"
                    );
                    interrupted(c)?;
                    win::shell(url, &[], "", false)?;
                    return Ok(Outcome::success("URL handed to the system handler"));
                }
                let (mut tab, endpoint) = bridge::action(
                    url,
                    profile.as_deref(),
                    mode,
                    fallback,
                    selected.as_ref(),
                    c,
                )?;
                if !tab.focused {
                    return Ok(Outcome::new(Status::Partial, "Browser focus not verified")
                        .with_diagnostic(DiagnosticCode::BrowserFocusUnverified)
                        .with_output(Output::Browser { tab, window: None }));
                }
                if let Some(p) = placement
                    .as_ref()
                    .filter(|p| tab.created_window || p.move_existing)
                {
                    let created = tab.created_window;
                    let result = (|| -> Result<TabId> {
                        let ds = win::displays()?;
                        let target_id = match &p.display {
                            DisplayTarget::Existing => None,
                            DisplayTarget::Named(id) => Some(id.clone()),
                            DisplayTarget::Cursor => {
                                Some(captured_target(&ds, ctx.cursor_display.as_ref())?.id)
                            }
                            DisplayTarget::Foreground => {
                                Some(captured_target(&ds, ctx.foreground_display.as_ref())?.id)
                            }
                            DisplayTarget::Primary => Some(
                                ds.iter()
                                    .find(|d| d.primary)
                                    .ok_or_else(|| anyhow!("Primary display missing"))?
                                    .id
                                    .clone(),
                            ),
                        };
                        let placed = bridge::place(
                            &endpoint,
                            &tab,
                            bridge::BrowserPlacement {
                                displays: &ds,
                                target: target_id.as_deref(),
                                cursor: ctx.cursor_display.as_ref().map(|_| ctx.cursor),
                                size: p.size,
                                center: p.center,
                            },
                            c,
                        )?;
                        ensure!(
                            same_display_topology(&ds, &win::displays()?),
                            "Native display topology changed during Chrome placement"
                        );
                        Ok(placed)
                    })();
                    match result {
                        Ok(mut placed) => {
                            placed.created_window = created;
                            tab = placed;
                        }
                        Err(_) => {
                            return Ok(Outcome::new(
                                Status::Partial,
                                "Browser placement not verified",
                            )
                            .with_diagnostic(DiagnosticCode::BrowserPlacementUnverified)
                            .with_output(Output::Browser { tab, window: None }));
                        }
                    }
                }
                Ok(Outcome::success("Browser tab operation completed")
                    .with_output(Output::Browser { tab, window: None }))
            }
            Action::Arrange {
                selection,
                display,
                layout,
                gap,
                padding,
            } => {
                let displays = win::displays()?;
                let d = target(&displays, display, ctx, None)?;
                if selection.rule == Selection::WorkflowOutputs {
                    return self.arrange_outputs(
                        selection,
                        layout,
                        (*gap, *padding),
                        (d, displays),
                        o,
                        c,
                    );
                }
                let all = if selection.rule == Selection::Recent {
                    win::recent()?
                } else {
                    win::windows()?
                };
                let ws = geometry::select(
                    &all,
                    selection,
                    if selection.rule == Selection::Visible {
                        Some(d.id.as_str())
                    } else {
                        None
                    },
                );
                let count = ws.len();
                let cells = geometry::cells(d.work, layout, count, *gap, *padding)?;
                let mut out = self.apply(displays, ws.into_iter().zip(cells).collect(), false, c);
                if count < selection.count && out.status == Status::Success {
                    out.status = Status::Partial;
                    out.message = format!(
                        "Only {count} of {} requested windows available; {}",
                        selection.count, out.message
                    );
                }
                Ok(out)
            }
            Action::Transfer {
                window,
                display,
                group,
                include_minimized,
            } => {
                let displays = win::displays()?;
                let w = selected(window, ctx, o)?;
                let src = named(&displays, &w.display)?;
                let dst = named(&displays, display)?;
                ensure!(
                    !display.starts_with("session:"),
                    "Destination display identity is not stable"
                );
                ensure!(src.id != dst.id, "Window already on target display");
                let ws = if *group {
                    group_snapshot(win::windows()?, &w, *include_minimized)?
                } else {
                    vec![w]
                };
                Ok(self.apply(
                    displays,
                    ws.into_iter()
                        .map(|w| {
                            let r = geometry::transfer(w.rect, src.work, dst.work);
                            (w, r)
                        })
                        .collect(),
                    true,
                    c,
                ))
            }
            Action::Swap {
                first,
                second,
                include_minimized,
            } => {
                ensure!(
                    !first.starts_with("session:") && !second.starts_with("session:"),
                    "Display identity is not stable"
                );
                let displays = win::displays()?;
                let a = named(&displays, first)?;
                let b = named(&displays, second)?;
                ensure!(a.id != b.id, "Select two distinct displays");
                let snapshot = win::windows()?;
                let moves = snapshot
                    .into_iter()
                    .filter(|w| *include_minimized || !w.minimized)
                    .filter_map(|w| {
                        let r = if w.display == a.id {
                            geometry::transfer(w.rect, a.work, b.work)
                        } else if w.display == b.id {
                            geometry::transfer(w.rect, b.work, a.work)
                        } else {
                            return None;
                        };
                        Some((w, r))
                    })
                    .collect();
                Ok(self.apply(displays, moves, true, c))
            }
            Action::Undo => {
                let displays = win::displays()?;
                let batch = self
                    .undo
                    .as_mut()
                    .ok_or_else(|| anyhow!("No layout operation to undo"))?;
                ensure!(
                    same_display_topology(&batch.displays, &displays),
                    "Layout display topology changed"
                );
                let mut remaining = Vec::new();
                let (mut restored, mut changed) = (0, 0);
                for mut entry in std::mem::take(&mut batch.entries).into_iter().rev() {
                    if c.check().is_err()
                        || !win::displays()
                            .is_ok_and(|current| same_display_topology(&displays, &current))
                    {
                        remaining.push(entry);
                        continue;
                    }
                    let (complete, progress) = match &mut entry {
                        UndoEntry::Native(entry) => {
                            entry.restore_with(native_observation, |before, original| {
                                let (placed, issued) = win::place_tracked(
                                    &before.id,
                                    original.rect,
                                    original.minimized || original.maximized,
                                    c,
                                );
                                let matched =
                                    placed.is_ok() && win::restore_state(original, c).is_ok();
                                (matched, issued)
                            })
                        }
                        UndoEntry::Browser(entry) => entry.restore(&displays, c),
                    };
                    let topology_verified = win::displays()
                        .is_ok_and(|current| same_display_topology(&displays, &current));
                    if complete && topology_verified {
                        restored += 1;
                    } else {
                        if progress {
                            changed += 1;
                        }
                        remaining.push(entry);
                    }
                }
                remaining.reverse();
                let count = remaining.len();
                let unknown = remaining
                    .iter()
                    .filter(|entry| match entry {
                        UndoEntry::Browser(entry) => entry.applied.is_none(),
                        UndoEntry::Native(entry) => entry.applied.is_none(),
                    })
                    .count();
                batch.entries = remaining;
                if count == 0 {
                    self.undo = None;
                }
                let mut outcome = Outcome::new(
                    c.check().err().unwrap_or(if unknown > 0 {
                        Status::Partial
                    } else {
                        layout_status(restored + changed, count)
                    }),
                    format!("{restored} restored; {count} remaining; {unknown} unverified"),
                )
                .with_layout(LayoutSummary {
                    verified: restored,
                    changed,
                    failed: 0,
                    remaining: count,
                    unknown,
                });
                if unknown > 0 {
                    outcome = outcome.with_diagnostic(DiagnosticCode::LayoutOutcomeUnknown);
                }
                Ok(outcome)
            }
            Action::Workflow { .. } => bail!("Workflow must run through action engine"),
        }
    }
}
impl Platform for Windows {
    fn snapshot(&self, source: &str) -> InvocationContext {
        win::snapshot(source)
    }
    fn windows(&self, recent: bool) -> Result<Vec<Window>> {
        if recent {
            win::recent()
        } else {
            win::windows()
        }
    }
    fn displays(&self) -> Result<Vec<Display>> {
        win::displays()
    }
    fn condition(
        &mut self,
        condition: &Condition,
        ctx: &InvocationContext,
        outputs: &BTreeMap<String, Output>,
        c: &Control<'_>,
    ) -> Result<bool> {
        interrupted(c)?;
        match condition {
            Condition::WindowExists(WindowTarget::Durable {
                executable,
                title,
                elevated,
            }) => {
                let windows = win::windows()?;
                Ok(windows
                    .iter()
                    .filter(|w| durable_matches(w, executable, title, *elevated))
                    .count()
                    == 1)
            }
            Condition::WindowExists(t) => Ok(selected(t, ctx, outputs).is_ok()),
            Condition::DisplayExists(id) => Ok(win::displays()?.iter().any(|d| &d.id == id)),
            Condition::UrlExists(url) => {
                Ok(bridge::tabs(c)?.iter().any(|t| exact_url(&t.url, url)))
            }
            _ => Ok(true),
        }
    }
    fn execute(
        &mut self,
        action: &Action,
        settings: &Settings,
        ctx: &InvocationContext,
        outputs: &BTreeMap<String, Output>,
        control: &Control<'_>,
    ) -> Outcome {
        let code = match action {
            Action::CopySnippet { .. } => DiagnosticCode::ClipboardFailed,
            Action::Focus { .. } => DiagnosticCode::WindowFailed,
            Action::Launch { .. } => DiagnosticCode::LaunchFailed,
            Action::Command { .. } => DiagnosticCode::CommandFailed,
            Action::Browser { .. } => DiagnosticCode::BrowserFailed,
            Action::Workflow { .. } => DiagnosticCode::WorkflowFailed,
            _ => DiagnosticCode::LayoutFailed,
        };
        let mut outcome = match self.perform(action, settings, ctx, outputs, control) {
            Ok(o) => o,
            Err(e) => {
                let uncertain = e.is::<bridge::BrowserMutationUnknown>();
                let status = control.check().err().unwrap_or(if uncertain {
                    Status::Partial
                } else {
                    Status::Failed
                });
                let mut out = Outcome::new(status, e.to_string());
                if uncertain {
                    out = out.with_diagnostic(DiagnosticCode::BrowserOutcomeUnknown);
                }
                out
            }
        };
        if matches!(outcome.status, Status::Partial | Status::Failed)
            && outcome.diagnostic.is_none()
        {
            outcome.diagnostic = Some(code);
        }
        outcome
    }
}

#[cfg(test)]
mod focus_effect_tests {
    use super::*;
    #[test]
    fn verified_minimize_never_selects_existing_window_placement() {
        let mut p = Placement {
            display: DisplayTarget::Cursor,
            size: Some([800, 600]),
            center: true,
            move_existing: true,
        };
        assert!(existing_placement(Some(&p), win::FocusEffect::Minimized).is_none());
        assert_eq!(
            existing_placement(Some(&p), win::FocusEffect::Activated),
            Some(&p)
        );
        p.move_existing = false;
        assert!(existing_placement(Some(&p), win::FocusEffect::Activated).is_none());
        assert!(existing_placement(None, win::FocusEffect::Activated).is_none());
    }
}

#[cfg(test)]
mod clipboard_outcome_tests {
    use super::*;
    #[test]
    fn confirmed_clipboard_clear_has_typed_public_partial_outcome() {
        let outcome = clipboard_outcome(win::ClipboardEffect::ClearedButCopyFailed).redacted();
        assert_eq!(outcome.status, Status::Partial);
        assert_eq!(outcome.diagnostic, Some(DiagnosticCode::ClipboardCleared));
        assert_eq!(
            outcome.message,
            "Clipboard was cleared, but Windows refused the new text"
        );
        assert_eq!(
            clipboard_outcome(win::ClipboardEffect::Copied).status,
            Status::Success
        );
        for (effect, diagnostic) in [
            (
                win::ClipboardEffect::CopiedButCloseFailed,
                DiagnosticCode::ClipboardCopiedCloseFailed,
            ),
            (
                win::ClipboardEffect::ClearedButCloseFailed,
                DiagnosticCode::ClipboardClearedCloseFailed,
            ),
        ] {
            let outcome = clipboard_outcome(effect).redacted();
            assert_eq!(outcome.status, Status::Partial);
            assert_eq!(outcome.diagnostic, Some(diagnostic));
        }
    }
}

#[cfg(test)]
mod layout_status_tests {
    use super::*;
    #[test]
    fn verified_geometry_with_failed_state_restore_is_partial() {
        assert_eq!(layout_status(1, 1), Status::Partial);
        assert_eq!(layout_status(0, 1), Status::Failed);
        assert_eq!(layout_status(1, 0), Status::Success);
    }
}

#[cfg(test)]
mod cursor_placement_tests {
    use super::*;
    #[test]
    fn missing_cursor_does_not_anchor_at_zero() {
        let area = Rect {
            x: 0,
            y: 0,
            w: 1000,
            h: 800,
        };
        let ctx = InvocationContext::default();
        assert_eq!(placement_cursor(&ctx, area), [500, 400]);
    }
}

#[cfg(test)]
mod mixed_workflow_tests {
    use super::*;
    #[test]
    fn direct_image_requires_exact_path_and_elevation() {
        let w = Window {
            executable: r"C:\terminal\WindowsTerminal.exe".into(),
            elevated: Some(false),
            ..Default::default()
        };
        assert!(matches_resolved(
            &w,
            Path::new(r"C:\terminal\WindowsTerminal.exe"),
            false
        ));
        assert!(!matches_resolved(
            &w,
            Path::new("WindowsTerminal.exe"),
            false
        ));
        assert!(!matches_resolved(
            &w,
            Path::new(r"C:\terminal\WindowsTerminal.exe"),
            true
        ));
        assert!(!matches_resolved(
            &w,
            Path::new(r"C:\other\WindowsTerminal.exe"),
            false
        ));
    }
    #[test]
    fn direct_launch_ignores_existing_and_unrelated_process_windows() {
        let w = Window {
            id: WindowId {
                handle: 10,
                pid: 20,
                started: 30,
                generation: 1,
            },
            executable: r"C:\terminal\WindowsTerminal.exe".into(),
            elevated: Some(false),
            ..Default::default()
        };
        let mut old = w.clone();
        old.id.handle = 11;
        let mut unrelated = w.clone();
        unrelated.id.pid = 21;
        let mut stale = w.clone();
        stale.id.started = 29;
        let mut dead = w.clone();
        dead.id.handle = 12;
        let result = unique_launched_window(
            std::slice::from_ref(&old),
            vec![old.clone(), unrelated, stale, dead, w.clone()],
            (20, 30),
            r"C:\terminal\WindowsTerminal.exe",
            false,
            |id| id.handle != 12,
        )
        .unwrap()
        .unwrap();
        assert_eq!(result.id, w.id);
        let mut second = w.clone();
        second.id.handle = 13;
        assert!(unique_launched_window(
            &[],
            vec![w, second],
            (20, 30),
            r"C:\terminal\WindowsTerminal.exe",
            false,
            |_| true,
        )
        .is_err());
    }
    #[test]
    fn layout_topology_rejects_changed_geometry_and_duplicate_displays() {
        let a = Display {
            id: "a".into(),
            dpi: 96,
            ..Default::default()
        };
        let b = Display {
            id: "b".into(),
            dpi: 144,
            ..Default::default()
        };
        assert!(same_display_topology(
            &[a.clone(), b.clone()],
            &[b.clone(), a.clone()]
        ));
        assert!(!same_display_topology(
            &[a.clone(), b.clone()],
            &[a.clone(), a.clone()]
        ));
        let changed = Display {
            dpi: 120,
            ..b.clone()
        };
        assert!(!same_display_topology(&[a.clone(), b], &[a, changed]));
    }
    #[test]
    fn mixed_workflow_outputs_keep_order_and_deduplicate_browser_window_identity() {
        let tab = TabId {
            profile: "profile".into(),
            session: "session".into(),
            window: 4,
            tab: 1,
            url: "https://example.com/".into(),
            window_bounds: None,
            focused: false,
            created_window: true,
        };
        let other_tab = TabId {
            tab: 2,
            ..tab.clone()
        };
        let native = WindowId {
            handle: 10,
            ..Default::default()
        };
        let outputs = BTreeMap::from([
            ("native".into(), Output::Window(native.clone())),
            (
                "browser".into(),
                Output::Browser {
                    tab: tab.clone(),
                    window: None,
                },
            ),
            (
                "duplicate".into(),
                Output::Browser {
                    tab: other_tab,
                    window: None,
                },
            ),
        ]);
        let mut selection = WindowSelection {
            rule: Selection::WorkflowOutputs,
            count: 2,
            executable_filter: String::new(),
            include_minimized: false,
            outputs: vec!["native".into(), "browser".into(), "duplicate".into()],
        };
        assert_eq!(
            prepare_workflow_outputs(&selection, &outputs, |target| Ok(Some(target))).unwrap(),
            vec![LayoutWindow::Native(native), LayoutWindow::Browser(tab)]
        );
        selection.outputs.push("missing".into());
        assert_eq!(
            prepare_workflow_outputs(&selection, &outputs, |target| Ok(Some(target)))
                .unwrap()
                .len(),
            2
        );
        selection.count = 3;
        assert!(prepare_workflow_outputs(&selection, &outputs, |target| Ok(Some(target))).is_err());
    }
}

#[cfg(test)]
mod browser_partial_undo_tests {
    use super::*;
    #[test]
    fn confirmed_partial_change_retains_original_and_actual_bounds() {
        let tab = TabId {
            profile: "test".into(),
            session: "session".into(),
            tab: 1,
            window: 2,
            url: "https://example.com/".into(),
            window_bounds: None,
            focused: false,
            created_window: false,
        };
        let bounds = Rect {
            x: 10,
            y: 20,
            w: 800,
            h: 600,
        };
        let original = bridge::BrowserLayoutSnapshot {
            tab: tab.clone(),
            bounds,
            display: "display".into(),
            work: bounds,
        };
        let change = bridge::BrowserLayoutChange {
            tab: tab.clone(),
            bounds: Rect { x: 30, ..bounds },
            matched: false,
        };
        let entry = BrowserUndo::from_change(tab.clone(), original.clone(), &change).unwrap();
        assert_eq!(entry.original.bounds, bounds);
        assert_eq!(entry.applied, Some(change.bounds));
        assert!(!change.matched);
        let unchanged = bridge::BrowserLayoutChange { bounds, ..change };
        assert!(BrowserUndo::from_change(tab, original, &unchanged).is_none());

        let native_before = Window {
            id: WindowId {
                handle: 10,
                pid: 1,
                started: 2,
                generation: 3,
            },
            rect: bounds,
            display: "display".into(),
            ..Default::default()
        };
        let native_after = Window {
            rect: Rect { x: 50, ..bounds },
            ..native_before.clone()
        };
        let native = NativeUndo::from_change(native_before, native_after).unwrap();
        let mut platform = Windows::default();
        platform.commit_undo(
            vec![],
            vec![
                UndoEntry::Native(Box::new(native)),
                UndoEntry::Browser(Box::new(entry)),
            ],
        );
        platform.commit_undo(vec![], vec![]);
        let batch = platform.undo.as_ref().unwrap();
        assert_eq!(batch.entries.len(), 2);
        assert!(matches!(&batch.entries[0], UndoEntry::Native(_)));
        assert!(matches!(&batch.entries[1], UndoEntry::Browser(_)));
    }
}

#[cfg(test)]
mod native_undo_tests {
    use super::*;
    fn window(x: i32) -> Window {
        Window {
            id: WindowId {
                handle: 10,
                pid: 1,
                started: 2,
                generation: 3,
            },
            rect: Rect {
                x,
                y: 0,
                w: 800,
                h: 600,
            },
            display: "display".into(),
            ..Default::default()
        }
    }
    #[test]
    fn issued_unconfirmed_move_remains_unknown_even_if_initial_bounds_are_unchanged() {
        let before = window(0);
        assert!(matches!(
            native_transition(&before, |_| Some(before.clone()), |_| (false, true)),
            NativeTransition::Unknown { confirmed: false }
        ));
        let mut entry = NativeUndo::unknown(before.clone(), None);
        assert_eq!(
            entry.restore_with(|_| Some(before.clone()), |_, _| panic!("unconfirmed")),
            (false, false)
        );
        assert_eq!(
            entry.restore_with(|_| Some(window(20)), |_, _| panic!("late unconfirmed move")),
            (false, false)
        );
        assert!(entry.applied.is_none());
    }
    #[test]
    fn partially_applied_native_move_records_actual_geometry() {
        let before = window(0);
        let actual = window(40);
        let mut observations = [before.clone(), actual.clone()].into_iter();
        let NativeTransition::Observed {
            matched,
            actual: after,
        } = native_transition(&before, |_| observations.next(), |_| (false, true))
        else {
            panic!("expected observed partial mutation");
        };
        assert!(!matched);
        let entry = NativeUndo::from_change(before.clone(), after).unwrap();
        assert!(same_native_state(&entry.original, &before));
        assert!(same_native_state(entry.applied.as_ref().unwrap(), &actual));
    }
    #[test]
    fn changed_or_reused_window_is_not_mutated_by_undo() {
        let expected = window(20);
        for actual in [
            window(30),
            Window {
                id: WindowId {
                    generation: 4,
                    ..expected.id.clone()
                },
                ..expected.clone()
            },
        ] {
            assert!(matches!(
                native_transition(
                    &expected,
                    |_| Some(actual.clone()),
                    |_| panic!("unexpected mutation")
                ),
                NativeTransition::Rejected
            ));
        }
    }
    #[test]
    fn empty_batch_preserves_previous_undo() {
        let mut platform = Windows::default();
        let entry = NativeUndo::from_change(window(0), window(20)).unwrap();
        platform.commit_undo(vec![], vec![UndoEntry::Native(Box::new(entry))]);
        platform.commit_undo(vec![], vec![]);
        let batch = platform.undo.as_ref().unwrap();
        assert_eq!(batch.entries.len(), 1);
        assert!(
            matches!(&batch.entries[0], UndoEntry::Native(entry) if entry.applied.as_ref().unwrap().rect.x == 20)
        );
    }
    #[test]
    fn state_only_change_is_recoverable() {
        let before = window(0);
        let after = Window {
            minimized: true,
            ..before.clone()
        };
        assert!(NativeUndo::from_change(before, after).is_some());
    }
    #[test]
    fn pre_mutation_failure_does_not_claim_external_change() {
        let before = window(0);
        let mut observations = [before.clone(), window(30)].into_iter();
        assert!(matches!(
            native_transition(&before, |_| observations.next(), |_| (false, false)),
            NativeTransition::Rejected
        ));
        assert_eq!(observations.next().unwrap().rect.x, 30);
    }
    #[test]
    fn lost_or_reused_post_mutation_identity_retains_uncertainty() {
        let before = window(0);
        let mut observations = [
            Some(before.clone()),
            Some(Window {
                id: WindowId {
                    generation: 4,
                    ..before.id.clone()
                },
                ..window(20)
            }),
        ]
        .into_iter();
        assert!(matches!(
            native_transition(&before, |_| observations.next().flatten(), |_| (true, true)),
            NativeTransition::Unknown { confirmed: true }
        ));
        let mut observations = [Some(before.clone()), None].into_iter();
        assert!(matches!(
            native_transition(&before, |_| observations.next().flatten(), |_| (true, true)),
            NativeTransition::Unknown { confirmed: true }
        ));
    }
    #[test]
    fn partial_native_restore_updates_retry_guard() {
        let mut entry = NativeUndo::from_change(window(0), window(40)).unwrap();
        assert_eq!(entry.observe_restore(false, window(20)), (false, true));
        assert_eq!(entry.applied.as_ref().unwrap().rect.x, 20);
        assert!(matches!(
            native_transition(
                entry.applied.as_ref().unwrap(),
                |_| Some(window(40)),
                |_| panic!("stale guard must not mutate")
            ),
            NativeTransition::Rejected
        ));
        assert_eq!(entry.observe_restore(true, window(0)), (true, true));
    }

    #[test]
    fn confirmed_manual_restore_is_reconciled_without_mutation() {
        let mut entry = NativeUndo::from_change(window(0), window(20)).unwrap();
        assert_eq!(
            entry.restore_with(|_| Some(window(0)), |_, _| panic!("already restored")),
            (true, false)
        );
        assert_eq!(
            entry.restore_with(|_| Some(window(30)), |_, _| panic!("third state")),
            (false, false)
        );
    }

    #[test]
    fn confirmed_unknown_reacquires_only_its_exact_guard() {
        let mut entry = NativeUndo::unknown(window(0), Some(window(20)));
        assert_eq!(
            entry.restore_with(|_| Some(window(30)), |_, _| panic!("third state")),
            (false, false)
        );
        let mut observations = [window(20), window(20), window(0)].into_iter();
        assert_eq!(
            entry.restore_with(
                |_| observations.next(),
                |before, original| {
                    assert_eq!(before.rect.x, 20);
                    assert_eq!(original.rect.x, 0);
                    (true, true)
                }
            ),
            (true, true)
        );
    }
}

#[cfg(test)]
mod checked_snapshot_tests {
    use super::*;
    #[test]
    fn target_resolution_uses_planned_inventory() {
        let d = Display {
            id: "target".into(),
            primary: true,
            ..Default::default()
        };
        let ctx = InvocationContext::default();
        assert_eq!(
            target(
                std::slice::from_ref(&d),
                &DisplayTarget::Primary,
                &ctx,
                None
            )
            .unwrap(),
            d
        );
        assert!(named(&[], "target").is_err());
        assert!(named(&[d.clone(), d], "target").is_err());
    }
    #[test]
    fn preserved_window_must_match_geometry_and_display() {
        let rect = Rect {
            x: 100,
            y: 100,
            w: 800,
            h: 600,
        };
        let display = Display {
            id: "target".into(),
            area: Rect {
                x: 0,
                y: 0,
                w: 1920,
                h: 1080,
            },
            ..Default::default()
        };
        let mut w = Window {
            rect,
            display: display.id.clone(),
            maximized: true,
            resizable: true,
            ..Default::default()
        };
        assert!(verified_native_geometry(
            &w,
            rect,
            std::slice::from_ref(&display)
        ));
        w.rect.x += 50;
        assert!(!verified_native_geometry(
            &w,
            rect,
            std::slice::from_ref(&display)
        ));
        w.rect = rect;
        w.display = "wrong".into();
        assert!(!verified_native_geometry(&w, rect, &[display]));
    }
}

#[cfg(test)]
mod recovered_audit_regressions {
    use super::*;
    #[test]
    fn bounded_preparation_skips_filtered_items_without_touching_excess() {
        let outputs = BTreeMap::from([(
            "a".into(),
            Output::Windows(
                (1..=4)
                    .map(|handle| WindowId {
                        handle,
                        ..Default::default()
                    })
                    .collect(),
            ),
        )]);
        let selection = WindowSelection {
            rule: Selection::WorkflowOutputs,
            count: 2,
            executable_filter: String::new(),
            include_minimized: false,
            outputs: vec!["a".into(), "missing".into()],
        };
        let mut calls = Vec::new();
        let result = prepare_workflow_outputs(&selection, &outputs, |target| {
            let LayoutWindow::Native(id) = target else {
                panic!("native expected")
            };
            calls.push(id.handle);
            Ok((id.handle % 2 == 0).then_some(id.handle))
        })
        .unwrap();
        assert_eq!(result, vec![2, 4]);
        assert_eq!(calls, vec![1, 2, 3, 4]);
    }

    #[test]
    fn chrome_minimized_filter_skips_or_explicitly_rejects_unsupported_state() {
        use bridge::BrowserWindowState::*;
        assert!(!browser_layout_eligible(Minimized, false).unwrap());
        assert!(browser_layout_eligible(Minimized, true).is_err());
        assert!(browser_layout_eligible(Normal, false).unwrap());
        assert!(browser_layout_eligible(Maximized, false).is_err());
    }

    #[test]
    fn smart_placement_requires_final_monitor_state_and_topology() {
        let rect = Rect {
            x: 10,
            y: 10,
            w: 200,
            h: 100,
        };
        let display = Display {
            id: "target".into(),
            area: Rect {
                x: 0,
                y: 0,
                w: 800,
                h: 600,
            },
            work: Rect {
                x: 0,
                y: 0,
                w: 800,
                h: 600,
            },
            ..Default::default()
        };
        let before = vec![display.clone()];
        let mut window = Window {
            rect,
            display: display.id.clone(),
            resizable: true,
            ..Default::default()
        };
        assert!(smart_placement_verified(
            &window, rect, &display, &before, &before
        ));
        window.maximized = true;
        assert!(!smart_placement_verified(
            &window, rect, &display, &before, &before
        ));
        window.maximized = false;
        window.display = "other".into();
        assert!(!smart_placement_verified(
            &window, rect, &display, &before, &before
        ));
        window.display = display.id.clone();
        let edge = Rect {
            x: 0,
            y: 0,
            w: 200,
            h: 100,
        };
        window.rect = Rect { x: -1, ..edge };
        assert!(!smart_placement_verified(
            &window, edge, &display, &before, &before
        ));
        window.rect = rect;
        let changed = vec![Display {
            dpi: 144,
            ..display.clone()
        }];
        assert!(!smart_placement_verified(
            &window, rect, &display, &before, &changed
        ));
    }

    #[test]
    fn accepted_command_without_process_is_partial_not_failure_or_success() {
        let outcome = unobserved_command_launch();
        assert_eq!(outcome.status, Status::Partial);
        assert_eq!(outcome.diagnostic, Some(DiagnosticCode::CommandUnverified));
        assert!(outcome.output.is_none());
        assert!(outcome
            .redacted()
            .message
            .contains("completion could not be verified"));
    }
}

#[cfg(test)]
mod post_mutation_topology_regressions {
    use super::*;
    #[test]
    fn identical_coordinates_do_not_prove_same_display_identity() {
        let before = Display {
            id: "display-a".into(),
            ..Default::default()
        };
        let after = Display {
            id: "display-b".into(),
            ..before.clone()
        };
        assert!(!same_display_topology(&[before], &[after]));
    }
}

#[cfg(test)]
mod executable_identity_regressions {
    use super::*;
    #[test]
    fn reuse_requires_exact_absolute_image_and_elevation() {
        let w = Window {
            executable: r"C:\install-a\example.exe".into(),
            elevated: Some(false),
            ..Default::default()
        };
        assert!(matches_resolved(
            &w,
            Path::new(r"C:\install-a\example.exe"),
            false
        ));
        assert!(!matches_resolved(
            &w,
            Path::new(r"c:\install-a\EXAMPLE.exe"),
            false
        ));
        assert!(!matches_resolved(
            &w,
            Path::new(r"C:\install-b\example.exe"),
            false
        ));
        assert!(!matches_resolved(&w, Path::new("example.exe"), false));
        assert!(!matches_resolved(
            &w,
            Path::new(r"C:\install-a\example.exe"),
            true
        ));
    }
}

#[cfg(test)]
mod unknown_browser_undo_regressions {
    use super::*;
    #[test]
    fn unknown_mutation_never_authorizes_arbitrary_observed_geometry() {
        let original = bridge::BrowserLayoutSnapshot {
            tab: TabId {
                profile: "test".into(),
                session: "session".into(),
                tab: 1,
                window: 2,
                url: "https://example.com/".into(),
                window_bounds: None,
                focused: false,
                created_window: false,
            },
            bounds: Rect {
                x: 0,
                y: 0,
                w: 800,
                h: 600,
            },
            display: "monitor".into(),
            work: Rect {
                x: 0,
                y: 0,
                w: 1920,
                h: 1080,
            },
        };
        let expected = Rect {
            x: 200,
            ..original.bounds
        };
        let other = bridge::BrowserLayoutSnapshot {
            bounds: Rect {
                x: 400,
                ..original.bounds
            },
            ..original.clone()
        };
        let mut unknown = BrowserUndo::unknown(original.tab.clone(), original.clone(), None);
        assert!(!unknown.reconcile(&other));
        assert!(unknown.applied.is_none());
        let mut known =
            BrowserUndo::unknown(original.tab.clone(), original.clone(), Some(expected));
        assert!(!known.reconcile(&other));
        assert!(known.applied.is_none());
        assert!(!known.reconcile(&bridge::BrowserLayoutSnapshot {
            bounds: expected,
            ..original.clone()
        }));
        assert_eq!(known.applied, Some(expected));
        assert!(unknown.reconcile(&original));
    }
}

#[cfg(test)]
mod snapshot_guard_regressions {
    use super::*;

    #[test]
    fn moved_anchor_cannot_select_an_unrelated_group() {
        let anchor = Window {
            id: WindowId {
                handle: 1,
                generation: 1,
                ..Default::default()
            },
            display: "left".into(),
            ..Default::default()
        };
        let other = Window {
            id: WindowId {
                handle: 2,
                generation: 1,
                ..Default::default()
            },
            ..anchor.clone()
        };
        let moved = Window {
            display: "right".into(),
            ..anchor.clone()
        };
        assert!(group_snapshot(vec![moved, other.clone()], &anchor, true).is_err());
        assert!(group_snapshot(vec![other.clone()], &anchor, true).is_err());
        assert!(group_snapshot(vec![anchor.clone(), anchor.clone()], &anchor, true).is_err());
        assert_eq!(
            group_snapshot(vec![anchor.clone(), other.clone()], &anchor, true).unwrap(),
            vec![anchor, other]
        );
    }

    #[test]
    fn captured_monitor_rejects_same_id_with_changed_work_area_or_dpi() {
        let original = Display {
            id: "monitor".into(),
            dpi: 96,
            work: Rect {
                x: 0,
                y: 0,
                w: 1920,
                h: 1040,
            },
            ..Default::default()
        };
        assert!(captured_target(std::slice::from_ref(&original), Some(&original)).is_ok());
        let dpi = Display {
            dpi: 144,
            ..original.clone()
        };
        assert!(captured_target(&[dpi], Some(&original)).is_err());
        let work = Display {
            work: Rect {
                h: 1000,
                ..original.work
            },
            ..original.clone()
        };
        assert!(captured_target(&[work], Some(&original)).is_err());
    }
}
