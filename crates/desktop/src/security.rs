//! Local transport checks based on the live Windows TCP owner and process token.
use crate::win::{self, Handle, Owned};
use anyhow::{anyhow, ensure, Result};
use std::{
    ffi::c_void,
    net::{SocketAddr, TcpStream},
};

const TOKEN_QUERY: u32 = 8;
const PROCESS_QUERY_LIMITED_INFORMATION: u32 = 0x1000;
const SYNCHRONIZE: u32 = 0x0010_0000;
const TOKEN_USER: u32 = 1;
const TOKEN_SESSION_ID: u32 = 12;
const TOKEN_ELEVATION: u32 = 20;
const TOKEN_INTEGRITY_LEVEL: u32 = 25;
const TOKEN_IS_APP_CONTAINER: u32 = 29;
const MEDIUM_INTEGRITY: u32 = 0x2000;
const INSUFFICIENT_BUFFER: u32 = 122;
const TCP_ESTABLISHED: u32 = 5;

#[link(name = "kernel32")]
extern "system" {
    fn OpenProcess(access: u32, inherit: i32, pid: u32) -> Handle;
    fn WaitForSingleObject(handle: Handle, ms: u32) -> u32;
    fn GetCurrentThread() -> Handle;
}

#[link(name = "advapi32")]
extern "system" {
    fn OpenProcessToken(process: Handle, access: u32, token: *mut Handle) -> i32;
    fn GetTokenInformation(
        token: Handle,
        class: u32,
        buffer: *mut c_void,
        length: u32,
        needed: *mut u32,
    ) -> i32;
    fn IsTokenRestricted(token: Handle) -> i32;
    fn ImpersonateNamedPipeClient(pipe: Handle) -> i32;
    fn OpenThreadToken(thread: Handle, access: u32, as_self: i32, token: *mut Handle) -> i32;
    fn RevertToSelf() -> i32;
}

#[link(name = "iphlpapi")]
extern "system" {
    fn GetExtendedTcpTable(
        table: *mut c_void,
        size: *mut u32,
        order: i32,
        family: u32,
        class: u32,
        reserved: u32,
    ) -> u32;
}

#[derive(Debug, PartialEq, Eq)]
struct Context {
    user: Vec<u8>,
    session: u32,
    authentication: u64,
    integrity: u32,
    elevated: bool,
    restricted: bool,
    app_container: bool,
}

fn normal_runtime(context: &Context) -> bool {
    context.integrity == MEDIUM_INTEGRITY
        && !context.elevated
        && !context.restricted
        && !context.app_container
}

fn same_account(a: &Context, b: &Context) -> bool {
    a.user == b.user && a.session == b.session
}

fn authorized_context(a: &Context, b: &Context) -> bool {
    a == b && !a.restricted && !a.app_container
}

fn open_process(pid: u32) -> Result<Owned> {
    let process = Owned(unsafe {
        OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION | SYNCHRONIZE, 0, pid)
    });
    ensure!(process.0 != 0, "Process security identity unavailable");
    Ok(process)
}

fn process_live(process: &Owned) -> bool {
    unsafe { WaitForSingleObject(process.0, 0) == 258 }
}

fn token_field(token: Handle, class: u32) -> Result<u32> {
    let mut field = 0u32;
    let mut needed = 0;
    // SAFETY: the OS writes at most the supplied four-byte field.
    let ok = unsafe {
        GetTokenInformation(token, class, (&mut field as *mut u32).cast(), 4, &mut needed)
    };
    ensure!(ok != 0 && needed == 4, "Token field unavailable");
    Ok(field)
}

