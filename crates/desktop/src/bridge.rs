//! Chrome native messaging over authenticated local Windows named pipes.
use anyhow::{anyhow, bail, ensure, Result};
use desk_impulse::pipe;
use desk_impulse_core::{engine::Control, *};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
#[cfg(test)]
use std::net::TcpListener;
#[cfg(test)]
use std::net::TcpStream;
use std::{
    fs,
    io::{self, Read, Write},
    os::windows::{
        fs::{MetadataExt, OpenOptionsExt},
        io::AsRawHandle,
    },
    path::PathBuf,
    sync::mpsc,
    time::{Duration, Instant},
};
pub(crate) const MAX: usize = 1024 * 1024;
const PIPE_PROTOCOL: u8 = 2;
#[link(name = "bcrypt")]
extern "system" {
    fn BCryptGenRandom(alg: isize, buf: *mut u8, len: u32, flags: u32) -> i32;
}
pub fn token() -> Result<String> {
    let mut b = [0u8; 32];
    ensure!(
        unsafe { BCryptGenRandom(0, b.as_mut_ptr(), 32, 2) } >= 0,
        "Random source unavailable"
    );
    Ok(b.iter().map(|x| format!("{x:02x}")).collect())
}
pub fn user_dir() -> Result<PathBuf> {
    let p = PathBuf::from(
        std::env::var_os("LOCALAPPDATA").ok_or_else(|| anyhow!("LocalAppData unavailable"))?,
    )
    .join("DeskImpulse");
    fs::create_dir_all(&p)?;
    Ok(p)
}
pub fn ipc_dir() -> Result<PathBuf> {
    let root = user_dir()?.join("ipc").join(crate::security::namespace()?);
    fs::create_dir_all(&root)?;
    Ok(root)
}
fn dir() -> Result<PathBuf> {
    let d = ipc_dir()?.join("bridge");
    fs::create_dir_all(&d)?;
    Ok(d)
}
fn safe_id(s: &str) -> bool {
    !s.is_empty() && s.len() <= 80 && s.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-')
}
#[derive(Serialize, Deserialize, Clone)]
pub struct Endpoint {
    #[serde(default)]
    protocol: u8,
    #[serde(default, skip_serializing_if = "legacy_port_absent")]
    port: u16,
    pub token: String,
    pub profile: String,
    pub pid: u32,
    pub started: u64,
    #[serde(default)]
    paged_inventory: bool,
}
fn legacy_port_absent(port: &u16) -> bool {
    *port == 0
}
impl Endpoint {
    pub fn new(profile: String) -> Result<Self> {
        let pid = std::process::id();
        let started = crate::win::process_started(pid)
            .ok_or_else(|| anyhow!("Current process identity unavailable"))?;
        Ok(Self {
            protocol: PIPE_PROTOCOL,
            port: 0,
            token: token()?,
            profile,
            pid,
            started,
            paged_inventory: false,
        })
    }
    pub fn enable_paged_inventory(&mut self) {
        self.paged_inventory = true;
    }

    pub fn supports_paged_inventory(&self) -> bool {
        self.paged_inventory
    }

    fn valid_descriptor(&self) -> bool {
        self.pid != 0
            && ((self.protocol == PIPE_PROTOCOL && self.port == 0)
                || (self.protocol == 0 && self.port != 0))
            && self.started != 0
            && safe_id(&self.profile)
            && self.token.len() == 64
            && self.token.bytes().all(|b| b.is_ascii_hexdigit())
    }
    fn checked_live(&self) -> Result<bool> {
        ensure!(self.valid_descriptor(), "Invalid endpoint identity");
        Ok(crate::win::live_process_birth(self.pid)? == Some(self.started))
    }
    fn live(&self) -> bool {
        self.protocol == PIPE_PROTOCOL && self.checked_live().unwrap_or(false)
    }
    fn require_pipe(&self) -> Result<()> {
        ensure!(
            self.protocol == PIPE_PROTOCOL && self.valid_descriptor(),
            "Legacy local endpoint; restart DeskImpulse and Chrome companion"
        );
        Ok(())
    }
}
pub fn publish_endpoint(path: &std::path::Path, endpoint: &Endpoint) -> Result<()> {
    let temp = path.with_extension(format!("{}.tmp", token()?));
    let mut file = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&temp)?;
    let written = file
        .write_all(&serde_json::to_vec(endpoint)?)
        .and_then(|_| file.sync_all());
    drop(file);
    let result = written
        .map_err(anyhow::Error::from)
        .and_then(|_| crate::win::atomic_replace(&temp, path));
    let cleanup = remove_if_present(&temp);
    result.and(cleanup)
}
fn read_descriptor(path: &std::path::Path) -> Result<Endpoint> {
    let file = fs::OpenOptions::new()
        .read(true)
        .custom_flags(0x0020_0000) // FILE_FLAG_OPEN_REPARSE_POINT
        .open(path)?;
    descriptor_from_file(&file)
}
fn descriptor_from_file(file: &fs::File) -> Result<Endpoint> {
    let meta = file.metadata()?;
    ensure!(
        meta.is_file() && meta.file_attributes() & 0x400 == 0 && meta.len() <= 4096,
        "Invalid endpoint file"
    );
    let mut bytes = Vec::new();
    file.take(4097).read_to_end(&mut bytes)?;
    ensure!(bytes.len() <= 4096, "Endpoint file too large");
    let endpoint: Endpoint = serde_json::from_slice(&bytes)?;
    ensure!(endpoint.valid_descriptor(), "Invalid endpoint identity");
    Ok(endpoint)
}
pub fn read_endpoint(path: &std::path::Path) -> Result<Endpoint> {
    let endpoint = read_descriptor(path)?;
    ensure!(endpoint.checked_live()?, "Endpoint is stale");
    endpoint.require_pipe()?;
    Ok(endpoint)
}
fn endpoints() -> Result<Vec<Endpoint>> {
    endpoints_in(&dir()?)
}
fn endpoints_in(root: &std::path::Path) -> Result<Vec<Endpoint>> {
    let mut list = Vec::new();
    for (index, entry) in fs::read_dir(root)?.enumerate() {
        ensure!(
            index < 1024,
            "Too many browser endpoint descriptors; inventory incomplete"
        );
        let ent = entry?;
        if ent.path().extension().and_then(|x| x.to_str()) != Some("json") {
            continue;
        }
        let path = ent.path();
        let endpoint = match read_descriptor(&path) {
            Ok(endpoint) => endpoint,
            Err(error)
                if error
                    .downcast_ref::<io::Error>()
                    .is_some_and(|e| e.kind() == io::ErrorKind::NotFound) =>
            {
                continue
            }
            Err(error) => return Err(error),
        };
        if endpoint.checked_live()? {
            endpoint.require_pipe()?;
            ensure!(list.len() < 128, "Too many live browser endpoints");
            list.push(endpoint);
        } else if let Some(live) = prune_stale_descriptor(&path)? {
            live.require_pipe()?;
            ensure!(list.len() < 128, "Too many live browser endpoints");
            list.push(live);
        }
    }
    list.sort_by(|a, b| (&a.profile, &a.token).cmp(&(&b.profile, &b.token)));
    list.dedup_by(|a, b| {
        a.protocol == b.protocol
            && a.pid == b.pid
            && a.started == b.started
            && a.token == b.token
            && a.profile == b.profile
    });
    Ok(list)
}
#[link(name = "kernel32")]
extern "system" {
    fn SetFileInformationByHandle(
        file: *mut std::ffi::c_void,
        class: u32,
        info: *const std::ffi::c_void,
        len: u32,
    ) -> i32;
}

