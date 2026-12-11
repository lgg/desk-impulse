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
    undo: Vec<Window>,
    browser_undo: Vec<BrowserUndo>,
}
struct BrowserUndo {
    tab: TabId,
    original: bridge::BrowserLayoutSnapshot,
    applied: Rect,
    displays: Vec<Display>,
}
impl BrowserUndo {
    fn from_change(
        tab: TabId,
        original: bridge::BrowserLayoutSnapshot,
        change: &bridge::BrowserLayoutChange,
        displays: &[Display],
    ) -> Option<Self> {
        if change.bounds == original.bounds {
            return None;
        }
        Some(Self {
            tab,
            original,
            applied: change.bounds,
            displays: displays.to_vec(),
        })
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
fn named(id: &str) -> Result<Display> {
    let mut ds = win::displays()?.into_iter().filter(|d| d.id == id);
    let d = ds
        .next()
        .ok_or_else(|| anyhow!("Target display is disconnected"))?;
    ensure!(ds.next().is_none(), "Display identity is ambiguous");
    Ok(d)
}
fn target(t: &DisplayTarget, ctx: &InvocationContext, w: Option<&Window>) -> Result<Display> {
    match t {
        DisplayTarget::Named(id) => named(id),
        DisplayTarget::Cursor => named(
            &ctx.cursor_display
                .as_ref()
                .ok_or_else(|| anyhow!("Cursor display missing"))?
                .id,
        ),
        DisplayTarget::Foreground => named(
            &ctx.foreground_display
                .as_ref()
                .ok_or_else(|| anyhow!("Foreground display missing"))?
                .id,
        ),
        DisplayTarget::Existing => named(
            &w.ok_or_else(|| anyhow!("Existing window required"))?
                .display,
        ),
        DisplayTarget::Primary => win::displays()?
            .into_iter()
            .find(|d| d.primary)
            .ok_or_else(|| anyhow!("Primary display missing")),
    }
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
        let mut matches = win::windows().into_iter().filter(|w| {
            !executable.is_empty()
                && w.executable.eq_ignore_ascii_case(executable)
                && w.title == *title
                && w.elevated == *elevated
        });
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
fn basename(s: &str) -> String {
    Path::new(s)
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .to_lowercase()
}
fn terminal_launch_args(executable: &str, args: &[String]) -> Vec<String> {
    if args.is_empty()
        && matches!(
            basename(executable).as_str(),
            "wt" | "wt.exe" | "windowsterminal.exe"
        )
    {
        vec!["--window".into(), "new".into()]
    } else {
        args.to_vec()
    }
}
fn matches(w: &Window, exe: &str, elevated: bool) -> bool {
    let candidate = basename(&w.executable);
    let wanted = basename(exe);
    if Path::new(exe)
        .parent()
        .is_some_and(|p| !p.as_os_str().is_empty())
    {
        return w.elevated == Some(elevated) && w.executable.eq_ignore_ascii_case(exe);
    }
    w.elevated == Some(elevated)
        && (candidate == wanted
            || (!wanted.contains('.') && candidate == format!("{wanted}.exe"))
            || (wanted == "wt.exe" && candidate == "windowsterminal.exe"))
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
    }
}
fn existing_placement(
    placement: Option<&Placement>,
    effect: win::FocusEffect,
) -> Option<&Placement> {
    placement.filter(|p| p.move_existing && effect == win::FocusEffect::Activated)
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
    let d = target(&p.display, ctx, Some(w))?;
    let size = p.size.unwrap_or([w.rect.w, w.rect.h]);
    let cursor = placement_cursor(ctx, d.work);
    win::place(
        &w.id,
        geometry::near_cursor(d.work, cursor, size, p.center),
        c,
    )
}
fn launch(exe: &str, args: &[String], cwd: &str, elevated: bool) -> Result<Option<Launched>> {
    if elevated {
        return Ok(win::shell(exe, args, cwd, true)?.map(Launched::Shell));
    }
    let executable = win::resolve_executable(exe)?;
    let mut cmd = Command::new(executable);
    cmd.args(args);
    if !cwd.is_empty() {
        cmd.current_dir(cwd);
    }
    Ok(Some(Launched::Child(cmd.spawn()?)))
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
        let mut candidates = win::windows_for_pid(pid).into_iter().filter(|w| {
            w.id.started == started
                && matches(w, exe, elevated)
                && !before.iter().any(|b| b.id == w.id)
                && win::valid(&w.id)
        });
        if let Some(w) = candidates.next() {
            ensure!(
                candidates.next().is_none(),
                "Multiple new windows; cannot identify target"
            );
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
fn same_display_topology(expected: &[Display], actual: &[Display]) -> bool {
    expected.len() == actual.len()
        && expected
            .iter()
            .all(|d| actual.iter().filter(|other| *other == d).count() == 1)
        && actual
            .iter()
            .all(|d| expected.iter().filter(|other| *other == d).count() == 1)
}
fn workflow_layout_targets(
    selection: &WindowSelection,
    outputs: &BTreeMap<String, Output>,
) -> Result<Vec<LayoutWindow>> {
    let mut result = Vec::new();
    for id in &selection.outputs {
        let targets = match outputs.get(id) {
            Some(Output::Window(w)) => vec![LayoutWindow::Native(w.clone())],
            Some(Output::Browser { tab, .. }) => vec![LayoutWindow::Browser(tab.clone())],
            Some(Output::Windows(ws)) => ws.iter().cloned().map(LayoutWindow::Native).collect(),
            Some(Output::Layout(ws)) => ws.clone(),
            _ => bail!("Required workflow window output missing"),
        };
        for target in targets {
            let duplicate = result.iter().any(|existing| match (existing, &target) {
                (LayoutWindow::Native(a), LayoutWindow::Native(b)) => a == b,
                (LayoutWindow::Browser(a), LayoutWindow::Browser(b)) => {
                    a.profile == b.profile && a.session == b.session && a.window == b.window
                }
                _ => false,
            });
            if !duplicate {
                result.push(target);
            }
        }
    }
    Ok(result)
}
impl Windows {
    fn apply(&mut self, moves: Vec<(Window, Rect)>, preserve: bool, c: &Control<'_>) -> Outcome {
        if moves.is_empty() {
            return Outcome::new(Status::Failed, "No eligible windows");
        }
        let mut undo = Vec::new();
        let mut verified = Vec::new();
        let (mut ok, mut fail, mut placed) = (0, 0, 0);
        for (w, r) in &moves {
            if let Err(status) = c.check() {
                if !undo.is_empty() {
                    self.undo = undo;
                    self.browser_undo.clear();
                }
                return Outcome::new(
                    status,
                    format!("Interrupted after {ok} moves; undo is available"),
                )
                .with_output(Output::Windows(verified));
            }
            if win::place(&w.id, *r, c).is_ok() {
                placed += 1;
                undo.push(w.clone());
                if preserve && win::restore_state(w, c).is_err() {
                    fail += 1;
                } else {
                    ok += 1;
                    verified.push(w.id.clone());
                }
            } else {
                if win::valid(&w.id) {
                    undo.push(w.clone());
                }
                fail += 1;
            }
        }
        if !undo.is_empty() {
            self.undo = undo;
            self.browser_undo.clear();
        }
        Outcome::new(
            layout_status(placed, fail),
            format!("{ok} moved, {fail} failed"),
        )
        .with_output(Output::Windows(verified))
    }
    fn arrange_outputs(
        &mut self,
        selection: &WindowSelection,
        layout: &Layout,
        spacing: (i32, i32),
        display: &Display,
        outputs: &BTreeMap<String, Output>,
        c: &Control<'_>,
    ) -> Result<Outcome> {
        let ids = workflow_layout_targets(selection, outputs)?;
        let mixed = ids.iter().any(|id| matches!(id, LayoutWindow::Browser(_)));
        let live = win::windows();
        let displays = win::displays()?;
        let needle = selection.executable_filter.to_lowercase();
        let mut prepared = Vec::new();
        for id in ids {
            interrupted(c)?;
            match id {
                LayoutWindow::Native(id) => {
                    let w = live
                        .iter()
                        .find(|w| w.id == id)
                        .ok_or_else(|| anyhow!("Workflow output window is no longer live"))?;
                    if mixed {
                        ensure!(
                            !w.executable.is_empty() && basename(&w.executable) != "chrome.exe",
                            "Native Chrome output cannot be mixed with browser window IDs"
                        );
                    }
                    if (selection.include_minimized || !w.minimized)
                        && (needle.is_empty() || w.executable.to_lowercase().contains(&needle))
                    {
                        prepared.push(PreparedLayout::Native(w.clone()));
                    }
                }
                LayoutWindow::Browser(tab) => {
                    if !needle.is_empty() && !"chrome.exe".contains(&needle) {
                        continue;
                    }
                    let endpoint = bridge::layout_endpoint(&tab, c)?;
                    let original = bridge::layout_snapshot(&endpoint, &tab, &displays, c)?;
                    prepared.push(PreparedLayout::Browser(Box::new(PreparedBrowserLayout {
                        tab,
                        endpoint,
                        original,
                    })));
                }
            }
        }
        prepared.truncate(selection.count);
        ensure!(
            displays.iter().any(|d| d == display)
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
            let mut outcome = self.apply(moves, false, c);
            if count < selection.count && outcome.status == Status::Success {
                outcome.status = Status::Partial;
            }
            return Ok(outcome);
        }
        let mut native_undo = Vec::new();
        let mut browser_undo = Vec::new();
        let mut verified = Vec::new();
        let mut failed = 0;
        let mut attempted = false;
        let mut changed = false;
        for (window, cell) in prepared.into_iter().zip(cells) {
            if c.check().is_err() {
                break;
            }
            if !win::displays().is_ok_and(|current| same_display_topology(&displays, &current)) {
                failed += 1;
                break;
            }
            attempted = true;
            match window {
                PreparedLayout::Native(w) => {
                    if win::place(&w.id, cell, c).is_ok() {
                        verified.push(LayoutWindow::Native(w.id.clone()));
                    } else {
                        failed += 1;
                    }
                    if win::valid(&w.id) {
                        native_undo.push(w);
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
                        Ok(applied) => {
                            if applied.matched {
                                verified.push(LayoutWindow::Browser(tab.clone()));
                            } else {
                                failed += 1;
                            }
                            if let Some(entry) =
                                BrowserUndo::from_change(tab, original, &applied, &displays)
                            {
                                changed = true;
                                browser_undo.push(entry);
                            }
                        }
                        Err(_) => failed += 1,
                    }
                }
            }
        }
        if attempted {
            self.undo = native_undo;
            self.browser_undo = browser_undo;
        }
        let status = c.check().err().unwrap_or({
            if verified.is_empty() && !changed {
                Status::Failed
            } else if failed > 0 || count < selection.count {
                Status::Partial
            } else {
                Status::Success
            }
        });
        Ok(
            Outcome::new(status, "Workflow layout completed with verified outputs")
                .with_output(Output::Layout(verified)),
        )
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
                let before = win::windows();
                if *mode != LaunchMode::AlwaysNew {
                    let mru = win::recent_from(&before);
                    let found = mru
                        .iter()
                        .chain(before.iter())
                        .find(|w| matches(w, executable, *elevated));
                    if let Some(w) = found {
                        let effect = win::focus(&w.id, *mode == LaunchMode::Toggle, c)?;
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
                let launch_args = terminal_launch_args(executable, args);
                let Some(p) = launch(executable, &launch_args, cwd, *elevated)? else {
                    return Ok(Outcome::new(
                        Status::Partial,
                        "Application launched without observable process",
                    )
                    .with_diagnostic(DiagnosticCode::LaunchUnverified));
                };
                let w = match correlate(&before, &p, executable, *elevated, c) {
                    Ok(w) => w,
                    Err(e) => {
                        interrupted(c)?;
                        return Ok(Outcome::new(
                            Status::Partial,
                            format!("Process started but window was not verified: {e}"),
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
                if win::focus(&w.id, false, c).is_err() {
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
                let mut p = launch(executable, args, cwd, *elevated)?.ok_or_else(|| {
                    anyhow!(
                        "Command launch has no observable process; completion cannot be verified"
                    )
                })?;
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
                            DisplayTarget::Cursor => Some(
                                ctx.cursor_display
                                    .as_ref()
                                    .ok_or_else(|| anyhow!("Cursor display missing"))?
                                    .id
                                    .clone(),
                            ),
                            DisplayTarget::Foreground => Some(
                                ctx.foreground_display
                                    .as_ref()
                                    .ok_or_else(|| anyhow!("Foreground display missing"))?
                                    .id
                                    .clone(),
                            ),
                            DisplayTarget::Primary => Some(
                                ds.iter()
                                    .find(|d| d.primary)
                                    .ok_or_else(|| anyhow!("Primary display missing"))?
                                    .id
                                    .clone(),
                            ),
                        };
                        bridge::place(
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
                        )
                    })();
                    match result {
                        Ok(mut placed) => {
                            placed.created_window = created;
                            tab = placed;
                        }
                        Err(_) => {
                            interrupted(c)?;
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
                let d = target(display, ctx, None)?;
                if selection.rule == Selection::WorkflowOutputs {
                    return self.arrange_outputs(selection, layout, (*gap, *padding), &d, o, c);
                }
                let all = if selection.rule == Selection::Recent {
                    win::recent()
                } else {
                    win::windows()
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
                let mut out = self.apply(ws.into_iter().zip(cells).collect(), false, c);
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
                let w = selected(window, ctx, o)?;
                let src = named(&w.display)?;
                let dst = named(display)?;
                ensure!(
                    !display.starts_with("session:"),
                    "Destination display identity is not stable"
                );
                ensure!(src.id != dst.id, "Window already on target display");
                let ws = if *group {
                    win::windows()
                        .into_iter()
                        .filter(|x| x.display == src.id && (*include_minimized || !x.minimized))
                        .collect()
                } else {
                    vec![w]
                };
                Ok(self.apply(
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
                let a = named(first)?;
                let b = named(second)?;
                ensure!(a.id != b.id, "Select two distinct displays");
                let snapshot = win::windows();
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
                Ok(self.apply(moves, true, c))
            }
            Action::Undo => {
                ensure!(
                    !self.undo.is_empty() || !self.browser_undo.is_empty(),
                    "No layout operation to undo"
                );
                let displays = win::displays()?;
                let (mut ok, mut placed, mut failed) = (0, 0, Vec::new());
                for w in self.undo.drain(..) {
                    if c.check().is_err()
                        || named(&w.display).is_err()
                        || win::place(&w.id, w.rect, c).is_err()
                    {
                        failed.push(w);
                        continue;
                    }
                    placed += 1;
                    if win::restore_state(&w, c).is_err() {
                        failed.push(w);
                    } else {
                        ok += 1;
                    }
                }
                self.undo = failed;
                let mut browser_failed = Vec::new();
                for mut entry in self.browser_undo.drain(..) {
                    let result = (|| -> Result<bridge::BrowserLayoutChange> {
                        interrupted(c)?;
                        let current_displays = win::displays()?;
                        ensure!(
                            same_display_topology(&entry.displays, &current_displays)
                                && same_display_topology(&displays, &current_displays),
                            "Browser layout display topology changed"
                        );
                        let endpoint = bridge::layout_endpoint(&entry.tab, c)?;
                        bridge::layout_set(
                            &endpoint,
                            &entry.tab,
                            bridge::BrowserLayoutMutation {
                                displays: &current_displays,
                                target: &entry.original.display,
                                expected: entry.applied,
                                cell: None,
                                restore: Some(&entry.original),
                            },
                            c,
                        )
                    })();
                    match result {
                        Ok(change) if change.matched => {
                            placed += 1;
                            ok += 1;
                        }
                        Ok(change) => {
                            if change.bounds != entry.applied {
                                placed += 1;
                            }
                            entry.applied = change.bounds;
                            browser_failed.push(entry);
                        }
                        Err(_) => browser_failed.push(entry),
                    }
                }
                self.browser_undo = browser_failed;
                let remaining = self.undo.len() + self.browser_undo.len();
                Ok(Outcome::new(
                    layout_status(placed, remaining),
                    format!("{ok} restored; {remaining} remaining"),
                ))
            }
            Action::Workflow { .. } => bail!("Workflow must run through action engine"),
        }
    }
}
impl Platform for Windows {
    fn snapshot(&self, source: &str) -> InvocationContext {
        win::snapshot(source)
    }
    fn windows(&self, recent: bool) -> Vec<Window> {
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
            Err(e) => Outcome::new(
                control.check().err().unwrap_or(Status::Failed),
                e.to_string(),
            ),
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
    fn terminal_default_recipe_requests_new_window_but_custom_args_are_preserved() {
        assert_eq!(terminal_launch_args("wt.exe", &[]), ["--window", "new"]);
        let custom = vec!["-w".into(), "last".into()];
        assert_eq!(terminal_launch_args("wt.exe", &custom), custom);
        assert!(terminal_launch_args("notepad.exe", &[]).is_empty());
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
            workflow_layout_targets(&selection, &outputs).unwrap(),
            vec![LayoutWindow::Native(native), LayoutWindow::Browser(tab)]
        );
        selection.outputs.push("missing".into());
        assert!(workflow_layout_targets(&selection, &outputs).is_err());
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
        let entry = BrowserUndo::from_change(tab.clone(), original.clone(), &change, &[]).unwrap();
        assert_eq!(entry.original.bounds, bounds);
        assert_eq!(entry.applied, change.bounds);
        assert!(!change.matched);
        let unchanged = bridge::BrowserLayoutChange { bounds, ..change };
        assert!(BrowserUndo::from_change(tab, original, &unchanged, &[]).is_none());
    }
}