fn token_sid(token: Handle, class: u32) -> Result<Vec<u8>> {
    let mut needed = 0u32;
    // SAFETY: a null buffer with length zero requests the required size.
    unsafe {
        GetTokenInformation(token, class, std::ptr::null_mut(), 0, &mut needed);
    }
    ensure!((16..=65536).contains(&needed), "Invalid token SID buffer size");
    let mut buffer = vec![0usize; (needed as usize).div_ceil(std::mem::size_of::<usize>())];
    let capacity = (buffer.len() * std::mem::size_of::<usize>()) as u32;
    // SAFETY: the aligned buffer is writable for capacity bytes. Both supported
    // token structures start with a SID pointer into that buffer.
    let ok = unsafe {
        GetTokenInformation(token, class, buffer.as_mut_ptr().cast(), capacity, &mut needed)
    };
    ensure!(ok != 0 && needed <= capacity, "Token SID unavailable");
    let start = buffer.as_ptr() as usize;
    let end = start + needed as usize;
    let sid = buffer[0];
    ensure!(
        sid >= start && sid.checked_add(8).is_some_and(|p| p <= end),
        "Invalid token SID pointer"
    );
    // SAFETY: the eight-byte SID header was bounds checked against the live buffer.
    let header = unsafe { std::slice::from_raw_parts(sid as *const u8, 8) };
    let len = 8 + usize::from(header[1]) * 4;
    ensure!(
        header[0] == 1 && header[1] <= 15 && sid.checked_add(len).is_some_and(|p| p <= end),
        "Invalid token SID length"
    );
    // SAFETY: the complete SID has been bounds checked and is copied before buffer drop.
    Ok(unsafe { std::slice::from_raw_parts(sid as *const u8, len) }.to_vec())
}

fn context(process: &Owned) -> Result<Context> {
    let mut handle = 0;
    // SAFETY: process is an owned live handle and handle is writable.
    let ok = unsafe { OpenProcessToken(process.0, TOKEN_QUERY, &mut handle) };
    ensure!(ok != 0 && handle != 0, "Process token unavailable");
    let token = Owned(handle);
    token_context(token.0)
}

fn authentication_id(token: Handle) -> Result<u64> {
    // TOKEN_STATISTICS starts with TokenId and AuthenticationId, both LUIDs.
    let mut stats = [0u64; 8];
    let mut needed = 0;
    let ok = unsafe {
        GetTokenInformation(token, 10, stats.as_mut_ptr().cast(), 64, &mut needed)
    };
    ensure!(ok != 0 && (16..=64).contains(&needed), "Token logon identity unavailable");
    Ok(stats[1])
}

fn token_context(token: Handle) -> Result<Context> {
    let integrity = token_sid(token, TOKEN_INTEGRITY_LEVEL)?;
    ensure!(
        integrity.len() == 12 && integrity[..8] == [1, 1, 0, 0, 0, 0, 0, 16],
        "Invalid mandatory integrity SID"
    );
    Ok(Context {
        user: token_sid(token, TOKEN_USER)?,
        session: token_field(token, TOKEN_SESSION_ID)?,
        authentication: authentication_id(token)?,
        integrity: u32::from_le_bytes(integrity[8..12].try_into()?),
        elevated: token_field(token, TOKEN_ELEVATION)? != 0,
        restricted: unsafe { IsTokenRestricted(token) != 0 },
        app_container: token_field(token, TOKEN_IS_APP_CONTAINER)? != 0,
    })
}

pub fn require_normal_runtime() -> Result<()> {
    let own = open_process(std::process::id())?;
    ensure!(
        normal_runtime(&context(&own)?),
        "DeskImpulse must run as a normal, non-elevated desktop application"
    );
    Ok(())
}

pub fn same_user_session(pid: u32, birth: u64) -> Result<bool> {
    let own = open_process(std::process::id())?;
    let peer = open_process(pid)?;
    Ok(win::process_birth(peer.0) == Some(birth)
        && process_live(&peer)
        && same_account(&context(&own)?, &context(&peer)?)
        && process_live(&peer))
}