// DELETE access plus no write/delete sharing protects the exact descriptor while
// it is re-read. Disposition is set on that handle, never on a reused pathname.
fn prune_stale_descriptor(path: &std::path::Path) -> Result<Option<Endpoint>> {
    let file = match fs::OpenOptions::new()
        .access_mode(0x8001_0000)
        .share_mode(1)
        .custom_flags(0x0020_0000)
        .open(path)
    {
        Ok(file) => file,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e.into()),
    };
    let endpoint = descriptor_from_file(&file)?;
    if endpoint.checked_live()? {
        return Ok(Some(endpoint));
    }
    let delete = 1u8;
    // SAFETY: the live file handle has DELETE access; FileDispositionInfo
    // accepts a one-byte BOOLEAN read synchronously by the OS.
    let ok = unsafe {
        SetFileInformationByHandle(file.as_raw_handle(), 4, (&delete as *const u8).cast(), 1)
    };
    if ok == 0 {
        return Err(io::Error::last_os_error().into());
    }
    Ok(None)
}
pub fn send(e: &Endpoint, body: Value, timeout: Duration) -> Result<Value> {
    send_inner(e, body, Instant::now() + timeout, None)
}
fn send_inner(
    e: &Endpoint,
    body: Value,
    deadline: Instant,
    control: Option<&Control<'_>>,
) -> Result<Value> {
    if let Some(c) = control {
        c.check().map_err(|s| anyhow!("{s:?}"))?;
    }
    let timeout = deadline.saturating_duration_since(Instant::now());
    ensure!(!timeout.is_zero(), "Bridge deadline expired");
    e.require_pipe()?;
    let connect_deadline = Instant::now()
        + timeout.min(Duration::from_millis(if control.is_some() {
            500
        } else {
            2000
        }));
    let mut socket = pipe::connect(&e.token, connect_deadline)?;
    crate::security::verify_pipe_server(&socket, (e.pid, e.started))?;
    let tracked = body["tracked_mutation"] == true;
    let request = json!({"token":e.token,"body":body});
    // Serialization and authentication are preflight; after starting the
    // write, a lost response cannot establish that no external mutation ran.
    if tracked {
        bounded_json(&request, MAX - 1)?;
    }
    let result = (|| {
        write_socket_frame(&mut socket, &request, deadline, control)?;
        let reply = read_socket_frame(&mut socket, deadline, control, MAX)?;
        ensure!(
            reply["token"].as_str() == Some(e.token.as_str()),
            "Invalid bridge authentication"
        );
        finish_response(reply, || {
            let ack_deadline = deadline.min(Instant::now() + Duration::from_millis(50));
            write_socket_frame(&mut socket, &json!({"ack": e.token}), ack_deadline, control)
        })
    })();
    if tracked {
        result.map_err(|_| BrowserMutationUnknown.into())
    } else {
        result
    }
}
fn finish_response(reply: Value, acknowledge: impl FnOnce() -> Result<()>) -> Result<Value> {
    ensure!(reply["ok"].is_boolean(), "Invalid bridge response");
    // The authenticated outcome is established before transport acknowledgement.
    if let Err(error) = acknowledge() {
        eprintln!("DeskImpulse response acknowledgement failed: {}", error);
    }
    ensure!(
        reply["ok"].as_bool() == Some(true),
        "Browser rejected action: {}",
        reply["error"].as_str().unwrap_or("unknown error")
    );
    Ok(reply["result"].clone())
}

fn send_control(e: &Endpoint, mut body: Value, c: &Control<'_>) -> Result<Value> {
    c.check().map_err(|s| anyhow!("{s:?}"))?;
    let remaining = c
        .deadline
        .saturating_duration_since(Instant::now())
        .min(Duration::from_secs(12));
    ensure!(!remaining.is_zero(), "Bridge deadline expired");
    ensure!(e.live(), "Browser endpoint is stale or invalid");
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)?
        .as_millis() as u64;
    body["expires_at_ms"] = json!(now.saturating_add(remaining.as_millis() as u64));
    // A verified response remains evidence even when its ACK failed.
    // The engine still enforces the action deadline, and every subsequent
    // request rechecks cancellation before performing any mutation.
    send_inner(e, body, Instant::now() + remaining, Some(c))
}
struct Inventory {
    profiles: Vec<(Endpoint, Vec<TabId>)>,
    complete: bool,
}
fn browser_inventory(endpoint: &Endpoint, c: &Control<'_>) -> Result<Vec<TabId>> {
    if !endpoint.paged_inventory {
        return Ok(serde_json::from_value(send_control(
            endpoint,
            json!({"op":"list"}),
            c,
        )?)?);
    }
    let mut snapshot: Option<String> = None;
    let mut offset = 0usize;
    let mut data = String::new();
    loop {
        let page = send_control(
            endpoint,
            json!({"op":"list_page","snapshot":snapshot,"offset":offset}),
            c,
        )?;
        let id = page["snapshot"]
            .as_str()
            .filter(|s| safe_id(s))
            .ok_or_else(|| anyhow!("Invalid inventory snapshot ID"))?;
        ensure!(
            snapshot.as_deref().is_none_or(|previous| previous == id),
            "Inventory snapshot changed"
        );
        ensure!(
            page["offset"].as_u64() == Some(offset as u64),
            "Inventory page offset changed"
        );
        let chunk = page["chunk"]
            .as_str()
            .ok_or_else(|| anyhow!("Invalid inventory page"))?;
        let length = chunk.encode_utf16().count();
        ensure!(
            length > 0
                && length <= 65536
                && data.len().saturating_add(chunk.len()) <= 32 * 1024 * 1024,
            "Inventory page or aggregate exceeds limits"
        );
        offset += length;
        ensure!(
            page["next"].as_u64() == Some(offset as u64),
            "Invalid inventory continuation"
        );
        data.push_str(chunk);
        match page["done"].as_bool() {
            Some(true) => return Ok(serde_json::from_str(&data)?),
            Some(false) => snapshot = Some(id.to_owned()),
            None => bail!("Invalid inventory completion flag"),
        }
    }
}
fn inventory(es: &[Endpoint], profile: Option<&str>, c: &Control<'_>) -> Result<Inventory> {
    let mut found = Inventory {
        profiles: Vec::new(),
        complete: true,
    };
    let mut total = 0usize;
    let mut total_bytes = 0usize;
    for e in es.iter().filter(|e| profile.is_none_or(|p| p == e.profile)) {
        c.check().map_err(|s| anyhow!("{s:?}"))?;
        match browser_inventory(e, c) {
            Ok(tabs) => {
                ensure!(
                    tabs.iter().all(|t| t.profile == e.profile
                        && safe_id(&t.session)
                        && t.tab >= 0
                        && t.window >= 0),
                    "Invalid browser inventory identity"
                );
                let mut identities = std::collections::HashSet::new();
                let session = tabs.first().map(|tab| tab.session.as_str());
                for tab in &tabs {
                    ensure!(
                        Some(tab.session.as_str()) == session && identities.insert(tab.tab),
                        "Browser inventory has inconsistent session or duplicate tab identity"
                    );
                    total_bytes = total_bytes.saturating_add(
                        tab.profile.len() + tab.session.len() + tab.url.len() + 128,
                    );
                }
                total = total.saturating_add(tabs.len());
                ensure!(
                    total <= 4096 && total_bytes <= 32 * 1024 * 1024,
                    "Browser inventory exceeds supported size"
                );
                found.profiles.push((e.clone(), tabs));
            }
            Err(_) => found.complete = false,
        }
    }
    c.check().map_err(|s| anyhow!("{s:?}"))?;
    ensure!(
        !found.profiles.is_empty(),
        "Chrome bridge disconnected. Load the extension and register its native host."
    );
    Ok(found)
}
pub fn tabs(c: &Control<'_>) -> Result<Vec<TabId>> {
    let scanned = inventory(&endpoints()?, None, c)?;
    ensure!(scanned.complete, "Browser inventory is incomplete");
    let mut tabs: Vec<_> = scanned
        .profiles
        .into_iter()
        .flat_map(|(_, tabs)| tabs)
        .collect();
    tabs.sort_by(|a, b| {
        (&a.profile, &a.session, a.window, a.tab).cmp(&(&b.profile, &b.session, b.window, b.tab))
    });
    tabs.dedup_by(|a, b| {
        a.profile == b.profile && a.session == b.session && a.window == b.window && a.tab == b.tab
    });
    Ok(tabs)
}
pub fn action(
    url: &str,
    profile: Option<&str>,
    mode: &BrowserMode,
    fallback: &BrowserMode,
    selected: Option<&TabId>,
    c: &Control<'_>,
) -> Result<(TabId, Endpoint)> {
    ensure!(valid_web_url(url), "Invalid browser URL");
    let es = endpoints()?;
    action_from_endpoints(&es, url, profile, mode, fallback, selected, c)
}
#[derive(Debug)]
pub struct BrowserMutationUnknown;
impl std::fmt::Display for BrowserMutationUnknown {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Browser mutation may have occurred; verify before repeating")
    }
}
impl std::error::Error for BrowserMutationUnknown {}

fn send_mutation(endpoint: &Endpoint, mut body: Value, c: &Control<'_>) -> Result<TabId> {
    c.check().map_err(|status| anyhow!("{status:?}"))?;
    body["tracked_mutation"] = json!(true);
    decode_mutation(send_control(endpoint, body, c)?)
}

