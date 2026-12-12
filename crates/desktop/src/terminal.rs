use crate::{bridge, locale::t, terminal_protocol::*, win};
use anyhow::{anyhow, ensure, Result};
use desk_impulse_core::{engine::Control, Window};
use std::{
    io::{Read, Write},
    path::Path,
    time::{Duration, Instant},
};

pub fn default_recipe(exe: &str, args: &[String]) -> bool {
    args.is_empty()
        && matches!(
            exe.to_ascii_lowercase().as_str(),
            "wt" | "wt.exe" | "windowsterminal.exe"
        )
}
fn probe_args(
    path: &Path,
    token: &str,
    title: &str,
    server: (u32, u64),
    cwd: &str,
) -> Result<Vec<String>> {
    let path = path
        .to_str()
        .ok_or_else(|| anyhow!("Terminal probe path is not Unicode"))?;
    ensure!(
        !path.contains([';', '\n', '\r']),
        "Terminal probe path contains unsupported command separators"
    );
    ensure!(
        !title.contains([';', '\n', '\r']),
        "Terminal probe title contains unsupported command separators"
    );
    ensure!(
        !cwd.contains([';', '\n', '\r', '\0']),
        "Terminal working directory contains unsupported command separators"
    );
    let mut args = vec!["--window".to_owned(), "new".into(), "new-tab".into()];
    if !cwd.is_empty() {
        args.extend(["--startingDirectory".into(), cwd.into()]);
    }
    args.extend([
        ";".into(),
        "new-tab".into(),
        "--title".into(),
        title.into(),
        "--suppressApplicationTitle".into(),
        path.into(),
        token.into(),
        title.into(),
        server.0.to_string(),
        server.1.to_string(),
        ";".into(),
        "focus-tab".into(),
        "-t".into(),
        "0".into(),
    ]);
    Ok(args)
}
pub struct Probe {
    listener: desk_impulse::pipe::Listener,
    token: String,
    title: String,
    before: Vec<u64>,
    pub args: Vec<String>,
}
impl Probe {
    pub fn prepare(cwd: &str) -> Result<Self> {
        let path = std::env::current_exe()?.with_file_name(PROBE_NAME);
        ensure!(
            path.is_file(),
            "Packaged Terminal verification helper missing"
        );
        let token = bridge::token()?;
        let marker = bridge::token()?;
        let title = format!("{} {}", t("DeskImpulse window verification"), &marker[..16]);
        let listener =
            desk_impulse::pipe::Listener::bind(&token, crate::security::local_pipe_acl()?)?;
        let pid = std::process::id();
        let birth = win::process_started(pid)
            .ok_or_else(|| anyhow!("Desktop process birth unavailable"))?;
        let args = probe_args(&path, &token, &title, (pid, birth), cwd)?;
        let before = win::all_window_handles()?;
        Ok(Self {
            listener,
            token,
            title,
            before,
            args,
        })
    }

    pub fn wait(self, elevated: bool, c: &Control<'_>) -> Result<Window> {
        self.wait_with(
            elevated,
            c,
            |socket| crate::security::verify_terminal_peer(socket, elevated).is_ok(),
            observe_host,
            |receipt, w| {
                owner_matches(receipt)
                    && win::valid(&w.id)
                    && crate::security::terminal_host_context(
                        receipt.pid,
                        receipt.started,
                        elevated,
                    )
                    .unwrap_or(false)
            },
            |w| win::valid(&w.id),
        )
    }

