//! Local, non-inheritable, byte-mode Windows named pipes.
use anyhow::{ensure, Result};
use std::{
    ffi::c_void,
    io::{self, Read, Write},
    time::{Duration, Instant},
};

type Handle = isize;
const INVALID: Handle = -1;
const PIPE_NOWAIT: u32 = 1;
const PIPE_REJECT_REMOTE_CLIENTS: u32 = 8;
const FIRST_INSTANCE: u32 = 0x0008_0000;
const DUPLEX: u32 = 3;
const PIPE_CONNECTED: i32 = 535;
const PIPE_LISTENING: i32 = 536;
const PIPE_BUSY: i32 = 231;
const NO_DATA: i32 = 232;
const BROKEN_PIPE: i32 = 109;
const NOT_CONNECTED: i32 = 233;
const POLL: Duration = Duration::from_millis(10);

#[repr(C)]
struct SecurityAttributes {
    length: u32,
    descriptor: *mut c_void,
    inherit: i32,
}
#[link(name = "kernel32")]
extern "system" {
    fn CreateNamedPipeW(
        name: *const u16,
        open_mode: u32,
        pipe_mode: u32,
        max_instances: u32,
        out_size: u32,
        in_size: u32,
        timeout: u32,
        attributes: *mut SecurityAttributes,
    ) -> Handle;
    fn ConnectNamedPipe(pipe: Handle, overlapped: *mut c_void) -> i32;
    fn DisconnectNamedPipe(pipe: Handle) -> i32;
    fn CreateFileW(
        name: *const u16,
        access: u32,
        share: u32,
        attributes: *mut SecurityAttributes,
        disposition: u32,
        flags: u32,
        template: Handle,
    ) -> Handle;
    fn SetNamedPipeHandleState(
        pipe: Handle,
        mode: *const u32,
        max_collection: *const u32,
        collect_timeout: *const u32,
    ) -> i32;
    fn GetNamedPipeClientProcessId(pipe: Handle, pid: *mut u32) -> i32;
    fn GetNamedPipeServerProcessId(pipe: Handle, pid: *mut u32) -> i32;
    fn ReadFile(
        pipe: Handle,
        buffer: *mut c_void,
        size: u32,
        read: *mut u32,
        overlapped: *mut c_void,
    ) -> i32;
    fn WriteFile(
        pipe: Handle,
        buffer: *const c_void,
        size: u32,
        written: *mut u32,
        overlapped: *mut c_void,
    ) -> i32;
    fn CloseHandle(handle: Handle) -> i32;
    fn LocalFree(handle: *mut c_void) -> *mut c_void;
}
#[link(name = "advapi32")]
extern "system" {
    fn ConvertStringSecurityDescriptorToSecurityDescriptorW(
        text: *const u16,
        revision: u32,
        descriptor: *mut *mut c_void,
        size: *mut u32,
    ) -> i32;
}