fn decode_mutation(response: Value) -> Result<TabId> {
    let value = match response["phase"].as_str() {
        Some("observed") => response["tab"].clone(),
        Some("rejected") => bail!("Browser mutation rejected before issuance"),
        Some(_) => return Err(BrowserMutationUnknown.into()),
        None if response.get("phase").is_none() => response,
        None => return Err(BrowserMutationUnknown.into()),
    };
    serde_json::from_value(value).map_err(|_| BrowserMutationUnknown.into())
}
fn action_from_endpoints(
    es: &[Endpoint],
    url: &str,
    profile: Option<&str>,
    mode: &BrowserMode,
    fallback: &BrowserMode,
    selected: Option<&TabId>,
    c: &Control<'_>,
) -> Result<(TabId, Endpoint)> {
    if let Some(profile) = profile.filter(|_| selected.is_none()) {
        ensure!(
            es.iter().filter(|e| e.profile == profile).count() <= 1,
            "Chrome profile identity is ambiguous"
        );
    }
    ensure!(
        selected.is_none() || matches!(mode, BrowserMode::FocusOnly | BrowserMode::FocusOrOpen),
        "Pinned tab requires a focus policy"
    );
    let mut selected_endpoint = None;
    if selected.is_some() || matches!(mode, BrowserMode::FocusOnly | BrowserMode::FocusOrOpen) {
        let scanned = inventory(es, selected.map(|s| s.profile.as_str()).or(profile), c)?;
        ensure!(
            scanned.complete,
            "Cannot choose an exact tab; browser inventory is incomplete"
        );
        let mut candidates: Vec<_> = scanned
            .profiles
            .iter()
            .flat_map(|(e, tabs)| tabs.iter().map(move |t| (e, t)))
            .filter(|(_, t)| {
                exact_url(&t.url, url)
                    && selected.is_none_or(|s| {
                        t.profile == s.profile
                            && t.session == s.session
                            && t.window == s.window
                            && t.tab == s.tab
                    })
            })
            .collect();
        candidates.sort_by(|(ea, a), (eb, b)| {
            (&a.profile, &a.session, a.window, a.tab, &ea.token)
                .cmp(&(&b.profile, &b.session, b.window, b.tab, &eb.token))
        });
        if selected.is_some() {
            ensure!(
                candidates.len() <= 1,
                "Pinned browser tab identity is ambiguous"
            );
        }
        if let Some(&(e, t)) = candidates.first() {
            let result = send_mutation(
                e,
                json!({"op":"focus","tab":t.tab,"window":t.window,"url":t.url,"session":t.session}),
                c,
            )?;
            if !(result.profile == t.profile
                && result.session == t.session
                && result.tab == t.tab
                && result.window == t.window
                && exact_url(&result.url, &t.url))
            {
                return Err(BrowserMutationUnknown.into());
            }
            return Ok((result, e.clone()));
        }
        ensure!(
            selected.is_none() && *mode != BrowserMode::FocusOnly,
            "Exact browser tab not found"
        );
        selected_endpoint = es.iter().find(|e| {
            scanned.profiles.iter().any(|(live, _)| {
                live.token == e.token && live.pid == e.pid && live.started == e.started
            })
        });
    }
    for e in es {
        if selected_endpoint.is_some() {
            break;
        }
        c.check().map_err(|s| anyhow!("{s:?}"))?;
        if profile.is_none_or(|p| p == e.profile)
            && send_control(e, json!({"op":"ping"}), c).is_ok()
        {
            selected_endpoint = Some(e);
            break;
        }
    }
    let e =
        selected_endpoint.ok_or_else(|| anyhow!("Requested Chrome profile is not connected"))?;
    let mode = if *mode == BrowserMode::FocusOrOpen {
        fallback
    } else {
        mode
    };
    let op = match mode {
        BrowserMode::NewTab => "new_tab",
        BrowserMode::NewWindow => "new_window",
        BrowserMode::ReplaceTab => "replace",
        _ => bail!("Unsupported browser operation"),
    };
    let result = send_mutation(e, json!({"op":op,"url":url}), c)?;
    if !(result.profile == e.profile
        && safe_id(&result.session)
        && result.tab >= 0
        && result.window >= 0
        && exact_url(&result.url, url))
    {
        return Err(BrowserMutationUnknown.into());
    }
    Ok((result, e.clone()))
}
#[derive(Serialize)]
pub struct BrowserPlacement<'a> {
    pub displays: &'a [Display],
    pub target: Option<&'a str>,
    pub cursor: Option<[i32; 2]>,
    pub size: Option<[i32; 2]>,
    pub center: bool,
}
pub fn place(e: &Endpoint, tab: &TabId, p: BrowserPlacement<'_>, c: &Control<'_>) -> Result<TabId> {
    let result = send_mutation(
        e,
        json!({"op":"place","tab":tab.tab,"window":tab.window,"url":tab.url,"session":tab.session,"placement":p}),
        c,
    )?;
    if !(result.profile == tab.profile
        && result.session == tab.session
        && result.tab == tab.tab
        && result.window == tab.window
        && exact_url(&result.url, &tab.url)
        && result.focused)
    {
        return Err(BrowserMutationUnknown.into());
    }
    Ok(result)
}
#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct BrowserLayoutSnapshot {
    pub tab: TabId,
    pub bounds: desk_impulse_core::geometry::Rect,
    pub display: String,
    pub work: desk_impulse_core::geometry::Rect,
}
pub fn layout_endpoint(tab: &TabId, c: &Control<'_>) -> Result<Endpoint> {
    layout_endpoint_from(&endpoints()?, tab, c)
}
fn layout_endpoint_from(endpoints: &[Endpoint], tab: &TabId, c: &Control<'_>) -> Result<Endpoint> {
    ensure!(
        endpoints
            .iter()
            .filter(|e| e.profile == tab.profile)
            .count()
            == 1,
        "Browser layout profile is missing or ambiguous"
    );
    let scan = inventory(endpoints, Some(&tab.profile), c)?;
    ensure!(scan.complete, "Browser layout inventory incomplete");
    let mut found = scan.profiles.iter().flat_map(|(e, tabs)| {
        tabs.iter().filter_map(move |t| {
            (t.profile == tab.profile
                && t.session == tab.session
                && t.window == tab.window
                && t.tab == tab.tab
                && exact_url(&t.url, &tab.url))
            .then_some(e)
        })
    });
    let endpoint = found
        .next()
        .ok_or_else(|| anyhow!("Browser layout tab changed"))?;
    ensure!(found.next().is_none(), "Browser layout tab is ambiguous");
    Ok(endpoint.clone())
}
#[derive(Clone, Debug, Deserialize)]
pub struct BrowserLayoutChange {
    pub tab: TabId,
    pub bounds: desk_impulse_core::geometry::Rect,
    pub matched: bool,
}
fn layout_identity_matches(actual: &TabId, expected: &TabId) -> bool {
    actual.profile == expected.profile
        && actual.session == expected.session
        && actual.window == expected.window
        && actual.tab == expected.tab
        && exact_url(&actual.url, &expected.url)
}
fn layout_request(
    endpoint: &Endpoint,
    tab: &TabId,
    op: &str,
    layout: Value,
    c: &Control<'_>,
) -> Result<Value> {
    send_control(
        endpoint,
        json!({"op":op,"tab":tab.tab,"window":tab.window,"url":tab.url,"session":tab.session,"layout":layout}),
        c,
    )
}
#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum BrowserWindowState {
    Normal,
    Minimized,
    Maximized,
    Fullscreen,
    #[serde(rename = "locked-fullscreen")]
    LockedFullscreen,
}

pub fn layout_state(
    endpoint: &Endpoint,
    tab: &TabId,
    c: &Control<'_>,
) -> Result<BrowserWindowState> {
    #[derive(Deserialize)]
    struct Observed {
        tab: TabId,
        state: BrowserWindowState,
    }
    let observed: Observed = serde_json::from_value(layout_request(
        endpoint,
        tab,
        "layout_state_v1",
        Value::Null,
        c,
    )?)?;
    ensure!(
        layout_identity_matches(&observed.tab, tab),
        "Browser layout identity changed"
    );
    Ok(observed.state)
}