fn owner_from_rows(rows: &[u32], local: SocketAddr, remote: SocketAddr) -> Result<u32> {
    let (SocketAddr::V4(local), SocketAddr::V4(remote)) = (local, remote) else {
        return Err(anyhow!("Non-IPv4 local transport"));
    };
    ensure!(
        local.ip().is_loopback() && remote.ip().is_loopback(),
        "Non-loopback transport"
    );
    let local_address = u32::from_ne_bytes(local.ip().octets());
    let remote_address = u32::from_ne_bytes(remote.ip().octets());
    let mut matches = rows.chunks_exact(6).filter(|row| {
        row[0] == TCP_ESTABLISHED
            && row[1] == remote_address
            && u16::from_be(row[2] as u16) == remote.port()
            && row[3] == local_address
            && u16::from_be(row[4] as u16) == local.port()
            && row[5] != 0
    });
    let owner = matches
        .next()
        .ok_or_else(|| anyhow!("TCP peer owner unavailable"))?[5];
    ensure!(matches.next().is_none(), "Ambiguous TCP peer owner");
    Ok(owner)
}

fn tcp_owner(socket: &TcpStream) -> Result<u32> {
    let local = socket.local_addr()?;
    let remote = socket.peer_addr()?;
    let mut needed = 0u32;
    // AF_INET=2, TCP_TABLE_OWNER_PID_ALL=5. The table contains one DWORD count
    // followed by six DWORDs per IPv4 owner row.
    // SAFETY: size query has a null buffer and a valid size pointer.
    let status = unsafe {
        GetExtendedTcpTable(std::ptr::null_mut(), &mut needed, 0, 2, 5, 0)
    };
    ensure!(status == INSUFFICIENT_BUFFER, "TCP owner table unavailable");
    for _ in 0..3 {
        ensure!((4..=8 * 1024 * 1024).contains(&needed), "Invalid TCP table size");
        let mut buffer = vec![0u32; (needed as usize).div_ceil(4)];
        let mut capacity = (buffer.len() * 4) as u32;
        // SAFETY: the DWORD-aligned buffer is writable for capacity bytes.
        let status = unsafe {
            GetExtendedTcpTable(buffer.as_mut_ptr().cast(), &mut capacity, 0, 2, 5, 0)
        };
        if status == INSUFFICIENT_BUFFER {
            needed = capacity;
            continue;
        }
        ensure!(status == 0, "TCP owner lookup failed");
        let count = buffer[0] as usize;
        let end = count
            .checked_mul(6)
            .and_then(|n| n.checked_add(1))
            .ok_or_else(|| anyhow!("Invalid TCP owner row count"))?;
        ensure!(end <= buffer.len(), "Truncated TCP owner table");
        return owner_from_rows(&buffer[1..end], local, remote);
    }
    Err(anyhow!("TCP owner table changed repeatedly"))
}

fn authorized_probe_context(own: &Context, peer: &Context, elevated: bool) -> bool {
    normal_runtime(own)
        && same_account(own, peer)
        && !peer.restricted
        && !peer.app_container
        && peer.elevated == elevated
        && if elevated {
            peer.integrity == 0x3000
        } else {
            normal_runtime(peer)
        }
}

pub fn verify_terminal_peer(socket: &TcpStream, elevated: bool) -> Result<()> {
    let pid = tcp_owner(socket)?;
    let own = open_process(std::process::id())?;
    let peer = open_process(pid)?;
    let expected = std::env::current_exe()?.with_file_name(crate::terminal_protocol::PROBE_NAME);
    let image = win::process_image(peer.0)
        .ok_or_else(|| anyhow!("Terminal helper image unavailable"))?;
    ensure!(
        std::fs::canonicalize(image)? == std::fs::canonicalize(expected)?
            && process_live(&peer)
            && authorized_probe_context(&context(&own)?, &context(&peer)?, elevated),
        "Terminal helper identity or privilege mismatch"
    );
    ensure!(
        tcp_owner(socket)? == pid && process_live(&peer),
        "Terminal helper connection owner changed"
    );
    Ok(())
}

