//! Win32 ABI and native operations. WindowId carries HWND, PID, process birth time and observed generation. Win32 cannot make a cross-process identity check and subsequent mutation atomic.
use anyhow::{anyhow, bail, ensure, Result};
use desk_impulse_core::{geometry::Rect, *};
use std::{
    collections::HashMap,
    ffi::c_void,
    os::windows::ffi::{OsStrExt, OsStringExt},
    path::Path,
    sync::{
        atomic::{AtomicBool, Ordering},
        Condvar, Mutex, OnceLock,
    },
    time::{Duration, SystemTime, UNIX_EPOCH},
};
pub type Handle = isize;
pub type Hwnd = isize;
type Bool = i32;
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Point {
    pub x: i32,
    pub y: i32,
}
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct R {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}
impl From<R> for Rect {
    fn from(r: R) -> Self {
        Self {
            x: r.left,
            y: r.top,
            w: r.right.saturating_sub(r.left),
            h: r.bottom.saturating_sub(r.top),
        }
    }
}
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Msg {
    pub hwnd: Hwnd,
    pub message: u32,
    pub wparam: usize,
    pub lparam: isize,
    pub time: u32,
    pub pt: Point,
    pub private: u32,
}
#[repr(C)]
struct MonitorInfo {
    size: u32,
    monitor: R,
    work: R,
    flags: u32,
    device: [u16; 32],
}
#[repr(C)]
#[derive(Default)]
struct FileTime {
    lo: u32,
    hi: u32,
}
#[repr(C)]
struct ShellInfo {
    size: u32,
    mask: u32,
    hwnd: Hwnd,
    verb: *const u16,
    file: *const u16,
    parameters: *const u16,
    directory: *const u16,
    show: i32,
    instance: Handle,
    idlist: *mut c_void,
    class: *const u16,
    class_key: Handle,
    hotkey: u32,
    icon: Handle,
    process: Handle,
}
#[link(name = "user32")]
extern "system" {
    fn EnumWindows(cb: extern "system" fn(Hwnd, isize) -> Bool, data: isize) -> Bool;
    fn GetWindowTextLengthW(hwnd: Hwnd) -> i32;
    fn GetClassNameW(hwnd: Hwnd, name: *mut u16, count: i32) -> i32;
    fn GetAncestor(hwnd: Hwnd, flags: u32) -> Hwnd;
    fn GetWindowTextW(hwnd: Hwnd, text: *mut u16, count: i32) -> i32;
    fn IsWindow(hwnd: Hwnd) -> Bool;
    fn IsWindowVisible(hwnd: Hwnd) -> Bool;
    fn IsIconic(hwnd: Hwnd) -> Bool;
    fn IsZoomed(hwnd: Hwnd) -> Bool;
    fn GetWindowLongPtrW(hwnd: Hwnd, index: i32) -> isize;
    fn GetWindowThreadProcessId(hwnd: Hwnd, pid: *mut u32) -> u32;
    fn GetWindowRect(hwnd: Hwnd, rect: *mut R) -> Bool;
    fn GetShellWindow() -> Hwnd;
    pub fn GetForegroundWindow() -> Hwnd;
    fn SetForegroundWindow(hwnd: Hwnd) -> Bool;
    fn ShowWindowAsync(hwnd: Hwnd, cmd: i32) -> Bool;
    fn InvalidateRect(hwnd: Hwnd, rect: *const R, erase: Bool) -> Bool;
    fn SetWindowPos(hwnd: Hwnd, after: Hwnd, x: i32, y: i32, w: i32, h: i32, flags: u32) -> Bool;
    fn MonitorFromWindow(hwnd: Hwnd, flags: u32) -> Handle;
    fn MonitorFromPoint(point: Point, flags: u32) -> Handle;
    fn GetMonitorInfoW(monitor: Handle, info: *mut MonitorInfo) -> Bool;
    fn EnumDisplayMonitors(
        dc: Handle,
        clip: *const R,
        cb: extern "system" fn(Handle, Handle, *mut R, isize) -> Bool,
        data: isize,
    ) -> Bool;
    fn GetCursorPos(point: *mut Point) -> Bool;
    fn SetProcessDpiAwarenessContext(context: Handle) -> Bool;
    fn GetThreadDpiAwarenessContext() -> Handle;
    fn AreDpiAwarenessContextsEqual(a: Handle, b: Handle) -> Bool;
    pub fn RegisterHotKey(hwnd: Hwnd, id: i32, mods: u32, key: u32) -> Bool;
    pub fn UnregisterHotKey(hwnd: Hwnd, id: i32) -> Bool;
    pub fn PeekMessageW(msg: *mut Msg, hwnd: Hwnd, min: u32, max: u32, remove: u32) -> Bool;
    pub fn GetMessageW(msg: *mut Msg, hwnd: Hwnd, min: u32, max: u32) -> Bool;
    pub fn PostThreadMessageW(thread: u32, msg: u32, wparam: usize, lparam: isize) -> Bool;
    pub fn TranslateMessage(msg: *const Msg) -> Bool;
    pub fn DispatchMessageW(msg: *const Msg) -> isize;
    fn SetWinEventHook(
        min: u32,
        max: u32,
        module: Handle,
        cb: extern "system" fn(Handle, u32, Hwnd, i32, i32, u32, u32),
        pid: u32,
        thread: u32,
        flags: u32,
    ) -> Handle;
    fn UnhookWinEvent(hook: Handle) -> Bool;
    fn OpenClipboard(hwnd: Hwnd) -> Bool;
    fn CloseClipboard() -> Bool;
    fn EmptyClipboard() -> Bool;
    fn SetClipboardData(format: u32, mem: Handle) -> Handle;
    fn MessageBoxW(hwnd: Hwnd, text: *const u16, title: *const u16, flags: u32) -> i32;
}
#[link(name = "kernel32")]
extern "system" {
    fn OpenProcess(access: u32, inherit: Bool, pid: u32) -> Handle;
    fn GetProcessTimes(
        process: Handle,
        created: *mut FileTime,
        exit: *mut FileTime,
        kernel: *mut FileTime,
        user: *mut FileTime,
    ) -> Bool;
    fn QueryFullProcessImageNameW(
        process: Handle,
        flags: u32,
        name: *mut u16,
        len: *mut u32,
    ) -> Bool;
    pub fn CloseHandle(handle: Handle) -> Bool;
    pub fn GetCurrentProcessId() -> u32;
    pub fn GetCurrentThreadId() -> u32;
    pub fn GetTickCount64() -> u64;
    pub fn CreateMutexW(attributes: *const c_void, initial: Bool, name: *const u16) -> Handle;
    pub fn GetLastError() -> u32;
    fn MoveFileExW(from: *const u16, to: *const u16, flags: u32) -> Bool;
    fn GlobalAlloc(flags: u32, size: usize) -> Handle;
    fn GlobalLock(mem: Handle) -> *mut c_void;
    fn GlobalUnlock(mem: Handle) -> Bool;
    fn GlobalFree(mem: Handle) -> Handle;
    fn GetProcessId(handle: Handle) -> u32;
    fn WaitForSingleObject(handle: Handle, ms: u32) -> u32;
    fn GetExitCodeProcess(handle: Handle, code: *mut u32) -> Bool;
}
#[link(name = "advapi32")]
extern "system" {
    fn OpenProcessToken(process: Handle, access: u32, token: *mut Handle) -> Bool;
    fn GetTokenInformation(
        token: Handle,
        class: u32,
        out: *mut c_void,
        len: u32,
        needed: *mut u32,
    ) -> Bool;
}
#[link(name = "shell32")]
extern "system" {
    fn ShellExecuteExW(info: *mut ShellInfo) -> Bool;
}
#[link(name = "dwmapi")]
extern "system" {
    fn DwmGetWindowAttribute(hwnd: Hwnd, attr: u32, out: *mut c_void, len: u32) -> i32;
}
#[link(name = "shcore")]
extern "system" {
    fn GetDpiForMonitor(monitor: Handle, kind: i32, x: *mut u32, y: *mut u32) -> i32;
}
pub fn wide(s: impl AsRef<std::ffi::OsStr>) -> Vec<u16> {
    s.as_ref().encode_wide().chain(Some(0)).collect()
}
fn string(s: &[u16]) -> String {
    String::from_utf16_lossy(&s[..s.iter().position(|&x| x == 0).unwrap_or(s.len())])
}
fn last() -> anyhow::Error {
    std::io::Error::last_os_error().into()
}
pub fn wake_settings_window(hwnd: Hwnd, restore: bool) {
    unsafe {
        let mut pid = 0;
        if hwnd == 0
            || IsWindow(hwnd) == 0
            || GetWindowThreadProcessId(hwnd, &mut pid) == 0
            || pid != GetCurrentProcessId()
        {
            return;
        }
        if restore && IsIconic(hwnd) != 0 {
            ShowWindowAsync(hwnd, 9);
        } else if IsWindowVisible(hwnd) == 0 {
            ShowWindowAsync(hwnd, 4);
        }
        InvalidateRect(hwnd, std::ptr::null(), 0);
    }
}

pub fn choose_json_file(owner: Hwnd, save: bool) -> Result<Option<std::path::PathBuf>> {
    use windows_sys::Win32::UI::Controls::Dialogs::{
        CommDlgExtendedError, GetOpenFileNameW, GetSaveFileNameW, OFN_EXPLORER, OFN_FILEMUSTEXIST,
        OFN_HIDEREADONLY, OFN_NOCHANGEDIR, OFN_PATHMUSTEXIST, OPENFILENAMEW,
    };
    let mut buffer = vec![0_u16; 32768];
    let filter = wide("JSON settings (*.json)\0*.json\0");
    let extension = wide("json");
    let title = wide(if save {
        "Choose a new JSON backup file"
    } else {
        "Open JSON settings"
    });
    if save {
        let default = wide("DeskImpulse-backup.json");
        buffer[..default.len()].copy_from_slice(&default);
    }
    let mut dialog: OPENFILENAMEW = unsafe { std::mem::zeroed() };
    dialog.lStructSize = std::mem::size_of::<OPENFILENAMEW>() as u32;
    dialog.hwndOwner = owner as _;
    dialog.lpstrFilter = filter.as_ptr();
    dialog.nFilterIndex = 1;
    dialog.lpstrFile = buffer.as_mut_ptr();
    dialog.nMaxFile = buffer.len() as u32;
    dialog.lpstrDefExt = extension.as_ptr();
    dialog.lpstrTitle = title.as_ptr();
    dialog.Flags = OFN_EXPLORER | OFN_NOCHANGEDIR | OFN_PATHMUSTEXIST | OFN_HIDEREADONLY;
    if !save {
        dialog.Flags |= OFN_FILEMUSTEXIST;
    }
    let accepted = unsafe {
        if save {
            GetSaveFileNameW(&mut dialog)
        } else {
            GetOpenFileNameW(&mut dialog)
        }
    };
    if accepted == 0 {
        let error = unsafe { CommDlgExtendedError() };
        ensure!(error == 0, "Windows file dialog failed (code {error})");
        return Ok(None);
    }
    let length = buffer
        .iter()
        .position(|value| *value == 0)
        .unwrap_or(buffer.len());
    ensure!(length > 0, "No file selected");
    Ok(Some(std::path::PathBuf::from(
        std::ffi::OsString::from_wide(&buffer[..length]),
    )))
}

pub fn alert(title: &str, message: &str) {
    unsafe {
        MessageBoxW(0, wide(message).as_ptr(), wide(title).as_ptr(), 0x10);
    }
}
fn verify_dpi_context(set: impl FnOnce() -> bool, effective: impl FnOnce() -> bool) -> Result<()> {
    // Windows may refuse to set an already established correct context.
    let _ = set();
    ensure!(effective(), "Per-monitor DPI awareness v2 unavailable");
    Ok(())
}
pub fn dpi_init() -> Result<()> {
    verify_dpi_context(
        || unsafe { SetProcessDpiAwarenessContext(-4) != 0 },
        || unsafe { AreDpiAwarenessContextsEqual(GetThreadDpiAwarenessContext(), -4) != 0 },
    )
}
pub struct Owned(pub Handle);
impl Drop for Owned {
    fn drop(&mut self) {
        if self.0 != 0 {
            unsafe {
                CloseHandle(self.0);
            }
        }
    }
}
pub fn process_image(handle: Handle) -> Option<std::path::PathBuf> {
    let mut buffer = vec![0u16; 1024];
    loop {
        let mut len = buffer.len() as u32;
        // SAFETY: the owned process handle is supplied by the caller and the
        // UTF-16 buffer is writable for the requested length.
        if unsafe { QueryFullProcessImageNameW(handle, 0, buffer.as_mut_ptr(), &mut len) } != 0 {
            return Some(std::path::PathBuf::from(std::ffi::OsString::from_wide(
                buffer.get(..len as usize)?,
            )));
        }
        if unsafe { GetLastError() } != 122 || buffer.len() >= 32768 {
            return None;
        }
        buffer.resize((buffer.len() * 2).min(32768), 0);
    }
}