pub fn layout_snapshot(
    endpoint: &Endpoint,
    tab: &TabId,
    displays: &[Display],
    c: &Control<'_>,
) -> Result<BrowserLayoutSnapshot> {
    let snapshot: BrowserLayoutSnapshot = serde_json::from_value(layout_request(
        endpoint,
        tab,
        "layout_snapshot",
        json!({"displays":displays}),
        c,
    )?)?;
    ensure!(
        layout_identity_matches(&snapshot.tab, tab)
            && snapshot.bounds.valid()
            && snapshot.work.valid()
            && displays.iter().any(|d| d.id == snapshot.display),
        "Invalid browser layout snapshot"
    );
    Ok(snapshot)
}
#[derive(Serialize)]
pub struct BrowserLayoutMutation<'a> {
    pub displays: &'a [Display],
    pub target: &'a str,
    pub expected: desk_impulse_core::geometry::Rect,
    pub cell: Option<desk_impulse_core::geometry::Rect>,
    pub restore: Option<&'a BrowserLayoutSnapshot>,
}
pub enum BrowserLayoutResult {
    Observed(BrowserLayoutChange),
    Rejected,
    Unknown(Option<desk_impulse_core::geometry::Rect>),
}
pub fn layout_set(
    endpoint: &Endpoint,
    tab: &TabId,
    mutation: BrowserLayoutMutation<'_>,
    c: &Control<'_>,
) -> Result<BrowserLayoutResult> {
    let mut payload = serde_json::to_value(&mutation)?;
    payload["tracked"] = json!(true);
    let response = layout_request(endpoint, tab, "layout_set_v2", payload, c)?;
    match response["phase"].as_str() {
        Some("rejected") => return Ok(BrowserLayoutResult::Rejected),
        Some("unknown") => {
            let observed: TabId = serde_json::from_value(response["tab"].clone())?;
            ensure!(
                layout_identity_matches(&observed, tab),
                "Browser layout identity changed"
            );
            let desired: Option<desk_impulse_core::geometry::Rect> =
                serde_json::from_value(response["desired"].clone())?;
            ensure!(
                desired.is_none_or(|r| r.valid()),
                "Invalid planned browser geometry"
            );
            return Ok(BrowserLayoutResult::Unknown(desired));
        }
        None | Some("observed") => {}
        _ => bail!("Unknown layout response phase"),
    }
    let mut result: BrowserLayoutChange = serde_json::from_value(response)?;
    ensure!(
        layout_identity_matches(&result.tab, tab) && result.bounds.valid(),
        "Invalid browser layout result"
    );
    if mutation
        .restore
        .is_some_and(|original| result.bounds != original.bounds)
    {
        result.matched = false;
    }
    Ok(BrowserLayoutResult::Observed(result))
}
fn request_deadline(body: &Value, now: u64) -> Result<Duration> {
    let expires = body["expires_at_ms"]
        .as_u64()
        .ok_or_else(|| anyhow!("Browser request deadline missing"))?;
    let remaining = expires
        .checked_sub(now)
        .filter(|n| *n > 0 && *n <= 12_000)
        .ok_or_else(|| anyhow!("Browser request deadline invalid or expired"))?;
    Ok(Duration::from_millis(remaining))
}
fn matching_response(
    rx: &mpsc::Receiver<Value>,
    id: &str,
    deadline: Instant,
    mut check_client: impl FnMut() -> Result<()>,
) -> Result<Value> {
    let value = loop {
        let remaining = deadline.saturating_duration_since(Instant::now());
        ensure!(!remaining.is_zero(), "Browser response timed out");
        match rx.recv_timeout(remaining.min(Duration::from_millis(25))) {
            Ok(value) => break value,
            Err(mpsc::RecvTimeoutError::Timeout) => check_client()?,
            Err(error) => return Err(error.into()),
        }
    };
    ensure!(Instant::now() < deadline, "Browser response timed out");
    ensure!(
        value["request"] == id && value["ok"].is_boolean(),
        "Unexpected browser response"
    );
    Ok(value)
}
fn native_read(r: &mut impl Read) -> Result<Value> {
    let mut len = [0u8; 4];
    r.read_exact(&mut len)?;
    let len = u32::from_le_bytes(len) as usize;
    ensure!(len > 0 && len <= MAX, "Invalid native message size");
    let mut b = vec![0; len];
    r.read_exact(&mut b)?;
    Ok(serde_json::from_slice(&b)?)
}
fn bounded_json(value: &Value, limit: usize) -> Result<Vec<u8>> {
    struct Buffer {
        bytes: Vec<u8>,
        limit: usize,
    }
    impl Write for Buffer {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            if bytes.len() > self.limit.saturating_sub(self.bytes.len()) {
                return Err(io::Error::other("IPC frame too large"));
            }
            self.bytes.extend_from_slice(bytes);
            Ok(bytes.len())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }
    let mut buffer = Buffer {
        bytes: Vec::new(),
        limit,
    };
    serde_json::to_writer(&mut buffer, value)?;
    Ok(buffer.bytes)
}
fn native_write(w: &mut impl Write, v: &Value) -> Result<()> {
    let b = bounded_json(v, MAX)?;
    w.write_all(&(b.len() as u32).to_le_bytes())?;
    w.write_all(&b)?;
    w.flush()?;
    Ok(())
}
fn valid_extension(id: &str) -> bool {
    id.len() == 32 && id.bytes().all(|c| (b'a'..=b'p').contains(&c))
}
const NATIVE_KEY: &str = r"Software\Google\Chrome\NativeMessagingHosts\space.deskimpulse.bridge";
fn manifest_origin(data: &[u8]) -> Result<String> {
    ensure!(data.len() <= 16 * 1024, "Native host manifest too large");
    let value: Value = serde_json::from_slice(data)?;
    ensure!(
        value["name"] == "space.deskimpulse.bridge" && value["type"] == "stdio",
        "Invalid native host manifest"
    );
    let origins = value["allowed_origins"]
        .as_array()
        .ok_or_else(|| anyhow!("Native host origin missing"))?;
    ensure!(
        origins.len() == 1,
        "Native host must have one authorized origin"
    );
    let origin = origins[0]
        .as_str()
        .ok_or_else(|| anyhow!("Native host origin invalid"))?;
    let id = origin
        .strip_prefix("chrome-extension://")
        .and_then(|s| s.strip_suffix('/'))
        .filter(|s| valid_extension(s))
        .ok_or_else(|| anyhow!("Invalid registered extension ID"))?;
    Ok(id.to_owned())
}
fn installed_id() -> Result<String> {
    let manifest = user_dir()?.join("native-host.json");
    ensure!(
        crate::win::registry_read_string(NATIVE_KEY, "")?.as_deref() == Some(manifest.as_os_str()),
        "Native host registration is absent or not reconciled"
    );
    let file = fs::File::open(manifest)?;
    let meta = file.metadata()?;
    ensure!(
        meta.is_file() && meta.len() <= 16 * 1024,
        "Invalid native host manifest"
    );
    let mut bytes = Vec::new();
    file.take(16 * 1024 + 1).read_to_end(&mut bytes)?;
    manifest_origin(&bytes)
}
fn remove_if_present(path: &std::path::Path) -> Result<()> {
    match fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e.into()),
    }
}
fn read_native_manifest(path: &std::path::Path) -> Result<Option<Vec<u8>>> {
    let file = match fs::File::open(path) {
        Ok(file) => file,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e.into()),
    };
    let meta = file.metadata()?;
    ensure!(
        meta.is_file() && meta.len() <= 16 * 1024,
        "Invalid native manifest snapshot"
    );
    let mut bytes = Vec::new();
    file.take(16 * 1024 + 1).read_to_end(&mut bytes)?;
    ensure!(
        bytes.len() <= 16 * 1024,
        "Native manifest snapshot too large"
    );
    Ok(Some(bytes))
}
fn stage_native_manifest(dir: &std::path::Path, bytes: &[u8]) -> Result<PathBuf> {
    let tmp = dir.join(format!("native-host-{}.tmp", token()?));
    let mut file = fs::OpenOptions::new()
        .create_new(true)
        .write(true)
        .open(&tmp)?;
    let result = file.write_all(bytes).and_then(|_| file.sync_all());
    drop(file);
    if let Err(error) = result {
        remove_if_present(&tmp)?;
        return Err(error.into());
    }
    Ok(tmp)
}
#[derive(Debug)]
pub struct RegistrationIssue(&'static str);
impl std::fmt::Display for RegistrationIssue {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.0)
    }
}
impl std::error::Error for RegistrationIssue {}
fn registration_commit(
    replace: impl FnOnce() -> Result<()>,
    publish: impl FnOnce() -> Result<()>,
    rollback: impl FnOnce() -> Result<()>,
) -> Result<()> {
    replace()?;
    if let Err(error) = publish() {
        if let Err(repair) = rollback() {
            return Err(anyhow::Error::new(RegistrationIssue("Native host registration rollback incomplete; retry unregister or repair registration")).context(format!("{error}; {repair}")));
        }
        return Err(anyhow::Error::new(RegistrationIssue(
            "Native host registration failed; previous state restored",
        ))
        .context(error));
    }
    Ok(())
}
pub fn register(id: &str) -> Result<()> {
    ensure!(
        valid_extension(id),
        "Chrome extension ID must be 32 letters a–p"
    );
    let p = user_dir()?;
    let exe = std::env::current_exe()?;
    let manifest = p.join("native-host.json");
    let bytes = serde_json::to_vec_pretty(
        &json!({"name":"space.deskimpulse.bridge","description":"DeskImpulse local browser bridge","path":exe,"type":"stdio","allowed_origins":[format!("chrome-extension://{id}/")]}),
    )?;
    manifest_origin(&bytes)?;
    let previous = read_native_manifest(&manifest)?;
    let previous_registry = crate::win::registry_read_string(NATIVE_KEY, "")?;
    let tmp = stage_native_manifest(&p, &bytes)?;
    let backup = match previous
        .as_ref()
        .map(|data| stage_native_manifest(&p, data))
        .transpose()
    {
        Ok(backup) => backup,
        Err(error) => {
            remove_if_present(&tmp)?;
            return Err(error);
        }
    };
    let result = registration_commit(
        || {
            // Revoke legacy authority; failed registration must never restore it.
            remove_if_present(&p.join("extension-id.txt"))?;
            crate::win::atomic_replace(&tmp, &manifest)
        },
        || {
            ensure!(
                read_native_manifest(&manifest)?.as_deref() == Some(bytes.as_slice()),
                "Native manifest publication not verified"
            );
            crate::win::registry_set(NATIVE_KEY, None, manifest.as_os_str())?;
            ensure!(
                crate::win::registry_read_string(NATIVE_KEY, "")?.as_deref()
                    == Some(manifest.as_os_str()),
                "Native registration not verified"
            );
            Ok(())
        },
        || {
            let registry = (|| -> Result<()> {
                match previous_registry.as_deref() {
                    Some(value) => crate::win::registry_set(NATIVE_KEY, None, value)?,
                    None => crate::win::registry_delete_value(NATIVE_KEY, "")?,
                }
                ensure!(
                    crate::win::registry_read_string(NATIVE_KEY, "")? == previous_registry,
                    "Previous registry value not restored"
                );
                Ok(())
            })();
            let restore = (|| -> Result<()> {
                if let (Some(backup), Some(previous_bytes)) = (&backup, &previous) {
                    // Preserve the staged backup until the restore is verified.
                    let copy = stage_native_manifest(&p, previous_bytes)?;
                    let replaced = crate::win::atomic_replace(&copy, &manifest);
                    let cleanup = remove_if_present(&copy);
                    replaced.and(cleanup)?;
                    ensure!(
                        read_native_manifest(&manifest)? == previous,
                        "Previous manifest not restored"
                    );
                    ensure!(backup.is_file(), "Native rollback evidence missing");
                } else {
                    remove_if_present(&manifest)?;
                    ensure!(
                        read_native_manifest(&manifest)?.is_none(),
                        "Manifest revocation not verified"
                    );
                }
                Ok(())
            })();
            if registry.is_err() || restore.is_err() {
                // Incomplete rollback must not leave the newly authorized origin active.
                let revoke = remove_if_present(&manifest);
                let revoke_registry = crate::win::registry_delete_value(NATIVE_KEY, "");
                bail!("Registration repair required (registry: {:?}; manifest: {:?}; revoke: {:?}; registry revoke: {:?})",
                    registry.err(), restore.err(), revoke.err(), revoke_registry.err());
            }
            Ok(())
        },
    );
    let cleanup = remove_if_present(&tmp);
    // Keep recovery evidence if publication/rollback could not be verified.
    if result.is_ok()
        || (read_native_manifest(&manifest).ok().as_ref() == Some(&previous)
            && crate::win::registry_read_string(NATIVE_KEY, "")
                .ok()
                .as_ref()
                == Some(&previous_registry))
    {
        if let Some(backup) = backup {
            remove_if_present(&backup)?;
        }
    }
    result.and(cleanup)
}
pub fn unregister() -> Result<()> {
    let p = user_dir()?;
    // Revocation first; never restore authority after a failed registry cleanup.
    let legacy = remove_if_present(&p.join("extension-id.txt"));
    let manifest = p.join("native-host.json");
    let file = remove_if_present(&manifest);
    let registry = crate::win::registry_delete_key(NATIVE_KEY);
    if legacy.is_err()
        || file.is_err()
        || registry.is_err()
        || !read_native_manifest(&manifest).is_ok_and(|value| value.is_none())
        || !crate::win::registry_read_string(NATIVE_KEY, "").is_ok_and(|value| value.is_none())
    {
        return Err(RegistrationIssue(
            "Native host removal incomplete; retry unregister to reconcile manifest and registry",
        )
        .into());
    }
    Ok(())
}
pub fn native_host(origin: &str) -> Result<()> {
    ensure!(
        origin == format!("chrome-extension://{}/", installed_id()?),
        "Unrecognized native messaging origin"
    );
    let (tx, rx) = mpsc::sync_channel::<Value>(8);
    let disconnected = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let reader_closed = disconnected.clone();
    std::thread::Builder::new()
        .name("chrome-native-reader".into())
        .spawn(move || {
            let stdin = io::stdin();
            let mut input = stdin.lock();
            while let Ok(v) = native_read(&mut input) {
                if tx.try_send(v).is_err() {
                    break;
                }
            }
            reader_closed.store(true, std::sync::atomic::Ordering::Release);
            drop(tx);
        })?;
    let hello = rx.recv_timeout(Duration::from_secs(10))?;
    let profile = hello["profile"]
        .as_str()
        .ok_or_else(|| anyhow!("Missing profile identity"))?
        .to_owned();
    ensure!(
        hello["op"] == "hello" && safe_id(&profile),
        "Invalid browser handshake"
    );
    let mut endpoint = Endpoint::new(profile.clone())?;
    endpoint.paged_inventory = hello["paged_inventory"].as_bool() == Some(true);
    let mut listener = pipe::Listener::bind(&endpoint.token, crate::security::local_pipe_acl()?)?;
    ensure!(
        !disconnected.load(std::sync::atomic::Ordering::Acquire),
        "Browser disconnected during handshake"
    );
    let path = dir()?.join(format!(
        "{profile}-{}-{}.json",
        endpoint.pid, endpoint.started
    ));
    publish_endpoint(&path, &endpoint)?;
    struct Cleanup(PathBuf);
    impl Drop for Cleanup {
        fn drop(&mut self) {
            let _ = fs::remove_file(&self.0);
        }
    }
    let _cleanup = Cleanup(path);
    let (write_tx, write_rx) = mpsc::sync_channel::<(Value, mpsc::Sender<Result<()>>)>(1);
    std::thread::Builder::new()
        .name("chrome-native-writer".into())
        .spawn(move || {
            let stdout = io::stdout();
            let mut output = stdout.lock();
            while let Ok((message, ack)) = write_rx.recv() {
                let result = native_write(&mut output, &message);
                let failed = result.is_err();
                let _ = ack.send(result);
                if failed {
                    break;
                }
            }
        })?;
    let send_native = |message: Value| -> Result<()> {
        let (tx, rx) = mpsc::channel();
        write_tx
            .try_send((message, tx))
            .map_err(|_| anyhow!("Native writer unavailable"))?;
        rx.recv_timeout(Duration::from_secs(2))
            .map_err(|_| anyhow!("Native pipe write deadline expired"))?
    };
    send_native(json!({"op":"ready"}))?;
    loop {
        match rx.try_recv() {
            Err(mpsc::TryRecvError::Empty) => {}
            Err(mpsc::TryRecvError::Disconnected) => break,
            Ok(_) => bail!("Unsolicited browser response"),
        }
        let Some(mut socket) = listener.accept_for(Duration::from_millis(100))? else {
            continue;
        };
        match rx.try_recv() {
            Err(mpsc::TryRecvError::Empty) => {}
            Err(mpsc::TryRecvError::Disconnected) => break,
            Ok(_) => bail!("Unsolicited browser response"),
        }
        let req = match read_socket_frame(
            &mut socket,
            Instant::now() + Duration::from_secs(2),
            None,
            MAX,
        ) {
            Ok(v) => v,
            Err(_) => continue,
        };
        if disconnected.load(std::sync::atomic::Ordering::Acquire) {
            break;
        }
        if req["token"].as_str() != Some(endpoint.token.as_str())
            || crate::security::verify_pipe_client(&socket).is_err()
        {
            continue;
        }
        if installed_id().ok().as_deref()
            != Some(
                origin
                    .trim_start_matches("chrome-extension://")
                    .trim_end_matches('/'),
            )
        {
            break;
        }
        let body = &req["body"];
        let op = body["op"].as_str().unwrap_or_default();
        if !matches!(
            op,
            "ping"
                | "list"
                | "list_page"
                | "focus"
                | "new_tab"
                | "new_window"
                | "replace"
                | "place"
                | "layout_state_v1"
                | "layout_snapshot"
                | "layout_set_v2"
        ) {
            continue;
        }
        if matches!(
            op,
            "focus"
                | "new_tab"
                | "new_window"
                | "replace"
                | "place"
                | "layout_state_v1"
                | "layout_snapshot"
                | "layout_set_v2"
        ) && !body["url"].as_str().is_some_and(valid_web_url)
        {
            continue;
        }
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)?
            .as_millis() as u64;
        let remaining = match request_deadline(body, now) {
            Ok(remaining) => remaining,
            Err(_) => {
                let reply = json!({"token":endpoint.token,"ok":false,"error":"Browser request deadline invalid or expired"});
                let _ = reply_and_ack(&mut socket, &reply, &endpoint.token);
                continue;
            }
        };
        let deadline = Instant::now() + remaining;
        let id = token()?;
        let mut request = body.clone();
        request["request"] = Value::String(id.clone());
        send_native(request)?;
        let (response, failed) = match matching_response(&rx, &id, deadline, || {
            socket.set_read_timeout(Duration::from_millis(10));
            let mut probe = [0u8; 1];
            match socket.read(&mut probe) {
                Err(error) if error.kind() == io::ErrorKind::TimedOut => Ok(()),
                _ => bail!("Browser request client disconnected or sent unexpected data"),
            }
        }) {
            Ok(v) if !disconnected.load(std::sync::atomic::Ordering::Acquire) => (v, false),
            _ => {
                let _ = send_native(json!({"op":"cancel","request":id}));
                (
                    json!({"ok":false,"error":"Browser response missing, expired or invalid"}),
                    true,
                )
            }
        };
        let reply = json!({"token":endpoint.token,"ok":response["ok"],"result":response["result"],"error":response["error"]});
        let _ = reply_and_ack(&mut socket, &reply, &endpoint.token);
        if failed {
            break;
        }
    }
    Ok(())
}

