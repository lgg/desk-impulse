#[cfg(windows)]
#[path = "../terminal_protocol.rs"]
mod terminal_protocol;

#[cfg(windows)]
mod native {
    use super::terminal_protocol::{
        selected_user_tab, Receipt, TabObservation, HOST_CLASS, MAX_RECEIPT, PROBE_NAME,
    };
    use anyhow::{ensure, Result};
    use std::{
        io::{Read, Write},
        time::{Duration, Instant},
    };

    use windows::{
        core::VARIANT,
        Win32::{
            Foundation::HWND,
            System::Com::{
                CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_INPROC_SERVER,
                COINIT_MULTITHREADED,
            },
            UI::Accessibility::{
                CUIAutomation8, IUIAutomation2, IUIAutomationElement,
                IUIAutomationSelectionItemPattern, TreeScope_Descendants,
                UIA_ControlTypePropertyId, UIA_SelectionItemPatternId, UIA_TabItemControlTypeId,
            },
        },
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
            if len <= 0 || String::from_utf16_lossy(&class[..len as usize]) != HOST_CLASS {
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
            let ok = GetProcessTimes(process, &mut created, &mut exit, &mut kernel, &mut user);
            CloseHandle(process);
            let mut current_pid = 0;
            if ok == 0
                || GetConsoleWindow() != console
                || GetAncestor(console, 3) != hwnd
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

    struct Com;
    impl Com {
        fn initialize() -> Result<Self> {
            // SAFETY: this dedicated helper thread owns its COM apartment.
            unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).ok()? };
            Ok(Self)
        }
    }
    impl Drop for Com {
        fn drop(&mut self) {
            // SAFETY: paired with successful initialization on this same thread.
            unsafe { CoUninitialize() };
        }
    }

    fn observe_tabs(
        automation: &IUIAutomation2,
        hwnd: u64,
        pid: u32,
    ) -> Result<(Vec<TabObservation>, Vec<IUIAutomationElement>)> {
        // SAFETY: COM is initialized on the helper thread; only read-only UIA
        // calls are made against the independently observed Terminal owner.
        unsafe {
            let root = automation.ElementFromHandle(HWND(hwnd as usize as *mut _))?;
            ensure!(
                root.CurrentProcessId()? == pid as i32,
                "Terminal UIA owner changed"
            );
            let condition = automation.CreatePropertyCondition(
                UIA_ControlTypePropertyId,
                &VARIANT::from(UIA_TabItemControlTypeId.0),
            )?;
            let array = root.FindAll(TreeScope_Descendants, &condition)?;
            ensure!(
                array.Length()? == 2,
                "Terminal startup tabs not established"
            );
            let mut observations = Vec::new();
            let mut elements = Vec::new();
            for index in 0..2 {
                let element = array.GetElement(index)?;
                ensure!(
                    element.CurrentProcessId()? == pid as i32,
                    "Terminal tab owner changed"
                );
                let pattern: IUIAutomationSelectionItemPattern =
                    element.GetCurrentPatternAs(UIA_SelectionItemPatternId)?;
                observations.push(TabObservation {
                    title: element.CurrentName()?.to_string(),
                    selected: pattern.CurrentIsSelected()?.as_bool(),
                });
                elements.push(element);
            }
            Ok((observations, elements))
        }
    }

    fn process_birth(pid: u32) -> Option<u64> {
        // SAFETY: the successful OpenProcess handle is closed exactly once.
        unsafe {
            let handle = OpenProcess(0x1000, 0, pid);
            if handle == 0 {
                return None;
            }
            let (mut created, mut exit, mut kernel, mut user) = (
                FileTime::default(),
                FileTime::default(),
                FileTime::default(),
                FileTime::default(),
            );
            let ok = GetProcessTimes(handle, &mut created, &mut exit, &mut kernel, &mut user);
            CloseHandle(handle);
            (ok != 0).then(|| (u64::from(created.hi) << 32) | u64::from(created.lo))
        }
    }

    pub fn run() -> Result<()> {
        let args: Vec<_> = std::env::args().skip(1).collect();
        if args == ["--version"] {
            println!("{} {}", PROBE_NAME, env!("CARGO_PKG_VERSION"));
            return Ok(());
        }
        ensure!(args.len() == 4, "Invalid Terminal verification arguments");
        let token = &args[0];
        let title = &args[1];
        let server_pid: u32 = args[2].parse()?;
        let server_birth: u64 = args[3].parse()?;
        ensure!(
            server_pid != 0
                && server_birth != 0
                && !title.is_empty()
                && title.len() <= 256
                && token.len() == 64
                && token.bytes().all(|b| b.is_ascii_hexdigit()),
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
        let _com = Com::initialize()?;
        // SAFETY: this helper owns the COM apartment and all interfaces.
        let automation: IUIAutomation2 =
            unsafe { CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER)? };
        unsafe {
            automation.SetConnectionTimeout(500)?;
            automation.SetTransactionTimeout(500)?;
        }
        let (tabs, elements) = loop {
            ensure!(
                Instant::now() < deadline,
                "Terminal intended user tab unavailable"
            );
            ensure!(
                owner() == Some((console, handle, pid, started)),
                "Terminal owner changed"
            );
            if let Ok((tabs, elements)) = observe_tabs(&automation, handle, pid) {
                if selected_user_tab(&tabs, title) {
                    break (tabs, elements);
                }
            }
            std::thread::sleep(Duration::from_millis(50));
        };
        let mut socket = desk_impulse::pipe::connect(token, deadline)?;
        ensure!(
            socket.peer_pid()? == server_pid && process_birth(server_pid) == Some(server_birth),
            "Terminal verification server identity mismatch"
        );
        socket.set_write_timeout(Duration::from_secs(1));
        socket.set_read_timeout(Duration::from_secs(2));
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
            tabs,
        })?;
        bytes.push(b'\n');
        ensure!(bytes.len() <= MAX_RECEIPT, "Terminal receipt too large");
        socket.write_all(&bytes)?;
        let mut ack = [0u8; 1];
        socket.read_exact(&mut ack)?;
        ensure!(ack == *b"1", "Terminal receipt not accepted");
        let (tabs, current) = observe_tabs(&automation, handle, pid)?;
        ensure!(
            selected_user_tab(&tabs, title)
                && owner() == Some((console, handle, pid, started))
                && socket.peer_pid()? == server_pid
                && process_birth(server_pid) == Some(server_birth),
            "Terminal user tab or owner changed"
        );
        // SAFETY: compare the two live UIA elements on this same COM apartment.
        ensure!(
            unsafe {
                automation
                    .CompareElements(&elements[0], &current[0])?
                    .as_bool()
                    && automation
                        .CompareElements(&elements[1], &current[1])?
                        .as_bool()
            },
            "Terminal startup tab identities changed"
        );
        socket.write_all(b"2")?;
        socket.read_exact(&mut ack)?;
        ensure!(ack == *b"3", "Terminal final proof was not accepted");
        socket.write_all(b"4")?;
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
