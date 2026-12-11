use crate::{bridge, terminal_protocol::*, win};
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
fn probe_args(path: &Path, port: u16, token: &str) -> Result<Vec<String>> {
    let path = path
        .to_str()
        .ok_or_else(|| anyhow!("Terminal probe path is not Unicode"))?;
    ensure!(
        !path.contains([';', '\n', '\r']),
        "Terminal probe path contains unsupported command separators"
    );
    Ok(vec![
        "--window".to_owned(),
        "new".into(),
        "new-tab".into(),
        ";".into(),
        "new-tab".into(),
        "--title".into(),
        "DeskImpulse window verification".into(),
        path.into(),
        port.to_string(),
        token.into(),
        ";".into(),
        "focus-tab".into(),
        "-t".into(),
        "0".into(),
    ])
}
pub struct Probe {
    listener: TcpListener,
    token: String,
    before: Vec<u64>,
    pub args: Vec<String>,
}
impl Probe {
    pub fn prepare() -> Result<Self> {
        let path = std::env::current_exe()?.with_file_name(PROBE_NAME);
        ensure!(path.is_file(), "Packaged Terminal verification helper missing");
        let listener = TcpListener::bind(("127.0.0.1", 0))?;
        listener.set_nonblocking(true)?;
        let token = bridge::token()?;
        let args = probe_args(&path, listener.local_addr()?.port(), &token)?;
        let before = win::all_window_handles()?;
        Ok(Self {
            listener,
            token,
            before,
            args,
        })
    }

    pub fn wait(self, elevated: bool, c: &Control<'_>) -> Result<Window> {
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
            let frame = bridge::read_socket_frame(
                &mut socket,
                deadline.min(Instant::now() + Duration::from_millis(750)),
                Some(c),
                MAX_RECEIPT,
            );
            let Ok(receipt) = frame.and_then(|v| serde_json::from_value::<Receipt>(v).map_err(Into::into)) else {
                continue;
            };
            if receipt.token != self.token {
                continue;
            }
            ensure!(
                receipt.version == env!("CARGO_PKG_VERSION"),
                "Terminal verification helper version mismatch"
            );
            ensure!(
                receipt.handle != 0 && receipt.pid != 0 && receipt.started != 0,
                "Invalid Terminal window receipt"
            );
            ensure!(
                !self.before.contains(&receipt.handle),
                "Terminal verification referred to a pre-existing window"
            );
            let hwnd = win::Hwnd::try_from(receipt.handle)?;
            ensure!(win::is_terminal_host(hwnd), "Terminal host class unavailable");
            let visible_deadline = deadline.min(Instant::now() + Duration::from_secs(1));
            let w = loop {
                c.check().map_err(|status| anyhow!("{status:?}"))?;
                ensure!(
                    Instant::now() < visible_deadline,
                    "Terminal host is not accessible"
                );
                if let Some(window) = win::window(hwnd) {
                    break window;
                }
                std::thread::sleep(Duration::from_millis(20));
            };
            ensure!(
                receipt_matches(&receipt, &w, elevated, &self.before),
                "Terminal receipt does not match the live window"
            );
            ensure!(win::valid(&w.id), "Terminal window identity changed");
            c.check().map_err(|status| anyhow!("{status:?}"))?;
            ensure!(Instant::now() < deadline, "Terminal verification timed out");
            socket.set_write_timeout(Some(Duration::from_millis(100)))?;
            socket.write_all(b"1")?;
            ensure!(win::valid(&w.id), "Terminal window identity changed");
            c.check().map_err(|status| anyhow!("{status:?}"))?;
            ensure!(Instant::now() < deadline, "Terminal verification timed out");
            return Ok(w);
        }
    }
}

fn receipt_matches(receipt: &Receipt, w: &Window, elevated: bool, before: &[u64]) -> bool {
    let exe = Path::new(&w.executable)
        .file_name()
        .and_then(|name| name.to_str());
    receipt.handle != 0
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
        let args = probe_args(Path::new("C:/Program Files/DeskImpulse/DeskImpulseTerminalProbe.exe"), 42, "nonce").unwrap();
        assert_eq!(&args[..4], ["--window", "new", "new-tab", ";"]);
        assert_eq!(&args[8..10], ["42", "nonce"]);
        assert!(probe_args(Path::new("C:/bad;path/probe.exe"), 42, "nonce").is_err());
    }
    #[test]
    fn malformed_receipts_are_rejected() {
        assert!(serde_json::from_str::<Receipt>(r#"{"token":"x","handle":10}"#).is_err());
        assert!(serde_json::from_str::<Receipt>(r#"{"token":"x","version":"1","handle":10,"pid":20,"started":30,"extra":true}"#).is_err());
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