#[cfg(test)]
mod protocol_tests {
    use super::*;
    #[test]
    fn bounded_framing_rejects_truncated_and_oversized() {
        fn frame(data: &[u8], limit: usize) -> Result<Value> {
            let listener = TcpListener::bind(("127.0.0.1", 0))?;
            let mut writer = TcpStream::connect(listener.local_addr()?)?;
            let (mut reader, _) = listener.accept()?;
            writer.write_all(data)?;
            writer.shutdown(std::net::Shutdown::Write)?;
            read_socket_frame(
                &mut reader,
                Instant::now() + Duration::from_secs(2),
                None,
                limit,
            )
        }
        assert_eq!(frame(b"{\"ok\":true}\n", MAX).unwrap()["ok"], true);
        assert!(frame(b"{\"ok\":true}", MAX).is_err());
        assert!(frame(b"{invalid}\n", MAX).is_err());
        assert!(frame(&[b'x'; 129], 128).is_err());
        assert!(frame(b"{\"ok\":true}\n", 4).is_err());
        assert!(native_read(&mut std::io::Cursor::new(((MAX + 1) as u32).to_le_bytes())).is_err());
        let mut frame = Vec::new();
        let msg = json!({"unicode":"Привет 🦀"});
        native_write(&mut frame, &msg).unwrap();
        assert_eq!(native_read(&mut std::io::Cursor::new(frame)).unwrap(), msg);
    }
    #[test]
    fn strict_extension_and_profile_identity() {
        assert!(valid_extension("abcdefghijklmnopabcdefghijklmnop"));
        assert!(!valid_extension("abcdefghijklmnopabcdefghijklmnox"));
        assert!(!safe_id("../outside"));
        assert!(safe_id("profile-123"));
    }
}