fn process(pid: u32) -> Option<(u64, String, Option<bool>)> {
    unsafe {
        let p = Owned(OpenProcess(0x1000, 0, pid));
        if p.0 == 0 {
            return None;
        }
        let (mut c, mut e, mut k, mut u) = (
            FileTime::default(),
            FileTime::default(),
            FileTime::default(),
            FileTime::default(),
        );
        if GetProcessTimes(p.0, &mut c, &mut e, &mut k, &mut u) == 0 {
            return None;
        }
        let exe = process_image(p.0)
            .and_then(|path| path.to_str().map(str::to_owned))
            .unwrap_or_default();
        let mut tok = 0;
        let elevated = if OpenProcessToken(p.0, 8, &mut tok) != 0 {
            let tok = Owned(tok);
            let mut val = 0u32;
            let mut needed = 0;
            if GetTokenInformation(tok.0, 20, (&mut val as *mut u32).cast(), 4, &mut needed) != 0 {
                Some(val != 0)
            } else {
                None
            }
        } else {
            None
        };
        Some(((u64::from(c.hi) << 32) | u64::from(c.lo), exe, elevated))
    }
}
static IDENTITY_LOST: AtomicBool = AtomicBool::new(false);
static GENERATIONS: OnceLock<Mutex<std::collections::HashMap<Hwnd, u64>>> = OnceLock::new();
static GENERATION: OnceLock<std::sync::atomic::AtomicU64> = OnceLock::new();
const MAX_GENERATIONS: usize = 16384;
fn generation_entry(
    map: &mut std::collections::HashMap<Hwnd, u64>,
    hwnd: Hwnd,
    seq: &std::sync::atomic::AtomicU64,
    limit: usize,
) -> u64 {
    if let Some(value) = map.get(&hwnd) {
        return *value;
    }
    if map.len() >= limit {
        // Forget old observations rather than reuse an identity after missed lifecycle notifications.
        map.clear();
    }
    let value = seq.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    map.insert(hwnd, value);
    value
}
fn generation(hwnd: Hwnd) -> u64 {
    let seq = GENERATION.get_or_init(|| {
        std::sync::atomic::AtomicU64::new(
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos() as u64,
        )
    });
    let mut map = GENERATIONS
        .get_or_init(Default::default)
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    generation_entry(&mut map, hwnd, seq, MAX_GENERATIONS)
}
static WINDOW_CHANGES: OnceLock<(Mutex<u64>, Condvar)> = OnceLock::new();
static WATCH_PID: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
pub struct WindowWatch;
impl WindowWatch {
    pub fn start(pid: u32) -> Result<Self> {
        ensure!(
            pid != 0
                && WATCH_PID
                    .compare_exchange(
                        0,
                        pid,
                        std::sync::atomic::Ordering::AcqRel,
                        std::sync::atomic::Ordering::Acquire
                    )
                    .is_ok(),
            "A window correlation is already active"
        );
        Ok(Self)
    }
}
impl Drop for WindowWatch {
    fn drop(&mut self) {
        WATCH_PID.store(0, std::sync::atomic::Ordering::Release);
    }
}
fn signal_for_window(hwnd: Hwnd) {
    let wanted = WATCH_PID.load(std::sync::atomic::Ordering::Acquire);
    if wanted == 0 {
        return;
    }
    let mut pid = 0;
    unsafe {
        GetWindowThreadProcessId(hwnd, &mut pid);
    }
    if pid == wanted {
        signal_window_change();
    }
}
fn changes() -> &'static (Mutex<u64>, Condvar) {
    WINDOW_CHANGES.get_or_init(Default::default)
}
fn signal_window_change() {
    let (lock, cv) = changes();
    let mut n = lock.lock().unwrap_or_else(|e| e.into_inner());
    *n = n.wrapping_add(1);
    cv.notify_all();
}
pub fn window_change_epoch() -> u64 {
    *changes().0.lock().unwrap_or_else(|e| e.into_inner())
}
pub fn wait_window_change(
    epoch: u64,
    deadline: std::time::Instant,
    process: Option<Handle>,
    c: &desk_impulse_core::engine::Control<'_>,
) -> Result<bool> {
    let (lock, cv) = changes();
    let mut n = lock.lock().unwrap_or_else(|e| e.into_inner());
    loop {
        native_check(c)?;
        if *n != epoch {
            return Ok(true);
        }
        if let Some(h) = process {
            match unsafe { WaitForSingleObject(h, 0) } {
                0 => return Ok(false),
                258 => {}
                _ => return Err(last()),
            }
        }
        let remaining = deadline.saturating_duration_since(std::time::Instant::now());
        if remaining.is_zero() {
            return Ok(false);
        }
        let (guard, _) = cv
            .wait_timeout(n, remaining.min(Duration::from_millis(100)))
            .unwrap_or_else(|e| e.into_inner());
        n = guard;
    }
}
extern "system" fn lifecycle_event(
    _: Handle,
    event: u32,
    hwnd: Hwnd,
    object: i32,
    child: i32,
    _: u32,
    _: u32,
) {
    if hwnd == 0 || object != 0 || child != 0 {
        return;
    }
    if matches!(event, 0x8000 | 0x8001) {
        if let Ok(mut m) = GENERATIONS.get_or_init(Default::default).lock() {
            m.remove(&hwnd);
        }
        if let Ok(mut h) = HISTORY.get_or_init(Default::default).lock() {
            h.retain(|w| w.handle != hwnd as u64);
        }
    }
    signal_for_window(hwnd);
}
pub fn live_process_birth(pid: u32) -> Result<Option<u64>> {
    ensure!(pid != 0, "Invalid process ID");
    let handle = unsafe { OpenProcess(0x1000 | 0x0010_0000, 0, pid) };
    if handle == 0 {
        let error = std::io::Error::last_os_error();
        if error.raw_os_error() == Some(87) {
            return Ok(None);
        }
        return Err(error.into());
    }
    let process = Owned(handle);
    match unsafe { WaitForSingleObject(process.0, 0) } {
        0 => Ok(None),
        258 => process_birth(process.0)
            .map(Some)
            .ok_or_else(|| anyhow!("Cannot verify process birth")),
        _ => Err(last()),
    }
}
pub fn process_started(pid: u32) -> Option<u64> {
    let p = Owned(unsafe { OpenProcess(0x1000, 0, pid) });
    if p.0 == 0 {
        return None;
    }
    process_birth(p.0)
}
pub fn process_birth(handle: Handle) -> Option<u64> {
    let (mut c, mut e, mut k, mut u) = (
        FileTime::default(),
        FileTime::default(),
        FileTime::default(),
        FileTime::default(),
    );
    if unsafe { GetProcessTimes(handle, &mut c, &mut e, &mut k, &mut u) } == 0 {
        return None;
    }
    Some((u64::from(c.hi) << 32) | u64::from(c.lo))
}
pub fn identity(hwnd: Hwnd) -> Option<WindowId> {
    if IDENTITY_LOST.load(Ordering::Acquire) {
        return None;
    }
    unsafe {
        if hwnd == 0 || IsWindow(hwnd) == 0 {
            return None;
        }
        let mut pid = 0;
        GetWindowThreadProcessId(hwnd, &mut pid);
        let started = process_started(pid)?;
        let generation = generation(hwnd);
        let mut current_pid = 0;
        if GetWindowThreadProcessId(hwnd, &mut current_pid) == 0 || current_pid != pid {
            return None;
        }
        if IDENTITY_LOST.load(Ordering::Acquire) {
            return None;
        }
        Some(WindowId {
            handle: hwnd as u64,
            pid,
            started,
            generation,
        })
    }
}
pub fn valid(id: &WindowId) -> bool {
    identity(id.handle as Hwnd).as_ref() == Some(id)
}
fn checked_monitor_dpi(result: i32, x: u32, y: u32) -> Option<u32> {
    (result == 0 && x > 0 && x == y).then_some(x)
}
type PhysicalPaths = std::collections::BTreeMap<String, Vec<String>>;

fn unique_physical_id(paths: &PhysicalPaths, source: &str) -> Option<String> {
    let ids = paths.get(&source.to_ascii_uppercase())?;
    if ids.len() != 1 || ids[0].is_empty() {
        return None;
    }
    let id = &ids[0];
    (paths
        .values()
        .flatten()
        .filter(|other| other.eq_ignore_ascii_case(id))
        .count()
        == 1)
        .then(|| id.clone())
}

fn physical_paths() -> Result<PhysicalPaths> {
    use windows_sys::Win32::Devices::Display::{
        DisplayConfigGetDeviceInfo, GetDisplayConfigBufferSizes, QueryDisplayConfig,
        DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME, DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_NAME,
        DISPLAYCONFIG_MODE_INFO, DISPLAYCONFIG_PATH_INFO, DISPLAYCONFIG_SOURCE_DEVICE_NAME,
        DISPLAYCONFIG_TARGET_DEVICE_NAME, QDC_ONLY_ACTIVE_PATHS,
    };
    for _ in 0..3 {
        let (mut path_count, mut mode_count) = (0u32, 0u32);
        // SAFETY: count pointers remain writable for the synchronous size query.
        let status = unsafe {
            GetDisplayConfigBufferSizes(QDC_ONLY_ACTIVE_PATHS, &mut path_count, &mut mode_count)
        };
        ensure!(
            status == 0 && (1..=1024).contains(&path_count) && (1..=4096).contains(&mode_count),
            "Active display paths unavailable"
        );
        // SAFETY: these SDK C records contain integer fields and unions for which zero
        // is a valid bit pattern. QueryDisplayConfig initializes the returned entries.
        let mut paths =
            vec![unsafe { std::mem::zeroed::<DISPLAYCONFIG_PATH_INFO>() }; path_count as usize];
        let mut modes =
            vec![unsafe { std::mem::zeroed::<DISPLAYCONFIG_MODE_INFO>() }; mode_count as usize];
        let status = unsafe {
            QueryDisplayConfig(
                QDC_ONLY_ACTIVE_PATHS,
                &mut path_count,
                paths.as_mut_ptr(),
                &mut mode_count,
                modes.as_mut_ptr(),
                std::ptr::null_mut(),
            )
        };
        if status == 122 {
            continue;
        }
        ensure!(
            status == 0 && path_count as usize <= paths.len() && mode_count as usize <= modes.len(),
            "Active display query failed"
        );
        paths.truncate(path_count as usize);
        let mut result = PhysicalPaths::new();
        for path in paths {
            // SAFETY: the two SDK records are zero-initializable; the header specifies
            // the complete record size and remains live for DisplayConfigGetDeviceInfo.
            let mut source: DISPLAYCONFIG_SOURCE_DEVICE_NAME = unsafe { std::mem::zeroed() };
            source.header.r#type = DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME;
            source.header.size = std::mem::size_of_val(&source) as u32;
            source.header.adapterId = path.sourceInfo.adapterId;
            source.header.id = path.sourceInfo.id;
            let status = unsafe { DisplayConfigGetDeviceInfo(&mut source.header) };
            let name = string(&source.viewGdiDeviceName).to_ascii_uppercase();
            ensure!(
                status == 0 && !name.is_empty(),
                "Display source identity unavailable"
            );
            let mut target: DISPLAYCONFIG_TARGET_DEVICE_NAME = unsafe { std::mem::zeroed() };
            target.header.r#type = DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_NAME;
            target.header.size = std::mem::size_of_val(&target) as u32;
            target.header.adapterId = path.targetInfo.adapterId;
            target.header.id = path.targetInfo.id;
            let target_status = unsafe { DisplayConfigGetDeviceInfo(&mut target.header) };
            let id = if path.targetInfo.targetAvailable != 0 && target_status == 0 {
                string(&target.monitorDevicePath)
            } else {
                String::new()
            };
            result.entry(name).or_default().push(id);
        }
        // Query order can change independently of the topology.
        for ids in result.values_mut() {
            ids.sort();
        }
        return Ok(result);
    }
    bail!("Active display topology changed repeatedly")
}