struct Owned(Handle);
impl Drop for Owned {
    fn drop(&mut self) {
        // SAFETY: this wrapper uniquely owns the successful Win32 handle.
        unsafe { CloseHandle(self.0) };
    }
}
struct Descriptor(*mut c_void);
impl Drop for Descriptor {
    fn drop(&mut self) {
        // SAFETY: ConvertStringSecurityDescriptor... allocated this descriptor with LocalAlloc.
        unsafe { LocalFree(self.0) };
    }
}
fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}
fn pipe_name(nonce: &str) -> Result<Vec<u16>> {
    ensure!(
        nonce.len() == 64 && nonce.bytes().all(|b| b.is_ascii_hexdigit()),
        "Invalid local pipe identity"
    );
    Ok(wide(&format!(r"\\.\pipe\DeskImpulse-v2-{nonce}")))
}
fn create_instance(name: &[u16], sddl: &str, first: bool) -> Result<Owned> {
    let mut descriptor = std::ptr::null_mut();
    let text = wide(sddl);
    // SAFETY: terminated text and writable descriptor pointer; Win32 owns allocation.
    let ok = unsafe {
        ConvertStringSecurityDescriptorToSecurityDescriptorW(
            text.as_ptr(), 1, &mut descriptor, std::ptr::null_mut(),
        )
    };
    if ok == 0 {
        return Err(io::Error::last_os_error().into());
    }
    let descriptor = Descriptor(descriptor);
    let mut attributes = SecurityAttributes {
        length: std::mem::size_of::<SecurityAttributes>() as u32,
        descriptor: descriptor.0,
        inherit: 0,
    };
    // SAFETY: name and security attributes are live for the synchronous call.
    let handle = unsafe {
        CreateNamedPipeW(
            name.as_ptr(),
            DUPLEX | if first { FIRST_INSTANCE } else { 0 },
            PIPE_NOWAIT | PIPE_REJECT_REMOTE_CLIENTS,
            16,
            65536,
            65536,
            0,
            &mut attributes,
        )
    };
    if handle == INVALID {
        return Err(io::Error::last_os_error().into());
    }
    Ok(Owned(handle))
}

pub struct Listener {
    name: Vec<u16>,
    sddl: String,
    pending: Owned,
}
impl Listener {
    pub fn bind(nonce: &str, sddl: String) -> Result<Self> {
        let name = pipe_name(nonce)?;
        let pending = create_instance(&name, &sddl, true)?;
        Ok(Self { name, sddl, pending })
    }

    pub fn try_accept(&mut self) -> Result<Option<Stream>> {
        // SAFETY: pending is a live server handle in nonblocking mode.
        let connected = unsafe { ConnectNamedPipe(self.pending.0, std::ptr::null_mut()) };
        if connected != 0 {
            // In PIPE_NOWAIT mode a nonzero result means the disconnected
            // instance is listening, not that a client has connected.
            return Ok(None);
        }
        {
            let error = io::Error::last_os_error();
            match error.raw_os_error() {
                Some(PIPE_CONNECTED) => {}
                Some(PIPE_LISTENING) => return Ok(None),
                Some(NO_DATA) => {
                    // A client connected and closed before acceptance.
                    if unsafe { DisconnectNamedPipe(self.pending.0) } == 0 {
                        let error = io::Error::last_os_error();
                        if error.raw_os_error() != Some(NOT_CONNECTED) {
                            return Err(error.into());
                        }
                    }
                    return Ok(None);
                }
                _ => return Err(error.into()),
            }
        }
        // Keep an instance alive while opening the next one: no unowned name gap.
        let next = create_instance(&self.name, &self.sddl, false)?;
        let accepted = std::mem::replace(&mut self.pending, next);
        Ok(Some(Stream::new(accepted, true)))
    }

    pub fn accept(&mut self, deadline: Instant) -> Result<Stream> {
        loop {
            ensure!(Instant::now() < deadline, "Local pipe accept deadline expired");
            if let Some(stream) = self.try_accept()? {
                return Ok(stream);
            }
            std::thread::sleep(POLL);
        }
    }
}

pub struct Stream {
    handle: Owned,
    server: bool,
    read_timeout: Duration,
    write_timeout: Duration,
}
impl Stream {
    fn new(handle: Owned, server: bool) -> Self {
        Self {
            handle,
            server,
            read_timeout: Duration::from_secs(2),
            write_timeout: Duration::from_secs(2),
        }
    }
    pub fn handle(&self) -> Handle {
        self.handle.0
    }
    pub fn is_server(&self) -> bool {
        self.server
    }
    pub fn peer_pid(&self) -> Result<u32> {
        let mut pid = 0;
        // SAFETY: the connected pipe handle and writable PID remain valid.
        let ok = unsafe {
            if self.server {
                GetNamedPipeClientProcessId(self.handle.0, &mut pid)
            } else {
                GetNamedPipeServerProcessId(self.handle.0, &mut pid)
            }
        };
        ensure!(ok != 0 && pid != 0, "Local pipe peer identity unavailable");
        Ok(pid)
    }
    pub fn set_read_timeout(&mut self, timeout: Duration) {
        self.read_timeout = timeout;
    }
    pub fn set_write_timeout(&mut self, timeout: Duration) {
        self.write_timeout = timeout;
    }
}

