use crate::{backend::Windows, bridge, ui, win};
use anyhow::{anyhow, bail, ensure, Result};
use desk_impulse_core::{
    config,
    engine::{self, Control},
    *,
};
use serde_json::{json, Value};
use std::{
    collections::{HashMap, VecDeque},
    fs,
    net::TcpListener,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc::{self, Receiver, Sender, SyncSender},
        Arc, Mutex, RwLock,
    },
    time::{Duration, Instant},
};
pub enum Job {
    Apply(Arc<Settings>),
    Run(String, InvocationContext, Option<Sender<Outcome>>),
    RunUi(String, win::UiInvocation),
    Scan,
    Identify,
    Tabs,
    Pause(bool),
    Import(PathBuf),
    Export(PathBuf),
    Register(String),
    Unregister,
}
pub enum Event {
    SystemTheme(bool),
    ApplyFailed(String),
    Show,
    Applied(Arc<Settings>),
    Status(String),
    Outcome(String, Outcome),
    Inventory(
        Vec<Window>,
        Vec<Display>,
        std::collections::BTreeMap<String, Vec<u8>>,
    ),
    Tabs(Vec<TabId>),
    Paused(bool),
}
struct QueuedAction {
    job: Job,
    revision: u64,
}
struct SettingsChange<'a>(&'a AtomicU64);
impl<'a> SettingsChange<'a> {
    fn begin(revision: &'a AtomicU64) -> Self {
        revision.fetch_add(1, Ordering::AcqRel);
        Self(revision)
    }
}
impl Drop for SettingsChange<'_> {
    fn drop(&mut self) {
        self.0.fetch_add(1, Ordering::Release);
    }
}
fn revision_valid(current: u64, queued: u64) -> bool {
    current == queued && current & 1 == 0
}

const MAX_OUTCOMES: usize = 100;
#[derive(Default)]
struct EventState {
    queue: VecDeque<Event>,
    wake: Option<Arc<dyn Fn() + Send + Sync>>,
    closed: bool,
}
#[derive(Clone, Default)]
pub struct EventBus(Arc<Mutex<EventState>>);
impl EventBus {
    // All non-history events are latest-value state notifications. Never accumulate
    // unbounded copies of inventories/settings while the UI is hidden or busy.
    pub fn send(&self, event: Event) -> std::result::Result<(), ()> {
        let (wake, removed) = {
            let mut s = self.0.lock().unwrap_or_else(|e| e.into_inner());
            if s.closed {
                return Err(());
            }
            let empty = s.queue.is_empty();
            let index = if matches!(&event, Event::Outcome(..)) {
                if s.queue
                    .iter()
                    .filter(|e| matches!(e, Event::Outcome(..)))
                    .count()
                    >= MAX_OUTCOMES
                {
                    s.queue.iter().position(|e| matches!(e, Event::Outcome(..)))
                } else {
                    None
                }
            } else {
                s.queue
                    .iter()
                    .position(|e| std::mem::discriminant(e) == std::mem::discriminant(&event))
            };
            let removed = index.and_then(|i| s.queue.remove(i));
            s.queue.push_back(event);
            (if empty { s.wake.clone() } else { None }, removed)
        };
        drop(removed);
        if let Some(wake) = wake {
            wake();
        }
        Ok(())
    }
    pub fn try_recv(&self) -> std::result::Result<Event, ()> {
        self.0
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .queue
            .pop_front()
            .ok_or(())
    }
    pub fn set_waker(&self, wake: impl Fn() + Send + Sync + 'static) {
        let wake: Arc<dyn Fn() + Send + Sync> = Arc::new(wake);
        let pending = {
            let mut s = self.0.lock().unwrap_or_else(|e| e.into_inner());
            s.wake = Some(wake.clone());
            !s.queue.is_empty()
        };
        if pending {
            wake();
        }
    }
    pub fn close(&self) {
        let queue = {
            let mut s = self.0.lock().unwrap_or_else(|e| e.into_inner());
            s.closed = true;
            s.wake = None;
            std::mem::take(&mut s.queue)
        };
        drop(queue);
    }
}

