#[cfg(windows)]
#[path = "../terminal_protocol.rs"]
mod terminal_protocol;

#[cfg(windows)]
mod native {
    use super::terminal_protocol::{Receipt, HOST_CLASS, MAX_RECEIPT, PROBE_NAME};
    use anyhow::{ensure, Result};
    use std::{
        io::{Read, Write},
        net::{SocketAddr, TcpStream},
        time::{Duration, Instant},
    };

    type Handle = isize;
    #[repr(C)]
    #[derive(Default)]
    struct FileTime {
        lo: u32,
        hi: u32,
    }
    #[link(name = "kernel32")]
    extern "system" {
        fn GetConsoleWindow() -> Handle;
        fn OpenProcess(access: u32, inherit: i32, pid: u32) -> Handle;
        fn CloseHandle(handle: Handle) -> i32;
        fn GetProcessTimes(
            process: Handle,
            created: *mut FileTime,
            exit: *mut FileTime,
            kernel: *mut FileTime,
            user: *mut FileTime,
        ) -> i32;
    }
    #[link(name = "user32")]
    extern "system" {
        fn GetAncestor(hwnd: Handle, flags: u32) -> Handle;
        fn GetClassNameW(hwnd: Handle, name: *mut u16, count: i32) -> i32;
        fn GetWindowThreadProcessId(hwnd: Handle, pid: *mut u32) -> u32;
    }

    fn owner() -> Option<(u64, u64, u32, u64)> {
        // SAFETY: handles are borrowed from Win32; writable buffers remain live for synchronous calls.
        unsafe {
            let console = GetConsoleWindow();
            if console == 0 {
                return None;
            }
            let hwnd = GetAncestor(console, 3);
            if hwnd == 0 || hwnd == console {
                return None;
            }
            let mut class = [0u16; 128];
            let len = GetClassNameW(hwnd, class.as_mut_ptr(), class.len() as i32);
            if len <= 0
                || String::from_utf16_lossy(&class[..len as usize])
                    != HOST_CLASS
            {
                return None;
            }
            let mut pid = 0;
            if GetWindowThreadProcessId(hwnd, &mut pid) == 0 || pid == 0 {
                return None;
            }
            let process = OpenProcess(0x1000, 0, pid);
            if process == 0 {
                return None;
            }
            let (mut created, mut exit, mut kernel, mut user) = (
                FileTime::default(),
                FileTime::default(),
                FileTime::default(),
                FileTime::default(),
            );
            let ok = GetProcessTimes(
                process,
                &mut created,
                &mut exit,
                &mut kernel,
                &mut user,
            );
            CloseHandle(process);
            let mut current_pid = 0;
            if ok == 0
                || GetAncestor(GetConsoleWindow(), 3) != hwnd
                || GetWindowThreadProcessId(hwnd, &mut current_pid) == 0
                || current_pid != pid
            {
                return None;
            }
            Some((
                console as u64,
                hwnd as u64,
                pid,
                (u64::from(created.hi) << 32) | u64::from(created.lo),
            ))
        }
    }

    pub fn run() -> Result<()> {
        let args: Vec<_> = std::env::args().skip(1).collect();
        if args == ["--version"] {
            println!("{} {}", PROBE_NAME, env!("CARGO_PKG_VERSION"));
            return Ok(());
        }
        ensure!(args.len() == 2, "Invalid Terminal verification arguments");
        let port: u16 = args[0].parse()?;
        let token = &args[1];
        ensure!(
            port != 0 && token.len() == 64 && token.bytes().all(|b| b.is_ascii_hexdigit()),
            "Invalid Terminal verification request"
        );
        let deadline = Instant::now() + Duration::from_secs(10);
        let (console, handle, pid, started) = loop {
            ensure!(Instant::now() < deadline, "Terminal host unavailable");
            if let Some(identity) = owner() {
                break identity;
            }
            std::thread::sleep(Duration::from_millis(25));
        };
        let address = SocketAddr::from(([127, 0, 0, 1], port));
        let mut socket = TcpStream::connect_timeout(&address, Duration::from_secs(1))?;
        socket.set_write_timeout(Some(Duration::from_secs(1)))?;
        socket.set_read_timeout(Some(Duration::from_secs(2)))?;
        ensure!(
            owner() == Some((console, handle, pid, started)),
            "Terminal owner changed"
        );
        let mut bytes = serde_json::to_vec(&Receipt {
            token: token.clone(),
            version: env!("CARGO_PKG_VERSION").into(),
            console,
            handle,
            pid,
            started,
        })?;
        bytes.push(b'\n');
        ensure!(bytes.len() <= MAX_RECEIPT, "Terminal receipt too large");
        socket.write_all(&bytes)?;
        let mut ack = [0u8; 1];
        socket.read_exact(&mut ack)?;
        ensure!(ack == *b"1", "Terminal receipt not accepted");
        Ok(())
    }
}

fn main() {
    #[cfg(windows)]
    if native::run().is_ok() {
        return;
    }
    std::process::exit(1);
}
