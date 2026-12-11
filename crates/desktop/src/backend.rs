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
}
fn interrupted(c: &Control<'_>) -> Result<()> {
    c.check().map_err(|s| anyhow!("{s:?}"))
}
fn named(id: &str) -> Result<Display> {
    let mut ds = win::displays().into_iter().filter(|d| d.id == id);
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
        DisplayTarget::Primary => win::displays()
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
fn move_near(w: &Window, p: &Placement, ctx: &InvocationContext, c: &Control<'_>) -> Result<()> {
    let d = target(&p.display, ctx, Some(w))?;
    let size = p.size.unwrap_or([w.rect.w, w.rect.h]);
    let cursor = if d.work.contains(ctx.cursor) {
        ctx.cursor
    } else {
        [d.work.x + d.work.w / 2, d.work.y + d.work.h / 2]
    };
    win::place(
        &w.id,
        geometry::near_cursor(d.work, cursor, size, p.center),
        c,
    )
}
fn launch(exe: &str, args: &[String], cwd: &str, elevated: bool) -> Result<Launched> {
    if elevated {
        let p = win::shell(exe, args, cwd, true)?
            .ok_or_else(|| anyhow!("Elevated launch has no observable process"))?;
        return Ok(Launched::Shell(p));
    }
    let executable = win::resolve_executable(exe)?;
    let mut cmd = Command::new(executable);
    cmd.args(args);
    if !cwd.is_empty() {
        cmd.current_dir(cwd);
    }
    Ok(Launched::Child(cmd.spawn()?))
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
    fn wait_interval(&self, timeout: Duration) -> Result<bool> {
        use std::os::windows::io::AsRawHandle;
        let h = match self {
            Self::Child(p) => p.as_raw_handle() as win::Handle,
            Self::Shell(p) => p.0,
        };
        win::wait_process(h, timeout)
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
    // Require a new live window belonging to the actual spawned process; never move an unrelated existing window.
    let deadline = (std::time::Instant::now() + Duration::from_secs(12)).min(c.deadline);
    let pid = p.pid();
    ensure!(pid != 0, "Launched process identity unavailable");
    while std::time::Instant::now() < deadline {
        interrupted(c)?;
        let mut candidates = win::windows_for_pid(pid)
            .into_iter()
            .filter(|w| matches(w, exe, elevated) && !before.iter().any(|b| b.id == w.id));
        if let Some(w) = candidates.next() {
            ensure!(
                candidates.next().is_none(),
                "Multiple new windows; cannot identify target"
            );
            return Ok(w);
        }
        std::thread::sleep(Duration::from_millis(80));
    }
    bail!("No unambiguous new window from launched process")
}
impl Windows {
    fn apply(&mut self, moves: Vec<(Window, Rect)>, preserve: bool, c: &Control<'_>) -> Outcome {
        if moves.is_empty() {
            return Outcome::new(Status::Failed, "No eligible windows");
        }
        let mut undo = Vec::new();
        let mut verified = Vec::new();
        let (mut ok, mut fail) = (0, 0);
        for (w, r) in &moves {
            if let Err(status) = c.check() {
                if !undo.is_empty() {
                    self.undo = undo;
                }
                return Outcome::new(
                    status,
                    format!("Interrupted after {ok} moves; undo is available"),
                )
                .with_output(Output::Windows(verified));
            }
            if win::place(&w.id, *r, c).is_ok() {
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
        }
        Outcome::new(
            if fail == 0 {
                Status::Success
            } else if ok > 0 {
                Status::Partial
            } else {
                Status::Failed
            },
            format!("{ok} moved, {fail} failed"),
        )
        .with_output(Output::Windows(verified))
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
                win::clipboard(text, c)?;
                Ok(Outcome::success("Snippet copied"))
            }
            Action::Focus {
                window,
                toggle,
                placement,
            } => {
                let w = selected(window, ctx, o)?;
                let minimizing = *toggle && win::is_foreground(&w.id);
                win::focus(&w.id, *toggle, c)?;
                if let Some(p) = placement {
                    if p.move_existing && !minimizing {
                        move_near(&w, p, ctx, c)?;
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
                        let minimizing = *mode == LaunchMode::Toggle && win::is_foreground(&w.id);
                        win::focus(&w.id, *mode == LaunchMode::Toggle, c)?;
                        if let Some(p) = placement {
                            if p.move_existing && !minimizing {
                                move_near(w, p, ctx, c)?;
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
                let p = launch(executable, args, cwd, *elevated)?;
                let w = match correlate(&before, &p, executable, *elevated, c) {
                    Ok(w) => w,
                    Err(e) => {
                        interrupted(c)?;
                        return Ok(Outcome::new(
                            Status::Partial,
                            format!("Process started but window was not verified: {e}"),
                        ));
                    }
                };
                if let Some(p) = placement {
                    move_near(&w, p, ctx, c)?;
                }
                win::focus(&w.id, false, c)?;
                Ok(Outcome::success("New application window verified")
                    .with_output(Output::Window(w.id)))
            }
            Action::Command {
                executable,
                args,
                cwd,
                elevated,
            } => {
                let mut p = launch(executable, args, cwd, *elevated)?;
                loop {
                    if let Err(status) = c.check() {
                        if let Launched::Child(child) = &mut p {
                            if child.kill().is_ok() {
                                let until = std::time::Instant::now() + Duration::from_millis(250);
                                while std::time::Instant::now() < until {
                                    match child.try_wait() {
                                        Ok(None) => std::thread::sleep(Duration::from_millis(10)),
                                        _ => break,
                                    }
                                }
                            }
                        }
                        return Ok(Outcome::new(
                            status,
                            if *elevated {
                                "Elevated command interrupted; process may still be running"
                            } else {
                                "Command interrupted"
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
                    win::shell(url, &[], "", false)?;
                    return Ok(Outcome::success("URL handed to the system handler"));
                }
                let before = win::windows();
                let out = bridge::action(
                    url,
                    profile.as_deref(),
                    mode,
                    fallback,
                    selected.as_ref(),
                    c,
                )?;
                let needs_window = out.created_window
                    || *mode == BrowserMode::NewWindow
                    || placement.is_some()
                    || (*mode == BrowserMode::FocusOrOpen && *fallback == BrowserMode::NewWindow);
                let created_window = out.created_window;
                let mut native = None;
                if needs_window && out.focused {
                    let end = (std::time::Instant::now() + Duration::from_secs(3)).min(c.deadline);
                    while std::time::Instant::now() < end {
                        interrupted(c)?;
                        let fg = unsafe { win::GetForegroundWindow() } as u64;
                        let mut candidates = win::windows().into_iter().filter(|w| {
                            basename(&w.executable) == "chrome.exe"
                                && out
                                    .window_bounds
                                    .is_some_and(|r| win::matches_browser_geometry(w, r))
                                && (if created_window {
                                    !before.iter().any(|b| b.id == w.id)
                                } else {
                                    before.iter().any(|b| b.id == w.id)
                                })
                        });
                        if let Some(w) = candidates.next() {
                            if candidates.next().is_none() && w.id.handle == fg {
                                native = Some(w);
                                break;
                            }
                        }
                        std::thread::sleep(Duration::from_millis(80));
                    }
                }
                let output = Output::Browser {
                    tab: out,
                    window: native.as_ref().map(|w| w.id.clone()),
                };
                if let Some(p) = placement {
                    if let Some(w) = native
                        .as_ref()
                        .filter(|_| created_window || p.move_existing)
                    {
                        if move_near(w, p, ctx, c).is_err() {
                            return Ok(Outcome::new(
                                Status::Partial,
                                "Browser tab opened, window placement failed",
                            )
                            .with_output(output));
                        }
                    } else if p.move_existing || created_window {
                        return Ok(Outcome::new(Status::Partial,"Browser action completed; native window identity could not be verified").with_output(output));
                    }
                }
                if created_window && native.is_none() && needs_window {
                    return Ok(Outcome::new(
                        Status::Partial,
                        "Browser created a window; native identity not verified",
                    )
                    .with_output(output));
                }
                Ok(Outcome::success("Browser tab operation completed").with_output(output))
            }
            Action::Arrange {
                selection,
                display,
                layout,
                gap,
                padding,
            } => {
                let d = target(display, ctx, None)?;
                let all = if selection.rule == Selection::WorkflowOutputs {
                    let mut ids = Vec::new();
                    for id in &selection.outputs {
                        match o.get(id) {
                            Some(Output::Window(w))
                            | Some(Output::Browser {
                                window: Some(w), ..
                            }) => {
                                if !ids.contains(w) {
                                    ids.push(w.clone())
                                }
                            }
                            Some(Output::Windows(ws)) => {
                                for w in ws {
                                    if !ids.contains(w) {
                                        ids.push(w.clone())
                                    }
                                }
                            }
                            _ => bail!("Required workflow window output missing"),
                        }
                    }
                    let live = win::windows();
                    let mut result = Vec::new();
                    for id in ids {
                        result.push(
                            live.iter()
                                .find(|w| w.id == id)
                                .ok_or_else(|| anyhow!("Workflow output window is no longer live"))?
                                .clone(),
                        );
                    }
                    result
                } else if selection.rule == Selection::Recent {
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
                ensure!(!self.undo.is_empty(), "No layout operation to undo");
                let (mut ok, mut failed) = (0, Vec::new());
                for w in self.undo.drain(..) {
                    if c.check().is_err()
                        || named(&w.display).is_err()
                        || win::place(&w.id, w.rect, c).is_err()
                        || win::restore_state(&w, c).is_err()
                    {
                        failed.push(w)
                    } else {
                        ok += 1;
                    }
                }
                self.undo = failed;
                Ok(Outcome::new(
                    if self.undo.is_empty() {
                        Status::Success
                    } else if ok > 0 {
                        Status::Partial
                    } else {
                        Status::Failed
                    },
                    format!("{ok} restored; {} remaining", self.undo.len()),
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
    fn displays(&self) -> Vec<Display> {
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
            Condition::DisplayExists(id) => Ok(named(id).is_ok()),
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
        match self.perform(action, settings, ctx, outputs, control) {
            Ok(o) => o,
            Err(e) => Outcome::new(
                control.check().err().unwrap_or(Status::Failed),
                e.to_string(),
            ),
        }
    }
}