pub(crate) trait FrameStream: Read + Write {
    fn frame_read_timeout(&mut self, timeout: Duration) -> io::Result<()>;
    fn frame_write_timeout(&mut self, timeout: Duration) -> io::Result<()>;
}
#[cfg(test)]
impl FrameStream for TcpStream {
    fn frame_read_timeout(&mut self, timeout: Duration) -> io::Result<()> {
        self.set_read_timeout(Some(timeout))
    }
    fn frame_write_timeout(&mut self, timeout: Duration) -> io::Result<()> {
        self.set_write_timeout(Some(timeout))
    }
}
impl FrameStream for pipe::Stream {
    fn frame_read_timeout(&mut self, timeout: Duration) -> io::Result<()> {
        self.set_read_timeout(timeout);
        Ok(())
    }
    fn frame_write_timeout(&mut self, timeout: Duration) -> io::Result<()> {
        self.set_write_timeout(timeout);
        Ok(())
    }
}

pub(crate) fn reply_and_ack(socket: &mut pipe::Stream, reply: &Value, token: &str) -> Result<()> {
    let deadline = Instant::now() + Duration::from_secs(2);
    write_socket_frame(socket, reply, deadline, None)?;
    let ack = read_socket_frame(socket, deadline, None, 256)?;
    ensure!(
        ack["ack"].as_str() == Some(token),
        "Local response not acknowledged"
    );
    Ok(())
}

pub(crate) fn read_socket_frame(
    socket: &mut impl FrameStream,
    deadline: Instant,
    control: Option<&Control<'_>>,
    limit: usize,
) -> Result<Value> {
    let mut bytes = Vec::new();
    let mut chunk = [0u8; 4096];
    loop {
        if let Some(c) = control {
            c.check().map_err(|s| anyhow!("{s:?}"))?;
        }
        let remaining = deadline.saturating_duration_since(Instant::now());
        ensure!(!remaining.is_zero(), "IPC read deadline expired");
        socket.frame_read_timeout(if control.is_some() {
            remaining.min(Duration::from_millis(100))
        } else {
            remaining
        })?;
        match socket.read(&mut chunk) {
            Ok(0) => bail!("IPC frame ended before newline"),
            Ok(n) => {
                let end = chunk[..n].iter().position(|b| *b == b'\n');
                let len = end.map_or(n, |i| i + 1);
                ensure!(bytes.len() + len <= limit, "IPC frame too large");
                bytes.extend_from_slice(&chunk[..len]);
                if end.is_some() {
                    ensure!(len == n, "Unexpected bytes after IPC frame");
                    if let Some(c) = control {
                        c.check().map_err(|s| anyhow!("{s:?}"))?;
                    }
                    let value = serde_json::from_slice(&bytes)?;
                    if let Some(c) = control {
                        c.check().map_err(|s| anyhow!("{s:?}"))?;
                    }
                    ensure!(Instant::now() < deadline, "IPC read deadline expired");
                    return Ok(value);
                }
            }
            Err(e)
                if matches!(
                    e.kind(),
                    io::ErrorKind::WouldBlock
                        | io::ErrorKind::TimedOut
                        | io::ErrorKind::Interrupted
                ) =>
            {
                continue
            }
            Err(e) => return Err(e.into()),
        }
    }
}
#[cfg(test)]
mod deadline_tests {
    use super::*;
    #[test]
    fn slow_peer_cannot_extend_absolute_deadline() {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let address = listener.local_addr().unwrap();
        let writer = std::thread::spawn(move || {
            let (mut s, _) = listener.accept().unwrap();
            for _ in 0..20 {
                if s.write_all(b" ").is_err() {
                    break;
                }
                std::thread::sleep(Duration::from_millis(20));
            }
        });
        let mut client = TcpStream::connect(address).unwrap();
        let start = Instant::now();
        assert!(
            read_socket_frame(&mut client, start + Duration::from_millis(100), None, 1024).is_err()
        );
        assert!(start.elapsed() < Duration::from_secs(2));
        drop(client);
        writer.join().unwrap();
    }
    #[test]
    fn cancelled_peer_read_returns_without_full_network_timeout() {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let mut client = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        let (_peer, _) = listener.accept().unwrap();
        let stop = std::sync::atomic::AtomicBool::new(true);
        let now = Instant::now();
        let c = Control {
            cancelled: &stop,
            deadline: now + Duration::from_secs(10),
        };
        assert!(read_socket_frame(&mut client, c.deadline, Some(&c), 1024).is_err());
        assert!(now.elapsed() < Duration::from_secs(1));
    }
}