pub fn connect(nonce: &str, deadline: Instant) -> Result<Stream> {
    let name = pipe_name(nonce)?;
    loop {
        ensure!(Instant::now() < deadline, "Local pipe connection deadline expired");
        // Request identification, not delegation/impersonation privileges. The
        // server may inspect the effective token but cannot act on its behalf.
        // Explicit data/attribute rights avoid FILE_CREATE_PIPE_INSTANCE.
        let handle = unsafe {
            CreateFileW(
                name.as_ptr(),
                0x0010_0183,
                0,
                std::ptr::null_mut(),
                3,
                0x0015_0000,
                0,
            )
        };
        if handle != INVALID {
            let handle = Owned(handle);
            // SAFETY: the owned client handle and mode pointer are valid.
            if unsafe {
                SetNamedPipeHandleState(
                    handle.0, &PIPE_NOWAIT, std::ptr::null(), std::ptr::null(),
                )
            } == 0 {
                return Err(io::Error::last_os_error().into());
            }
            return Ok(Stream::new(handle, false));
        }
        let error = io::Error::last_os_error();
        if error.raw_os_error() != Some(PIPE_BUSY) {
            return Err(error.into());
        }
        std::thread::sleep(POLL);
    }
}

fn wait_io(deadline: Instant) -> io::Result<()> {
    let remaining = deadline.saturating_duration_since(Instant::now());
    if remaining.is_zero() {
        return Err(io::ErrorKind::TimedOut.into());
    }
    std::thread::sleep(POLL.min(remaining));
    Ok(())
}
impl Read for Stream {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        if buffer.is_empty() {
            return Ok(0);
        }
        let deadline = Instant::now() + self.read_timeout;
        loop {
            let mut count = 0;
            let size = buffer.len().min(u32::MAX as usize) as u32;
            // SAFETY: nonblocking synchronous I/O cannot retain the borrowed buffer.
            let ok = unsafe {
                ReadFile(self.handle.0, buffer.as_mut_ptr().cast(), size, &mut count, std::ptr::null_mut())
            };
            if ok != 0 && count != 0 {
                return Ok(count as usize);
            }
            if ok == 0 {
                let error = io::Error::last_os_error();
                match error.raw_os_error() {
                    Some(BROKEN_PIPE | NOT_CONNECTED) => return Ok(0),
                    Some(NO_DATA) => {}
                    _ => return Err(error),
                }
            }
            wait_io(deadline)?;
        }
    }
}
impl Write for Stream {
    fn write(&mut self, buffer: &[u8]) -> io::Result<usize> {
        if buffer.is_empty() {
            return Ok(0);
        }
        let deadline = Instant::now() + self.write_timeout;
        loop {
            let mut count = 0;
            let size = buffer.len().min(u32::MAX as usize) as u32;
            // SAFETY: nonblocking synchronous I/O cannot retain the borrowed buffer.
            let ok = unsafe {
                WriteFile(self.handle.0, buffer.as_ptr().cast(), size, &mut count, std::ptr::null_mut())
            };
            if ok != 0 && count != 0 {
                return Ok(count as usize);
            }
            if ok == 0 {
                let error = io::Error::last_os_error();
                if error.raw_os_error() != Some(NO_DATA) {
                    return Err(error);
                }
            }
            wait_io(deadline)?;
        }
    }
    fn flush(&mut self) -> io::Result<()> {
        // Writes enter the OS pipe buffer immediately. Application-level receipt
        // acknowledgement, not unbounded FlushFileBuffers, confirms consumption.
        Ok(())
    }
}