pub struct Client {
    pub jobs: SyncSender<Job>,
    actions: SyncSender<QueuedAction>,
    inventory: SyncSender<Job>,
    inventory_pending: Arc<std::sync::atomic::AtomicU8>,
    revision: Arc<AtomicU64>,
    pub events: EventBus,
    pub cancel: Arc<AtomicBool>,
    pub shutdown: Arc<AtomicBool>,
    pub path: PathBuf,
    pub initial: Arc<Settings>,
    pub visible: Arc<AtomicBool>,
    pub paused: bool,
    pub system_dark: bool,
}
impl Client {
    pub fn stop(&self) {
        self.shutdown.store(true, Ordering::Release);
        self.cancel.store(true, Ordering::Release);
    }
    pub fn submit(&self, job: Job) -> bool {
        if self.shutdown.load(Ordering::Acquire) {
            return false;
        }
        let bit = inventory_bit(&job);
        if bit != 0 {
            if self.inventory_pending.fetch_or(bit, Ordering::AcqRel) & bit != 0 {
                return true;
            }
            if self.inventory.try_send(job).is_ok() {
                return true;
            }
            self.inventory_pending.fetch_and(!bit, Ordering::AcqRel);
            return false;
        }
        if matches!(&job, Job::Run(..) | Job::RunUi(..)) {
            self.actions
                .try_send(QueuedAction {
                    job,
                    revision: self.revision.load(Ordering::Acquire),
                })
                .is_ok()
        } else {
            self.jobs.try_send(job).is_ok()
        }
    }
}
const UPDATE: u32 = 0x8001;
const HOTKEY: u32 = 0x0312;
enum HotCommand {
    Set(Vec<TriggerSpec>, Sender<Result<()>>, Instant),
    Quit,
}
struct HotService {
    tx: Sender<HotCommand>,
    thread: u32,
    blocked: Arc<AtomicBool>,
}
impl HotService {
    fn set(&self, triggers: Vec<TriggerSpec>) -> Result<()> {
        let (tx, rx) = mpsc::channel();
        let deadline = Instant::now() + Duration::from_secs(3);
        self.tx.send(HotCommand::Set(triggers, tx, deadline))?;
        if unsafe { win::PostThreadMessageW(self.thread, UPDATE, 0, 0) } == 0 {
            self.blocked.store(true, Ordering::Release);
            bail!("Hotkey service is unavailable; shortcuts blocked");
        }
        match rx.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
            Ok(result) => {
                if result.is_ok() {
                    self.blocked.store(false, Ordering::Release);
                }
                result
            }
            Err(e) => {
                self.blocked.store(true, Ordering::Release);
                Err(anyhow!("Hotkey registration timed out; shortcuts blocked until successful re-registration: {e}"))
            }
        }
    }
}
impl Drop for HotService {
    fn drop(&mut self) {
        let _ = self.tx.send(HotCommand::Quit);
        unsafe {
            win::PostThreadMessageW(self.thread, UPDATE, 0, 0);
        }
    }
}
struct Registration {
    id: i32,
    action: String,
}
fn replace_hotkeys(
    old: &mut HashMap<Hotkey, Registration>,
    triggers: Vec<TriggerSpec>,
    next: &mut i32,
) -> Result<()> {
    let wanted: HashMap<_, _> = triggers
        .into_iter()
        .filter(|t| t.enabled)
        .filter_map(|t| match t.kind {
            TriggerKind::Hotkey(h) => Some((h, t.action)),
            _ => None,
        })
        .collect();
    let mut added: Vec<(Hotkey, i32)> = Vec::new();
    for h in wanted.keys().filter(|h| !old.contains_key(*h)) {
        while old.values().any(|r| r.id == *next) || added.iter().any(|(_, id)| *id == *next) {
            *next = if *next >= 0xbfff { 1 } else { *next + 1 };
        }
        let id = *next;
        *next = if *next >= 0xbfff { 1 } else { *next + 1 };
        if unsafe { win::RegisterHotKey(0, id, h.modifiers | 0x4000, h.key) } == 0 {
            for (_, id) in added {
                unsafe {
                    win::UnregisterHotKey(0, id);
                }
            }
            return Err(anyhow!(
                "Shortcut {} is reserved or already in use; previous bindings retained",
                h.label()
            ));
        }
        added.push((h.clone(), id));
    }
    old.retain(|h, r| {
        if wanted.contains_key(h) {
            true
        } else {
            unsafe {
                win::UnregisterHotKey(0, r.id);
            }
            false
        }
    });
    for (h, id) in added {
        old.insert(
            h.clone(),
            Registration {
                id,
                action: wanted[&h].clone(),
            },
        );
    }
    for (h, r) in old.iter_mut() {
        r.action = wanted[h].clone();
    }
    Ok(())
}
fn start_hotkeys(
    jobs: SyncSender<QueuedAction>,
    events: EventBus,
    revision: Arc<AtomicU64>,
) -> Result<HotService> {
    let (tx, rx) = mpsc::channel();
    let (ready_tx, ready_rx) = mpsc::channel();
    let blocked = Arc::new(AtomicBool::new(true));
    let thread_blocked = blocked.clone();
    std::thread::Builder::new()
        .name("hotkey-message-loop".into())
        .spawn(move || {
            let mut msg = win::Msg::default();
            unsafe {
                win::PeekMessageW(&mut msg, 0, 0, 0, 0);
            }
            let hook = match win::Hook::install() {
                Ok(h) => h,
                Err(e) => {
                    let _ = ready_tx.send(Err(e.to_string()));
                    return;
                }
            };
            let _clipboard_owner = match win::ClipboardOwner::create() {
                Ok(owner) => Some(owner),
                Err(e) => {
                    let _ = events.send(Event::Status(format!("Clipboard owner unavailable: {e}")));
                    None
                }
            };
            win::seed_foreground();
            let _ = ready_tx.send(Ok(unsafe { win::GetCurrentThreadId() }));
            let mut active = HashMap::<Hotkey, Registration>::new();
            let mut next = 1;
            'messages: loop {
                if unsafe { win::GetMessageW(&mut msg, 0, 0, 0) } <= 0 {
                    break;
                }
                match msg.message {
                    UPDATE => {
                        while let Ok(cmd) = rx.try_recv() {
                            match cmd {
                                HotCommand::Set(triggers, reply, deadline) => {
                                    if Instant::now() >= deadline {
                                        let _ = reply.send(Err(anyhow!(
                                            "Expired hotkey registration request"
                                        )));
                                        continue;
                                    }
                                    let _ = reply.send(replace_hotkeys(
                                        &mut active,
                                        triggers,
                                        &mut next,
                                    ));
                                }
                                HotCommand::Quit => break 'messages,
                            }
                        }
                    }
                    HOTKEY => {
                        if let Some(r) = active.values().find(|r| {
                            r.id == msg.wparam as i32
                                && !thread_blocked.load(Ordering::Acquire)
                                && !win::RECORDING.load(Ordering::Acquire)
                        }) {
                            let ctx = win::capture_invocation("hotkey");
                            let revision = revision.load(Ordering::Acquire);
                            if revision & 1 == 0
                                && jobs
                                    .try_send(QueuedAction {
                                        job: Job::RunUi(r.action.clone(), ctx),
                                        revision,
                                    })
                                    .is_err()
                            {
                                let _ = events.send(Event::Status("Action queue is full".into()));
                            }
                        }
                    }
                    _ => unsafe {
                        win::TranslateMessage(&msg);
                        win::DispatchMessageW(&msg);
                    },
                }
            }
            for r in active.values() {
                unsafe {
                    win::UnregisterHotKey(0, r.id);
                }
            }
            drop(hook);
        })?;
    let thread = ready_rx
        .recv_timeout(Duration::from_secs(3))?
        .map_err(|e| anyhow!("{e}"))?;
    Ok(HotService {
        tx,
        thread,
        blocked,
    })
}
fn config_path() -> Result<PathBuf> {
    let exe = std::env::current_exe()?;
    let portable = exe
        .parent()
        .ok_or_else(|| anyhow!("Executable directory missing"))?
        .join("DeskImpulse-data");
    let probe = portable.join(format!(".write-test-{}", std::process::id()));
    if fs::create_dir_all(&portable).is_ok()
        && fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&probe)
            .is_ok()
    {
        let _ = fs::remove_file(probe);
        return Ok(portable.join("settings.json"));
    }
    Ok(bridge::user_dir()?.join("settings.json"))
}
fn startup(enable: bool) -> Result<()> {
    let key = r"Software\Microsoft\Windows\CurrentVersion\Run";
    if enable {
        let exe = std::env::current_exe()?;
        let value = format!("\"{}\" --tray", exe.display());
        win::registry_set(key, Some("DeskImpulse"), std::ffi::OsStr::new(&value))
    } else {
        win::registry_delete_value(key, "DeskImpulse")
    }
}