pub(crate) fn write_socket_frame(
    socket: &mut impl FrameStream,
    value: &Value,
    deadline: Instant,
    control: Option<&Control<'_>>,
) -> Result<()> {
    let mut bytes = bounded_json(value, MAX - 1)?;
    bytes.push(b'\n');
    let mut offset = 0;
    while offset < bytes.len() {
        if let Some(c) = control {
            c.check().map_err(|s| anyhow!("{s:?}"))?;
        }
        let remaining = deadline.saturating_duration_since(Instant::now());
        ensure!(!remaining.is_zero(), "IPC write deadline expired");
        socket.frame_write_timeout(if control.is_some() {
            remaining.min(Duration::from_millis(100))
        } else {
            remaining
        })?;
        match socket.write(&bytes[offset..]) {
            Ok(0) => bail!("IPC peer closed"),
            Ok(n) => offset += n,
            Err(e)
                if matches!(
                    e.kind(),
                    io::ErrorKind::WouldBlock
                        | io::ErrorKind::TimedOut
                        | io::ErrorKind::Interrupted
                ) =>
            {
                continue
            }
            Err(e) => return Err(e.into()),
        }
    }
    if let Some(c) = control {
        c.check().map_err(|s| anyhow!("{s:?}"))?;
    }
    ensure!(Instant::now() < deadline, "IPC write deadline expired");
    Ok(())
}

#[cfg(test)]
mod write_deadline_tests {
    use super::*;
    #[test]
    fn cancelled_write_does_not_send_request() {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let mut client = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        let (mut peer, _) = listener.accept().unwrap();
        let cancel = std::sync::atomic::AtomicBool::new(true);
        let c = Control {
            cancelled: &cancel,
            deadline: Instant::now() + Duration::from_secs(2),
        };
        assert!(
            write_socket_frame(&mut client, &json!({"op":"test"}), c.deadline, Some(&c)).is_err()
        );
        peer.set_nonblocking(true).unwrap();
        let mut b = [0];
        assert_eq!(
            peer.read(&mut b).unwrap_err().kind(),
            io::ErrorKind::WouldBlock
        );
    }
}

#[cfg(test)]
mod endpoint_tests {
    use super::*;
    #[test]
    fn descriptor_scan_rejects_malformed_entries_but_ignores_proven_stale_identity() {
        let root = std::env::temp_dir().join(format!("deskimpulse-scan-{}", token().unwrap()));
        fs::create_dir_all(&root).unwrap();
        let mut stale = Endpoint::new("stale".into()).unwrap();
        stale.started = stale.started.wrapping_add(1);
        publish_endpoint(&root.join("stale.json"), &stale).unwrap();
        let live = Endpoint::new("live".into()).unwrap();
        publish_endpoint(&root.join("live.json"), &live).unwrap();
        let found = endpoints_in(&root).unwrap();
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].profile, "live");
        assert!(!root.join("stale.json").exists());
        assert!(root.join("live.json").exists());
        let replaced = root.join("replaced.json");
        publish_endpoint(&replaced, &stale).unwrap();
        publish_endpoint(&replaced, &live).unwrap();
        assert_eq!(
            prune_stale_descriptor(&replaced).unwrap().unwrap().token,
            live.token
        );
        assert!(replaced.exists());
        fs::write(root.join("broken.json"), b"broken").unwrap();
        assert!(endpoints_in(&root).is_err());
        fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn endpoint_identity_rejects_stale_birth_and_invalid_tokens() {
        let mut endpoint = Endpoint::new("test".into()).unwrap();
        assert!(endpoint.live());
        endpoint.started = endpoint.started.wrapping_add(1);
        assert!(!endpoint.live());
        endpoint.started = crate::win::process_started(endpoint.pid).unwrap();
        endpoint.token = "!".repeat(64);
        assert!(!endpoint.live());
    }
}

#[cfg(test)]
mod response_contract_tests {
    use super::*;
    #[test]
    fn deadline_is_mandatory_bounded_and_future() {
        assert!(request_deadline(&json!({}), 100).is_err());
        assert!(request_deadline(&json!({"expires_at_ms":100}), 100).is_err());
        assert!(request_deadline(&json!({"expires_at_ms":12101}), 100).is_err());
        assert_eq!(
            request_deadline(&json!({"expires_at_ms":200}), 100).unwrap(),
            Duration::from_millis(100)
        );
    }
    #[test]
    fn queued_wrong_or_expired_response_cannot_extend_deadline() {
        let (tx, rx) = mpsc::channel();
        tx.send(json!({"request":"old","ok":true})).unwrap();
        assert!(matching_response(
            &rx,
            "current",
            Instant::now() + Duration::from_secs(1),
            || Ok(())
        )
        .is_err());
        tx.send(json!({"request":"current","ok":true})).unwrap();
        assert!(matching_response(&rx, "current", Instant::now(), || Ok(())).is_err());
        assert!(matching_response(
            &rx,
            "current",
            Instant::now() + Duration::from_secs(1),
            || Ok(())
        )
        .is_ok());
    }
    #[test]
    fn malformed_reply_is_not_a_valid_completion() {
        let (tx, rx) = mpsc::channel();
        tx.send(json!({"request":"current","ok":"true"})).unwrap();
        assert!(matching_response(
            &rx,
            "current",
            Instant::now() + Duration::from_secs(1),
            || Ok(())
        )
        .is_err());
    }
}

#[cfg(test)]
mod inventory_decision_tests {
    use super::*;
    fn profile_server(profile: &str, ok: bool) -> (Endpoint, std::thread::JoinHandle<()>) {
        profile_server_result(profile, ok, json!([]))
    }
    fn profile_server_result(
        profile: &str,
        ok: bool,
        result: Value,
    ) -> (Endpoint, std::thread::JoinHandle<()>) {
        let endpoint = Endpoint::new(profile.to_owned()).unwrap();
        let mut listener =
            pipe::Listener::bind(&endpoint.token, crate::security::local_pipe_acl().unwrap())
                .unwrap();
        let token = endpoint.token.clone();
        let handle = std::thread::spawn(move || {
            let mut socket = listener
                .accept(Instant::now() + Duration::from_secs(3))
                .unwrap();
            let req = read_socket_frame(
                &mut socket,
                Instant::now() + Duration::from_secs(2),
                None,
                MAX,
            )
            .unwrap();
            assert_eq!(req["token"], token);
            assert_eq!(req["body"]["op"], "list");
            crate::security::verify_pipe_client(&socket).unwrap();
            reply_and_ack(
                &mut socket,
                &json!({"token":token,"ok":ok,"result":result,"error":"Unavailable"}),
                &token,
            )
            .unwrap();
        });
        (endpoint, handle)
    }
    #[test]
    fn layout_endpoint_checks_exact_session_and_refuses_duplicate_profiles() {
        let tab = TabId {
            profile: "layout".into(),
            session: "session".into(),
            tab: 1,
            window: 2,
            url: "https://example.com/".into(),
            window_bounds: None,
            focused: false,
            created_window: true,
        };
        let cancel = std::sync::atomic::AtomicBool::new(false);
        let c = Control {
            cancelled: &cancel,
            deadline: Instant::now() + Duration::from_secs(5),
        };
        let (endpoint, worker) = profile_server_result("layout", true, json!([tab]));
        assert_eq!(
            layout_endpoint_from(std::slice::from_ref(&endpoint), &tab, &c)
                .unwrap()
                .token,
            endpoint.token
        );
        worker.join().unwrap();
        let other = Endpoint::new("layout".into()).unwrap();
        assert!(layout_endpoint_from(&[endpoint, other], &tab, &c).is_err());
        let stale = TabId {
            session: "stale".into(),
            ..tab.clone()
        };
        let (endpoint, worker) = profile_server_result("layout", true, json!([tab]));
        assert!(layout_endpoint_from(&[endpoint], &stale, &c).is_err());
        worker.join().unwrap();
    }
    #[test]
    fn pinned_tab_rejects_duplicate_exact_identity_across_live_endpoints() {
        let tab = TabId {
            profile: "duplicate".into(),
            session: "session".into(),
            tab: 1,
            window: 1,
            url: "https://example.com/".into(),
            window_bounds: None,
            focused: true,
            created_window: false,
        };
        let (a, ta) = profile_server_result("duplicate", true, json!([tab.clone()]));
        let (b, tb) = profile_server_result("duplicate", true, json!([tab.clone()]));
        let cancel = std::sync::atomic::AtomicBool::new(false);
        let c = Control {
            cancelled: &cancel,
            deadline: Instant::now() + Duration::from_secs(5),
        };
        let result = action_from_endpoints(
            &[a, b],
            &tab.url,
            Some(&tab.profile),
            &BrowserMode::FocusOnly,
            &BrowserMode::NewTab,
            Some(&tab),
            &c,
        );
        assert!(
            matches!(result,Err(e) if e.to_string().contains("Pinned browser tab identity is ambiguous"))
        );
        ta.join().unwrap();
        tb.join().unwrap();
    }
    #[test]
    fn pinned_tab_rejects_incomplete_identity_discovery() {
        let tab = TabId {
            profile: "duplicate".into(),
            session: "session".into(),
            tab: 1,
            window: 1,
            url: "https://example.com/".into(),
            window_bounds: None,
            focused: true,
            created_window: false,
        };
        let (a, ta) = profile_server_result("duplicate", true, json!([tab.clone()]));
        let (b, tb) = profile_server("duplicate", false);
        let cancel = std::sync::atomic::AtomicBool::new(false);
        let c = Control {
            cancelled: &cancel,
            deadline: Instant::now() + Duration::from_secs(5),
        };
        let result = action_from_endpoints(
            &[a, b],
            &tab.url,
            Some(&tab.profile),
            &BrowserMode::FocusOnly,
            &BrowserMode::NewTab,
            Some(&tab),
            &c,
        );
        assert!(matches!(result,Err(e) if e.to_string().contains("inventory is incomplete")));
        ta.join().unwrap();
        tb.join().unwrap();
    }
    #[test]
    fn explicit_duplicate_profile_is_rejected_before_network_mutation() {
        let a = Endpoint::new("duplicate".into()).unwrap();
        let b = Endpoint::new("duplicate".into()).unwrap();
        let cancel = std::sync::atomic::AtomicBool::new(false);
        let c = Control {
            cancelled: &cancel,
            deadline: Instant::now() + Duration::from_secs(2),
        };
        let result = action_from_endpoints(
            &[a, b],
            "https://example.com/",
            Some("duplicate"),
            &BrowserMode::NewTab,
            &BrowserMode::NewTab,
            None,
            &c,
        );
        assert!(matches!(result,Err(e) if e.to_string().contains("profile identity is ambiguous")));
    }
    #[test]
    fn incomplete_inventory_cannot_focus_a_found_tab() {
        let tab = TabId {
            profile: "a".into(),
            session: "session".into(),
            tab: 1,
            window: 1,
            url: "https://example.com/".into(),
            window_bounds: None,
            focused: true,
            created_window: false,
        };
        let (a, ta) = profile_server_result("a", true, json!([tab]));
        let (b, tb) = profile_server("b", false);
        let cancel = std::sync::atomic::AtomicBool::new(false);
        let c = Control {
            cancelled: &cancel,
            deadline: Instant::now() + Duration::from_secs(5),
        };
        let result = action_from_endpoints(
            &[a, b],
            "https://example.com/",
            None,
            &BrowserMode::FocusOnly,
            &BrowserMode::NewTab,
            None,
            &c,
        );
        assert!(matches!(result,Err(e) if e.to_string().contains("inventory is incomplete")));
        ta.join().unwrap();
        tb.join().unwrap();
    }
    #[test]
    fn incomplete_inventory_cannot_create_fallback_tab() {
        let (a, ta) = profile_server("a", true);
        let (b, tb) = profile_server("b", false);
        let cancel = std::sync::atomic::AtomicBool::new(false);
        let c = Control {
            cancelled: &cancel,
            deadline: Instant::now() + Duration::from_secs(5),
        };
        let result = action_from_endpoints(
            &[a, b],
            "https://example.com/",
            None,
            &BrowserMode::FocusOrOpen,
            &BrowserMode::NewTab,
            None,
            &c,
        );
        assert!(matches!(result,Err(e) if e.to_string().contains("inventory is incomplete")));
        ta.join().unwrap();
        tb.join().unwrap();
    }
}