    fn wait_with(
        mut self,
        elevated: bool,
        c: &Control<'_>,
        authenticate: impl Fn(&desk_impulse::pipe::Stream) -> bool,
        observe: impl Fn(&Receipt, Instant, &Control<'_>) -> Result<Window>,
        recheck: impl Fn(&Receipt, &Window) -> bool,
        live: impl Fn(&Window) -> bool,
    ) -> Result<Window> {
        let deadline = c.deadline.min(Instant::now() + Duration::from_secs(12));
        loop {
            c.check().map_err(|status| anyhow!("{status:?}"))?;
            ensure!(Instant::now() < deadline, "Terminal verification timed out");
            let remaining = deadline.saturating_duration_since(Instant::now());
            let Some(mut socket) = self
                .listener
                .accept_for(remaining.min(Duration::from_millis(100)))?
            else {
                continue;
            };
            let frame = bridge::read_socket_frame(
                &mut socket,
                deadline.min(Instant::now() + Duration::from_millis(750)),
                Some(c),
                MAX_RECEIPT,
            );
            let Ok(receipt) =
                frame.and_then(|v| serde_json::from_value::<Receipt>(v).map_err(Into::into))
            else {
                continue;
            };
            if receipt.token != self.token || !authenticate(&socket) {
                continue;
            }
            ensure!(
                receipt.version == env!("CARGO_PKG_VERSION"),
                "Terminal verification helper version mismatch"
            );
            ensure!(
                receipt.console != 0
                    && receipt.console != receipt.handle
                    && receipt.handle != 0
                    && receipt.pid != 0
                    && receipt.started != 0,
                "Invalid Terminal window receipt"
            );
            ensure!(
                !self.before.contains(&receipt.handle),
                "Terminal verification referred to a pre-existing window"
            );
            ensure!(
                selected_user_tab(&receipt.tabs, &self.title),
                "Terminal intended user tab not verified"
            );
            let w = observe(&receipt, deadline, c)?;
            ensure!(
                receipt_matches(&receipt, &w, elevated, &self.before),
                "Terminal receipt does not match the live window"
            );
            ensure!(recheck(&receipt, &w), "Terminal owner or identity changed");
            c.check().map_err(|status| anyhow!("{status:?}"))?;
            let remaining = deadline.saturating_duration_since(Instant::now());
            ensure!(!remaining.is_zero(), "Terminal verification timed out");
            socket.set_write_timeout(remaining.min(Duration::from_millis(100)));
            socket.write_all(b"1")?;
            // The helper re-observes the same UIA elements and owner after the
            // desktop's validation. Never accept a receipt alone as final proof.
            let mut final_ack = [0u8; 1];
            loop {
                c.check().map_err(|status| anyhow!("{status:?}"))?;
                let remaining = deadline.saturating_duration_since(Instant::now());
                ensure!(!remaining.is_zero(), "Terminal final proof expired");
                socket.set_read_timeout(remaining.min(Duration::from_millis(100)));
                match socket.read_exact(&mut final_ack) {
                    Ok(()) => break,
                    Err(e) if e.kind() == std::io::ErrorKind::TimedOut => continue,
                    Err(e) => return Err(e.into()),
                }
            }
            ensure!(
                final_ack == *b"2" && recheck(&receipt, &w) && live(&w),
                "Terminal user tab or window identity changed"
            );
            c.check().map_err(|status| anyhow!("{status:?}"))?;
            let remaining = deadline.saturating_duration_since(Instant::now());
            ensure!(!remaining.is_zero(), "Terminal verification timed out");
            // Release the helper only after the final owner check. Until this
            // byte it keeps the console proxy and UIA elements alive.
            socket.set_write_timeout(remaining.min(Duration::from_millis(100)));
            socket.write_all(b"3")?;
            let mut release_ack = [0u8; 1];
            let remaining = deadline.saturating_duration_since(Instant::now());
            ensure!(!remaining.is_zero(), "Terminal final proof expired");
            socket.set_read_timeout(remaining.min(Duration::from_millis(500)));
            socket.read_exact(&mut release_ack)?;
            ensure!(
                release_ack == *b"4" && live(&w),
                "Terminal helper release not confirmed"
            );
            c.check().map_err(|status| anyhow!("{status:?}"))?;
            return Ok(w);
        }
    }
}

fn owner_matches(receipt: &Receipt) -> bool {
    let (Ok(console), Ok(hwnd)) = (
        win::Hwnd::try_from(receipt.console),
        win::Hwnd::try_from(receipt.handle),
    ) else {
        return false;
    };
    win::terminal_owner(console) == Some(hwnd)
}

fn observe_host(receipt: &Receipt, deadline: Instant, c: &Control<'_>) -> Result<Window> {
    let hwnd = win::Hwnd::try_from(receipt.handle)?;
    let visible_deadline = deadline.min(Instant::now() + Duration::from_secs(1));
    loop {
        c.check().map_err(|status| anyhow!("{status:?}"))?;
        ensure!(
            Instant::now() < visible_deadline,
            "Terminal host is not accessible"
        );
        ensure!(owner_matches(receipt), "Terminal console owner changed");
        if let Some(window) = win::window(hwnd) {
            return Ok(window);
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn receipt_matches(receipt: &Receipt, w: &Window, elevated: bool, before: &[u64]) -> bool {
    let exe = Path::new(&w.executable)
        .file_name()
        .and_then(|name| name.to_str());
    receipt.console != 0
        && receipt.console != receipt.handle
        && receipt.handle != 0
        && receipt.pid != 0
        && receipt.started != 0
        && !before.contains(&receipt.handle)
        && w.id.handle == receipt.handle
        && w.id.pid == receipt.pid
        && w.id.started == receipt.started
        && w.elevated == Some(elevated)
        && exe.is_some_and(|name| name.eq_ignore_ascii_case("WindowsTerminal.exe"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use desk_impulse::pipe;
    use desk_impulse_core::WindowId;
    use std::sync::atomic::AtomicBool;

    const TITLE: &str = "verification-marker";

    fn receipt(token: &str) -> Receipt {
        Receipt {
            token: token.into(),
            version: env!("CARGO_PKG_VERSION").into(),
            console: 99,
            handle: 10,
            pid: 20,
            started: 30,
            tabs: vec![
                TabObservation {
                    title: "PowerShell".into(),
                    selected: true,
                },
                TabObservation {
                    title: TITLE.into(),
                    selected: false,
                },
            ],
        }
    }
    fn window() -> Window {
        Window {
            id: WindowId {
                handle: 10,
                pid: 20,
                started: 30,
                generation: 1,
            },
            executable: "WindowsTerminal.exe".into(),
            elevated: Some(false),
            ..Default::default()
        }
    }
    fn fixture(before: Vec<u64>) -> Probe {
        let token = bridge::token().unwrap();
        let listener =
            pipe::Listener::bind(&token, crate::security::local_pipe_acl().unwrap()).unwrap();
        Probe {
            listener,
            token,
            title: TITLE.into(),
            before,
            args: vec![],
        }
    }
    fn send(nonce: &str, receipt: &Receipt) -> pipe::Stream {
        let mut socket = pipe::connect(nonce, Instant::now() + Duration::from_secs(2)).unwrap();
        let mut bytes = serde_json::to_vec(receipt).unwrap();
        bytes.push(b'\n');
        socket.write_all(&bytes).unwrap();
        socket
    }
    #[test]
    fn delegated_receipt_identifies_exact_host_not_launcher_pid() {
        let r = receipt("test");
        let w = window();
        assert!(receipt_matches(&r, &w, false, &[11, 12]));
        let mut unrelated = w.clone();
        unrelated.id.handle = 11;
        assert!(!receipt_matches(&r, &unrelated, false, &[]));
    }
    #[test]
    fn refuses_preexisting_reused_or_wrong_privilege_host() {
        let r = receipt("test");
        let mut w = window();
        assert!(!receipt_matches(&r, &w, false, &[10]));
        assert!(!receipt_matches(&r, &w, true, &[]));
        w.elevated = None;
        assert!(!receipt_matches(&r, &w, false, &[]));
        w = window();
        w.id.started += 1;
        assert!(!receipt_matches(&r, &w, false, &[]));
        w = window();
        w.id.pid += 1;
        assert!(!receipt_matches(&r, &w, false, &[]));
        w = window();
        w.executable = "other.exe".into();
        assert!(!receipt_matches(&r, &w, false, &[]));
    }
    #[test]
    fn standard_recipe_preserves_default_profile_and_explicit_args() {
        assert!(default_recipe("wt", &[]));
        assert!(default_recipe("WT.EXE", &[]));
        assert!(!default_recipe("wt.exe", &["-w".into(), "last".into()]));
        assert!(!default_recipe("other.exe", &[]));
        assert!(!default_recipe("C:/custom/wt.exe", &[]));
        let path = Path::new("C:/Program Files/DeskImpulse/DeskImpulseTerminalProbe.exe");
        let args = probe_args(path, "nonce", TITLE, (42, 123), "").unwrap();
        assert_eq!(&args[..4], ["--window", "new", "new-tab", ";"]);
        assert_eq!(
            &args[6..13],
            [
                TITLE,
                "--suppressApplicationTitle",
                path.to_str().unwrap(),
                "nonce",
                TITLE,
                "42",
                "123"
            ]
        );
        assert!(probe_args(
            Path::new("C:/bad;path/probe.exe"),
            "nonce",
            TITLE,
            (42, 123),
            ""
        )
        .is_err());
        let args = probe_args(path, "nonce", TITLE, (42, 123), "C:/work dir").unwrap();
        assert_eq!(
            &args[..6],
            [
                "--window",
                "new",
                "new-tab",
                "--startingDirectory",
                "C:/work dir",
                ";"
            ]
        );
        assert!(probe_args(path, "nonce", TITLE, (42, 123), "C:/bad;dir").is_err());
    }
    #[test]
    fn malformed_receipts_are_rejected() {
        assert!(serde_json::from_str::<Receipt>(r#"{"token":"x","handle":10}"#).is_err());
        let mut value = serde_json::to_value(receipt("test")).unwrap();
        value["extra"] = serde_json::json!(true);
        assert!(serde_json::from_value::<Receipt>(value).is_err());
    }
    #[test]
    fn authenticated_pipe_receipt_requires_final_confirmation() {
        let probe = fixture(vec![11]);
        let nonce = probe.token.clone();
        let writer = std::thread::spawn(move || {
            // Keep the incorrect peer connected until the receiver has read it.
            let mut wrong = send(&nonce, &receipt("wrong"));
            wrong.set_read_timeout(Duration::from_millis(200));
            let mut ack = [0u8; 1];
            assert_ne!(wrong.read(&mut ack).ok(), Some(1));
            drop(wrong);
            let mut socket = send(&nonce, &receipt(&nonce));
            socket.read_exact(&mut ack).unwrap();
            assert_eq!(ack, *b"1");
            socket.write_all(b"2").unwrap();
            socket.read_exact(&mut ack).unwrap();
            assert_eq!(ack, *b"3");
            socket.write_all(b"4").unwrap();
        });
        let stop = AtomicBool::new(false);
        let c = Control {
            cancelled: &stop,
            deadline: Instant::now() + Duration::from_secs(4),
        };
        let result = probe
            .wait_with(
                false,
                &c,
                |_| true,
                |_, _, _| Ok(window()),
                |_, _| true,
                |_| true,
            )
            .unwrap();
        assert_eq!(result.id.handle, 10);
        writer.join().unwrap();
    }
    #[test]
    fn authenticated_receipt_with_stale_owner_is_not_acknowledged() {
        let probe = fixture(vec![]);
        let mut socket = send(&probe.token, &receipt(&probe.token));
        let stop = AtomicBool::new(false);
        let c = Control {
            cancelled: &stop,
            deadline: Instant::now() + Duration::from_secs(3),
        };
        assert!(probe
            .wait_with(
                false,
                &c,
                |_| true,
                |_, _, _| Ok(window()),
                |_, _| false,
                |_| true
            )
            .is_err());
        let mut ack = [0u8; 1];
        assert_ne!(socket.read(&mut ack).ok(), Some(1));
    }
    #[test]
    fn authenticated_preexisting_window_is_rejected_before_observation() {
        let probe = fixture(vec![10]);
        let _socket = send(&probe.token, &receipt(&probe.token));
        let stop = AtomicBool::new(false);
        let c = Control {
            cancelled: &stop,
            deadline: Instant::now() + Duration::from_secs(3),
        };
        assert!(probe
            .wait_with(
                false,
                &c,
                |_| true,
                |_, _, _| panic!("pre-existing window must not be observed as a launch"),
                |_, _| panic!("pre-existing window must not be acknowledged"),
                |_| panic!("pre-existing window must not be returned")
            )
            .is_err());
    }
    #[test]
    fn correct_nonce_does_not_override_rejected_peer_identity() {
        let probe = fixture(vec![]);
        let _socket = send(&probe.token, &receipt(&probe.token));
        let stop = AtomicBool::new(false);
        let c = Control {
            cancelled: &stop,
            deadline: Instant::now() + Duration::from_millis(200),
        };
        assert!(probe
            .wait_with(
                false,
                &c,
                |_| false,
                |_, _, _| panic!("unauthorized peer must not be observed"),
                |_, _| panic!("unauthorized peer must not be acknowledged"),
                |_| panic!("unauthorized peer must not be returned")
            )
            .is_err());
    }
    #[test]
    fn helper_only_or_missing_final_proof_never_returns_window() {
        let probe = fixture(vec![]);
        let mut r = receipt(&probe.token);
        r.tabs.remove(0);
        let _socket = send(&probe.token, &r);
        let stop = AtomicBool::new(false);
        let c = Control {
            cancelled: &stop,
            deadline: Instant::now() + Duration::from_secs(2),
        };
        assert!(probe
            .wait_with(
                false,
                &c,
                |_| true,
                |_, _, _| panic!("helper-only window is not a user launch"),
                |_, _| true,
                |_| true
            )
            .is_err());
        let probe = fixture(vec![]);
        let nonce = probe.token.clone();
        let writer = std::thread::spawn(move || {
            let mut socket = send(&nonce, &receipt(&nonce));
            let mut ack = [0u8; 1];
            socket.read_exact(&mut ack).unwrap();
            assert_eq!(ack, *b"1");
            socket.write_all(b"0").unwrap();
        });
        let c = Control {
            cancelled: &stop,
            deadline: Instant::now() + Duration::from_secs(3),
        };
        assert!(probe
            .wait_with(
                false,
                &c,
                |_| true,
                |_, _, _| Ok(window()),
                |_, _| true,
                |_| true
            )
            .is_err());
        writer.join().unwrap();
    }
    #[test]
    fn cancellation_and_expired_deadline_stop_listener_without_peer() {
        let cancelled = AtomicBool::new(true);
        let c = Control {
            cancelled: &cancelled,
            deadline: Instant::now() + Duration::from_secs(60),
        };
        assert!(fixture(vec![]).wait(false, &c).is_err());
        let cancelled = AtomicBool::new(false);
        let c = Control {
            cancelled: &cancelled,
            deadline: Instant::now(),
        };
        assert!(fixture(vec![]).wait(false, &c).is_err());
    }
}