fn apply(
    candidate: Arc<Settings>,
    settings: &Arc<RwLock<Arc<Settings>>>,
    hot: &HotService,
    paused: bool,
    path: &Path,
) -> Result<()> {
    candidate.validate()?;
    let previous = settings
        .read()
        .map_err(|_| anyhow!("Settings lock unavailable"))?
        .clone();
    let rebind =
        !paused && (candidate.triggers != previous.triggers || hot.blocked.load(Ordering::Acquire));
    if rebind {
        hot.set(candidate.triggers.clone())?;
    }
    if candidate.autostart != previous.autostart {
        if let Err(e) = startup(candidate.autostart) {
            if rebind {
                hot.set(previous.triggers.clone()).map_err(|rollback| {
                    anyhow!("Startup update failed: {e}; hotkey rollback failed: {rollback}")
                })?;
            }
            return Err(e);
        }
    }
    if let Err(e) = config::save(path, &candidate, win::atomic_replace) {
        let hot_result = if rebind {
            hot.set(previous.triggers.clone())
        } else {
            Ok(())
        };
        let startup_result = if candidate.autostart != previous.autostart {
            startup(previous.autostart)
        } else {
            Ok(())
        };
        if hot_result.is_err() || startup_result.is_err() {
            bail!(
                "Settings write failed: {e}; rollback incomplete (hotkeys: {}, startup: {})",
                hot_result.is_ok(),
                startup_result.is_ok()
            );
        }
        return Err(e);
    }
    let old = {
        let mut lock = settings
            .write()
            .map_err(|_| anyhow!("Settings lock unavailable"))?;
        std::mem::replace(&mut *lock, candidate)
    };
    drop(old);
    Ok(())
}
fn worker(
    rx: Receiver<Job>,
    events: EventBus,
    settings: Arc<RwLock<Arc<Settings>>>,
    hot: HotService,
    path: PathBuf,
    paused_state: Arc<AtomicBool>,
    lifecycle: (Arc<AtomicU64>, Arc<AtomicBool>),
) {
    let (revision, shutdown) = lifecycle;
    while let Ok(job) = rx.recv() {
        if shutdown.load(Ordering::Acquire) {
            break;
        }
        let settings_job = matches!(&job, Job::Apply(_) | Job::Import(_));
        let paused = paused_state.load(Ordering::Acquire);
        let _change = if settings_job || matches!(&job, Job::Pause(_)) {
            Some(SettingsChange::begin(&revision))
        } else {
            None
        };
        let result: Result<()> = (|| {
            match job {
                Job::Apply(s) => {
                    apply(s.clone(), &settings, &hot, paused, &path)?;
                    let _ = events.send(Event::Applied(s));
                }
                Job::Import(p) => {
                    let s = Arc::new(config::read(&p)?);
                    apply(s.clone(), &settings, &hot, paused, &path)?;
                    let _ = events.send(Event::Applied(s));
                }
                Job::Export(p) => {
                    let s = settings
                        .read()
                        .map_err(|_| anyhow!("Settings lock unavailable"))?
                        .clone();
                    config::save(&p, &s, win::atomic_replace)?;
                    let _ = events.send(Event::Status(
                        "Settings exported; file contains private snippets and action parameters"
                            .into(),
                    ));
                }
                Job::Pause(v) => {
                    let triggers = if v {
                        vec![]
                    } else {
                        settings
                            .read()
                            .map_err(|_| anyhow!("Settings lock unavailable"))?
                            .triggers
                            .clone()
                    };
                    hot.set(triggers)?;
                    paused_state.store(v, Ordering::Release);
                    let _ = events.send(Event::Paused(v));
                }
                Job::Scan | Job::Identify | Job::Tabs => {
                    bail!("Inventory request routed to settings queue")
                }
                Job::Register(id) => {
                    bridge::register(&id)?;
                    let _ = events.send(Event::Status(
                        "Native host registered. Reload the Chrome extension.".into(),
                    ));
                }
                Job::Unregister => {
                    bridge::unregister()?;
                    let _ = events.send(Event::Status("Native host unregistered".into()));
                }
                Job::Run(..) | Job::RunUi(..) => bail!("Invocation routed to settings queue"),
            }
            Ok(())
        })();
        if let Err(e) = result {
            let _ = events.send(if settings_job {
                Event::ApplyFailed(e.to_string())
            } else {
                Event::Status(e.to_string())
            });
        }
    }
}
fn inventory_bit(job: &Job) -> u8 {
    match job {
        Job::Scan => 1,
        Job::Identify => 2,
        Job::Tabs => 4,
        _ => 0,
    }
}
fn inventory_worker(
    rx: Receiver<Job>,
    events: EventBus,
    pending: Arc<std::sync::atomic::AtomicU8>,
    shutdown: Arc<AtomicBool>,
) {
    let mut icon_cache = std::collections::BTreeMap::<String, Option<Vec<u8>>>::new();
    while let Ok(job) = rx.recv() {
        if shutdown.load(Ordering::Acquire) {
            break;
        }
        let bit = inventory_bit(&job);
        let result: Result<()> = (|| {
            match job {
                Job::Scan => {
                    let windows = win::windows();
                    let executables: std::collections::BTreeSet<_> = windows
                        .iter()
                        .map(|w| w.executable.as_str())
                        .filter(|s| !s.is_empty())
                        .collect();
                    icon_cache.retain(|exe, _| executables.contains(exe.as_str()));
                    for exe in executables.into_iter().take(256) {
                        if shutdown.load(Ordering::Acquire) {
                            break;
                        }
                        icon_cache
                            .entry(exe.to_owned())
                            .or_insert_with(|| win::window_icon(exe));
                    }
                    let icons = icon_cache
                        .iter()
                        .filter_map(|(exe, icon)| icon.as_ref().map(|i| (exe.clone(), i.clone())))
                        .collect();
                    let _ = events.send(Event::Inventory(windows, win::displays(), icons));
                }
                Job::Identify => {
                    win::identify_displays()?;
                    let _ = events.send(Event::Status("Displays identified".into()));
                }
                Job::Tabs => {
                    let c = Control {
                        cancelled: &shutdown,
                        deadline: Instant::now() + Duration::from_secs(15),
                    };
                    let tabs = bridge::tabs(&c)?;
                    let _ = events.send(Event::Tabs(tabs));
                }

                _ => bail!("Unexpected inventory request"),
            }
            Ok(())
        })();
        pending.fetch_and(!bit, Ordering::AcqRel);
        if let Err(e) = result {
            let _ = events.send(Event::Status(e.to_string()));
        }
    }
}
fn begin_action(cancel: &AtomicBool, shutdown: &AtomicBool) -> bool {
    if shutdown.load(Ordering::Acquire) {
        return false;
    }
    cancel.store(false, Ordering::Release);
    if shutdown.load(Ordering::Acquire) {
        cancel.store(true, Ordering::Release);
        return false;
    }
    true
}
fn action_worker(
    rx: Receiver<QueuedAction>,
    events: EventBus,
    settings: Arc<RwLock<Arc<Settings>>>,
    cancel: Arc<AtomicBool>,
    paused_state: Arc<AtomicBool>,
    revision: Arc<AtomicU64>,
    shutdown: Arc<AtomicBool>,
) {
    let mut platform = Windows::default();
    while let Ok(queued) = rx.recv() {
        if shutdown.load(Ordering::Acquire) {
            break;
        }
        let queued_revision = queued.revision;
        let job = queued.job;
        let job = match job {
            Job::RunUi(id, seed) => {
                if seed.expired() {
                    continue_run_rejected(None, &events, &id, "Queued shortcut expired");
                    continue;
                }
                Job::Run(id, win::resolve_ui_invocation(seed), None)
            }
            other => other,
        };

        let result: Result<()> = (|| {
            match job {
                Job::RunUi(..) => bail!("UI invocation was not normalized"),
                Job::Run(id, ctx, response) => {
                    let paused = paused_state.load(Ordering::Acquire);
                    if (ctx.source == "cli" && win::invocation_expired(&ctx))
                        || (paused && ctx.source == "hotkey")
                    {
                        continue_run_rejected(
                            response,
                            &events,
                            &id,
                            if paused && ctx.source == "hotkey" {
                                "Shortcut paused"
                            } else {
                                "Queued CLI request expired"
                            },
                        );
                        return Ok(());
                    }
                    if !revision_valid(revision.load(Ordering::Acquire), queued_revision) {
                        continue_run_rejected(
                            response,
                            &events,
                            &id,
                            "Settings changed before action started",
                        );
                        return Ok(());
                    }
                    if !begin_action(&cancel, &shutdown) {
                        continue_run_rejected(
                            response,
                            &events,
                            &id,
                            "Application is shutting down",
                        );
                        return Ok(());
                    }
                    let s = settings
                        .read()
                        .map_err(|_| anyhow!("Settings lock unavailable"))?
                        .clone();
                    if !revision_valid(revision.load(Ordering::Acquire), queued_revision) {
                        continue_run_rejected(
                            response,
                            &events,
                            &id,
                            "Settings changed before action started",
                        );
                        return Ok(());
                    }
                    let out = engine::run(&mut platform, &s, &id, &ctx, &cancel);
                    if let Some(tx) = response {
                        let _ = tx.send(out.clone());
                    }
                    // Keep diagnostics free of raw OS/bridge errors that may contain paths or URLs.
                    let safe = if matches!(out.status, Status::Success | Status::Partial)
                        || [
                            "Window is missing",
                            "Window closed",
                            "Windows refused",
                            "Window minimum",
                            "Target display",
                            "Display identity",
                            "Clipboard is busy",
                            "Chrome bridge disconnected",
                            "Requested Chrome profile",
                            "Exact browser tab",
                            "No matching application",
                            "No unambiguous",
                            "Multiple new windows",
                            "Workflow output",
                            "Required workflow",
                            "No eligible",
                            "Action missing",
                            "No layout",
                            "Durable window",
                        ]
                        .iter()
                        .any(|p| out.message.starts_with(p))
                    {
                        out.message.clone()
                    } else {
                        format!("{:?}: action did not complete", out.status)
                    };
                    let _ = events.send(Event::Outcome(
                        id,
                        Outcome {
                            status: out.status.clone(),
                            message: safe,
                            output: None,
                        },
                    ));
                }
                _ => bail!("Settings job routed to invocation queue"),
            }
            Ok(())
        })();
        if let Err(e) = result {
            let _ = events.send(Event::Status(e.to_string()));
        }
    }
}

