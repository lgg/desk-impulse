use crate::{bridge, locale::t, terminal_protocol::*, win};
use anyhow::{anyhow, ensure, Result};
use desk_impulse_core::{engine::Control, Window};
use std::{
    io::{ErrorKind, Write},
    net::TcpListener,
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
fn probe_args(path: &Path, port: u16, token: &str, cwd: &str) -> Result<Vec<String>> {
    let path = path
        .to_str()
        .ok_or_else(|| anyhow!("Terminal probe path is not Unicode"))?;
    ensure!(
        !path.contains([';', '\n', '\r']),
        "Terminal probe path contains unsupported command separators"
    );
    let title = t("DeskImpulse window verification");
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
        title,
        path.into(),
        port.to_string(),
        token.into(),
        ";".into(),
        "focus-tab".into(),
        "-t".into(),
        "0".into(),
    ]);
    Ok(args)
}
pub struct Probe {
    listener: TcpListener,
    token: String,
    before: Vec<u64>,
    pub args: Vec<String>,
}
impl Probe {
    pub fn prepare(cwd: &str) -> Result<Self> {
        let path = std::env::current_exe()?.with_file_name(PROBE_NAME);
        ensure!(path.is_file(), "Packaged Terminal verification helper missing");
        let listener = TcpListener::bind(("127.0.0.1", 0))?;
        listener.set_nonblocking(true)?;
        let token = bridge::token()?;
        let args = probe_args(&path, listener.local_addr()?.port(), &token, cwd)?;
        let before = win::all_window_handles()?;
        Ok(Self {
            listener,
            token,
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
                    && crate::security::same_user_session(receipt.pid, receipt.started)
                        .unwrap_or(false)
            },
            |w| win::valid(&w.id),
        )
    }