pub fn local_pipe_acl() -> Result<String> {
    let own = context(&open_process(std::process::id())?)?;
    let sid = &own.user;
    let authority = sid[2..8].iter().fold(0u64, |acc, &b| (acc << 8) | u64::from(b));
    let mut text = format!("S-1-{authority}");
    for part in sid[8..].chunks_exact(4) {
        text.push_str(&format!("-{}", u32::from_le_bytes(part.try_into()?)));
    }
    // Only the current account has access. The OS also rejects remote clients;
    // effective token, logon session and integrity are checked after reading.
    Ok(format!("D:P(A;;GA;;;{text})"))
}

fn effective_pipe_context(pipe: &desk_impulse::pipe::Stream) -> Result<Context> {
    ensure!(pipe.is_server(), "Only a server can inspect the client token");
    // Impersonation must follow a successful read from this exact pipe.
    // The client requested identification-level SQOS.
    ensure!(unsafe { ImpersonateNamedPipeClient(pipe.handle()) } != 0,
        "Cannot identify local pipe client");
    let mut handle = 0;
    let opened = unsafe { OpenThreadToken(GetCurrentThread(), TOKEN_QUERY, 1, &mut handle) };
    // Never return to application logic under a client token.
    if unsafe { RevertToSelf() } == 0 {
        std::process::abort();
    }
    ensure!(opened != 0 && handle != 0, "Client effective token unavailable");
    let token = Owned(handle);
    ensure!((1..=3).contains(&token_field(token.0, 9)?), "Anonymous pipe client");
    token_context(token.0)
}

pub fn verify_pipe_client(pipe: &desk_impulse::pipe::Stream) -> Result<()> {
    let pid = pipe.peer_pid()?;
    let own = context(&open_process(std::process::id())?)?;
    let peer = open_process(pid)?;
    let primary = context(&peer)?;
    let effective = effective_pipe_context(pipe)?;
    ensure!(
        authorized_context(&own, &primary)
            && authorized_context(&primary, &effective)
            && pipe.peer_pid()? == pid
            && process_live(&peer),
        "Local pipe client security context mismatch"
    );
    Ok(())
}

pub fn verify_pipe_server(pipe: &desk_impulse::pipe::Stream, expected: (u32, u64)) -> Result<()> {
    ensure!(!pipe.is_server(), "Expected client pipe handle");
    let pid = pipe.peer_pid()?;
    let peer = open_process(pid)?;
    let own = context(&open_process(std::process::id())?)?;
    ensure!(
        pid == expected.0
            && win::process_birth(peer.0) == Some(expected.1)
            && authorized_context(&own, &context(&peer)?)
            && pipe.peer_pid()? == pid
            && process_live(&peer),
        "Local pipe server identity mismatch"
    );
    Ok(())
}