#[cfg(test)]
mod manifest_tests {
    use super::*;
    #[test]
    fn authoritative_manifest_rejects_multiple_or_malformed_origins() {
        let id = "abcdefghijklmnopabcdefghijklmnop";
        let valid = json!({"name":"space.deskimpulse.bridge","type":"stdio","allowed_origins":[format!("chrome-extension://{id}/")]});
        assert_eq!(
            manifest_origin(&serde_json::to_vec(&valid).unwrap()).unwrap(),
            id
        );
        let mut bad = valid.clone();
        bad["allowed_origins"] = json!([
            format!("chrome-extension://{id}/"),
            "chrome-extension://aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa/"
        ]);
        assert!(manifest_origin(&serde_json::to_vec(&bad).unwrap()).is_err());
        bad = valid;
        bad["allowed_origins"] = json!([format!("chrome-extension://{id}/extra")]);
        assert!(manifest_origin(&serde_json::to_vec(&bad).unwrap()).is_err());
        assert!(manifest_origin(&vec![b' '; 16 * 1024 + 1]).is_err());
    }
}

#[cfg(test)]
mod endpoint_publication_tests {
    use super::*;
    #[test]
    fn endpoint_publication_replaces_complete_descriptor_and_leaves_no_temp() {
        let root = std::env::temp_dir().join(format!("deskimpulse-endpoint-{}", token().unwrap()));
        fs::create_dir_all(&root).unwrap();
        let path = root.join("endpoint.json");
        let a = Endpoint::new("test".into()).unwrap();
        let b = Endpoint::new("test".into()).unwrap();
        publish_endpoint(&path, &a).unwrap();
        assert_eq!(read_endpoint(&path).unwrap().token, a.token);
        publish_endpoint(&path, &b).unwrap();
        assert_eq!(read_endpoint(&path).unwrap().token, b.token);
        assert_eq!(fs::read_dir(&root).unwrap().count(), 1);
        fs::remove_dir_all(root).unwrap();
    }
}

#[cfg(test)]
mod serialization_bound_tests {
    use super::*;
    #[test]
    fn escaped_payloads_obey_actual_serialized_byte_limit() {
        let value = json!({"text":"\n🦀\""});
        let expected = serde_json::to_vec(&value).unwrap();
        assert_eq!(bounded_json(&value, expected.len()).unwrap(), expected);
        assert!(bounded_json(&value, expected.len() - 1).is_err());
    }
    #[test]
    fn oversized_native_payload_writes_no_partial_header_or_body() {
        let value = json!("x".repeat(MAX));
        let mut output = Vec::new();
        assert!(native_write(&mut output, &value).is_err());
        assert!(output.is_empty());
    }
}

#[cfg(test)]
mod ack_tests {
    use super::*;
    #[test]
    fn authenticated_result_survives_failed_ack() {
        assert_eq!(
            finish_response(json!({"ok":true,"result":42}), || anyhow::bail!("closed")).unwrap(),
            json!(42)
        );
        assert!(
            finish_response(json!({"ok":false,"error":"rejected"}), || anyhow::bail!(
                "closed"
            ))
            .is_err()
        );
        assert!(finish_response(json!({"result":42}), || panic!("malformed response")).is_err());
    }
}

#[cfg(test)]
mod registration_transaction_regressions {
    use super::*;
    use std::cell::RefCell;
    #[test]
    fn stage_failure_never_changes_registry_and_registry_failure_rolls_back() {
        let log = RefCell::new(Vec::new());
        assert!(registration_commit(
            || {
                log.borrow_mut().push("replace");
                bail!("sharing violation")
            },
            || panic!("must not publish"),
            || panic!("must not rollback unchanged state"),
        )
        .is_err());
        assert_eq!(*log.borrow(), vec!["replace"]);
        log.borrow_mut().clear();
        assert!(registration_commit(
            || {
                log.borrow_mut().push("replace");
                Ok(())
            },
            || {
                log.borrow_mut().push("publish");
                bail!("registry failure")
            },
            || {
                log.borrow_mut().push("rollback");
                Ok(())
            },
        )
        .is_err());
        assert_eq!(*log.borrow(), vec!["replace", "publish", "rollback"]);
    }
}

#[cfg(test)]
mod mutation_phase_tests {
    use super::*;

    #[test]
    fn preflight_rejection_is_distinct_from_unknown_or_malformed_receipt() {
        let rejected = decode_mutation(json!({"phase":"rejected"})).unwrap_err();
        assert!(!rejected.is::<BrowserMutationUnknown>());
        for response in [
            json!({"phase":"unknown"}),
            json!({"phase":null}),
            json!({"phase":"observed","tab":{}}),
            json!({"phase":"unexpected"}),
        ] {
            assert!(decode_mutation(response)
                .unwrap_err()
                .is::<BrowserMutationUnknown>());
        }
        let tab = json!({"profile":"profile","session":"session","window":3,"tab":1,"url":"https://example.com/"});
        assert_eq!(decode_mutation(tab.clone()).unwrap().tab, 1);
        assert_eq!(
            decode_mutation(json!({"phase":"observed","tab":tab}))
                .unwrap()
                .window,
            3
        );
    }

    #[test]
    fn response_wait_observes_client_disconnect_before_deadline() {
        let (_tx, rx) = mpsc::channel();
        let mut probes = 0;
        let error = matching_response(
            &rx,
            "request",
            Instant::now() + Duration::from_secs(2),
            || {
                probes += 1;
                bail!("client disconnected")
            },
        )
        .unwrap_err();
        assert_eq!(probes, 1);
        assert_eq!(error.to_string(), "client disconnected");
    }
}