    fn wait_with(
        self,
        elevated: bool,
        c: &Control<'_>,
        authenticate: impl Fn(&std::net::TcpStream) -> bool,
        observe: impl Fn(&Receipt, Instant, &Control<'_>) -> Result<Window>,
        recheck: impl Fn(&Receipt, &Window) -> bool,
        live: impl Fn(&Window) -> bool,
    ) -> Result<Window> {
        let deadline = c.deadline.min(Instant::now() + Duration::from_secs(12));
        loop {
            c.check().map_err(|status| anyhow!("{status:?}"))?;
            ensure!(Instant::now() < deadline, "Terminal verification timed out");
            let (mut socket, _) = match self.listener.accept() {
                Ok(pair) => pair,
                Err(e) if e.kind() == ErrorKind::WouldBlock => {
                    std::thread::sleep(Duration::from_millis(20));
                    continue;
                }
                Err(e) => return Err(e.into()),
            };
            socket.set_nonblocking(false)?;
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
            let w = observe(&receipt, deadline, c)?;
            ensure!(
                receipt_matches(&receipt, &w, elevated, &self.before),
                "Terminal receipt does not match the live window"
            );
            ensure!(recheck(&receipt, &w), "Terminal owner or identity changed");
            c.check().map_err(|status| anyhow!("{status:?}"))?;
            let remaining = deadline.saturating_duration_since(Instant::now());
            ensure!(!remaining.is_zero(), "Terminal verification timed out");
            socket.set_write_timeout(Some(remaining.min(Duration::from_millis(100))))?;
            socket.write_all(b"1")?;
            ensure!(live(&w), "Terminal window identity changed");
            c.check().map_err(|status| anyhow!("{status:?}"))?;
            ensure!(Instant::now() < deadline, "Terminal verification timed out");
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
    use desk_impulse_core::WindowId;

    fn receipt() -> Receipt {
        Receipt {
            token: "test".into(),
            version: env!("CARGO_PKG_VERSION").into(),
            console: 99,
            handle: 10,
            pid: 20,
            started: 30,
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
    #[test]
    fn delegated_receipt_identifies_exact_host_not_launcher_pid() {
        let r = receipt();
        let w = window();
        assert!(receipt_matches(&r, &w, false, &[11, 12]));
        let mut unrelated = w.clone();
        unrelated.id.handle = 11;
        assert!(!receipt_matches(&r, &unrelated, false, &[]));
    }
    #[test]
    fn refuses_preexisting_reused_or_wrong_privilege_host() {
        let r = receipt();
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
        let args = probe_args(
            Path::new("C:/Program Files/DeskImpulse/DeskImpulseTerminalProbe.exe"),
            42,
            "nonce",
            "",
        )
        .unwrap();
        assert_eq!(&args[..4], ["--window", "new", "new-tab", ";"]);
        assert_eq!(&args[8..10], ["42", "nonce"]);
        assert!(probe_args(Path::new("C:/bad;path/probe.exe"), 42, "nonce", "").is_err());
        let args = probe_args(Path::new("C:/probe.exe"), 42, "nonce", "C:/work dir").unwrap();
        assert_eq!(&args[..6], ["--window", "new", "new-tab", "--startingDirectory", "C:/work dir", ";"]);
        assert!(probe_args(Path::new("C:/probe.exe"), 42, "nonce", "C:/bad;dir").is_err());
    }
    #[test]
    fn malformed_receipts_are_rejected() {
        assert!(serde_json::from_str::<Receipt>(r#"{"token":"x","handle":10}"#).is_err());
        assert!(serde_json::from_str::<Receipt>(
            r#"{"token":"x","version":"1","console":99,"handle":10,"pid":20,"started":30,"extra":true}"#
        )
        .is_err());
    }
    #[test]
    fn authenticated_socket_receipt_uses_production_validation() {
        use std::{io::Read, net::TcpStream, sync::atomic::AtomicBool};
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        listener.set_nonblocking(true).unwrap();
        let address = listener.local_addr().unwrap();
        let probe = Probe {
            listener,
            token: "test".into(),
            before: vec![11],
            args: vec![],
        };
        let writer = std::thread::spawn(move || {
            let send = |r: &Receipt| {
                let mut socket = TcpStream::connect(address).unwrap();
                socket
                    .set_read_timeout(Some(Duration::from_secs(2)))
                    .unwrap();
                let mut bytes = serde_json::to_vec(r).unwrap();
                bytes.push(b'\n');
                socket.write_all(&bytes).unwrap();
                socket
            };
            let mut r = receipt();
            r.token = "wrong".into();
            drop(send(&r));
            r.token = "test".into();
            let mut socket = send(&r);
            let mut ack = [0u8; 1];
            socket.read_exact(&mut ack).unwrap();
            assert_eq!(ack, *b"1");
        });
        let stop = AtomicBool::new(false);
        let c = Control {
            cancelled: &stop,
            deadline: Instant::now() + Duration::from_secs(3),
        };
        let result = probe
            .wait_with(false, &c, |_| true, |_, _, _| Ok(window()), |_, _| true, |_| true)
            .unwrap();
        assert_eq!(result.id.handle, 10);
        writer.join().unwrap();
    }
    #[test]
    fn authenticated_receipt_with_stale_owner_is_not_acknowledged() {
        use std::{io::Read, net::TcpStream, sync::atomic::AtomicBool};
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let address = listener.local_addr().unwrap();
        let probe = Probe {
            listener,
            token: "test".into(),
            before: vec![],
            args: vec![],
        };
        let mut socket = TcpStream::connect(address).unwrap();
        socket.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
        let mut bytes = serde_json::to_vec(&receipt()).unwrap();
        bytes.push(b'\n');
        socket.write_all(&bytes).unwrap();
        let stop = AtomicBool::new(false);
        let c = Control {
            cancelled: &stop,
            deadline: Instant::now() + Duration::from_secs(3),
        };
        assert!(probe
            .wait_with(false, &c, |_| true, |_, _, _| Ok(window()), |_, _| false, |_| true)
            .is_err());
        let mut ack = [0u8; 1];
        assert_ne!(socket.read(&mut ack).ok(), Some(1));
    }
    #[test]
    fn authenticated_preexisting_window_is_rejected_before_observation() {
        use std::{net::TcpStream, sync::atomic::AtomicBool};
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let address = listener.local_addr().unwrap();
        let probe = Probe {
            listener,
            token: "test".into(),
            before: vec![10],
            args: vec![],
        };
        let mut socket = TcpStream::connect(address).unwrap();
        let mut bytes = serde_json::to_vec(&receipt()).unwrap();
        bytes.push(b'\n');
        socket.write_all(&bytes).unwrap();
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
                |_| panic!("pre-existing window must not be returned"),
            )
            .is_err());
    }
    #[test]
    fn correct_nonce_does_not_override_rejected_peer_identity() {
        use std::{net::TcpStream, sync::atomic::AtomicBool};
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        listener.set_nonblocking(true).unwrap();
        let address = listener.local_addr().unwrap();
        let probe = Probe {
            listener,
            token: "test".into(),
            before: vec![],
            args: vec![],
        };
        let mut socket = TcpStream::connect(address).unwrap();
        let mut bytes = serde_json::to_vec(&receipt()).unwrap();
        bytes.push(b'\n');
        socket.write_all(&bytes).unwrap();
        let stop = AtomicBool::new(false);
        let c = Control {
            cancelled: &stop,
            deadline: Instant::now() + Duration::from_millis(150),
        };
        assert!(probe
            .wait_with(
                false,
                &c,
                |_| false,
                |_, _, _| panic!("unauthorized peer must not be observed"),
                |_, _| panic!("unauthorized peer must not be acknowledged"),
                |_| panic!("unauthorized peer must not be returned"),
            )
            .is_err());
    }

    #[test]
    fn cancellation_and_expired_deadline_stop_listener_without_peer() {
        use std::sync::atomic::AtomicBool;
        let cancelled = AtomicBool::new(true);
        let probe = || Probe {
            listener: TcpListener::bind(("127.0.0.1", 0)).unwrap(),
            token: "test".into(),
            before: vec![],
            args: vec![],
        };
        let c = Control {
            cancelled: &cancelled,
            deadline: Instant::now() + Duration::from_secs(60),
        };
        assert!(probe().wait(false, &c).is_err());
        let cancelled = AtomicBool::new(false);
        let c = Control {
            cancelled: &cancelled,
            deadline: Instant::now(),
        };
        assert!(probe().wait(false, &c).is_err());
    }
}