fn endpoint_path() -> Result<PathBuf> {
    Ok(bridge::user_dir()?.join("instance.json"))
}
fn local_server(
    jobs: SyncSender<QueuedAction>,
    revision: Arc<AtomicU64>,
    settings: Arc<RwLock<Arc<Settings>>>,
    visible: Arc<AtomicBool>,
    events: EventBus,
    shutdown: Arc<AtomicBool>,
) -> Result<(PathBuf, u16)> {
    let listener = TcpListener::bind(("127.0.0.1", 0))?;
    let endpoint = bridge::Endpoint {
        port: listener.local_addr()?.port(),
        token: bridge::token()?,
        profile: "desktop".into(),
    };
    let path = endpoint_path()?;
    fs::write(&path, serde_json::to_vec(&endpoint)?)?;
    let port = endpoint.port;
    std::thread::Builder::new().name("ipc-listener".into()).spawn(move || {
        let clients = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let runs=Arc::new(std::sync::atomic::AtomicUsize::new(0));
        for socket in listener.incoming() {
            if shutdown.load(Ordering::Acquire){break;}
            let Ok(mut socket) = socket else { let _=events.send(Event::Status("Local IPC listener stopped".into())); break };
            if clients.fetch_add(1, Ordering::AcqRel) >= 8 {
                clients.fetch_sub(1, Ordering::AcqRel);
                continue;
            }
            let (clients, endpoint, jobs, settings, visible, events, revision) = (
                clients.clone(),
                endpoint.clone(),
                jobs.clone(),
                settings.clone(),
                visible.clone(),
                events.clone(),
                revision.clone(),
            );
            let slots = clients.clone();
            let runs=runs.clone();let closing=shutdown.clone();
            if std::thread::Builder::new().name("ipc-client".into()).spawn(move || {
                struct ClientSlot(Arc<std::sync::atomic::AtomicUsize>);
                impl Drop for ClientSlot {
                    fn drop(&mut self) {
                        self.0.fetch_sub(1, Ordering::AcqRel);
                    }
                }
                let _slot = ClientSlot(clients);
                let _ = socket.set_read_timeout(Some(Duration::from_secs(2)));
                let _ = socket.set_write_timeout(Some(Duration::from_secs(2)));
                let Ok(req) = bridge::read_socket_frame(
                    &mut socket,
                    Instant::now() + Duration::from_secs(2),
                    None,
                    65536,
                ) else {
                    return;
                };
                if closing.load(Ordering::Acquire)||req["token"].as_str() != Some(endpoint.token.as_str()) {
                    return;
                }
                let body = &req["body"];
                let result: Result<Value> = (|| match body["op"].as_str() {
                    Some("show") => {
                        visible.store(true, Ordering::Release);
                        let _ = events.send(Event::Show);
                        Ok(json!(true))
                    }
                    Some("list") => {
                        let s = settings
                            .read()
                            .map_err(|_| anyhow!("Settings unavailable"))?.clone();
                        Ok(json!(s
                            .actions
                            .iter()
                            .map(|a| json!({"id":a.id,"name":a.name}))
                            .collect::<Vec<_>>()))
                    }
                    Some("run") => {
                        if runs.fetch_add(1,Ordering::AcqRel)>=4{runs.fetch_sub(1,Ordering::AcqRel);bail!("Too many concurrent CLI actions");}
                        let _run_slot=ClientSlot(runs);
                        let id = body["id"]
                            .as_str()
                            .ok_or_else(|| anyhow!("Action ID required"))?
                            .to_owned();
                        let (tx, rx) = mpsc::channel();
                        jobs.try_send(QueuedAction {
                            job: Job::Run(id, win::snapshot_external("cli"), Some(tx)),
                            revision: revision.load(Ordering::Acquire),
                        })
                        .map_err(|_| anyhow!("Action queue is full"))?;
                        let result = rx.recv_timeout(Duration::from_secs(310))?;
                        Ok(
                            json!({"status":result.status,"message":if result.status==Status::Success{"Action completed"}else{"Action did not fully complete"}}),
                        )
                    }
                    _ => Err(anyhow!("Unsupported command")),
                })();
                let reply = match result {
                    Ok(v) => json!({"token":endpoint.token,"ok":true,"result":v}),
                    Err(e) => json!({"token":endpoint.token,"ok":false,"error":e.to_string()}),
                };
                let _ = bridge::write_socket_frame(&mut socket,&reply,Instant::now()+Duration::from_secs(2),None);
            }).is_err(){slots.fetch_sub(1,Ordering::AcqRel);}
        }
    })?;
    Ok((path, port))
}
fn remote(body: Value) -> Result<Value> {
    let path = endpoint_path()?;
    let e: bridge::Endpoint = serde_json::from_slice(&fs::read(path)?)?;
    let timeout = if body["op"] == "run" {
        Duration::from_secs(315)
    } else {
        Duration::from_secs(3)
    };
    bridge::send(&e, body, timeout)
}
pub fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().is_some_and(|a| a == "--version") {
        println!("DeskImpulse {}", env!("CARGO_PKG_VERSION"));
        return Ok(());
    }
    if args.first().is_some_and(|a| a == "--self-test") {
        let s = Settings::default();
        s.validate()?;
        let bytes = serde_json::to_vec(&s)?;
        config::decode(&bytes)?;
        ensure!(
            std::mem::size_of::<usize>() == 8,
            "Portable x64 target required"
        );
        println!("Self-test passed: schema and x64");
        return Ok(());
    }
    if let Some(origin) = args
        .first()
        .filter(|a| a.starts_with("chrome-extension://"))
    {
        return bridge::native_host(origin);
    }
    if args.first().is_some_and(|s| s == "--list" || s == "--run") {
        let body = if args[0] == "--list" {
            json!({"op":"list"})
        } else {
            json!({"op":"run","id":args.get(1).ok_or_else(||anyhow!("Usage: --run ACTION_ID"))?})
        };
        let result = remote(body)?;
        println!("{}", serde_json::to_string_pretty(&result)?);
        if result.get("status").is_some() && result["status"] != "Success" {
            std::process::exit(2)
        }
        return Ok(());
    }
    win::dpi_init();
    let mutex = win::Owned(unsafe {
        win::CreateMutexW(
            std::ptr::null(),
            0,
            win::wide("Local\\DeskImpulse-v1").as_ptr(),
        )
    });
    let error = unsafe { win::GetLastError() };
    ensure!(mutex.0 != 0, "Single-instance mutex unavailable");
    if error == 183 {
        remote(json!({"op":"show"}))?;
        return Ok(());
    }
    let path = config_path()?;
    let (initial, recovered) = config::load(&path)?;
    let initial = Arc::new(initial);
    let settings = Arc::new(RwLock::new(initial.clone()));
    let (cancel, visible) = (
        Arc::new(AtomicBool::new(false)),
        Arc::new(AtomicBool::new(!args.iter().any(|a| a == "--tray"))),
    );
    let (job_tx, job_rx) = mpsc::sync_channel(8);
    let (action_tx, action_rx) = mpsc::sync_channel(16);
    let (inventory_tx, inventory_rx) = mpsc::sync_channel(3);
    let inventory_pending = Arc::new(std::sync::atomic::AtomicU8::new(0));
    let revision = Arc::new(AtomicU64::new(0));
    let shutdown = Arc::new(AtomicBool::new(false));
    let event_tx = EventBus::default();
    let event_rx = event_tx.clone();
    let system_dark = win::system_dark();
    let theme_events = event_tx.clone();
    std::thread::Builder::new()
        .name("theme-notification".into())
        .spawn(move || {
            if let Err(e) =
                win::watch_system_theme(|dark| theme_events.send(Event::SystemTheme(dark)).is_ok())
            {
                let _ = theme_events.send(Event::Status(format!(
                    "System theme notification unavailable: {e}"
                )));
            }
        })?;
    let hot = start_hotkeys(action_tx.clone(), event_tx.clone(), revision.clone())?;
    let paused = match hot.set(initial.triggers.clone()) {
        Ok(()) => false,
        Err(e) => {
            let _ = event_tx.send(Event::Status(e.to_string()));
            true
        }
    };
    if recovered {
        let _ = event_tx.send(Event::Status("Recovered settings from backup".into()));
    }
    let paused_state = Arc::new(AtomicBool::new(paused));
    let (endpoint, ipc_port) = local_server(
        action_tx.clone(),
        revision.clone(),
        settings.clone(),
        visible.clone(),
        event_tx.clone(),
        shutdown.clone(),
    )?;
    let worker_path = path.clone();
    let (control_events, control_settings, control_paused, control_revision) = (
        event_tx.clone(),
        settings.clone(),
        paused_state.clone(),
        revision.clone(),
    );
    let control_shutdown = shutdown.clone();
    std::thread::Builder::new()
        .name("settings-worker".into())
        .spawn(move || {
            worker(
                job_rx,
                control_events,
                control_settings,
                hot,
                worker_path,
                control_paused,
                (control_revision, control_shutdown),
            )
        })?;
    let inventory_events = event_tx.clone();
    let inventory_state = inventory_pending.clone();
    let inventory_shutdown = shutdown.clone();
    std::thread::Builder::new()
        .name("inventory-worker".into())
        .spawn(move || {
            inventory_worker(
                inventory_rx,
                inventory_events,
                inventory_state,
                inventory_shutdown,
            )
        })?;
    let (action_cancel, action_revision) = (cancel.clone(), revision.clone());
    let action_shutdown = shutdown.clone();
    std::thread::Builder::new()
        .name("action-worker".into())
        .spawn(move || {
            action_worker(
                action_rx,
                event_tx,
                settings,
                action_cancel,
                paused_state,
                action_revision,
                action_shutdown,
            )
        })?;
    let client = Client {
        jobs: job_tx,
        actions: action_tx,
        inventory: inventory_tx,
        inventory_pending,
        revision,
        events: event_rx,
        cancel,
        shutdown: shutdown.clone(),
        path,
        initial,
        visible,
        paused,
        system_dark,
    };
    let shutdown_events = client.events.clone();
    let shutdown_cancel = client.cancel.clone();
    let result = ui::run(client);
    shutdown.store(true, Ordering::Release);
    shutdown_cancel.store(true, Ordering::Release);
    shutdown_events.close();
    let _ = std::net::TcpStream::connect_timeout(
        &std::net::SocketAddr::from(([127, 0, 0, 1], ipc_port)),
        Duration::from_millis(100),
    );
    let _ = fs::remove_file(endpoint);
    drop(mutex);
    result
}