fn monitor_info(m: Handle, paths: &PhysicalPaths) -> Option<Display> {
    unsafe {
        let mut info: MonitorInfo = std::mem::zeroed();
        info.size = std::mem::size_of::<MonitorInfo>() as u32;
        if GetMonitorInfoW(m, &mut info) == 0 {
            return None;
        }
        let label = string(&info.device);
        let id = unique_physical_id(paths, &label);
        let mut x = 0;
        let mut y = 0;
        let result = GetDpiForMonitor(m, 0, &mut x, &mut y);
        let dpi = checked_monitor_dpi(result, x, y)?;
        Some(Display {
            id: id.unwrap_or_else(|| format!("session:{label}")),
            label,
            area: info.monitor.into(),
            work: info.work.into(),
            dpi,
            primary: info.flags & 1 != 0,
        })
    }
}
fn complete_displays(completed: bool, list: Vec<Display>) -> Result<Vec<Display>> {
    ensure!(completed, "Display enumeration incomplete");
    ensure!(
        !list.is_empty()
            && list.iter().filter(|d| d.primary).count() == 1
            && list.iter().all(|d| {
                d.area.valid()
                    && d.work.valid()
                    && d.dpi > 0
                    && !d.id.is_empty()
                    && list.iter().filter(|other| other.id == d.id).count() == 1
            }),
        "Display inventory invalid or ambiguous"
    );
    Ok(list)
}
type DisplaySnapshot = std::sync::Arc<Vec<Display>>;
static DISPLAY_SNAPSHOT: OnceLock<std::sync::RwLock<Option<DisplaySnapshot>>> = OnceLock::new();
fn display_snapshot() -> Option<std::sync::Arc<Vec<Display>>> {
    DISPLAY_SNAPSHOT
        .get_or_init(Default::default)
        .try_read()
        .ok()?
        .clone()
}
pub fn displays() -> Result<Vec<Display>> {
    struct Scan {
        paths: PhysicalPaths,
        displays: Vec<Display>,
    }
    extern "system" fn cb(m: Handle, _: Handle, _: *mut R, data: isize) -> Bool {
        // SAFETY: EnumDisplayMonitors invokes the callback synchronously with the live scan.
        let scan = unsafe { &mut *(data as *mut Scan) };
        let Some(d) = monitor_info(m, &scan.paths) else {
            return 0;
        };
        scan.displays.push(d);
        1
    }
    // A failed CCD query permits temporary geometry only; persistent monitor
    // names remain unavailable rather than guessing a physical device.
    let before = physical_paths().ok();
    let mut scan = Scan {
        paths: before.clone().unwrap_or_default(),
        displays: Vec::new(),
    };
    let completed =
        unsafe { EnumDisplayMonitors(0, std::ptr::null(), cb, (&mut scan as *mut Scan) as isize) };
    ensure!(
        before == physical_paths().ok(),
        "Active display paths changed during enumeration"
    );
    let complete = complete_displays(completed != 0, scan.displays)?;
    if let Ok(mut cached) = DISPLAY_SNAPSHOT.get_or_init(Default::default).write() {
        *cached = Some(std::sync::Arc::new(complete.clone()));
    }
    Ok(complete)
}
fn display_of_with(hwnd: Hwnd, paths: &PhysicalPaths) -> Option<Display> {
    if hwnd == 0 {
        return None;
    }
    monitor_info(unsafe { MonitorFromWindow(hwnd, 2) }, paths)
}
fn display_of(hwnd: Hwnd) -> Option<Display> {
    display_of_with(hwnd, &physical_paths().unwrap_or_default())
}
#[repr(C)]
#[derive(Default)]
struct WindowPlacement {
    length: u32,
    flags: u32,
    show: u32,
    min: Point,
    max: Point,
    normal: R,
}
#[repr(C)]
#[derive(Default)]
struct MinMaxInfo {
    reserved: Point,
    max_size: Point,
    max_position: Point,
    min_track: Point,
    max_track: Point,
}
#[link(name = "user32")]
extern "system" {
    fn GetWindowPlacement(hwnd: Hwnd, placement: *mut WindowPlacement) -> Bool;
    fn SendMessageTimeoutW(
        hwnd: Hwnd,
        msg: u32,
        wparam: usize,
        lparam: isize,
        flags: u32,
        timeout: u32,
        result: *mut usize,
    ) -> usize;
    fn GetSystemMetricsForDpi(index: i32, dpi: u32) -> i32;
}
fn placement_to_screen(mut rect: Rect, display: &Display, tool_window: bool) -> Option<Rect> {
    // WINDOWPLACEMENT uses workspace coordinates except for WS_EX_TOOLWINDOW.
    if !tool_window {
        rect.x = i32::try_from(
            i64::from(rect.x) + i64::from(display.work.x) - i64::from(display.area.x),
        )
        .ok()?;
        rect.y = i32::try_from(
            i64::from(rect.y) + i64::from(display.work.y) - i64::from(display.area.y),
        )
        .ok()?;
    }
    rect.valid().then_some(rect)
}

fn normal_bounds(hwnd: Hwnd, display: &Display) -> Option<Rect> {
    unsafe {
        if IsIconic(hwnd) == 0 && IsZoomed(hwnd) == 0 {
            return bounds(hwnd);
        }
        let mut p = WindowPlacement {
            length: std::mem::size_of::<WindowPlacement>() as u32,
            ..Default::default()
        };
        if GetWindowPlacement(hwnd, &mut p) == 0 {
            return None;
        }
        placement_to_screen(
            p.normal.into(),
            display,
            GetWindowLongPtrW(hwnd, -20) & 0x80 != 0,
        )
    }
}
fn bounds(hwnd: Hwnd) -> Option<Rect> {
    unsafe {
        let mut rect = R::default();
        if DwmGetWindowAttribute(
            hwnd,
            9,
            (&mut rect as *mut R).cast(),
            std::mem::size_of::<R>() as u32,
        ) < 0
            && GetWindowRect(hwnd, &mut rect) == 0
        {
            return None;
        }
        let r: Rect = rect.into();
        r.valid().then_some(r)
    }
}
type ProcessInfo = (u64, String, Option<bool>);
struct ScanCache {
    processes: HashMap<u32, Option<ProcessInfo>>,
    monitors: HashMap<Handle, Option<Display>>,
    paths: PhysicalPaths,
}
impl Default for ScanCache {
    fn default() -> Self {
        Self {
            processes: HashMap::new(),
            monitors: HashMap::new(),
            paths: physical_paths().unwrap_or_default(),
        }
    }
}
pub fn window(hwnd: Hwnd) -> Option<Window> {
    window_cached(hwnd, &mut ScanCache::default())
}
fn window_cached(hwnd: Hwnd, cache: &mut ScanCache) -> Option<Window> {
    if IDENTITY_LOST.load(Ordering::Acquire) {
        return None;
    }
    unsafe {
        if hwnd == 0 || hwnd == GetShellWindow() || IsWindowVisible(hwnd) == 0 {
            return None;
        }
        let mut pid = 0;
        if GetWindowThreadProcessId(hwnd, &mut pid) == 0 || pid == 0 {
            return None;
        }
        if pid == GetCurrentProcessId() {
            return None;
        }
        let ex = GetWindowLongPtrW(hwnd, -20) as u32;
        if ex & 0x80 != 0 && ex & 0x40000 == 0 {
            return None;
        }
        let mut cloaked = 0u32;
        let _ = DwmGetWindowAttribute(hwnd, 14, (&mut cloaked as *mut u32).cast(), 4);
        if cloaked != 0 {
            return None;
        }
        let len = GetWindowTextLengthW(hwnd).clamp(0, 8192);
        if len == 0 {
            return None;
        }
        let mut text = vec![0u16; (len + 1) as usize];
        GetWindowTextW(hwnd, text.as_mut_ptr(), len + 1);
        let title = string(&text);
        if title.is_empty() {
            return None;
        }
        let (started, executable, elevated) = cache
            .processes
            .entry(pid)
            .or_insert_with(|| process(pid))
            .as_ref()?
            .clone();
        let m = MonitorFromWindow(hwnd, 2);
        let paths = &cache.paths;
        let monitor = cache
            .monitors
            .entry(m)
            .or_insert_with(|| monitor_info(m, paths))
            .as_ref()?;
        let rect = normal_bounds(hwnd, monitor)?;
        let display = monitor.id.clone();
        let observed_generation = generation(hwnd);
        let mut current_pid = 0;
        if GetWindowThreadProcessId(hwnd, &mut current_pid) == 0 || current_pid != pid {
            return None;
        }
        if IDENTITY_LOST.load(Ordering::Acquire) {
            return None;
        }
        Some(Window {
            id: WindowId {
                handle: hwnd as u64,
                pid,
                started,
                generation: observed_generation,
            },
            title,
            executable,
            display,
            rect,
            elevated,
            minimized: IsIconic(hwnd) != 0,
            maximized: IsZoomed(hwnd) != 0,
            resizable: GetWindowLongPtrW(hwnd, -16) & 0x40000 != 0,
        })
    }
}
pub fn terminal_owner(console: Hwnd) -> Option<Hwnd> {
    // SAFETY: Win32 window handles are borrowed; the class buffer lives through the call.
    unsafe {
        if console == 0 || IsWindow(console) == 0 {
            return None;
        }
        let owner = GetAncestor(console, 3);
        if owner == 0 || owner == console || IsWindow(owner) == 0 {
            return None;
        }
        let mut name = [0u16; 128];
        let len = GetClassNameW(owner, name.as_mut_ptr(), name.len() as i32);
        (len > 0
            && String::from_utf16_lossy(&name[..len as usize])
                == crate::terminal_protocol::HOST_CLASS)
            .then_some(owner)
    }
}

pub fn all_window_handles() -> Result<Vec<u64>> {
    extern "system" fn cb(hwnd: Hwnd, data: isize) -> Bool {
        // SAFETY: EnumWindows synchronously borrows the unique live vector below.
        let handles = unsafe { &mut *(data as *mut Vec<u64>) };
        handles.push(hwnd as u64);
        1
    }
    let mut handles = Vec::<u64>::new();
    let completed = unsafe { EnumWindows(cb, (&mut handles as *mut Vec<u64>) as isize) };
    ensure!(completed != 0, "Window enumeration incomplete");
    Ok(handles)
}

