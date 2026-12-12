//! Local, non-inheritable Windows named pipes with owned overlapped I/O.
use anyhow::{ensure, Result};
use std::{
    ffi::c_void,
    io::{self, Read, Write},
    time::{Duration, Instant},
};

type Handle = isize;
const INVALID: Handle = -1;
const PIPE_REJECT_REMOTE_CLIENTS: u32 = 8;
const FIRST_INSTANCE: u32 = 0x0008_0000;
const OVERLAPPED_IO: u32 = 0x4000_0000;
const DUPLEX: u32 = 3;
const PIPE_CONNECTED: i32 = 535;
const PIPE_BUSY: i32 = 231;
const NO_DATA: i32 = 232;
const BROKEN_PIPE: i32 = 109;
const NOT_CONNECTED: i32 = 233;
const IO_PENDING: i32 = 997;
const OPERATION_ABORTED: i32 = 995;
const WAIT_OBJECT: u32 = 0;
const WAIT_TIMEOUT: u32 = 258;
const POLL: Duration = Duration::from_millis(10);

#[repr(C)]
struct SecurityAttributes {
    length: u32,
    descriptor: *mut c_void,
    inherit: i32,
}
#[repr(C)]
struct Overlapped {
    internal: usize,
    internal_high: usize,
    offset: u32,
    offset_high: u32,
    event: Handle,
}
impl Overlapped {
    fn new(event: Handle) -> Self {
        Self {
            internal: 0,
            internal_high: 0,
            offset: 0,
            offset_high: 0,
            event,
        }
    }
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
    fn ConnectNamedPipe(pipe: Handle, overlapped: *mut Overlapped) -> i32;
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
    fn GetNamedPipeClientProcessId(pipe: Handle, pid: *mut u32) -> i32;
    fn GetNamedPipeServerProcessId(pipe: Handle, pid: *mut u32) -> i32;
    fn ReadFile(
        pipe: Handle,
        buffer: *mut c_void,
        size: u32,
        read: *mut u32,
        overlapped: *mut Overlapped,
    ) -> i32;
    fn WriteFile(
        pipe: Handle,
        buffer: *const c_void,
        size: u32,
        written: *mut u32,
        overlapped: *mut Overlapped,
    ) -> i32;
    fn CreateEventW(
        attributes: *const c_void,
        manual: i32,
        initial: i32,
        name: *const u16,
    ) -> Handle;
    fn WaitForSingleObject(handle: Handle, timeout: u32) -> u32;
    fn GetOverlappedResult(
        handle: Handle,
        overlapped: *mut Overlapped,
        transferred: *mut u32,
        wait: i32,
    ) -> i32;
    fn CancelIoEx(handle: Handle, overlapped: *mut Overlapped) -> i32;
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
fn event() -> io::Result<Owned> {
    // SAFETY: unnamed, non-inheritable manual-reset event.
    let handle = unsafe { CreateEventW(std::ptr::null(), 1, 0, std::ptr::null()) };
    if handle == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(Owned(handle))
}
fn create_instance(name: &[u16], sddl: &str, first: bool) -> Result<Owned> {
    let mut descriptor = std::ptr::null_mut();
    let text = wide(sddl);
    // SAFETY: terminated text and writable descriptor pointer; Win32 owns allocation.
    let ok = unsafe {
        ConvertStringSecurityDescriptorToSecurityDescriptorW(
            text.as_ptr(),
            1,
            &mut descriptor,
            std::ptr::null_mut(),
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
            DUPLEX | OVERLAPPED_IO | if first { FIRST_INSTANCE } else { 0 },
            PIPE_REJECT_REMOTE_CLIENTS,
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
fn wait_ms(duration: Duration) -> u32 {
    duration.as_millis().min(u128::from(u32::MAX - 1)) as u32
}
fn complete(handle: Handle, operation: &mut Overlapped, wait: bool) -> io::Result<u32> {
    let mut count = 0;
    // SAFETY: the pending operation and its event/buffer are still alive.
    let ok = unsafe { GetOverlappedResult(handle, operation, &mut count, i32::from(wait)) };
    if ok == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(count)
}
fn cancel_and_drain(handle: Handle, operation: &mut Overlapped) -> io::Result<u32> {
    // Cancellation may race successful completion. Always drain the exact
    // operation and report the actual transferred count if it completed.
    // SAFETY: the operation is still live; completion is awaited before release.
    unsafe { CancelIoEx(handle, operation) };
    complete(handle, operation, true)
}
struct Pending {
    handle: Option<Owned>,
    signal: Owned,
    operation: Box<Overlapped>,
    active: bool,
}
impl Pending {
    fn new(handle: Owned) -> io::Result<Self> {
        let signal = event()?;
        let mut operation = Box::new(Overlapped::new(signal.0));
        // SAFETY: the OVERLAPPED record is heap allocated and remains stable
        // until completion; the event and pipe are both owned by Pending.
        let retry_until = Instant::now() + Duration::from_millis(100);
        let active = loop {
            let connected = unsafe { ConnectNamedPipe(handle.0, operation.as_mut()) };
            if connected != 0 {
                break false;
            }
            let error = io::Error::last_os_error();
            match error.raw_os_error() {
                Some(IO_PENDING) => break true,
                Some(PIPE_CONNECTED) => break false,
                Some(NO_DATA | BROKEN_PIPE | NOT_CONNECTED) => {
                    let disconnected = unsafe { DisconnectNamedPipe(handle.0) };
                    if disconnected == 0 {
                        let error = io::Error::last_os_error();
                        if !matches!(
                            error.raw_os_error(),
                            Some(NOT_CONNECTED | NO_DATA | BROKEN_PIPE)
                        ) {
                            return Err(error);
                        }
                    }
                    if Instant::now() >= retry_until {
                        return Err(io::Error::from_raw_os_error(NO_DATA));
                    }
                    operation = Box::new(Overlapped::new(signal.0));
                }
                _ => return Err(error),
            }
        };
        Ok(Self {
            handle: Some(handle),
            signal,
            operation,
            active,
        })
    }
    fn ready(&mut self, timeout: Duration) -> io::Result<bool> {
        if !self.active {
            return Ok(true);
        }
        let handle = self
            .handle
            .as_ref()
            .ok_or_else(|| io::Error::other("Pending pipe missing"))?
            .0;
        // SAFETY: event remains owned while the connection operation is active.
        match unsafe { WaitForSingleObject(self.signal.0, wait_ms(timeout)) } {
            WAIT_TIMEOUT => Ok(false),
            WAIT_OBJECT => {
                let result = complete(handle, &mut self.operation, true);
                self.active = false;
                result.map(|_| true)
            }
            _ => Err(io::Error::last_os_error()),
        }
    }
}
impl Drop for Pending {
    fn drop(&mut self) {
        if self.active {
            if let Some(handle) = &self.handle {
                let _ = cancel_and_drain(handle.0, &mut self.operation);
            }
            self.active = false;
        }
    }
}

pub struct Listener {
    name: Vec<u16>,
    sddl: String,
    pending: Pending,
}
impl Listener {
    pub fn bind(nonce: &str, sddl: String) -> Result<Self> {
        let name = pipe_name(nonce)?;
        let pending = Pending::new(create_instance(&name, &sddl, true)?)?;
        Ok(Self {
            name,
            sddl,
            pending,
        })
    }

    pub fn accept_for(&mut self, timeout: Duration) -> Result<Option<Stream>> {
        match self.pending.ready(timeout) {
            Ok(false) => return Ok(None),
            Ok(true) => {}
            Err(error)
                if matches!(
                    error.raw_os_error(),
                    Some(BROKEN_PIPE | NO_DATA | NOT_CONNECTED)
                ) =>
            {
                match Pending::new(create_instance(&self.name, &self.sddl, false)?) {
                    Ok(next) => self.pending = next,
                    Err(error)
                        if matches!(
                            error.raw_os_error(),
                            Some(NO_DATA | BROKEN_PIPE | NOT_CONNECTED)
                        ) => {}
                    Err(error) => return Err(error.into()),
                }
                return Ok(None);
            }
            Err(error) => return Err(error.into()),
        }
        // Keep an instance alive while opening the next one: no unowned name gap.
        let next = match Pending::new(create_instance(&self.name, &self.sddl, false)?) {
            Ok(next) => next,
            Err(error)
                if matches!(
                    error.raw_os_error(),
                    Some(NO_DATA | BROKEN_PIPE | NOT_CONNECTED)
                ) =>
            {
                return Ok(None)
            }
            Err(error) => return Err(error.into()),
        };
        let mut accepted = std::mem::replace(&mut self.pending, next);
        let handle = accepted
            .handle
            .take()
            .ok_or_else(|| io::Error::other("Accepted pipe missing"))?;
        Ok(Some(Stream::new(handle, true)))
    }

    pub fn accept(&mut self, deadline: Instant) -> Result<Stream> {
        loop {
            let remaining = deadline.saturating_duration_since(Instant::now());
            ensure!(!remaining.is_zero(), "Local pipe accept deadline expired");
            if let Some(stream) = self.accept_for(remaining.min(Duration::from_millis(100)))? {
                return Ok(stream);
            }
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
        ensure!(
            Instant::now() < deadline,
            "Local pipe connection deadline expired"
        );
        // Identification-level, dynamic SQOS. Explicit data/attribute rights
        // avoid accidentally granting FILE_CREATE_PIPE_INSTANCE.
        let handle = unsafe {
            CreateFileW(
                name.as_ptr(),
                0x0010_0183,
                0,
                std::ptr::null_mut(),
                3,
                OVERLAPPED_IO | 0x0015_0000,
                0,
            )
        };
        if handle != INVALID {
            return Ok(Stream::new(Owned(handle), false));
        }
        let error = io::Error::last_os_error();
        if error.raw_os_error() != Some(PIPE_BUSY) {
            return Err(error.into());
        }
        std::thread::sleep(POLL.min(deadline.saturating_duration_since(Instant::now())));
    }
}

// ReadFile/WriteFile with OVERLAPPED_IO may retain their borrowed buffers.
// This routine always waits for completion or cancels AND drains before
// returning, so neither the buffer nor OVERLAPPED/event can outlive the call.
fn perform_io(
    handle: Handle,
    timeout: Duration,
    start: impl FnOnce(*mut Overlapped) -> i32,
) -> io::Result<usize> {
    let signal = event()?;
    let mut operation = Overlapped::new(signal.0);
    if start(&mut operation) != 0 {
        return complete(handle, &mut operation, true).map(|count| count as usize);
    }
    let error = io::Error::last_os_error();
    if error.raw_os_error() != Some(IO_PENDING) {
        return Err(error);
    }
    // SAFETY: the signal and operation remain valid until completion below.
    let wait = unsafe { WaitForSingleObject(signal.0, wait_ms(timeout)) };
    if wait == WAIT_OBJECT {
        return complete(handle, &mut operation, true).map(|count| count as usize);
    }
    let wait_error = if wait == WAIT_TIMEOUT {
        io::Error::from(io::ErrorKind::TimedOut)
    } else {
        io::Error::last_os_error()
    };
    match cancel_and_drain(handle, &mut operation) {
        Ok(count) => Ok(count as usize),
        Err(error) if error.raw_os_error() == Some(OPERATION_ABORTED) => Err(wait_error),
        Err(error) => Err(error),
    }
}
impl Read for Stream {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        if buffer.is_empty() {
            return Ok(0);
        }
        let size = buffer.len().min(u32::MAX as usize) as u32;
        // SAFETY: perform_io drains the operation before returning, while the
        // caller's writable buffer and the owned handle are still valid.
        match perform_io(self.handle.0, self.read_timeout, |operation| unsafe {
            ReadFile(
                self.handle.0,
                buffer.as_mut_ptr().cast(),
                size,
                std::ptr::null_mut(),
                operation,
            )
        }) {
            Err(error)
                if matches!(
                    error.raw_os_error(),
                    Some(BROKEN_PIPE | NO_DATA | NOT_CONNECTED)
                ) =>
            {
                Ok(0)
            }
            result => result,
        }
    }
}
impl Write for Stream {
    fn write(&mut self, buffer: &[u8]) -> io::Result<usize> {
        if buffer.is_empty() {
            return Ok(0);
        }
        let size = buffer.len().min(u32::MAX as usize) as u32;
        // SAFETY: perform_io drains the operation before returning, while the
        // caller's buffer and the owned handle are still valid.
        perform_io(self.handle.0, self.write_timeout, |operation| unsafe {
            WriteFile(
                self.handle.0,
                buffer.as_ptr().cast(),
                size,
                std::ptr::null_mut(),
                operation,
            )
        })
    }
    fn flush(&mut self) -> io::Result<()> {
        // Writes enter the OS pipe buffer immediately. Application-level receipt
        // acknowledgement, not unbounded FlushFileBuffers, confirms consumption.
        Ok(())
    }
}

#[cfg(test)]
mod early_disconnect_tests {
    use super::*;
    #[test]
    fn client_closes_before_connect_named_pipe_is_armed() {
        let unique = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let nonce = format!("{:032x}{:032x}", unique, std::process::id());
        let name = pipe_name(&nonce).unwrap();
        // Test-only isolated endpoint: the runner's authenticated account
        // needs access without depending on the desktop binary's SID module.
        let sddl = "D:P(A;;GA;;;AU)";
        let handle = create_instance(&name, sddl, true).unwrap();
        let deadline = Instant::now() + Duration::from_secs(3);
        drop(connect(&nonce, deadline).unwrap());
        let pending = Pending::new(handle).unwrap();
        let mut listener = Listener {
            name,
            sddl: sddl.into(),
            pending,
        };
        let mut client = connect(&nonce, deadline).unwrap();
        let mut server = listener.accept(deadline).unwrap();
        client.write_all(b"ok").unwrap();
        let mut bytes = [0; 2];
        server.read_exact(&mut bytes).unwrap();
        assert_eq!(&bytes, b"ok");
    }
}