fn continue_run_rejected(
    response: Option<Sender<Outcome>>,
    events: &EventBus,
    id: &str,
    reason: &str,
) {
    let out = Outcome::new(Status::Cancelled, reason);
    if let Some(tx) = response {
        let _ = tx.send(out.clone());
    }
    let _ = events.send(Event::Outcome(id.into(), out));
}

#[cfg(test)]
mod dispatch_tests {
    use super::*;
    #[test]
    fn settings_transactions_invalidate_queued_actions() {
        let rev = AtomicU64::new(0);
        assert!(revision_valid(rev.load(Ordering::Acquire), 0));
        {
            let _change = SettingsChange::begin(&rev);
            assert!(!revision_valid(rev.load(Ordering::Acquire), 0));
            assert!(!revision_valid(1, 1));
        }
        assert!(!revision_valid(rev.load(Ordering::Acquire), 0));
        assert!(revision_valid(rev.load(Ordering::Acquire), 2));
    }
    #[test]
    fn action_queue_saturation_does_not_block_control_queue() {
        let (jobs, control) = mpsc::sync_channel(1);
        let (actions, action_rx) = mpsc::sync_channel(1);
        let (inventory, _inventory_rx) = mpsc::sync_channel(3);
        let events = EventBus::default();
        let c = Client {
            jobs,
            actions,
            inventory,
            inventory_pending: Arc::new(std::sync::atomic::AtomicU8::new(0)),
            revision: Arc::new(AtomicU64::new(0)),
            events,
            cancel: Arc::new(AtomicBool::new(false)),
            shutdown: Arc::new(AtomicBool::new(false)),
            path: PathBuf::new(),
            initial: Arc::new(Settings::default()),
            visible: Arc::new(AtomicBool::new(false)),
            paused: false,
            system_dark: false,
        };
        assert!(c.submit(Job::Run("a".into(), InvocationContext::default(), None)));
        assert!(!c.submit(Job::Run("b".into(), InvocationContext::default(), None)));
        assert!(c.submit(Job::Pause(true)));
        assert!(matches!(control.try_recv().unwrap(), Job::Pause(true)));
        assert!(matches!(action_rx.try_recv().unwrap().job, Job::Run(..)));
    }
}