#[cfg(test)]
fn verify_local_peer(socket: &TcpStream, expected: Option<(u32, u64)>) -> Result<()> {
    let pid = tcp_owner(socket)?;
    let own = open_process(std::process::id())?;
    let peer = open_process(pid)?;
    let birth = win::process_birth(peer.0)
        .ok_or_else(|| anyhow!("TCP peer process birth unavailable"))?;
    ensure!(
        expected.is_none_or(|identity| identity == (pid, birth))
            && process_live(&peer)
            && authorized_context(&context(&own)?, &context(&peer)?),
        "Local transport security context mismatch"
    );
    ensure!(
        tcp_owner(socket)? == pid && process_live(&peer),
        "Local transport owner changed"
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;

    fn medium() -> Context {
        Context {
            user: vec![1, 2, 3],
            session: 7,
            authentication: 42,
            integrity: MEDIUM_INTEGRITY,
            elevated: false,
            restricted: false,
            app_container: false,
        }
    }

    #[test]
    fn rejects_other_accounts_sessions_and_privilege_boundaries() {
        let own = medium();
        assert!(authorized_context(&own, &medium()));
        let mut peer = medium();
        peer.user.push(4);
        assert!(!authorized_context(&own, &peer));
        peer = medium();
        peer.session += 1;
        assert!(!authorized_context(&own, &peer));
        peer = medium();
        peer.authentication += 1;
        assert!(!authorized_context(&own, &peer));
        peer = medium();
        peer.integrity = 0x1000;
        assert!(!authorized_context(&own, &peer));
        peer = medium();
        peer.elevated = true;
        assert!(!authorized_context(&own, &peer));
        assert!(!authorized_context(&peer, &own));
        assert!(!normal_runtime(&peer));
        assert!(normal_runtime(&own));
        peer = medium();
        peer.restricted = true;
        assert!(!authorized_context(&own, &peer));
        peer = medium();
        peer.app_container = true;
        assert!(!authorized_context(&own, &peer));
    }

    #[test]
    fn terminal_helper_must_match_requested_privilege_and_account() {
        let own = medium();
        let mut peer = medium();
        assert!(authorized_probe_context(&own, &peer, false));
        assert!(!authorized_probe_context(&own, &peer, true));
        peer.elevated = true;
        peer.integrity = 0x3000;
        assert!(authorized_probe_context(&own, &peer, true));
        assert!(!authorized_probe_context(&own, &peer, false));
        peer.session += 1;
        assert!(!authorized_probe_context(&own, &peer, true));
        peer.session = own.session;
        peer.restricted = true;
        assert!(!authorized_probe_context(&own, &peer, true));
    }

    #[test]
    fn tcp_owner_requires_exact_reversed_tuple_and_unique_established_row() {
        let local = "127.0.0.1:1234".parse().unwrap();
        let remote = "127.0.0.1:4321".parse().unwrap();
        let ip = u32::from_ne_bytes([127, 0, 0, 1]);
        let row = [5, ip, u32::from(4321u16.to_be()), ip, u32::from(1234u16.to_be()), 42];
        assert_eq!(owner_from_rows(&row, local, remote).unwrap(), 42);
        assert!(owner_from_rows(&row, remote, local).is_err());
        assert!(owner_from_rows(&[row, row].concat(), local, remote).is_err());
        let mut closed = row;
        closed[0] = 8;
        assert!(owner_from_rows(&closed, local, remote).is_err());
    }

    #[test]
    fn live_loopback_lookup_observes_actual_process_in_both_directions() {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let client = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        let (server, _) = listener.accept().unwrap();
        let pid = std::process::id();
        assert_eq!(tcp_owner(&client).unwrap(), pid);
        assert_eq!(tcp_owner(&server).unwrap(), pid);
        let birth = win::process_started(pid).unwrap();
        assert!(same_user_session(pid, birth).unwrap());
        assert!(!same_user_session(pid, birth.wrapping_add(1)).unwrap());
        let own = context(&open_process(pid).unwrap()).unwrap();
        if authorized_context(&own, &own) {
            assert!(verify_local_peer(&server, Some((pid, birth))).is_ok());
        } else {
            assert!(verify_local_peer(&server, Some((pid, birth))).is_err());
        }
        assert!(verify_local_peer(&server, Some((pid, birth.wrapping_add(1)))).is_err());
    }
}

#[cfg(test)]
mod pipe_identity_tests {
    use super::*;
    use desk_impulse::pipe;
    use std::{io::{Read, Write}, time::{Duration, Instant}};

    #[test]
    fn actual_pipe_effective_token_and_server_birth_are_verified() {
        let nonce = crate::bridge::token().unwrap();
        let mut listener = pipe::Listener::bind(&nonce, local_pipe_acl().unwrap()).unwrap();
        let deadline = Instant::now() + Duration::from_secs(3);
        let mut client = pipe::connect(&nonce, deadline).unwrap();
        let mut server = listener.accept(deadline).unwrap();
        let pid = std::process::id();
        let birth = win::process_started(pid).unwrap();
        assert!(verify_pipe_server(&client, (pid, birth)).is_ok());
        assert!(verify_pipe_server(&client, (pid, birth.wrapping_add(1))).is_err());
        client.write_all(b"x").unwrap();
        let mut byte = [0];
        server.read_exact(&mut byte).unwrap();
        assert_eq!(byte, *b"x");
        assert!(verify_pipe_client(&server).is_ok());
        assert!(verify_pipe_client(&client).is_err());
    }
}