fn complete_windows(completed: bool, windows: Vec<Window>) -> Result<Vec<Window>> {
    ensure!(completed, "Window enumeration incomplete");
    Ok(windows)
}
fn scan_windows(pid: Option<u32>) -> Result<Vec<Window>> {
    ensure!(
        !IDENTITY_LOST.load(Ordering::Acquire),
        "Window identity observer stopped; restart DeskImpulse"
    );
    struct Scan {
        pid: Option<u32>,
        windows: Vec<Window>,
        cache: ScanCache,
    }
    extern "system" fn cb(hwnd: Hwnd, data: isize) -> Bool {
        // SAFETY: EnumWindows calls synchronously with the unique live Scan pointer supplied below.
        let scan = unsafe { &mut *(data as *mut Scan) };
        if let Some(expected) = scan.pid {
            let mut pid = 0;
            if unsafe { GetWindowThreadProcessId(hwnd, &mut pid) } == 0 || pid != expected {
                return 1;
            }
        }
        if let Some(w) = window_cached(hwnd, &mut scan.cache) {
            scan.windows.push(w);
        }
        1
    }
    let mut scan = Scan {
        pid,
        windows: Vec::new(),
        cache: ScanCache::default(),
    };
    // SAFETY: scan outlives the synchronous enumeration; the callback does not retain its pointer.
    let completed = unsafe { EnumWindows(cb, (&mut scan as *mut Scan) as isize) };
    ensure!(
        !IDENTITY_LOST.load(Ordering::Acquire),
        "Window identity observer stopped during enumeration"
    );
    complete_windows(completed != 0, scan.windows)
}
pub fn windows() -> Result<Vec<Window>> {
    scan_windows(None)
}
static HISTORY: OnceLock<Mutex<Vec<WindowId>>> = OnceLock::new();
extern "system" fn foreground_event(_: Handle, _: u32, hwnd: Hwnd, _: i32, _: i32, _: u32, _: u32) {
    signal_for_window(hwnd);
    if hwnd == 0 || unsafe { IsWindowVisible(hwnd) == 0 || hwnd == GetShellWindow() } {
        return;
    }
    if let Some(id) = identity(hwnd).filter(|id| id.pid != unsafe { GetCurrentProcessId() }) {
        if let Ok(mut h) = HISTORY.get_or_init(Default::default).lock() {
            h.retain(|i| i != &id);
            h.insert(0, id);
            h.truncate(128);
        }
    }
}
pub struct Hook([Handle; 3]);
impl Hook {
    pub fn install() -> Result<Self> {
        let handles = unsafe {
            [
                SetWinEventHook(3, 3, 0, foreground_event, 0, 0, 2),
                SetWinEventHook(0x8000, 0x8002, 0, lifecycle_event, 0, 0, 2),
                SetWinEventHook(0x800c, 0x800c, 0, lifecycle_event, 0, 0, 2),
            ]
        };
        if handles.contains(&0) {
            for h in handles.into_iter().filter(|h| *h != 0) {
                unsafe {
                    UnhookWinEvent(h);
                }
            }
            bail!("Window event hooks unavailable")
        }
        Ok(Self(handles))
    }
}
fn invalidate_identity_observer(
    lost: &AtomicBool,
    generations: &Mutex<HashMap<Hwnd, u64>>,
    history: &Mutex<Vec<WindowId>>,
) {
    lost.store(true, Ordering::Release);
    if let Ok(mut generations) = generations.lock() {
        generations.clear();
    }
    if let Ok(mut history) = history.lock() {
        history.clear();
    }
}
impl Drop for Hook {
    fn drop(&mut self) {
        invalidate_identity_observer(
            &IDENTITY_LOST,
            GENERATIONS.get_or_init(Default::default),
            HISTORY.get_or_init(Default::default),
        );
        for h in self.0 {
            unsafe {
                UnhookWinEvent(h);
            }
        }
    }
}
pub fn recent() -> Result<Vec<Window>> {
    Ok(recent_from(&windows()?))
}
pub fn recent_from(windows: &[Window]) -> Vec<Window> {
    let history = HISTORY
        .get_or_init(Default::default)
        .lock()
        .map(|x| x.clone())
        .unwrap_or_default();
    history
        .iter()
        .filter_map(|id| windows.iter().find(|w| &w.id == id).cloned())
        .collect()
}
fn cursor_monitor_with(
    point: Point,
    available: bool,
    lookup: impl FnOnce(Point) -> Handle,
) -> Handle {
    if available {
        lookup(point)
    } else {
        0
    }
}
pub fn snapshot(source: &str) -> InvocationContext {
    unsafe {
        let mut p = Point::default();
        let available = GetCursorPos(&mut p) != 0;
        let monitor = cursor_monitor_with(p, available, |point| MonitorFromPoint(point, 2));
        let fg = GetForegroundWindow();
        let paths = physical_paths().unwrap_or_default();
        InvocationContext {
            timestamp_ms: SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_millis() as u64,
            cursor: [p.x, p.y],
            foreground: identity(fg),
            cursor_display: if monitor != 0 {
                monitor_info(monitor, &paths)
            } else {
                None
            },
            foreground_display: display_of_with(fg, &paths),
            source: source.into(),
        }
    }
}
fn native_check(c: &desk_impulse_core::engine::Control<'_>) -> Result<()> {
    c.check().map_err(|status| anyhow!("{status:?}"))
}
fn check_live(id: &WindowId, c: &desk_impulse_core::engine::Control<'_>) -> Result<()> {
    native_check(c)?;
    ensure!(valid(id), "Window is missing or changed");
    Ok(())
}
fn show_checked(
    id: &WindowId,
    command: i32,
    c: &desk_impulse_core::engine::Control<'_>,
) -> Result<()> {
    check_live(id, c)?;
    ensure!(
        unsafe { ShowWindowAsync(id.handle as Hwnd, command) } != 0,
        "Windows rejected state change"
    );
    Ok(())
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FocusEffect {
    Activated,
    Minimized,
    RestoredWithoutActivation,
}

fn focus_denied_effect(
    restored: bool,
    still_live: bool,
    still_restored: bool,
) -> Result<FocusEffect> {
    if restored && still_live && still_restored {
        Ok(FocusEffect::RestoredWithoutActivation)
    } else {
        bail!("Windows refused foreground activation")
    }
}
pub fn focus(
    id: &WindowId,
    toggle: bool,
    c: &desk_impulse_core::engine::Control<'_>,
) -> Result<FocusEffect> {
    native_check(c)?;
    ensure!(valid(id), "Window is missing or changed");
    let h = id.handle as Hwnd;
    unsafe {
        if toggle && GetForegroundWindow() == h {
            show_checked(id, 6, c)?;
            for _ in 0..15 {
                native_check(c)?;
                if IsIconic(h) != 0 {
                    check_live(id, c)?;
                    return Ok(FocusEffect::Minimized);
                }
                std::thread::sleep(Duration::from_millis(15));
            }
            bail!("Window did not minimize")
        }
        let was_iconic = IsIconic(h) != 0;
        if was_iconic {
            show_checked(id, 9, c)?;
            for _ in 0..15 {
                native_check(c)?;
                if IsIconic(h) == 0 {
                    break;
                }
                std::thread::sleep(Duration::from_millis(15));
            }
            ensure!(IsIconic(h) == 0, "Window did not restore");
        }
        native_check(c)?;
        ensure!(valid(id), "Window changed during focus");
        if GetForegroundWindow() == h {
            return Ok(FocusEffect::Activated);
        }
        if SetForegroundWindow(h) == 0 {
            native_check(c)?;
            return focus_denied_effect(was_iconic, valid(id), IsIconic(h) == 0);
        }
        for _ in 0..15 {
            native_check(c)?;
            if GetForegroundWindow() == h && valid(id) {
                return Ok(FocusEffect::Activated);
            }
            std::thread::sleep(Duration::from_millis(15));
        }
        native_check(c)?;
        focus_denied_effect(was_iconic, valid(id), IsIconic(h) == 0)
    }
}
pub fn placement_matches(actual: Rect, expected: Rect, resize: bool) -> bool {
    actual.valid()
        && expected.valid()
        && actual.x.abs_diff(expected.x) <= 4
        && actual.y.abs_diff(expected.y) <= 4
        && (!resize || (actual.w.abs_diff(expected.w) <= 4 && actual.h.abs_diff(expected.h) <= 4))
        && actual.w <= expected.w.saturating_add(4)
        && actual.h <= expected.h.saturating_add(4)
}
pub fn place(id: &WindowId, r: Rect, c: &desk_impulse_core::engine::Control<'_>) -> Result<()> {
    place_tracked(id, r, false, c).0
}
pub fn place_tracked(
    id: &WindowId,
    r: Rect,
    outer_geometry: bool,
    c: &desk_impulse_core::engine::Control<'_>,
) -> (Result<()>, bool) {
    let mut issued = false;
    let result = place_inner(id, r, outer_geometry, c, &mut issued);
    (result, issued)
}
fn place_inner(
    id: &WindowId,
    r: Rect,
    outer_geometry: bool,
    c: &desk_impulse_core::engine::Control<'_>,
    issued: &mut bool,
) -> Result<()> {
    native_check(c)?;
    ensure!(
        valid(id) && r.valid(),
        "Window is missing or invalid geometry"
    );
    let h = id.handle as Hwnd;
    let monitor = unsafe {
        MonitorFromPoint(
            Point {
                x: r.x + r.w / 2,
                y: r.y + r.h / 2,
            },
            2,
        )
    };
    let (mut x, mut y) = (0, 0);
    let status = unsafe { GetDpiForMonitor(monitor, 0, &mut x, &mut y) };
    let dpi = checked_monitor_dpi(status, x, y)
        .ok_or_else(|| anyhow!("Target display DPI unavailable"))?;
    unsafe {
        if IsIconic(h) != 0 || IsZoomed(h) != 0 {
            show_checked(id, 9, c)?;
            *issued = true;
            for _ in 0..15 {
                native_check(c)?;
                if IsIconic(h) == 0 && IsZoomed(h) == 0 {
                    break;
                }
                std::thread::sleep(Duration::from_millis(15));
            }
            ensure!(
                IsIconic(h) == 0 && IsZoomed(h) == 0,
                "Window did not restore"
            );
        }
        check_live(id, c)?;
        let mut outer = R::default();
        if GetWindowRect(h, &mut outer) == 0 {
            return Err(last());
        }
        let visible = if outer_geometry {
            outer.into()
        } else {
            bounds(h).ok_or_else(|| anyhow!("Window bounds unavailable"))?
        };
        let left = i64::from(visible.x) - i64::from(outer.left);
        let top = i64::from(visible.y) - i64::from(outer.top);
        let right = i64::from(outer.right) - i64::from(visible.x) - i64::from(visible.w);
        let bottom = i64::from(outer.bottom) - i64::from(visible.y) - i64::from(visible.h);
        let x = i32::try_from(i64::from(r.x) - left)?;
        let y = i32::try_from(i64::from(r.y) - top)?;
        let width = i32::try_from(i64::from(r.w) + left + right)?;
        let height = i32::try_from(i64::from(r.h) + top + bottom)?;
        ensure!(width > 0 && height > 0, "Invalid outer window geometry");
        let resize = GetWindowLongPtrW(h, -16) & 0x40000 != 0;
        if !resize && (visible.w > r.w || visible.h > r.h) {
            bail!("Non-resizable window cannot fit target")
        }
        if resize {
            let mut m = MinMaxInfo::default();
            m.min_track.x = GetSystemMetricsForDpi(34, dpi);
            m.min_track.y = GetSystemMetricsForDpi(35, dpi);
            let mut result = 0usize;
            check_live(id, c)?;
            // SAFETY: WM_GETMINMAXINFO is a system-marshalled synchronous message; m and result remain live until the call returns.
            let queried = SendMessageTimeoutW(
                h,
                0x24,
                0,
                (&mut m as *mut MinMaxInfo) as isize,
                0x23,
                100,
                &mut result,
            );
            ensure!(queried != 0, "Window did not respond to size query");
            ensure!(
                width >= m.min_track.x && height >= m.min_track.y,
                "Window minimum size exceeds target"
            );
        }
        native_check(c)?;
        ensure!(valid(id), "Window changed during placement");
        let flags = 0x4 | 0x10 | 0x200 | 0x4000 | if resize { 0 } else { 1 };
        if SetWindowPos(h, 0, x, y, width, height, flags) == 0 {
            return Err(last());
        }
        *issued = true;
        for _ in 0..30 {
            native_check(c)?;
            ensure!(valid(id), "Window changed during placement");
            let actual = if outer_geometry {
                let mut rect = R::default();
                (GetWindowRect(h, &mut rect) != 0).then(|| Rect::from(rect))
            } else {
                bounds(h)
            };
            if let Some(actual) = actual {
                if placement_matches(actual, r, resize) {
                    return Ok(());
                }
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        bail!("Window rejected requested bounds or did not respond")
    }
}
pub fn restore_state(w: &Window, c: &desk_impulse_core::engine::Control<'_>) -> Result<()> {
    check_live(&w.id, c)?;
    let h = w.id.handle as Hwnd;
    let matches = || unsafe {
        if w.minimized {
            IsIconic(h) != 0
        } else if w.maximized {
            IsIconic(h) == 0 && IsZoomed(h) != 0
        } else {
            IsIconic(h) == 0 && IsZoomed(h) == 0
        }
    };
    if matches() {
        return Ok(());
    }
    show_checked(
        &w.id,
        if w.minimized {
            7
        } else if w.maximized {
            3
        } else {
            9
        },
        c,
    )?;
    for _ in 0..15 {
        native_check(c)?;
        if matches() {
            check_live(&w.id, c)?;
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(15));
    }
    bail!("Window state was not restored")
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClipboardEffect {
    Copied,
    ClearedButCopyFailed,
    CopiedButCloseFailed,
    ClearedButCloseFailed,
}
fn clipboard_result(cleared: bool, copied: bool, closed: bool) -> Result<ClipboardEffect> {
    ensure!(cleared, "Windows refused to clear clipboard");
    Ok(match (copied, closed) {
        (true, true) => ClipboardEffect::Copied,
        (false, true) => ClipboardEffect::ClearedButCopyFailed,
        (true, false) => ClipboardEffect::CopiedButCloseFailed,
        (false, false) => ClipboardEffect::ClearedButCloseFailed,
    })
}
pub fn clipboard(
    text: &str,
    control: &desk_impulse_core::engine::Control<'_>,
) -> Result<ClipboardEffect> {
    ensure!(!text.contains('\0'), "Clipboard text contains NUL");
    let utf: Vec<u16> = text.encode_utf16().chain(Some(0)).collect();
    unsafe {
        let mem = GlobalAlloc(2, utf.len() * 2);
        if mem == 0 {
            return Err(last());
        }
        let ptr = GlobalLock(mem);
        if ptr.is_null() {
            GlobalFree(mem);
            return Err(last());
        }
        // SAFETY: GlobalLock returned writable storage allocated for exactly utf.len() UTF-16 units; the buffers do not overlap.
        std::ptr::copy_nonoverlapping(utf.as_ptr(), ptr.cast::<u16>(), utf.len());
        GlobalUnlock(mem);
        // The existing Win32 message loop owns a non-visible message-only HWND.
        let owner = clipboard_owner();
        if owner == 0 {
            GlobalFree(mem);
            bail!("Clipboard owner unavailable")
        }
        let mut opened = false;
        for _ in 0..20 {
            if control.check().is_err() {
                break;
            }
            if OpenClipboard(owner) != 0 {
                opened = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        if !opened {
            GlobalFree(mem);
            bail!("Clipboard is busy or action cancelled")
        }
        if control.check().is_err() {
            let closed = CloseClipboard() != 0;
            GlobalFree(mem);
            ensure!(
                closed,
                "Clipboard operation interrupted; clipboard close failed"
            );
            bail!("Clipboard operation interrupted");
        }
        let cleared = EmptyClipboard() != 0;
        let copied = cleared && SetClipboardData(13, mem) != 0;
        let closed = CloseClipboard() != 0;
        if !copied {
            GlobalFree(mem);
        }
        clipboard_result(cleared, copied, closed)
    }
}
#[link(name = "user32")]
extern "system" {
    fn CreateWindowExW(
        ex: u32,
        class: *const u16,
        name: *const u16,
        style: u32,
        x: i32,
        y: i32,
        w: i32,
        h: i32,
        parent: Hwnd,
        menu: Handle,
        instance: Handle,
        param: *const c_void,
    ) -> Hwnd;
}
static CLIP_OWNER: std::sync::atomic::AtomicIsize = std::sync::atomic::AtomicIsize::new(0);
// Must be constructed and destroyed on the existing Win32 message-loop thread.
pub struct ClipboardOwner {
    hwnd: Hwnd,
    _thread: std::marker::PhantomData<std::rc::Rc<()>>,
}
impl ClipboardOwner {
    pub fn create() -> Result<Self> {
        let hwnd = unsafe {
            CreateWindowExW(
                0,
                wide("STATIC").as_ptr(),
                wide("DeskImpulse Clipboard").as_ptr(),
                0,
                0,
                0,
                0,
                0,
                -3,
                0,
                0,
                std::ptr::null(),
            )
        };
        ensure!(hwnd != 0, "Clipboard owner window creation failed");
        if CLIP_OWNER
            .compare_exchange(
                0,
                hwnd,
                std::sync::atomic::Ordering::AcqRel,
                std::sync::atomic::Ordering::Acquire,
            )
            .is_err()
        {
            unsafe {
                DestroyWindow(hwnd);
            }
            bail!("Clipboard owner already exists");
        }
        Ok(Self {
            hwnd,
            _thread: std::marker::PhantomData,
        })
    }
}
impl Drop for ClipboardOwner {
    fn drop(&mut self) {
        CLIP_OWNER.store(0, std::sync::atomic::Ordering::Release);
        unsafe {
            DestroyWindow(self.hwnd);
        }
    }
}
fn clipboard_owner() -> Hwnd {
    CLIP_OWNER.load(std::sync::atomic::Ordering::Acquire)
}
pub fn atomic_replace(from: &Path, to: &Path) -> Result<()> {
    atomic_move(from, to, 1 | 8)
}
pub fn atomic_publish_new(from: &Path, to: &Path) -> Result<()> {
    atomic_move(from, to, 8)
}
fn atomic_move(from: &Path, to: &Path, flags: u32) -> Result<()> {
    unsafe {
        if MoveFileExW(
            wide(from.as_os_str()).as_ptr(),
            wide(to.as_os_str()).as_ptr(),
            flags,
        ) == 0
        {
            return Err(last());
        }
    }
    Ok(())
}
pub fn quote_arg(s: &str) -> String {
    if !s.is_empty() && !s.contains([' ', '\t', '"']) {
        return s.into();
    }
    let mut out = String::from("\"");
    let mut slashes = 0;
    for c in s.chars() {
        if c == '\\' {
            slashes += 1;
            continue;
        }
        if c == '"' {
            out.push_str(&"\\".repeat(slashes * 2 + 1));
        } else {
            out.push_str(&"\\".repeat(slashes));
        }
        slashes = 0;
        out.push(c);
    }
    out.push_str(&"\\".repeat(slashes * 2));
    out.push('"');
    out
}
pub fn validate_command_line(file: &str, args: &[String]) -> Result<()> {
    const MAX: usize = 32767;
    ensure!(
        file.encode_utf16().count() < MAX,
        "Executable path exceeds command-line limit"
    );
    let mut length = quote_arg(file).encode_utf16().count() + 1;
    for arg in args {
        ensure!(
            arg.encode_utf16().count() < MAX,
            "Argument exceeds command-line limit"
        );
        length = length.saturating_add(1 + quote_arg(arg).encode_utf16().count());
        ensure!(length <= MAX, "Windows command-line length exceeded");
    }
    ensure!(length <= MAX, "Windows command-line length exceeded");
    Ok(())
}

pub fn shell(file: &str, args: &[String], cwd: &str, elevated: bool) -> Result<Option<Owned>> {
    validate_command_line(file, args)?;
    let (f, p, d, v) = (
        wide(file),
        wide(
            args.iter()
                .map(|s| quote_arg(s))
                .collect::<Vec<_>>()
                .join(" "),
        ),
        wide(cwd),
        wide(if elevated { "runas" } else { "open" }),
    );
    unsafe {
        let mut s: ShellInfo = std::mem::zeroed();
        s.size = std::mem::size_of::<ShellInfo>() as u32;
        s.mask = 0x40 | 0x100 | 0x400;
        s.verb = v.as_ptr();
        s.file = f.as_ptr();
        s.parameters = if args.is_empty() {
            std::ptr::null()
        } else {
            p.as_ptr()
        };
        s.directory = if cwd.is_empty() {
            std::ptr::null()
        } else {
            d.as_ptr()
        };
        s.show = 1;
        if ShellExecuteExW(&mut s) == 0 {
            return Err(last());
        }
        Ok((s.process != 0).then(|| Owned(s.process)))
    }
}
pub fn pid(p: &Owned) -> u32 {
    unsafe { GetProcessId(p.0) }
}
pub fn exit_code(p: &Owned) -> Result<Option<i32>> {
    unsafe {
        match WaitForSingleObject(p.0, 0) {
            0 => {
                let mut n = 0;
                if GetExitCodeProcess(p.0, &mut n) == 0 {
                    return Err(last());
                }
                Ok(Some(n as i32))
            }
            258 => Ok(None),
            _ => Err(last()),
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn quoting() {
        assert_eq!(quote_arg("abc"), "abc");
        assert_eq!(quote_arg(""), "\"\"");
        assert_eq!(quote_arg("a b"), "\"a b\"");
        assert_eq!(quote_arg("a b\\"), "\"a b\\\\\"");
    }
}

#[link(name = "user32")]
extern "system" {
    fn GetAsyncKeyState(key: i32) -> i16;
    fn DestroyWindow(hwnd: Hwnd) -> Bool;
    fn SendMessageW(hwnd: Hwnd, message: u32, wparam: usize, lparam: isize) -> isize;
}
#[link(name = "gdi32")]
extern "system" {
    fn CreateFontW(
        height: i32,
        width: i32,
        escapement: i32,
        orientation: i32,
        weight: i32,
        italic: u32,
        underline: u32,
        strike: u32,
        charset: u32,
        out: u32,
        clip: u32,
        quality: u32,
        pitch: u32,
        face: *const u16,
    ) -> Handle;
    fn DeleteObject(object: Handle) -> Bool;
}
#[link(name = "advapi32")]
extern "system" {
    fn RegGetValueW(
        key: Handle,
        sub: *const u16,
        value: *const u16,
        flags: u32,
        kind: *mut u32,
        data: *mut c_void,
        size: *mut u32,
    ) -> i32;
}
pub static RECORDING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
fn held(key: u32) -> bool {
    unsafe { GetAsyncKeyState(key as i32) < 0 }
}
fn record_keys() -> impl Iterator<Item = u32> {
    (0x30..=0x39)
        .chain(0x41..=0x5a)
        .chain(0x70..=0x87)
        .chain(0x21..=0x28)
        .chain([0x20, 0x2d, 0x2e])
}
fn modifiers() -> u32 {
    u32::from(held(0x12))
        | (u32::from(held(0x11)) * 2)
        | (u32::from(held(0x10)) * 4)
        | (u32::from(held(0x5b) || held(0x5c)) * 8)
}
pub fn any_record_key() -> bool {
    modifiers() != 0 || record_keys().any(held) || escape_pressed()
}
pub fn escape_pressed() -> bool {
    held(0x1b)
}
pub fn record_key() -> Option<Hotkey> {
    let mods = modifiers();
    if mods == 0 {
        return None;
    }
    let key = record_keys().find(|&k| held(k))?;
    Some(Hotkey {
        modifiers: mods,
        key,
    })
}
pub fn system_dark() -> bool {
    let mut value = 1u32;
    let mut size = 4u32;
    let rc = unsafe {
        RegGetValueW(
            0x80000001u32 as i32 as isize,
            wide(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize").as_ptr(),
            wide("AppsUseLightTheme").as_ptr(),
            0x10,
            std::ptr::null_mut(),
            (&mut value as *mut u32).cast(),
            &mut size,
        )
    };
    rc == 0 && value == 0
}
fn identify_plan<'a>(expected: &'a [Display], current: &[Display]) -> Result<&'a [Display]> {
    ensure!(
        crate::backend::same_display_topology(expected, current),
        "Display topology changed before identification"
    );
    Ok(expected)
}
fn retain_positioned_overlay(
    handle: Hwnd,
    position: impl FnOnce(Hwnd) -> bool,
    destroy: impl FnOnce(Hwnd),
) -> Option<Hwnd> {
    if handle == 0 {
        return None;
    }
    if position(handle) {
        Some(handle)
    } else {
        destroy(handle);
        None
    }
}
pub fn identify_displays(expected: &[Display]) -> Result<()> {
    let displays = identify_plan(expected, &displays()?)?;
    let mut overlays = Vec::new();
    let font = unsafe {
        CreateFontW(
            -64,
            0,
            0,
            0,
            700,
            0,
            0,
            0,
            1,
            0,
            0,
            5,
            0,
            wide("Segoe UI").as_ptr(),
        )
    };
    for (i, d) in displays.iter().enumerate() {
        let text = wide(format!("{}", i + 1));
        let x = d.work.x + (d.work.w - 180) / 2;
        let y = d.work.y + (d.work.h - 110) / 2;
        let h = unsafe {
            CreateWindowExW(
                0x08000000 | 0x8 | 0x80,
                wide("STATIC").as_ptr(),
                text.as_ptr(),
                0x80000000 | 0x10000000 | 1 | 0x200,
                x,
                y,
                180,
                110,
                0,
                0,
                0,
                std::ptr::null(),
            )
        };
        let positioned = retain_positioned_overlay(
            h,
            |h| unsafe {
                SendMessageW(h, 0x30, font as usize, 1);
                let mut actual = R::default();
                SetWindowPos(h, -1, x, y, 180, 110, 0x10 | 0x40) != 0
                    && IsWindowVisible(h) != 0
                    && GetWindowRect(h, &mut actual) != 0
                    && Rect::from(actual)
                        == (Rect {
                            x,
                            y,
                            w: 180,
                            h: 110,
                        })
            },
            |h| unsafe {
                DestroyWindow(h);
            },
        );
        if let Some(h) = positioned {
            overlays.push(h);
        }
    }
    let end = std::time::Instant::now() + Duration::from_secs(2);
    let mut topology_valid = true;
    let mut next_check = std::time::Instant::now();
    while std::time::Instant::now() < end {
        if std::time::Instant::now() >= next_check {
            if !self::displays()
                .is_ok_and(|current| crate::backend::same_display_topology(displays, &current))
            {
                topology_valid = false;
                break;
            }
            next_check = std::time::Instant::now() + Duration::from_millis(150);
        }
        let mut msg = Msg::default();
        unsafe {
            while PeekMessageW(&mut msg, 0, 0, 0, 1) != 0 {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
        std::thread::sleep(Duration::from_millis(15));
    }
    let count = overlays.len();
    for h in overlays {
        unsafe {
            DestroyWindow(h);
        }
    }
    if font != 0 {
        unsafe {
            DeleteObject(font);
        }
    }
    ensure!(
        topology_valid && crate::backend::same_display_topology(displays, &self::displays()?),
        "Display topology changed during identification"
    );
    ensure!(count == displays.len(), "Some display overlays failed");
    Ok(())
}

#[link(name = "kernel32")]
extern "system" {
    fn AttachConsole(process: u32) -> Bool;
}
pub fn attach_console() {
    unsafe {
        AttachConsole(u32::MAX);
    }
}

#[repr(C)]
struct BitmapInfoHeader {
    size: u32,
    width: i32,
    height: i32,
    planes: u16,
    bit_count: u16,
    compression: u32,
    size_image: u32,
    x_pels: i32,
    y_pels: i32,
    clr_used: u32,
    clr_important: u32,
}
#[repr(C)]
struct BitmapInfo {
    header: BitmapInfoHeader,
    color: u32,
}
#[link(name = "shell32")]
extern "system" {
    fn ExtractIconExW(
        path: *const u16,
        index: i32,
        large: *mut Handle,
        small: *mut Handle,
        count: u32,
    ) -> u32;
}
#[link(name = "gdi32")]
extern "system" {
    fn CreateCompatibleDC(dc: Handle) -> Handle;
    fn DeleteDC(dc: Handle) -> Bool;
    fn CreateDIBSection(
        dc: Handle,
        info: *const BitmapInfo,
        usage: u32,
        bits: *mut *mut c_void,
        section: Handle,
        offset: u32,
    ) -> Handle;
    fn SelectObject(dc: Handle, object: Handle) -> Handle;
    fn GdiFlush() -> Bool;
}
#[link(name = "user32")]
extern "system" {
    fn DrawIconEx(
        dc: Handle,
        x: i32,
        y: i32,
        icon: Handle,
        w: i32,
        h: i32,
        step: u32,
        brush: Handle,
        flags: u32,
    ) -> Bool;
    fn DestroyIcon(icon: Handle) -> Bool;
}
fn rgba_from_icon_backgrounds(black: &[u8], white: &[u8]) -> Vec<u8> {
    let mut rgba = Vec::with_capacity(black.len());
    for (b, w) in black
        .as_chunks::<4>()
        .0
        .iter()
        .zip(white.as_chunks::<4>().0)
    {
        // For ordinary alpha and AND masks, white-minus-black is the
        // transmitted background intensity. Inverting XOR icons are not
        // representable as static alpha; retain their black-background color.
        let alpha = if (0..3).any(|i| w[i] < b[i]) {
            255
        } else {
            255 - (0..3).map(|i| u32::from(w[i] - b[i])).sum::<u32>() / 3
        };
        for channel in [2, 1, 0] {
            let value = (u32::from(b[channel]) * 255 + alpha / 2)
                .checked_div(alpha)
                .unwrap_or(0);
            rgba.push(value.min(255) as u8);
        }
        rgba.push(alpha as u8);
    }
    rgba
}

pub fn window_icon(executable: &str) -> Option<Vec<u8>> {
    if executable.is_empty() {
        return None;
    }
    unsafe {
        let mut icon = 0;
        ExtractIconExW(
            wide(executable).as_ptr(),
            0,
            std::ptr::null_mut(),
            &mut icon,
            1,
        );
        if icon == 0 {
            return None;
        }
        let dc = CreateCompatibleDC(0);
        if dc == 0 {
            DestroyIcon(icon);
            return None;
        }
        let info = BitmapInfo {
            header: BitmapInfoHeader {
                size: 40,
                width: 24,
                height: -24,
                planes: 1,
                bit_count: 32,
                compression: 0,
                size_image: 0,
                x_pels: 0,
                y_pels: 0,
                clr_used: 0,
                clr_important: 0,
            },
            color: 0,
        };
        let mut bits = std::ptr::null_mut();
        let bitmap = CreateDIBSection(dc, &info, 0, &mut bits, 0, 0);
        let result = if bitmap != 0 && !bits.is_null() {
            let old = SelectObject(dc, bitmap);
            if old == 0 || old == -1 {
                DeleteObject(bitmap);
                DeleteDC(dc);
                DestroyIcon(icon);
                return None;
            }
            std::ptr::write_bytes(bits.cast::<u8>(), 0, 24 * 24 * 4);
            let result = if DrawIconEx(dc, 0, 0, icon, 24, 24, 0, 0, 3) != 0 && GdiFlush() != 0 {
                // SAFETY: GdiFlush completed drawing; the live 24x24 32-bit DIB owns the pixel buffer until deletion.
                let black = std::slice::from_raw_parts(bits.cast::<u8>(), 24 * 24 * 4).to_vec();
                std::ptr::write_bytes(bits.cast::<u8>(), 255, 24 * 24 * 4);
                if DrawIconEx(dc, 0, 0, icon, 24, 24, 0, 0, 3) != 0 && GdiFlush() != 0 {
                    let white = std::slice::from_raw_parts(bits.cast::<u8>(), 24 * 24 * 4);
                    Some(rgba_from_icon_backgrounds(&black, white))
                } else {
                    None
                }
            } else {
                None
            };
            SelectObject(dc, old);
            DeleteObject(bitmap);
            result
        } else {
            if bitmap != 0 {
                DeleteObject(bitmap);
            }
            None
        };
        DeleteDC(dc);
        DestroyIcon(icon);
        result
    }
}

#[repr(C)]
#[derive(Default, PartialEq, Eq)]
struct FileIdentityInfo {
    volume: u64,
    identifier: [u8; 16],
}
#[link(name = "kernel32")]
extern "system" {
    fn GetFileInformationByHandleEx(file: Handle, class: i32, info: *mut c_void, size: u32)
        -> Bool;
}
fn file_identity(path: &Path) -> Option<FileIdentityInfo> {
    use std::os::windows::{fs::OpenOptionsExt, io::AsRawHandle};
    const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000;
    const FILE_ID_INFO_CLASS: i32 = 18;
    let file = std::fs::OpenOptions::new()
        .access_mode(0)
        .share_mode(7)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS)
        .open(path)
        .ok()?;
    let mut info = FileIdentityInfo::default();
    // SAFETY: the live file handle and writable FILE_ID_INFO buffer remain
    // valid for the synchronous query; backup semantics also permits directory handles.
    let ok = unsafe {
        GetFileInformationByHandleEx(
            file.as_raw_handle() as Handle,
            FILE_ID_INFO_CLASS,
            (&mut info as *mut FileIdentityInfo).cast(),
            std::mem::size_of::<FileIdentityInfo>() as u32,
        )
    };
    (ok != 0 && info.identifier != [0; 16]).then_some(info)
}
fn same_file_path_with(
    a: &Path,
    b: &Path,
    identify: impl Fn(&Path) -> Option<FileIdentityInfo>,
) -> bool {
    if !a.is_absolute() || !b.is_absolute() || a.to_str().is_none() || b.to_str().is_none() {
        return false;
    }
    if a.as_os_str() == b.as_os_str() {
        return true;
    }
    match (identify(a), identify(b)) {
        (Some(a), Some(b)) => a == b,
        _ => false,
    }
}

pub fn same_file_path(a: &Path, b: &Path) -> bool {
    same_file_path_with(a, b, file_identity)
}

pub fn resolve_executable(exe: &str) -> Result<std::path::PathBuf> {
    let path = std::path::PathBuf::from(exe);
    if path.components().count() > 1 || path.is_absolute() {
        return Ok(path);
    }
    let name = if exe.to_lowercase().ends_with(".exe") {
        exe.to_owned()
    } else {
        format!("{exe}.exe")
    };
    // App Paths provides registered executable locations independently of the current directory and PATH.
    let key = wide(format!(
        r"Software\Microsoft\Windows\CurrentVersion\App Paths\{name}"
    ));
    for hive in [0x80000001u32, 0x80000002u32] {
        let mut size = 0u32;
        let h = hive as i32 as isize;
        if unsafe {
            RegGetValueW(
                h,
                key.as_ptr(),
                std::ptr::null(),
                2 | 4,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                &mut size,
            )
        } == 0
            && size > 2
            && size <= 65536
        {
            let mut value = vec![0u16; size.div_ceil(2) as usize];
            if unsafe {
                RegGetValueW(
                    h,
                    key.as_ptr(),
                    std::ptr::null(),
                    2 | 4,
                    std::ptr::null_mut(),
                    value.as_mut_ptr().cast(),
                    &mut size,
                )
            } == 0
            {
                let v = std::path::PathBuf::from(string(&value));
                if v.is_file() {
                    return Ok(v);
                }
            }
        }
    }
    Ok(path)
}
#[link(name = "kernel32")]
extern "system" {
    fn SearchPathW(
        path: *const u16,
        file: *const u16,
        extension: *const u16,
        capacity: u32,
        buffer: *mut u16,
        file_part: *mut *mut u16,
    ) -> u32;
}
pub fn resolve_application_image(exe: &str) -> Result<Option<std::path::PathBuf>> {
    let path = resolve_executable(exe)?;
    if path.is_absolute() || path.components().count() > 1 {
        let path = std::path::absolute(path)?;
        return Ok(path.is_file().then_some(path));
    }
    let file = wide(path.as_os_str());
    let extension = wide(".exe");
    let mut buffer = vec![0u16; 32768];
    let len = unsafe {
        SearchPathW(
            std::ptr::null(),
            file.as_ptr(),
            extension.as_ptr(),
            buffer.len() as u32,
            buffer.as_mut_ptr(),
            std::ptr::null_mut(),
        )
    } as usize;
    if len == 0 || len >= buffer.len() {
        return Ok(None);
    }
    let resolved = std::path::PathBuf::from(std::ffi::OsString::from_wide(&buffer[..len]));
    Ok((resolved.is_absolute() && resolved.is_file()).then_some(resolved))
}
pub fn snapshot_external(source: &str) -> InvocationContext {
    let mut ctx = snapshot(source);
    if ctx
        .foreground
        .as_ref()
        .is_some_and(|id| id.pid == unsafe { GetCurrentProcessId() })
    {
        let id = HISTORY
            .get_or_init(Default::default)
            .lock()
            .ok()
            .and_then(|h| h.first().cloned());
        if let Some(id) = id.filter(valid) {
            ctx.foreground_display = display_of(id.handle as Hwnd);
            ctx.foreground = Some(id);
        } else {
            ctx.foreground = None;
            ctx.foreground_display = None;
        }
    }
    ctx
}

#[cfg(test)]
mod native_regressions {
    use super::*;
    #[test]
    fn actual_hotkey_conflict_and_release() {
        let mut msg = Msg::default();
        unsafe {
            PeekMessageW(&mut msg, 0, 0, 0, 0);
        }
        let mut registered = None;
        for key in 0x7c..=0x87 {
            if unsafe { RegisterHotKey(0, 0x4141, 2 | 4 | 0x4000, key) } != 0 {
                registered = Some(key);
                break;
            }
        }
        let key = registered.expect("No available test hotkey in hosted session");
        let duplicate = unsafe { RegisterHotKey(0, 0x4142, 2 | 4 | 0x4000, key) };
        if duplicate != 0 {
            unsafe {
                UnregisterHotKey(0, 0x4142);
            }
        }
        assert_eq!(unsafe { UnregisterHotKey(0, 0x4141) }, 1);
        assert_eq!(duplicate, 0, "Windows allowed duplicate global combination");
        assert_ne!(unsafe { RegisterHotKey(0, 0x4142, 2 | 4 | 0x4000, key) }, 0);
        assert_ne!(unsafe { UnregisterHotKey(0, 0x4142) }, 0);
    }
    #[test]
    fn actual_window_identity_rejects_destroyed_handle() {
        unsafe {
            let hwnd = CreateWindowExW(
                0,
                wide("STATIC").as_ptr(),
                wide("DeskImpulse QA").as_ptr(),
                0,
                0,
                0,
                200,
                100,
                0,
                0,
                0,
                std::ptr::null(),
            );
            assert_ne!(hwnd, 0);
            let id = identity(hwnd).expect("Real Win32 window identity");
            assert!(valid(&id));
            let mut wrong = id.clone();
            wrong.started = wrong.started.wrapping_add(1);
            assert!(!valid(&wrong));
            assert_ne!(DestroyWindow(hwnd), 0);
            assert!(!valid(&id));
        }
    }
}

pub fn seed_foreground() {
    foreground_event(0, 3, unsafe { GetForegroundWindow() }, 0, 0, 0, 0);
}

fn captured_display(monitor: Handle, topology: &[Display]) -> Option<Display> {
    if monitor == 0 {
        return None;
    }
    let mut info: MonitorInfo = unsafe { std::mem::zeroed() };
    info.size = std::mem::size_of::<MonitorInfo>() as u32;
    if unsafe { GetMonitorInfoW(monitor, &mut info) } == 0 {
        return None;
    }
    let label = string(&info.device);
    let mut matched = topology.iter().filter(|d| {
        d.label == label
            && d.area == Rect::from(info.monitor)
            && d.work == Rect::from(info.work)
            && d.primary == (info.flags & 1 != 0)
            && !d.id.starts_with("session:")
    });
    let chosen = matched.next()?;
    matched.next().is_none().then(|| chosen.clone())
}
fn confirmed_capture(
    captured: Option<Display>,
    topology: Option<&[Display]>,
    current: &[Display],
) -> Option<Display> {
    let captured = captured?;
    let topology = topology?;
    (crate::backend::same_display_topology(topology, current)
        && current.iter().filter(|d| *d == &captured).count() == 1)
        .then_some(captured)
}
pub struct UiInvocation {
    cursor: [i32; 2],
    topology: Option<std::sync::Arc<Vec<Display>>>,
    cursor_display: Option<Display>,
    foreground_display: Option<Display>,
    foreground: Option<WindowId>,
    timestamp_ms: u64,
    source: String,
    captured: std::time::Instant,
}
impl UiInvocation {
    pub fn expired(&self) -> bool {
        self.captured.elapsed() > Duration::from_secs(5)
    }
}
pub fn capture_ui_invocation() -> UiInvocation {
    capture_invocation("ui")
}
pub fn capture_invocation(source: &str) -> UiInvocation {
    let captured = std::time::Instant::now();
    let mut point = Point::default();
    let cursor_available = unsafe { GetCursorPos(&mut point) != 0 };
    let hwnd = unsafe { GetForegroundWindow() };
    let mut pid = 0;
    unsafe {
        GetWindowThreadProcessId(hwnd, &mut pid);
    }
    let foreground = {
        HISTORY
            .get_or_init(Default::default)
            .try_lock()
            .ok()
            .and_then(|h| h.first().cloned())
            .filter(|id| {
                pid == unsafe { GetCurrentProcessId() } || id.handle == hwnd as u64 && id.pid == pid
            })
    };
    let topology = display_snapshot();
    let cursor_monitor = cursor_monitor_with(point, cursor_available, |point| unsafe {
        MonitorFromPoint(point, 2)
    });
    let cursor_display = topology
        .as_ref()
        .and_then(|d| captured_display(cursor_monitor, d));
    let foreground_display = topology.as_ref().and_then(|d| {
        let id = foreground.as_ref()?;
        captured_display(unsafe { MonitorFromWindow(id.handle as Hwnd, 0) }, d)
    });
    UiInvocation {
        cursor: [point.x, point.y],
        topology,
        cursor_display,
        foreground_display,
        foreground,
        timestamp_ms: SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis() as u64,
        source: source.into(),
        captured,
    }
}
pub fn resolve_ui_invocation(seed: UiInvocation) -> Option<InvocationContext> {
    resolve_ui_invocation_with(seed, UiInvocation::expired)
}
fn resolve_ui_invocation_with(
    mut seed: UiInvocation,
    mut expired: impl FnMut(&UiInvocation) -> bool,
) -> Option<InvocationContext> {
    if expired(&seed) {
        return None;
    }
    let foreground = seed.foreground.take().filter(valid);
    // Resolve only against the captured display; never query the foreground
    // window's current monitor after queueing. Refresh the cache for the next invocation.
    let current = displays().unwrap_or_default();
    let topology = seed.topology.as_ref().map(|d| d.as_slice());
    let foreground_display = if foreground.is_some() {
        confirmed_capture(seed.foreground_display.clone(), topology, &current)
    } else {
        None
    };
    let cursor_display = confirmed_capture(seed.cursor_display.clone(), topology, &current);
    if expired(&seed) {
        return None;
    }
    Some(InvocationContext {
        cursor: seed.cursor,
        cursor_display,
        foreground,
        foreground_display,
        timestamp_ms: seed.timestamp_ms,
        source: seed.source,
    })
}
#[link(name = "advapi32")]
extern "system" {
    fn RegOpenKeyExW(
        key: Handle,
        sub: *const u16,
        options: u32,
        access: u32,
        out: *mut Handle,
    ) -> i32;
    fn RegNotifyChangeKeyValue(
        key: Handle,
        subtree: Bool,
        filter: u32,
        event: Handle,
        asynchronous: Bool,
    ) -> i32;
    fn RegCloseKey(key: Handle) -> i32;
}
#[link(name = "kernel32")]
extern "system" {
    fn SetEvent(event: Handle) -> Bool;
    fn WaitForMultipleObjects(count: u32, handles: *const Handle, all: Bool, ms: u32) -> u32;
    fn CreateEventW(
        attributes: *const c_void,
        manual: Bool,
        initial: Bool,
        name: *const u16,
    ) -> Handle;

}
pub struct ThemeStop(std::sync::Arc<Owned>);
impl ThemeStop {
    pub fn new() -> Result<Self> {
        let event = Owned(unsafe { CreateEventW(std::ptr::null(), 1, 0, std::ptr::null()) });
        ensure!(event.0 != 0, "Theme stop event unavailable");
        Ok(Self(std::sync::Arc::new(event)))
    }
    pub fn handle(&self) -> std::sync::Arc<Owned> {
        self.0.clone()
    }
}
impl Drop for ThemeStop {
    fn drop(&mut self) {
        unsafe {
            SetEvent(self.0 .0);
        }
    }
}
fn theme_wait(change: Handle, stop: Handle) -> Result<bool> {
    let handles = [stop, change];
    match unsafe { WaitForMultipleObjects(2, handles.as_ptr(), 0, u32::MAX) } {
        0 => Ok(false),
        1 => Ok(true),
        _ => Err(last()),
    }
}
pub fn watch_system_theme(
    stop: std::sync::Arc<Owned>,
    mut update: impl FnMut(bool) -> bool,
) -> Result<()> {
    let mut key = 0;
    let sub = wide(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize");
    let status = unsafe {
        RegOpenKeyExW(
            0x80000001u32 as i32 as isize,
            sub.as_ptr(),
            0,
            0x10,
            &mut key,
        )
    };
    ensure!(status == 0, "Theme registry key unavailable: {status}");
    struct Key(Handle);
    impl Drop for Key {
        fn drop(&mut self) {
            unsafe {
                RegCloseKey(self.0);
            }
        }
    }
    let key = Key(key);
    let event = Owned(unsafe { CreateEventW(std::ptr::null(), 0, 0, std::ptr::null()) });
    ensure!(event.0 != 0, "Theme notification event unavailable");
    let mut previous = None;
    loop {
        let status = unsafe { RegNotifyChangeKeyValue(key.0, 0, 4, event.0, 1) };
        ensure!(status == 0, "Theme registry notification failed: {status}");
        let dark = system_dark();
        if previous != Some(dark) {
            if !update(dark) {
                return Ok(());
            }
            previous = Some(dark);
        }
        if !theme_wait(event.0, stop.0)? {
            return Ok(());
        }
    }
}

#[link(name = "advapi32")]
extern "system" {
    fn RegCreateKeyExW(
        key: Handle,
        sub: *const u16,
        reserved: u32,
        class: *mut u16,
        options: u32,
        access: u32,
        security: *const c_void,
        result: *mut Handle,
        disposition: *mut u32,
    ) -> i32;
    fn RegSetValueExW(
        key: Handle,
        name: *const u16,
        reserved: u32,
        kind: u32,
        data: *const u8,
        size: u32,
    ) -> i32;
    fn RegDeleteValueW(key: Handle, name: *const u16) -> i32;
    fn RegDeleteKeyW(key: Handle, sub: *const u16) -> i32;
}
struct RegistryKey(Handle);
impl Drop for RegistryKey {
    fn drop(&mut self) {
        unsafe {
            RegCloseKey(self.0);
        }
    }
}
const HKCU: Handle = 0x80000001u32 as i32 as isize;
pub fn registry_read_string(sub: &str, name: &str) -> Result<Option<std::ffi::OsString>> {
    let sub = wide(sub);
    let name = wide(name);
    let mut size = 0u32;
    // SAFETY: both UTF-16 names are terminated and the size pointer is writable.
    let status = unsafe {
        RegGetValueW(
            HKCU,
            sub.as_ptr(),
            name.as_ptr(),
            2,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            &mut size,
        )
    };
    if status == 2 {
        return Ok(None);
    }
    ensure!(
        status == 0 && (2..=65536).contains(&size) && size.is_multiple_of(2),
        "Registry string unavailable: {status}"
    );
    let mut data = vec![0u16; size as usize / 2];
    let capacity = size;
    // SAFETY: the UTF-16 buffer is aligned and writable for capacity bytes.
    let status = unsafe {
        RegGetValueW(
            HKCU,
            sub.as_ptr(),
            name.as_ptr(),
            2,
            std::ptr::null_mut(),
            data.as_mut_ptr().cast(),
            &mut size,
        )
    };
    ensure!(
        status == 0 && size >= 2 && size <= capacity && size.is_multiple_of(2),
        "Registry string changed or unavailable: {status}"
    );
    data.truncate(size as usize / 2);
    ensure!(
        data.pop() == Some(0) && !data.contains(&0),
        "Invalid registry string"
    );
    Ok(Some(std::ffi::OsString::from_wide(&data)))
}

pub fn registry_set(sub: &str, name: Option<&str>, value: &std::ffi::OsStr) -> Result<()> {
    let mut h = 0;
    let rc = unsafe {
        RegCreateKeyExW(
            HKCU,
            wide(sub).as_ptr(),
            0,
            std::ptr::null_mut(),
            0,
            2,
            std::ptr::null(),
            &mut h,
            std::ptr::null_mut(),
        )
    };
    ensure!(rc == 0, "Registry key creation failed: {rc}");
    let key = RegistryKey(h);
    let n = name.map(wide);
    let v = wide(value);
    let rc = unsafe {
        RegSetValueExW(
            key.0,
            n.as_ref().map_or(std::ptr::null(), |n| n.as_ptr()),
            0,
            1,
            v.as_ptr().cast(),
            (v.len() * 2) as u32,
        )
    };
    ensure!(rc == 0, "Registry value write failed: {rc}");
    Ok(())
}
pub fn registry_delete_value(sub: &str, name: &str) -> Result<()> {
    let mut h = 0;
    let rc = unsafe { RegOpenKeyExW(HKCU, wide(sub).as_ptr(), 0, 2, &mut h) };
    if rc == 2 {
        return Ok(());
    }
    ensure!(rc == 0, "Registry key access failed: {rc}");
    let key = RegistryKey(h);
    let rc = unsafe { RegDeleteValueW(key.0, wide(name).as_ptr()) };
    ensure!(rc == 0 || rc == 2, "Registry value deletion failed: {rc}");
    Ok(())
}
pub fn registry_delete_key(sub: &str) -> Result<()> {
    let rc = unsafe { RegDeleteKeyW(HKCU, wide(sub).as_ptr()) };
    ensure!(rc == 0 || rc == 2, "Registry key deletion failed: {rc}");
    Ok(())
}
#[cfg(test)]
mod registry_tests {
    use super::*;
    #[test]
    fn native_registry_write_and_idempotent_delete() {
        let key = format!(r"Software\DeskImpulse-QA-{}", std::process::id());
        registry_set(&key, Some("test"), std::ffi::OsStr::new("Unicode Привет")).unwrap();
        let mut buf = [0u16; 128];
        let mut len = (buf.len() * 2) as u32;
        let rc = unsafe {
            RegGetValueW(
                HKCU,
                wide(&key).as_ptr(),
                wide("test").as_ptr(),
                2,
                std::ptr::null_mut(),
                buf.as_mut_ptr().cast(),
                &mut len,
            )
        };
        assert_eq!(rc, 0);
        assert_eq!(string(&buf), "Unicode Привет");
        registry_delete_value(&key, "test").unwrap();
        registry_delete_value(&key, "test").unwrap();
        registry_delete_key(&key).unwrap();
        registry_delete_key(&key).unwrap();
    }
}

pub fn windows_for_pid(pid: u32) -> Result<Vec<Window>> {
    ensure!(pid != 0, "Process identity unavailable");
    scan_windows(Some(pid))
}
pub fn wait_process(handle: Handle, timeout: Duration) -> Result<bool> {
    let ms = timeout.as_millis().clamp(1, u32::MAX as u128 - 1) as u32;
    match unsafe { WaitForSingleObject(handle, ms) } {
        0 => Ok(true),
        258 => Ok(false),
        _ => Err(last()),
    }
}

#[cfg(test)]
mod clipboard_owner_tests {
    use super::*;
    #[test]
    fn clipboard_owner_answers_messages_on_owning_thread() {
        let (tx, rx) = std::sync::mpsc::channel();
        let (done_tx, done_rx) = std::sync::mpsc::channel();
        let thread = std::thread::spawn(move || {
            let owner = ClipboardOwner::create().unwrap();
            let mut msg = Msg::default();
            unsafe {
                PeekMessageW(&mut msg, 0, 0, 0, 0);
            }
            tx.send((owner.hwnd, unsafe { GetCurrentThreadId() }))
                .unwrap();
            while unsafe { GetMessageW(&mut msg, 0, 0, 0) } > 0 {
                unsafe {
                    TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
            }
            drop(owner);
            done_tx.send(()).unwrap();
        });
        let (hwnd, id) = rx.recv_timeout(Duration::from_secs(3)).unwrap();
        let mut result = 0usize;
        let answered = unsafe { SendMessageTimeoutW(hwnd, 0, 0, 0, 0x23, 500, &mut result) };
        assert_ne!(unsafe { PostThreadMessageW(id, 0x12, 0, 0) }, 0);
        done_rx
            .recv_timeout(Duration::from_secs(3))
            .expect("Clipboard owner thread must exit");
        thread.join().unwrap();
        assert_ne!(answered, 0);
        assert_eq!(clipboard_owner(), 0);
    }
}

#[cfg(test)]
mod window_change_tests {
    use super::*;
    #[test]
    fn event_wait_observes_signal_and_respects_cancel() {
        let cancel = std::sync::atomic::AtomicBool::new(false);
        let c = desk_impulse_core::engine::Control {
            cancelled: &cancel,
            deadline: std::time::Instant::now() + Duration::from_secs(2),
        };
        let before = window_change_epoch();
        signal_window_change();
        assert!(wait_window_change(before, c.deadline, None, &c).unwrap());
        cancel.store(true, std::sync::atomic::Ordering::Release);
        assert!(wait_window_change(window_change_epoch(), c.deadline, None, &c).is_err());
    }
}

#[cfg(test)]
mod theme_shutdown_tests {
    use super::*;
    #[test]
    fn stop_event_releases_wait_without_registry_change() {
        let stop = ThemeStop::new().unwrap();
        let stop_handle = stop.handle();
        let change = Owned(unsafe { CreateEventW(std::ptr::null(), 0, 0, std::ptr::null()) });
        assert_ne!(change.0, 0);
        let (tx, rx) = std::sync::mpsc::channel();
        let worker = std::thread::spawn(move || {
            tx.send(theme_wait(change.0, stop_handle.0)).unwrap();
        });
        drop(stop);
        assert!(!rx.recv_timeout(Duration::from_secs(2)).unwrap().unwrap());
        worker.join().unwrap();
    }
}

#[cfg(test)]
mod clipboard_effect_tests {
    use super::*;
    #[test]
    fn clipboard_clear_is_distinct_from_rejected_clear_and_successful_copy() {
        assert!(clipboard_result(false, false, true).is_err());
        assert!(clipboard_result(false, false, false).is_err());
        assert_eq!(
            clipboard_result(true, false, true).unwrap(),
            ClipboardEffect::ClearedButCopyFailed
        );
        assert_eq!(
            clipboard_result(true, true, true).unwrap(),
            ClipboardEffect::Copied
        );
        assert_eq!(
            clipboard_result(true, true, false).unwrap(),
            ClipboardEffect::CopiedButCloseFailed
        );
        assert_eq!(
            clipboard_result(true, false, false).unwrap(),
            ClipboardEffect::ClearedButCloseFailed
        );
    }
}

#[cfg(test)]
mod generation_bound_tests {
    use super::*;
    #[test]
    fn generation_cache_is_bounded_and_eviction_cannot_revalidate_old_identity() {
        let mut map = std::collections::HashMap::new();
        let sequence = std::sync::atomic::AtomicU64::new(1);
        let old = generation_entry(&mut map, 1, &sequence, 2);
        assert_eq!(generation_entry(&mut map, 1, &sequence, 2), old);
        generation_entry(&mut map, 2, &sequence, 2);
        generation_entry(&mut map, 3, &sequence, 2);
        assert!(map.len() <= 2);
        assert_ne!(generation_entry(&mut map, 1, &sequence, 2), old);
    }
    fn invocation_seed(captured: std::time::Instant) -> UiInvocation {
        UiInvocation {
            cursor: [12, 34],
            topology: None,
            cursor_display: None,
            foreground_display: None,
            foreground: None,
            timestamp_ms: 42,
            source: "ui".into(),
            captured,
        }
    }
    #[test]
    fn stale_invocation_is_rejected_before_resolution() {
        let seed = invocation_seed(std::time::Instant::now() - Duration::from_secs(6));
        assert!(resolve_ui_invocation(seed).is_none());
    }
    #[test]
    fn invocation_expiring_during_resolution_is_rejected() {
        let seed = invocation_seed(std::time::Instant::now());
        let mut checks = 0;
        let result = resolve_ui_invocation_with(seed, |_| {
            checks += 1;
            checks == 2
        });
        assert!(result.is_none());
        assert_eq!(checks, 2);
    }
    #[test]
    fn fresh_invocation_preserves_context() {
        let seed = invocation_seed(std::time::Instant::now());
        let result = resolve_ui_invocation_with(seed, |_| false).unwrap();
        assert_eq!(result.cursor, [12, 34]);
        assert_eq!(result.timestamp_ms, 42);
        assert_eq!(result.source, "ui");
        assert!(result.foreground.is_none());
    }
}

#[cfg(test)]
mod snapshot_cursor_tests {
    use super::*;
    #[test]
    fn unavailable_cursor_does_not_query_monitor_at_origin() {
        assert_eq!(
            cursor_monitor_with(Point::default(), false, |_| panic!("unexpected lookup")),
            0
        );
        assert_eq!(cursor_monitor_with(Point::default(), true, |_| 42), 42);
    }
    #[test]
    fn live_process_probe_verifies_current_birth() {
        let pid = std::process::id();
        assert_eq!(live_process_birth(pid).unwrap(), process_started(pid));
        assert!(live_process_birth(0).is_err());
    }
}

#[cfg(test)]
mod display_inventory_tests {
    use super::*;
    #[test]
    fn dpi_must_be_confirmed_and_consistent() {
        assert_eq!(checked_monitor_dpi(0, 144, 144), Some(144));
        assert_eq!(checked_monitor_dpi(-1, 96, 96), None);
        assert_eq!(checked_monitor_dpi(0, 0, 0), None);
        assert_eq!(checked_monitor_dpi(0, 96, 144), None);
    }
    #[test]
    fn failed_enumeration_cannot_return_partial_inventory() {
        let area = Rect {
            x: 0,
            y: 0,
            w: 1920,
            h: 1080,
        };
        let primary = Display {
            id: "primary".into(),
            area,
            work: area,
            dpi: 96,
            primary: true,
            ..Default::default()
        };
        assert!(complete_displays(true, vec![primary.clone()]).is_ok());
        assert!(complete_displays(false, vec![primary.clone()]).is_err());
        assert!(complete_displays(true, vec![primary.clone(), primary.clone()]).is_err());
        let invalid = Display {
            id: "secondary".into(),
            primary: false,
            dpi: 0,
            ..primary.clone()
        };
        assert!(complete_displays(true, vec![primary, invalid]).is_err());
        assert!(complete_displays(true, vec![]).is_err());
    }
}

#[cfg(test)]
mod checked_window_scan_tests {
    use super::*;
    #[test]
    fn failed_scan_never_publishes_partial_windows() {
        let w = Window::default();
        assert!(complete_windows(false, vec![w.clone()]).is_err());
        assert_eq!(complete_windows(true, vec![w]).unwrap().len(), 1);
        assert!(complete_windows(true, vec![]).unwrap().is_empty());
        assert!(windows_for_pid(0).is_err());
    }
    #[test]
    fn placement_verification_requires_position_and_fit() {
        let target = Rect {
            x: 100,
            y: 200,
            w: 800,
            h: 600,
        };
        assert!(placement_matches(target, target, true));
        assert!(!placement_matches(Rect { x: 110, ..target }, target, true));
        assert!(!placement_matches(Rect { w: 900, ..target }, target, false));
    }
}

#[cfg(test)]
mod placement_coordinate_tests {
    use super::*;

    #[test]
    fn tool_windows_do_not_receive_workspace_offset() {
        let display = Display {
            area: Rect {
                x: -1200,
                y: 0,
                w: 1200,
                h: 800,
            },
            work: Rect {
                x: -1160,
                y: 30,
                w: 1160,
                h: 770,
            },
            ..Default::default()
        };
        let rect = Rect {
            x: -1000,
            y: 100,
            w: 300,
            h: 200,
        };
        assert_eq!(placement_to_screen(rect, &display, true), Some(rect));
        assert_eq!(
            placement_to_screen(rect, &display, false),
            Some(Rect {
                x: -960,
                y: 130,
                ..rect
            })
        );
    }
}

#[cfg(test)]
mod monitor_identity_regression {
    use super::{unique_physical_id, PhysicalPaths};
    #[test]
    fn only_a_unique_active_target_has_a_persistent_id() {
        let id = "monitor".to_owned();
        let mut paths = PhysicalPaths::from([("SOURCE".into(), vec![id.clone()])]);
        assert_eq!(unique_physical_id(&paths, "source"), Some(id.clone()));
        assert_eq!(unique_physical_id(&paths, "missing"), None);
        paths.get_mut("SOURCE").unwrap().push(String::new());
        assert_eq!(unique_physical_id(&paths, "SOURCE"), None);
        paths.insert("SOURCE".into(), vec![id.clone(), id.clone()]);
        assert_eq!(unique_physical_id(&paths, "SOURCE"), None);
        paths.insert("SOURCE".into(), vec![id]);
        paths.insert("SECOND".into(), vec!["MONITOR".into()]);
        assert_eq!(unique_physical_id(&paths, "SOURCE"), None);
        assert_eq!(unique_physical_id(&PhysicalPaths::new(), "SOURCE"), None);
    }
}

#[cfg(test)]
mod focus_denial_regressions {
    use super::*;
    #[test]
    fn only_observed_live_restoration_is_partial() {
        assert_eq!(
            focus_denied_effect(true, true, true).unwrap(),
            FocusEffect::RestoredWithoutActivation
        );
        for (restored, live, state) in [
            (false, true, true),
            (true, false, true),
            (true, true, false),
        ] {
            assert!(focus_denied_effect(restored, live, state).is_err());
        }
    }
}

#[cfg(test)]
mod captured_display_regressions {
    use super::*;
    #[test]
    fn captured_monitor_is_retained_and_changed_topology_is_rejected() {
        let a = Display {
            id: "a".into(),
            ..Default::default()
        };
        let b = Display {
            id: "b".into(),
            ..Default::default()
        };
        let before = vec![a.clone(), b.clone()];
        assert_eq!(
            confirmed_capture(Some(a.clone()), Some(&before), &[b.clone(), a.clone()]),
            Some(a.clone())
        );
        assert!(confirmed_capture(Some(a.clone()), Some(&before), &[b]).is_none());
        assert!(confirmed_capture(Some(a), None, &before).is_none());
    }
}

#[cfg(test)]
mod identify_plan_regressions {
    use super::*;
    #[test]
    fn identify_uses_ui_order_and_rejects_changed_membership() {
        let a = Display {
            id: "a".into(),
            ..Default::default()
        };
        let b = Display {
            id: "b".into(),
            ..Default::default()
        };
        let expected = vec![a.clone(), b.clone()];
        assert_eq!(
            identify_plan(&expected, &[b.clone(), a.clone()]).unwrap(),
            expected.as_slice()
        );
        assert!(identify_plan(&expected, &[a]).is_err());
        assert!(identify_plan(std::slice::from_ref(&b), &expected).is_err());
    }
}

#[cfg(test)]
mod icon_alpha_tests {
    use super::*;
    #[test]
    fn opaque_black_is_not_transparent_and_alpha_is_unpremultiplied() {
        let black = [0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 128, 0];
        let white = [0, 0, 0, 0, 255, 255, 255, 255, 127, 127, 255, 255];
        assert_eq!(
            rgba_from_icon_backgrounds(&black, &white),
            vec![0, 0, 0, 255, 0, 0, 0, 0, 255, 0, 0, 128]
        );
    }
}

#[cfg(test)]
mod command_and_file_identity_tests {
    use super::*;
    #[test]
    fn command_limit_counts_utf16_quoting_and_empty_arguments() {
        assert!(validate_command_line("x.exe", &[String::new()]).is_ok());
        assert!(validate_command_line("x.exe", &["🦀".repeat(16384)]).is_err());
        assert!(validate_command_line("x.exe", &vec![String::new(); 12000]).is_err());
        assert!(validate_command_line("x.exe", &["a".repeat(32760)]).is_ok());
        assert!(validate_command_line("x.exe", &["a".repeat(32761)]).is_err());
    }
    #[test]
    fn file_alias_is_proven_by_file_identity_not_case_folding() {
        let root = std::env::temp_dir().join(format!("deskimpulse-file-id-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        let original = root.join("original.exe");
        let alias = root.join("alias.exe");
        let unrelated = root.join("unrelated.exe");
        std::fs::write(&original, b"one").unwrap();
        std::fs::write(&unrelated, b"one").unwrap();
        std::fs::hard_link(&original, &alias).unwrap();
        assert!(same_file_path(&original, &alias));
        assert!(!same_file_path(&original, &unrelated));
        std::fs::remove_dir_all(root).unwrap();
    }
}

#[cfg(test)]
mod native_prerequisite_tests {
    use super::*;

    #[test]
    fn dpi_requires_effective_context_even_when_set_succeeds() {
        assert!(verify_dpi_context(|| true, || true).is_ok());
        assert!(verify_dpi_context(|| false, || true).is_ok());
        assert!(verify_dpi_context(|| true, || false).is_err());
        assert!(verify_dpi_context(|| false, || false).is_err());
    }

    #[test]
    fn failed_overlay_position_destroys_created_window() {
        let mut destroyed = Vec::new();
        assert_eq!(
            retain_positioned_overlay(17, |_| false, |h| destroyed.push(h)),
            None
        );
        assert_eq!(destroyed, [17]);
        assert_eq!(
            retain_positioned_overlay(18, |_| true, |_| panic!("live overlay")),
            Some(18)
        );
        assert_eq!(
            retain_positioned_overlay(0, |_| panic!("not created"), |_| panic!("not created")),
            None
        );
    }

    #[test]
    fn observer_loss_clears_generation_and_activation_history() {
        let lost = AtomicBool::new(false);
        let generations = Mutex::new(HashMap::from([(17, 100)]));
        let history = Mutex::new(vec![WindowId {
            handle: 17,
            generation: 100,
            ..Default::default()
        }]);
        invalidate_identity_observer(&lost, &generations, &history);
        assert!(lost.load(Ordering::Acquire));
        assert!(generations.lock().unwrap().is_empty());
        assert!(history.lock().unwrap().is_empty());
    }
}

#[cfg(test)]
mod file_identity_case_regressions {
    use super::*;

    #[test]
    fn distinct_case_sensitive_images_are_not_conflated() {
        let lower = Path::new(r"C:\apps\example.exe");
        let upper = Path::new(r"C:\apps\EXAMPLE.exe");
        assert!(!same_file_path_with(lower, upper, |path| {
            Some(FileIdentityInfo {
                volume: 1,
                identifier: if path.as_os_str() == lower.as_os_str() {
                    [1; 16]
                } else {
                    [2; 16]
                },
            })
        }));
        assert!(same_file_path_with(lower, upper, |_| {
            Some(FileIdentityInfo {
                volume: 1,
                identifier: [1; 16],
            })
        }));
        assert!(!same_file_path_with(lower, upper, |_| None));
    }

    #[test]
    fn unrepresentable_path_cannot_authorize_image_reuse() {
        let invalid =
            std::ffi::OsString::from_wide(&[b'C' as u16, b':' as u16, b'\\' as u16, 0xd800]);
        let path = Path::new(&invalid);
        assert!(!same_file_path_with(path, path, |_| panic!(
            "lossy identity"
        )));
    }
}