#[cfg(test)]
mod mailbox_tests {
    use super::*;
    #[test]
    fn event_storm_is_bounded_and_keeps_settings_completion() {
        let bus = EventBus::default();
        let wakes = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let count = wakes.clone();
        bus.set_waker(move || {
            count.fetch_add(1, Ordering::Relaxed);
        });
        bus.send(Event::Applied(Arc::new(Settings::default())))
            .unwrap();
        for n in 0..10000 {
            bus.send(Event::Outcome(n.to_string(), Outcome::success("done")))
                .unwrap();
            bus.send(Event::Status(n.to_string())).unwrap();
        }
        assert_eq!(wakes.load(Ordering::Relaxed), 1);
        assert!(matches!(bus.try_recv(), Ok(Event::Applied(_))));
        let (mut history, mut last) = (0, String::new());
        while let Ok(ev) = bus.try_recv() {
            match ev {
                Event::Outcome(..) => history += 1,
                Event::Status(s) => last = s,
                _ => panic!("Unexpected event"),
            }
        }
        assert_eq!(history, 100);
        assert_eq!(last, "9999");
        bus.send(Event::Show).unwrap();
        assert_eq!(wakes.load(Ordering::Relaxed), 2);
        bus.close();
        assert!(bus.send(Event::Show).is_err());
    }
    #[test]
    fn inventory_requests_coalesce_and_do_not_fill_control_queue() {
        let (jobs, control) = mpsc::sync_channel(1);
        let (actions, _action) = mpsc::sync_channel(1);
        let (inventory, rx) = mpsc::sync_channel(3);
        let c = Client {
            jobs,
            actions,
            inventory,
            inventory_pending: Arc::new(std::sync::atomic::AtomicU8::new(0)),
            revision: Arc::new(AtomicU64::new(0)),
            events: EventBus::default(),
            cancel: Arc::new(AtomicBool::new(false)),
            shutdown: Arc::new(AtomicBool::new(false)),
            path: PathBuf::new(),
            initial: Arc::new(Settings::default()),
            visible: Arc::new(AtomicBool::new(false)),
            paused: false,
            system_dark: false,
        };
        for _ in 0..1000 {
            assert!(c.submit(Job::Scan));
            assert!(c.submit(Job::Tabs));
        }
        assert!(c.submit(Job::Pause(true)));
        assert!(matches!(control.try_recv().unwrap(), Job::Pause(true)));
        assert!(matches!(rx.try_recv().unwrap(), Job::Scan));
        assert!(matches!(rx.try_recv().unwrap(), Job::Tabs));
        assert!(rx.try_recv().is_err());
    }
}

#[cfg(test)]
mod shutdown_tests {
    use super::*;
    #[test]
    fn shutdown_cannot_be_cleared_by_next_action() {
        let cancel = AtomicBool::new(true);
        let shutdown = AtomicBool::new(false);
        assert!(begin_action(&cancel, &shutdown));
        assert!(!cancel.load(Ordering::Acquire));
        shutdown.store(true, Ordering::Release);
        cancel.store(true, Ordering::Release);
        for _ in 0..100 {
            assert!(!begin_action(&cancel, &shutdown));
            assert!(cancel.load(Ordering::Acquire));
        }
    }
}

#[cfg(test)]
mod concurrent_stress_tests {
    use super::*;
    #[test]
    fn concurrent_producers_cannot_overflow_mailbox_or_lose_completion() {
        let bus = EventBus::default();
        let barrier = Arc::new(std::sync::Barrier::new(5));
        let mut threads = Vec::new();
        for producer in 0..4 {
            let bus = bus.clone();
            let barrier = barrier.clone();
            threads.push(std::thread::spawn(move || {
                barrier.wait();
                for n in 0..2500 {
                    bus.send(Event::Outcome(
                        format!("{producer}-{n}"),
                        Outcome::success("done"),
                    ))
                    .unwrap();
                    bus.send(Event::Status(n.to_string())).unwrap();
                }
            }));
        }
        barrier.wait();
        let settings = Arc::new(Settings::default());
        bus.send(Event::Applied(settings.clone())).unwrap();
        for thread in threads {
            thread.join().unwrap();
        }
        let (mut outcomes, mut statuses, mut completion) = (0, 0, false);
        while let Ok(event) = bus.try_recv() {
            match event {
                Event::Outcome(..) => outcomes += 1,
                Event::Status(_) => statuses += 1,
                Event::Applied(s) => completion = Arc::ptr_eq(&s, &settings),
                _ => panic!("Unexpected event"),
            }
        }
        assert_eq!(outcomes, MAX_OUTCOMES);
        assert_eq!(statuses, 1);
        assert!(completion);
    }
}
