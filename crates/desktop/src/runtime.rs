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
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc::{self, Receiver, Sender, SyncSender},
        Arc, Mutex, RwLock,
    },
    thread::JoinHandle,
    time::{Duration, Instant},
};
pub enum Job {
    Apply(Arc<Settings>),
    Run(String, InvocationContext, Option<Sender<Outcome>>),
    RunUi(String, win::UiInvocation),
    Scan(u64),
    ScanRebind(u64),
    Identify(Vec<Display>),
    Tabs(u64),
    Pause(bool),
    TogglePause,
    Import(PathBuf),
    Export(PathBuf),
    ExportDraft(PathBuf, Arc<Settings>),
    Register(String),
    Unregister,
    Shutdown,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum ControlKind {
    Pause,
    Chrome,
    Export,
    Identify,
}
impl ControlKind {
    pub fn pending_label(self) -> &'static str {
        match self {
            Self::Pause => "Updating shortcut state…",
            Self::Chrome => "Updating Chrome integration…",
            Self::Export => "Exporting settings…",
            Self::Identify => "Identifying displays…",
        }
    }
}
impl Job {
    pub fn control_kind(&self) -> Option<ControlKind> {
        match self {
            Self::Pause(_) => Some(ControlKind::Pause),
            Self::Register(_) | Self::Unregister => Some(ControlKind::Chrome),
            Self::Export(_) | Self::ExportDraft(..) => Some(ControlKind::Export),
            Self::Identify(_) => Some(ControlKind::Identify),
            _ => None,
        }
    }
}
pub enum Event {
    SystemTheme(bool),
    ApplyFailed(String),
    Show,
    Applied(Arc<Settings>),
    Status(String),
    ControlFinished(ControlKind, bool, String),
    ActionStarted(String),
    Outcome(String, Outcome),
    Inventory(
        Option<u64>,
        Vec<Window>,
        Vec<Display>,
        std::collections::BTreeMap<String, Vec<u8>>,
    ),
    Tabs(u64, Vec<TabId>),
    InventoryFailed(Option<u64>, String),
    TabsFailed(u64, String),
    Paused(bool),
    StartupVerified(bool),
    IdentifyFailed,
}
struct QueuedAction {
    job: Job,
    revision: u64,
    deadline: Instant,
}
const INVOCATION_TTL: Duration = Duration::from_secs(5);
fn invocation_is_current(deadline: Instant, now: Instant) -> bool {
    now < deadline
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
fn inventory_generation(event: &Event) -> Option<(u8, u64)> {
    match event {
        Event::Inventory(Some(id), ..) | Event::InventoryFailed(Some(id), _) => Some((1, *id)),
        Event::Tabs(id, _) | Event::TabsFailed(id, _) => Some((2, *id)),
        _ => None,
    }
}
#[derive(Default)]
struct EventState {
    queue: VecDeque<Event>,
    wake: Option<Arc<dyn Fn() + Send + Sync>>,
    closed: bool,
}
#[derive(Clone, Default)]
pub struct EventBus(Arc<Mutex<EventState>>);
impl EventBus {
    // Inventory successes/failures coalesce by request family and generation;
    // other state notifications coalesce by variant. Bound pending outcomes by MAX_OUTCOMES.
    // This bounds queued event count, not the size of an individual inventory.
    pub fn send(&self, event: Event) -> std::result::Result<(), ()> {
        let (wake, removed) = {
            let mut s = self.0.lock().unwrap_or_else(|e| e.into_inner());
            if s.closed {
                return Err(());
            }
            let wake_required = s.queue.is_empty() || matches!(&event, Event::Show);
            let index = if let Some((family, generation)) = inventory_generation(&event) {
                let pending = s
                    .queue
                    .iter()
                    .position(|e| inventory_generation(e).is_some_and(|(f, _)| f == family));
                if pending.is_some_and(|i| {
                    inventory_generation(&s.queue[i]).is_some_and(|(_, id)| id > generation)
                }) {
                    return Ok(());
                }
                pending
            } else if let Event::ControlFinished(kind, ..) = &event {
                s.queue
                    .iter()
                    .position(|e| matches!(e, Event::ControlFinished(other, ..) if other == kind))
            } else if matches!(&event, Event::Outcome(..)) {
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
            (if wake_required { s.wake.clone() } else { None }, removed)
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
    pub read_only: bool,
    pub initial: Arc<Settings>,
    pub visible: Arc<AtomicBool>,
    pub paused: bool,
    pub system_dark: bool,
}
impl Client {
    pub fn stop(&self) {
        self.shutdown.store(true, Ordering::Release);
        self.cancel.store(true, Ordering::Release);
        let _ = self.jobs.try_send(Job::Shutdown);
        let _ = self.inventory.try_send(Job::Shutdown);
        let _ = self.actions.try_send(QueuedAction {
            job: Job::Shutdown,
            revision: 0,
            deadline: Instant::now(),
        });
    }
    pub fn submit(&self, job: Job) -> bool {
        if self.shutdown.load(Ordering::Acquire) || (self.read_only && writes_settings(&job)) {
            return false;
        }
        let bit = inventory_bit(&job);
        if bit != 0 {
            if self.inventory_pending.fetch_or(bit, Ordering::AcqRel) & bit != 0 {
                // The caller must not interpret an older request as accepted.
                return false;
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
                    deadline: Instant::now() + INVOCATION_TTL,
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
}
struct HotService {
    tx: SyncSender<HotCommand>,
    thread: u32,
    blocked: Arc<AtomicBool>,
    alive: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
}
impl HotService {
    fn set(&self, triggers: Vec<TriggerSpec>) -> Result<()> {
        ensure!(
            self.alive.load(Ordering::Acquire),
            "Hotkey message thread exited"
        );
        let (tx, rx) = mpsc::channel();
        let deadline = Instant::now() + Duration::from_secs(3);
        if self
            .tx
            .try_send(HotCommand::Set(triggers, tx, deadline))
            .is_err()
        {
            self.blocked.store(true, Ordering::Release);
            bail!("Hotkey service is busy or unavailable; shortcuts blocked");
        }
        if unsafe { win::PostThreadMessageW(self.thread, UPDATE, 0, 0) } == 0 {
            self.blocked.store(true, Ordering::Release);
            bail!("Hotkey service is unavailable; shortcuts blocked");
        }
        match rx.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
            Ok(result) => {
                if Instant::now() >= deadline {
                    self.blocked.store(true, Ordering::Release);
                    bail!("Hotkey registration deadline expired; shortcuts blocked");
                }
                if result.is_ok() {
                    self.blocked.store(false, Ordering::Release);
                    if !self.alive.load(Ordering::Acquire) {
                        self.blocked.store(true, Ordering::Release);
                        bail!("Hotkey message thread exited");
                    }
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
        self.blocked.store(true, Ordering::Release);
        let deadline = Instant::now() + Duration::from_secs(5);
        while self.alive.load(Ordering::Acquire) {
            if unsafe { win::PostThreadMessageW(self.thread, 0x12, 0, 0) } != 0 {
                break;
            }
            if Instant::now() >= deadline {
                shutdown_timeout("hotkey message loop wake");
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        if let Some(handle) = self.handle.take() {
            if let Err(e) = join_worker(handle, deadline) {
                eprintln!("{e}");
            }
        }
    }
}
struct HotLoopGuard {
    alive: Arc<AtomicBool>,
    blocked: Arc<AtomicBool>,
    events: EventBus,
}
impl Drop for HotLoopGuard {
    fn drop(&mut self) {
        self.alive.store(false, Ordering::Release);
        self.blocked.store(true, Ordering::Release);
        let _ = self.events.send(Event::Paused(true));
    }
}
#[derive(Clone, Debug, PartialEq, Eq)]
struct Registration {
    id: i32,
    action: String,
}
trait HotkeyApi {
    fn register(&mut self, hotkey: &Hotkey, id: i32) -> bool;
    fn unregister(&mut self, id: i32) -> bool;
}
struct NativeHotkeys;
impl HotkeyApi for NativeHotkeys {
    fn register(&mut self, h: &Hotkey, id: i32) -> bool {
        unsafe { win::RegisterHotKey(0, id, h.modifiers | 0x4000, h.key) != 0 }
    }
    fn unregister(&mut self, id: i32) -> bool {
        unsafe { win::UnregisterHotKey(0, id) != 0 }
    }
}
#[derive(Debug)]
enum HotkeyFailure {
    Conflict(Hotkey),
    Removal,
    Rollback,
    StartupRollback,
    BothRollbacks,
}
impl std::fmt::Display for HotkeyFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self{
            Self::Conflict(h)=>write!(f,"Shortcut {} is reserved or already in use; previous bindings retained",h.label()),
            Self::Removal=>write!(f,"Windows refused shortcut removal; previous bindings retained"),
            Self::Rollback=>write!(f,"Hotkey rollback failed; shortcuts disabled until successful re-registration or restart"),
            Self::StartupRollback=>write!(f,"Windows autostart rollback could not be verified; review startup settings"),
            Self::BothRollbacks=>write!(f,"Autostart and hotkey rollback failed; shortcuts disabled; review startup settings"),
        }
    }
}
impl std::error::Error for HotkeyFailure {}
fn rollback_hotkeys(
    active: &mut HashMap<Hotkey, Registration>,
    before: &HashMap<Hotkey, Registration>,
    api: &mut impl HotkeyApi,
) -> bool {
    let extras: Vec<_> = active
        .keys()
        .filter(|h| !before.contains_key(*h))
        .cloned()
        .collect();
    let mut restored = true;
    for h in extras {
        if api.unregister(active[&h].id) {
            active.remove(&h);
        } else {
            restored = false;
        }
    }
    for (h, r) in before {
        if let std::collections::hash_map::Entry::Vacant(slot) = active.entry(h.clone()) {
            if api.register(h, r.id) {
                slot.insert(r.clone());
            } else {
                restored = false;
            }
        }
    }
    if restored {
        *active = before.clone();
    }
    restored
}
fn replace_hotkeys(
    old: &mut HashMap<Hotkey, Registration>,
    triggers: Vec<TriggerSpec>,
    next: &mut i32,
    blocked: &AtomicBool,
    api: &mut impl HotkeyApi,
) -> Result<()> {
    let wanted: HashMap<_, _> = triggers
        .into_iter()
        .filter(|t| t.enabled)
        .filter_map(|t| match t.kind {
            TriggerKind::Hotkey(h) => Some((h, t.action)),
            _ => None,
        })
        .collect();
    ensure!(
        old.len() + wanted.len() <= 0xbfff,
        "Hotkey registration capacity exceeded"
    );
    let before = old.clone();
    let result = (|| -> Result<()> {
        for (h, action) in &wanted {
            if old.contains_key(h) {
                continue;
            }
            while old.values().any(|r| r.id == *next) {
                *next = if *next >= 0xbfff { 1 } else { *next + 1 };
            }
            let id = *next;
            *next = if *next >= 0xbfff { 1 } else { *next + 1 };
            if !api.register(h, id) {
                return Err(HotkeyFailure::Conflict(h.clone()).into());
            }
            old.insert(
                h.clone(),
                Registration {
                    id,
                    action: action.clone(),
                },
            );
        }
        let removed: Vec<_> = old
            .keys()
            .filter(|h| !wanted.contains_key(*h))
            .cloned()
            .collect();
        for h in removed {
            if !api.unregister(old[&h].id) {
                return Err(HotkeyFailure::Removal.into());
            }
            old.remove(&h);
        }
        for (h, r) in old.iter_mut() {
            r.action = wanted[h].clone();
        }
        Ok(())
    })();
    if let Err(e) = result {
        if !rollback_hotkeys(old, &before, api) {
            blocked.store(true, Ordering::Release);
            return Err(HotkeyFailure::Rollback.into());
        }
        return Err(e);
    }
    Ok(())
}
#[derive(Debug)]
struct SettingsValidation(String);
impl std::fmt::Display for SettingsValidation {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}
impl std::error::Error for SettingsValidation {}

fn safe_control_error(error: &anyhow::Error, fallback: &str) -> String {
    if let Some(conflict) = error.downcast_ref::<config::SettingsConflict>() {
        return conflict.to_string();
    }
    if let Some(validation) = error.downcast_ref::<SettingsValidation>() {
        return validation.to_string();
    }
    if let Some(registration) = error.downcast_ref::<bridge::RegistrationIssue>() {
        return registration.to_string();
    }
    error
        .downcast_ref::<HotkeyFailure>()
        .map_or_else(|| fallback.to_owned(), ToString::to_string)
}
fn message_is_newer(message: u32, cutoff: u64, now: u64) -> bool {
    let age = u64::from((now as u32).wrapping_sub(message));
    age <= 5000 && now.checked_sub(age).is_some_and(|posted| posted > cutoff)
}
fn start_hotkeys(
    jobs: SyncSender<QueuedAction>,
    events: EventBus,
    revision: Arc<AtomicU64>,
) -> Result<HotService> {
    let (tx, rx) = mpsc::sync_channel(1);
    let (ready_tx, ready_rx) = mpsc::channel();
    let blocked = Arc::new(AtomicBool::new(true));
    let thread_blocked = blocked.clone();
    let alive = Arc::new(AtomicBool::new(true));
    let thread_alive = alive.clone();
    let handle = std::thread::Builder::new()
        .name("hotkey-message-loop".into())
        .spawn(move || {
            let _guard = HotLoopGuard {
                alive: thread_alive,
                blocked: thread_blocked.clone(),
                events: events.clone(),
            };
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
                Err(_) => {
                    let _ = events.send(Event::Status(
                        "Clipboard owner unavailable; snippet copying is disabled".into(),
                    ));
                    None
                }
            };
            win::seed_foreground();
            if ready_tx
                .send(Ok(unsafe { win::GetCurrentThreadId() }))
                .is_err()
            {
                return;
            }
            let mut active = HashMap::<Hotkey, Registration>::new();
            let mut next = 1;
            let mut api = NativeHotkeys;
            let mut registered_after = unsafe { win::GetTickCount64() };
            loop {
                let received = unsafe { win::GetMessageW(&mut msg, 0, 0, 0) };
                if received <= 0 {
                    if received < 0 {
                        thread_blocked.store(true, Ordering::Release);
                        let _ = events.send(Event::Paused(true));
                        let _ = events.send(Event::Status(
                            "Hotkey message loop failed; shortcuts unavailable".into(),
                        ));
                    }
                    break;
                }
                match msg.message {
                    UPDATE => {
                        while let Ok(HotCommand::Set(triggers, reply, deadline)) = rx.try_recv() {
                            if Instant::now() >= deadline {
                                let _ =
                                    reply.send(Err(anyhow!("Expired hotkey registration request")));
                                continue;
                            }
                            let result = replace_hotkeys(
                                &mut active,
                                triggers,
                                &mut next,
                                &thread_blocked,
                                &mut api,
                            );
                            registered_after = unsafe { win::GetTickCount64() };
                            let _ = reply.send(result);
                        }
                    }
                    HOTKEY => {
                        if let Some(r) = active.values().find(|r| {
                            r.id == msg.wparam as i32
                                && message_is_newer(msg.time, registered_after, unsafe {
                                    win::GetTickCount64()
                                })
                                && !thread_blocked.load(Ordering::Acquire)
                                && !win::RECORDING.load(Ordering::Acquire)
                        }) {
                            let revision = revision.load(Ordering::Acquire);
                            let deadline = Instant::now() + INVOCATION_TTL;
                            let ctx = win::capture_invocation("hotkey");
                            if revision & 1 == 0
                                && jobs
                                    .try_send(QueuedAction {
                                        job: Job::RunUi(r.action.clone(), ctx),
                                        revision,
                                        deadline,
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
            thread_blocked.store(true, Ordering::Release);
            for r in active.values() {
                if !api.unregister(r.id) {
                    let _ = events.send(Event::Status(
                        "Shortcut cleanup incomplete; message thread is exiting".into(),
                    ));
                }
            }
            drop(hook);
        })?;
    let ready = ready_rx
        .recv_timeout(Duration::from_secs(3))
        .map_err(anyhow::Error::from)
        .and_then(|result| result.map_err(|e| anyhow!("{e}")));
    drop(ready_rx);
    let thread = match ready {
        Ok(thread) => thread,
        Err(error) => {
            join_worker(handle, Instant::now() + Duration::from_secs(5))?;
            return Err(error);
        }
    };
    Ok(HotService {
        tx,
        thread,
        blocked,
        alive,
        handle: Some(handle),
    })
}
fn existing_config(path: &Path) -> Result<bool> {
    for file in [path.to_path_buf(), config::backup_path(path)] {
        match fs::symlink_metadata(&file) {
            Ok(_) => return Ok(true),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(e.into()),
        }
    }
    Ok(false)
}
fn choose_config(portable: &Path, local: impl FnOnce() -> Result<PathBuf>) -> Result<PathBuf> {
    let path = portable.join("settings.json");
    // Existing portable data remains authoritative even if the directory becomes read-only.
    if existing_config(&path)? {
        return Ok(path);
    }
    if fs::create_dir_all(portable).is_err() {
        return local();
    }
    let probe = portable.join(format!(".write-test-{}", bridge::token()?));
    match fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&probe)
    {
        Ok(file) => {
            drop(file);
            fs::remove_file(probe)?;
            Ok(path)
        }
        Err(_) => local(),
    }
}
fn config_path() -> Result<PathBuf> {
    let exe = std::env::current_exe()?;
    let portable = exe
        .parent()
        .ok_or_else(|| anyhow!("Executable directory missing"))?
        .join("DeskImpulse-data");
    if existing_config(&portable.join("settings.json"))? {
        return Ok(portable.join("settings.json"));
    }
    let local = bridge::user_dir()?.join("settings.json");
    choose_config_with_local(&portable, local)
}
fn choose_config_with_local(portable: &Path, local: PathBuf) -> Result<PathBuf> {
    if existing_config(&portable.join("settings.json"))? {
        return Ok(portable.join("settings.json"));
    }
    if existing_config(&local)? {
        return Ok(local);
    }
    choose_config(portable, || Ok(local))
}
fn validate_settings_files(path: &Path) -> Result<()> {
    use std::os::windows::fs::MetadataExt;
    for candidate in [path.to_path_buf(), config::backup_path(path)] {
        match fs::symlink_metadata(candidate) {
            Ok(meta) => ensure!(
                meta.is_file() && meta.file_attributes() & 0x400 == 0,
                "Settings and backup must be regular non-reparse files"
            ),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(error.into()),
        }
    }
    Ok(())
}

fn settings_access(path: &Path, explicit_read_only: bool) -> Result<Option<fs::File>> {
    validate_settings_files(path)?;
    if explicit_read_only {
        ensure!(
            existing_config(path)?,
            "Read-only mode requires existing settings"
        );
        return Ok(None);
    }
    match lock_settings(path) {
        Ok(lock) => Ok(Some(lock)),
        Err(error)
            if error.downcast_ref::<std::io::Error>().is_some_and(|e| {
                matches!(e.raw_os_error(), Some(5 | 19))
                    || (e.raw_os_error().is_none()
                        && e.kind() == std::io::ErrorKind::PermissionDenied)
            }) && existing_config(path)? =>
        {
            Ok(None)
        }
        Err(error) => Err(error),
    }
}

fn lock_settings(path: &Path) -> Result<fs::File> {
    use std::os::windows::fs::OpenOptionsExt;
    let parent = path
        .parent()
        .ok_or_else(|| anyhow!("Settings parent missing"))?;
    fs::create_dir_all(parent)?;
    let parent = fs::canonicalize(parent)?;
    let path = parent.join(
        path.file_name()
            .ok_or_else(|| anyhow!("Settings filename missing"))?,
    );
    use std::os::windows::fs::MetadataExt;
    let lock = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .share_mode(0)
        .custom_flags(0x0020_0000)
        .open(path.with_extension("json.lock"))
        .map_err(|error| anyhow::Error::new(error).context("Settings are locked or unavailable"))?;
    let metadata = lock.metadata()?;
    ensure!(
        metadata.is_file() && metadata.file_attributes() & 0x400 == 0,
        "Settings lock must be a regular non-reparse file"
    );
    validate_settings_files(&path)?;
    Ok(lock)
}

fn path_identity(path: &Path) -> Result<PathBuf> {
    let absolute = std::path::absolute(path)?;
    let mut current = absolute.as_path();
    let mut suffix = Vec::new();
    loop {
        match fs::canonicalize(current) {
            Ok(mut actual) => {
                for name in suffix.into_iter().rev() {
                    actual.push(name);
                }
                return Ok(actual);
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(e.into()),
        }
        let name = current
            .file_name()
            .ok_or_else(|| anyhow!("Path has no filename"))?;
        suffix.push(name);
        current = current
            .parent()
            .ok_or_else(|| anyhow!("Path has no parent"))?;
    }
}
fn safe_export(destination: &Path, active: &Path) -> Result<()> {
    let name = destination
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or_else(|| anyhow!("Export requires a normal filename"))?;
    ensure!(
        !name.contains(':') && !name.ends_with(['.', ' ']),
        "Export requires a normal filename"
    );
    let protected = [
        path_identity(active)?,
        path_identity(&config::backup_path(active))?,
    ];
    for candidate in [destination.to_path_buf(), config::backup_path(destination)] {
        let candidate = path_identity(&candidate)?;
        ensure!(
            !protected.iter().any(|p| p.to_string_lossy().to_lowercase()
                == candidate.to_string_lossy().to_lowercase()),
            "Export must not overwrite live settings or recovery backup"
        );
    }
    Ok(())
}
const STARTUP_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const STARTUP_NAME: &str = "DeskImpulse";
fn startup_value(enable: bool) -> Result<Option<std::ffi::OsString>> {
    if !enable {
        return Ok(None);
    }
    Ok(Some(startup_command(std::env::current_exe()?.as_os_str())?))
}
fn startup_command(exe: &std::ffi::OsStr) -> Result<std::ffi::OsString> {
    let mut value = std::ffi::OsString::from("\"");
    value.push(exe);
    value.push("\" --tray");
    use std::os::windows::ffi::OsStrExt;
    if value.encode_wide().count() > 260 {
        return Err(SettingsValidation(
            "Autostart command exceeds Windows Run length limit".into(),
        )
        .into());
    }
    Ok(value)
}
fn read_startup() -> Result<Option<std::ffi::OsString>> {
    win::registry_read_string(STARTUP_KEY, STARTUP_NAME)
}
fn write_startup(value: Option<&std::ffi::OsStr>) -> Result<()> {
    match value {
        Some(value) => win::registry_set(STARTUP_KEY, Some(STARTUP_NAME), value),
        None => win::registry_delete_value(STARTUP_KEY, STARTUP_NAME),
    }
}
fn startup_matches_saved(saved: &Settings) -> bool {
    startup_value(saved.autostart)
        .and_then(|desired| Ok(read_startup()? == desired))
        .unwrap_or(false)
}
fn startup_transaction(
    desired: Option<std::ffi::OsString>,
    mut read: impl FnMut() -> Result<Option<std::ffi::OsString>>,
    mut write: impl FnMut(Option<&std::ffi::OsStr>) -> Result<()>,
    commit: impl FnOnce() -> Result<()>,
) -> Result<()> {
    let previous = read()?;
    let changed = previous != desired;
    let result = (|| {
        if changed {
            write(desired.as_deref())?;
            ensure!(
                read()? == desired,
                "Windows autostart write could not be verified"
            );
        }
        commit()
    })();
    if result.is_err() && changed {
        match read() {
            Ok(actual) if actual == previous => {}
            Ok(actual) if actual == desired => {
                let restored = write(previous.as_deref())
                    .and_then(|_| read())
                    .is_ok_and(|actual| actual == previous);
                if !restored {
                    return Err(HotkeyFailure::StartupRollback.into());
                }
            }
            // An unrelated registry writer may have changed the value while
            // settings were being saved. Never overwrite an unowned value.
            _ => return Err(HotkeyFailure::StartupRollback.into()),
        }
    }
    result
}

fn apply(
    candidate: Arc<Settings>,
    settings: &Arc<RwLock<Arc<Settings>>>,
    hot: &HotService,
    paused: bool,
    path: &Path,
    disk: &mut config::DiskRevision,
) -> Result<()> {
    disk.verify(path)?;
    candidate
        .validate()
        .map_err(|error| SettingsValidation(error.to_string()))?;
    let previous = settings
        .read()
        .map_err(|_| anyhow!("Settings lock unavailable"))?
        .clone();
    let rebind =
        !paused && (candidate.triggers != previous.triggers || hot.blocked.load(Ordering::Acquire));
    if rebind {
        hot.set(candidate.triggers.clone())?;
    }
    let startup_result = startup_value(candidate.autostart).and_then(|desired| {
        startup_transaction(desired, read_startup, write_startup, || {
            config::save_checked(path, &candidate, disk, win::atomic_replace)
        })
    });
    if let Err(e) = startup_result {
        if rebind && hot.set(previous.triggers.clone()).is_err() {
            hot.blocked.store(true, Ordering::Release);
            if matches!(
                e.downcast_ref::<HotkeyFailure>(),
                Some(HotkeyFailure::StartupRollback)
            ) {
                return Err(HotkeyFailure::BothRollbacks.into());
            }
            return Err(HotkeyFailure::Rollback.into());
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
fn hotkeys_unavailable(paused: &AtomicBool, blocked: &AtomicBool) -> bool {
    paused.load(Ordering::Acquire) || blocked.load(Ordering::Acquire)
}
pub fn writes_settings(job: &Job) -> bool {
    matches!(
        job,
        Job::Apply(_) | Job::Import(_) | Job::Register(_) | Job::Unregister
    )
}

fn worker(
    rx: Receiver<Job>,
    events: EventBus,
    settings: Arc<RwLock<Arc<Settings>>>,
    hot: Arc<HotService>,
    path: PathBuf,
    paused_state: Arc<AtomicBool>,
    lifecycle: (Arc<AtomicU64>, Arc<AtomicBool>, bool, config::DiskRevision),
) {
    let (revision, shutdown, read_only, mut disk) = lifecycle;
    let mut reported_paused = hotkeys_unavailable(&paused_state, &hot.blocked);
    while let Ok(job) = rx.recv() {
        if shutdown.load(Ordering::Acquire) {
            break;
        }
        let settings_job = matches!(&job, Job::Apply(_) | Job::Import(_));
        let control_kind = job.control_kind();
        if read_only && writes_settings(&job) {
            let message = "Read-only settings: persistent changes are disabled".into();
            let _ = events.send(if settings_job {
                Event::ApplyFailed(message)
            } else if let Some(kind) = control_kind {
                Event::ControlFinished(kind, false, message)
            } else {
                Event::Status(message)
            });
            continue;
        }
        let failure = match &job {
            Job::Apply(_) => {
                "Settings could not be saved or applied; check values, disk and permissions"
            }
            Job::Import(_) => "Settings import failed; check file format and permissions",
            Job::Export(_) | Job::ExportDraft(..) => {
                "Settings export failed; check validity, choose a new file and check permissions"
            }
            Job::Pause(_) | Job::TogglePause => {
                "Shortcut state could not be changed; check conflicts or restart"
            }
            Job::Register(_) => {
                "Native host registration failed; check extension ID and permissions"
            }
            Job::Unregister => "Native host removal failed; check permissions",
            _ => "Control operation failed",
        };
        let paused = paused_state.load(Ordering::Acquire);
        let job = if matches!(&job, Job::TogglePause) {
            Job::Pause(!hotkeys_unavailable(&paused_state, &hot.blocked))
        } else {
            job
        };
        let _change = if settings_job || matches!(&job, Job::Pause(_) | Job::TogglePause) {
            Some(SettingsChange::begin(&revision))
        } else {
            None
        };
        let success_message = match &job {
            Job::Export(_) => {
                "Settings exported; file contains private snippets and action parameters"
            }
            Job::ExportDraft(..) => {
                "Draft exported; keep the private file and restart to reload external settings"
            }
            Job::Register(_) => "Native host registered. Reload the Chrome extension.",
            Job::Unregister => "Native host unregistered",
            _ => "Shortcut state updated",
        };
        let result: Result<()> = (|| {
            match job {
                Job::Apply(s) => {
                    apply(s.clone(), &settings, &hot, paused, &path, &mut disk)?;
                    let _ = events.send(Event::Applied(s));
                }
                Job::Import(p) => {
                    let s = Arc::new(config::read(&p)?);
                    apply(s.clone(), &settings, &hot, paused, &path, &mut disk)?;
                    let _ = events.send(Event::Applied(s));
                }
                Job::Export(p) => {
                    safe_export(&p, &path)?;
                    let s = settings
                        .read()
                        .map_err(|_| anyhow!("Settings lock unavailable"))?
                        .clone();
                    config::export_new(&p, &s, win::atomic_publish_new)?;
                }
                Job::ExportDraft(p, draft) => {
                    safe_export(&p, &path)?;
                    config::export_new(&p, &draft, win::atomic_publish_new)?;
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
                }
                Job::Scan(_) | Job::ScanRebind(_) | Job::Identify(_) | Job::Tabs(_) => {
                    bail!("Inventory request routed to settings queue")
                }
                Job::Register(id) => {
                    bridge::register(&id)?;
                }
                Job::Unregister => {
                    bridge::unregister()?;
                }
                Job::TogglePause => bail!("Toggle request was not normalized"),
                Job::Shutdown => bail!("Shutdown request outside shutdown"),
                Job::Run(..) | Job::RunUi(..) => bail!("Invocation routed to settings queue"),
            }
            Ok(())
        })();
        let effective_paused = hotkeys_unavailable(&paused_state, &hot.blocked);
        if reported_paused != effective_paused {
            reported_paused = effective_paused;
            let _ = events.send(Event::Paused(effective_paused));
        }
        if settings_job {
            let verified = settings.read().is_ok_and(|s| startup_matches_saved(&s));
            let _ = events.send(Event::StartupVerified(verified));
        }
        if let Err(e) = result {
            let _ = events.send(if settings_job {
                Event::ApplyFailed(safe_control_error(&e, failure))
            } else if let Some(kind) = control_kind {
                Event::ControlFinished(kind, false, safe_control_error(&e, failure))
            } else {
                Event::Status(safe_control_error(&e, failure))
            });
        } else if let Some(kind) = control_kind {
            let message = if kind == ControlKind::Pause {
                if effective_paused {
                    "Shortcuts paused"
                } else {
                    "Shortcuts active"
                }
            } else {
                success_message
            };
            let _ = events.send(Event::ControlFinished(kind, true, message.into()));
        }
    }
}
fn inventory_bit(job: &Job) -> u8 {
    match job {
        Job::Scan(_) => 1,
        Job::Identify(_) => 2,
        Job::Tabs(_) => 4,
        Job::ScanRebind(_) => 8,
        _ => 0,
    }
}
fn inventory_failure(bit: u8, request: Option<u64>, message: &str) -> Event {
    match bit {
        1 | 8 => Event::InventoryFailed(request, message.into()),
        4 => Event::TabsFailed(request.unwrap_or_default(), message.into()),
        2 => Event::IdentifyFailed,
        _ => Event::Status(message.into()),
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
        let request = match &job {
            Job::Scan(id) | Job::ScanRebind(id) | Job::Tabs(id) => Some(*id),
            _ => None,
        };
        let failure = match &job {
            Job::Scan(_) | Job::ScanRebind(_) => "Window inventory failed",
            Job::Identify(_) => "Display identification failed",
            Job::Tabs(_) => {
                "Browser inventory unavailable or incomplete; check the extension and profiles"
            }
            _ => "Inventory request failed",
        };
        let result: Result<Event> = (|| match job {
            Job::Scan(_) | Job::ScanRebind(_) => {
                let displays = win::displays()?;
                let windows = win::windows()?;
                anyhow::ensure!(
                    crate::backend::same_display_topology(&displays, &win::displays()?),
                    "Display topology changed during window inventory"
                );
                let executables: std::collections::BTreeSet<_> = windows
                    .iter()
                    .map(|w| w.executable.as_str())
                    .filter(|s| !s.is_empty())
                    .collect();
                let executables: std::collections::BTreeSet<_> =
                    executables.into_iter().take(256).collect();
                icon_cache.retain(|exe, _| executables.contains(exe.as_str()));
                for exe in executables {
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
                anyhow::ensure!(
                    crate::backend::same_display_topology(&displays, &win::displays()?),
                    "Display topology changed before inventory publication"
                );
                Ok(Event::Inventory(request, windows, displays, icons))
            }
            Job::Identify(displays) => {
                win::identify_displays(&displays)?;
                Ok(Event::ControlFinished(
                    ControlKind::Identify,
                    true,
                    "Displays identified".into(),
                ))
            }
            Job::Tabs(_) => {
                let c = Control {
                    cancelled: &shutdown,
                    deadline: Instant::now() + Duration::from_secs(15),
                };
                let tabs = bridge::tabs(&c)?;
                Ok(Event::Tabs(request.unwrap_or_default(), tabs))
            }

            _ => bail!("Unexpected inventory request"),
        })();
        pending.fetch_and(!bit, Ordering::AcqRel);
        let event = result.unwrap_or_else(|_| inventory_failure(bit, request, failure));
        let _ = events.send(event);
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
    shortcut_state: (Arc<AtomicBool>, Arc<AtomicBool>),
    revision: Arc<AtomicU64>,
    shutdown: Arc<AtomicBool>,
) {
    let (paused_state, blocked) = shortcut_state;
    let mut platform = Windows::default();
    while let Ok(queued) = rx.recv() {
        if shutdown.load(Ordering::Acquire) {
            break;
        }
        let queued_revision = queued.revision;
        let deadline = queued.deadline;
        let job = queued.job;
        let job = match job {
            Job::RunUi(id, seed) => {
                if seed.expired() || !invocation_is_current(deadline, Instant::now()) {
                    continue_run_rejected(None, &events, &id, "Queued shortcut expired");
                    continue;
                }
                let Some(ctx) = win::resolve_ui_invocation(seed) else {
                    continue_run_rejected(
                        None,
                        &events,
                        &id,
                        "Queued invocation expired during context resolution",
                    );
                    continue;
                };
                Job::Run(id, ctx, None)
            }
            other => other,
        };

        let result: Result<()> = (|| {
            match job {
                Job::RunUi(..) => bail!("UI invocation was not normalized"),
                Job::Run(id, ctx, response) => {
                    let paused = hotkeys_unavailable(&paused_state, &blocked);
                    if !invocation_is_current(deadline, Instant::now())
                        || (paused && ctx.source == "hotkey")
                    {
                        continue_run_rejected(
                            response,
                            &events,
                            &id,
                            if paused && ctx.source == "hotkey" {
                                "Shortcut paused"
                            } else {
                                "Queued invocation expired"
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
                    if ctx.source == "hotkey" && hotkeys_unavailable(&paused_state, &blocked) {
                        continue_run_rejected(
                            response,
                            &events,
                            &id,
                            "Shortcut paused or registration unavailable",
                        );
                        return Ok(());
                    }
                    if !invocation_is_current(deadline, Instant::now()) {
                        continue_run_rejected(
                            response,
                            &events,
                            &id,
                            "Queued invocation expired before execution",
                        );
                        return Ok(());
                    }
                    let _ = events.send(Event::ActionStarted(id.clone()));
                    let out = engine::run(&mut platform, &s, &id, &ctx, &cancel).redacted();
                    if let Some(tx) = response {
                        let _ = tx.send(out.clone());
                    }
                    let _ = events.send(Event::Outcome(id, out));
                }
                _ => bail!("Settings job routed to invocation queue"),
            }
            Ok(())
        })();
        if result.is_err() {
            let _ = events.send(Event::Status("Action dispatcher failed".into()));
        }
    }
}

fn wait_cli_outcome(
    rx: &Receiver<Outcome>,
    shutdown: &AtomicBool,
    deadline: Instant,
) -> Result<Outcome> {
    loop {
        ensure!(
            !shutdown.load(Ordering::Acquire),
            "Application is shutting down; action may have had side effects"
        );
        let remaining = deadline.saturating_duration_since(Instant::now());
        ensure!(!remaining.is_zero(), "CLI response deadline expired");
        match rx.recv_timeout(remaining.min(Duration::from_millis(100))) {
            Ok(outcome) => {
                ensure!(Instant::now() < deadline, "CLI response deadline expired");
                return Ok(outcome);
            }
            Err(mpsc::RecvTimeoutError::Timeout) => continue,
            Err(mpsc::RecvTimeoutError::Disconnected) => bail!("Action dispatcher stopped"),
        }
    }
}

fn endpoint_path() -> Result<PathBuf> {
    Ok(bridge::ipc_dir()?.join("instance.json"))
}
fn action_inventory(s: &Settings) -> Value {
    json!(s
        .actions
        .iter()
        .map(|a| json!({"id":a.id,"name":a.name}))
        .collect::<Vec<_>>())
}

const INVENTORY_CHUNK: usize = 128 * 1024;

#[derive(Default)]
struct ActionInventoryCache {
    snapshot: Option<(u64, Arc<str>)>,
}
impl ActionInventoryCache {
    fn snapshot(&mut self, settings: &Settings, revision: u64) -> Result<Arc<str>> {
        if let Some((cached, data)) = &self.snapshot {
            if *cached == revision {
                return Ok(data.clone());
            }
        }
        let data = serde_json::to_string(&action_inventory(settings))?;
        ensure!(
            data.len() as u64 <= config::MAX_CONFIG,
            "Action inventory exceeds configuration limit"
        );
        let data: Arc<str> = data.into();
        self.snapshot = Some((revision, data.clone()));
        Ok(data)
    }
}

fn inventory_page(data: &str, offset: usize, revision: u64) -> Result<Value> {
    ensure!(
        offset < data.len() && data.is_char_boundary(offset),
        "Invalid inventory offset"
    );
    let mut end = offset.saturating_add(INVENTORY_CHUNK).min(data.len());
    while !data.is_char_boundary(end) {
        end -= 1;
    }
    Ok(
        json!({"revision":revision,"offset":offset,"next":end,"done":end==data.len(),"chunk":&data[offset..end]}),
    )
}

fn local_server(
    jobs: SyncSender<QueuedAction>,
    revision: Arc<AtomicU64>,
    settings: Arc<RwLock<Arc<Settings>>>,
    visible: Arc<AtomicBool>,
    events: EventBus,
    shutdown: Arc<AtomicBool>,
) -> Result<(PathBuf, bridge::Endpoint, JoinHandle<()>)> {
    let mut endpoint = bridge::Endpoint::new("desktop".into())?;
    endpoint.enable_paged_inventory();
    let mut listener =
        desk_impulse::pipe::Listener::bind(&endpoint.token, crate::security::local_pipe_acl()?)?;
    let path = endpoint_path()?;
    let published = endpoint.clone();
    let handle = std::thread::Builder::new()
        .name("ipc-listener".into())
        .spawn(move || {
            let clients = Arc::new(std::sync::atomic::AtomicUsize::new(0));
            let runs = Arc::new(std::sync::atomic::AtomicUsize::new(0));
            let inventory_cache = Arc::new(Mutex::new(ActionInventoryCache::default()));
            let mut workers = Vec::<JoinHandle<()>>::new();
            while !shutdown.load(Ordering::Acquire) {
                let mut index = 0;
                while index < workers.len() {
                    if workers[index].is_finished() {
                        if workers.swap_remove(index).join().is_err() {
                            let _ = events.send(Event::Status("Local IPC client failed".into()));
                        }
                    } else {
                        index += 1;
                    }
                }
                if shutdown.load(Ordering::Acquire) {
                    break;
                }
                let mut socket = match listener.accept_for(Duration::from_millis(100)) {
                    Ok(Some(socket)) => socket,
                    Ok(None) => continue,
                    Err(_) => {
                        let _ = events.send(Event::Status("Local IPC listener stopped".into()));
                        break;
                    }
                };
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
                let runs = runs.clone();
                let closing = shutdown.clone();
                let inventory_cache = inventory_cache.clone();
                let worker =
                    std::thread::Builder::new()
                        .name("ipc-client".into())
                        .spawn(move || {
                            struct ClientSlot(Arc<std::sync::atomic::AtomicUsize>);
                            impl Drop for ClientSlot {
                                fn drop(&mut self) {
                                    self.0.fetch_sub(1, Ordering::AcqRel);
                                }
                            }
                            let _slot = ClientSlot(clients);
                            let Ok(req) = bridge::read_socket_frame(
                                &mut socket,
                                Instant::now() + Duration::from_secs(2),
                                None,
                                65536,
                            ) else {
                                return;
                            };
                            if closing.load(Ordering::Acquire)
                                || req["token"].as_str() != Some(endpoint.token.as_str())
                                || crate::security::verify_pipe_client(&socket).is_err()
                            {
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
                                        .map_err(|_| anyhow!("Settings unavailable"))?
                                        .clone();
                                    Ok(action_inventory(&s))
                                }
                                Some("list_page") => {
                                    let current = revision.load(Ordering::Acquire);
                                    ensure!(current & 1 == 0, "Settings transaction in progress");
                                    let offset = body["offset"].as_u64().and_then(|v| usize::try_from(v).ok()).ok_or_else(|| anyhow!("Inventory offset required"))?;
                                    ensure!((offset == 0 && body["revision"].is_null()) || body["revision"].as_u64() == Some(current), "Settings changed during inventory");
                                    let s = settings.read().map_err(|_| anyhow!("Settings unavailable"))?.clone();
                                    let data = inventory_cache
                                        .lock()
                                        .map_err(|_| anyhow!("Inventory cache unavailable"))?
                                        .snapshot(&s, current)?;
                                    let page = inventory_page(&data, offset, current)?;
                                    ensure!(revision_valid(revision.load(Ordering::Acquire), current), "Settings changed during inventory");
                                    Ok(page)
                                }
                                Some("run") => {
                                    if runs.fetch_add(1, Ordering::AcqRel) >= 4 {
                                        runs.fetch_sub(1, Ordering::AcqRel);
                                        bail!("Too many concurrent CLI actions");
                                    }
                                    let _run_slot = ClientSlot(runs);
                                    let id = body["id"]
                                        .as_str()
                                        .ok_or_else(|| anyhow!("Action ID required"))?;
                                    ensure!(!id.is_empty() && id.len() <= 128, "Invalid action ID");
                                    let id = id.to_owned();
                                    let deadline = Instant::now() + INVOCATION_TTL;
                                    let queued_revision = revision.load(Ordering::Acquire);
                                    let ctx = win::snapshot_external("cli");
                                    ensure!(
                                        invocation_is_current(deadline, Instant::now()),
                                        "CLI invocation expired during context resolution"
                                    );
                                    ensure!(
                                        !closing.load(Ordering::Acquire),
                                        "Application is shutting down"
                                    );
                                    let (tx, rx) = mpsc::channel();
                                    jobs.try_send(QueuedAction {
                                        job: Job::Run(id, ctx, Some(tx)),
                                        revision: queued_revision,
                                        deadline,
                                    })
                                    .map_err(|_| anyhow!("Action queue is full"))?;
                                    let result = wait_cli_outcome(
                                        &rx,
                                        &closing,
                                        Instant::now() + Duration::from_secs(310),
                                    )?;
                                    Ok(json!({"status":result.status,"message":result.message,"diagnostic":result.diagnostic,"details":result.details,"layouts":result.layouts}))
                                }
                                _ => Err(anyhow!("Unsupported command")),
                            })();
                            let reply = match result {
                                Ok(v) => json!({"token":endpoint.token,"ok":true,"result":v}),
                                Err(e) => {
                                    json!({"token":endpoint.token,"ok":false,"error":e.to_string()})
                                }
                            };
                            let reply = if serde_json::to_vec(&reply).is_ok_and(|bytes| bytes.len() < bridge::MAX) {
                                reply
                            } else {
                                json!({"token":endpoint.token,"ok":false,"error":"Response exceeds IPC limit; use a matching client with paged inventory support"})
                            };
                            let _ = bridge::reply_and_ack(&mut socket, &reply, &endpoint.token);
                        });
                match worker {
                    Ok(handle) => workers.push(handle),
                    Err(_) => {
                        slots.fetch_sub(1, Ordering::AcqRel);
                    }
                }
            }
            for worker in workers {
                if worker.join().is_err() {
                    let _ = events.send(Event::Status("Local IPC client failed".into()));
                }
            }
        })?;
    Ok((path, published, handle))
}
fn shutdown_timeout(name: &str) -> ! {
    // Exit while the single-instance mutex is still owned: releasing it before
    // an uninterruptible native operation ends could permit concurrent mutation.
    eprintln!("DeskImpulse shutdown deadline exceeded: {name}");
    std::process::exit(1)
}

fn join_worker(handle: JoinHandle<()>, deadline: Instant) -> Result<()> {
    while !handle.is_finished() {
        if Instant::now() >= deadline {
            shutdown_timeout(handle.thread().name().unwrap_or("worker"));
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    handle
        .join()
        .map_err(|_| anyhow!("DeskImpulse worker panicked"))
}

struct RuntimeTasks {
    _mutex: win::Owned,
    _settings_lock: Option<fs::File>,
    shutdown: Arc<AtomicBool>,
    cancel: Arc<AtomicBool>,
    events: EventBus,
    jobs: SyncSender<Job>,
    inventory: SyncSender<Job>,
    actions: SyncSender<QueuedAction>,
    theme: Option<win::ThemeStop>,
    hot: Option<Arc<HotService>>,
    endpoint: Option<PathBuf>,
    workers: Vec<JoinHandle<()>>,
    finished: bool,
}
impl RuntimeTasks {
    fn finish(&mut self) -> Result<()> {
        if self.finished {
            return Ok(());
        }
        self.finished = true;
        self.shutdown.store(true, Ordering::Release);
        self.cancel.store(true, Ordering::Release);
        if let Some(hot) = &self.hot {
            hot.blocked.store(true, Ordering::Release);
        }
        // A full queue is already a wake-up; all consumers check shutdown
        // before executing their next job.
        let _ = self.jobs.try_send(Job::Shutdown);
        let _ = self.inventory.try_send(Job::Shutdown);
        let _ = self.actions.try_send(QueuedAction {
            job: Job::Shutdown,
            revision: 0,
            deadline: Instant::now(),
        });
        self.events.close();
        drop(self.theme.take());
        let deadline = Instant::now() + Duration::from_secs(10);
        let mut result = Ok(());
        for handle in self.workers.drain(..) {
            if let Err(e) = join_worker(handle, deadline) {
                result = Err(e);
            }
        }
        // Keep the clipboard-owner message loop alive until all action and
        // settings workers have stopped.
        drop(self.hot.take());
        if let Some(path) = self.endpoint.take() {
            if let Err(e) = fs::remove_file(path) {
                if e.kind() != std::io::ErrorKind::NotFound {
                    result = Err(e.into());
                }
            }
        }
        result
    }
}
impl Drop for RuntimeTasks {
    fn drop(&mut self) {
        if let Err(e) = self.finish() {
            eprintln!("{e}");
        }
    }
}

fn remote(body: Value) -> Result<Value> {
    let path = endpoint_path()?;
    let e = bridge::read_endpoint(&path)?;
    let timeout = if body["op"] == "run" {
        Duration::from_secs(315)
    } else {
        Duration::from_secs(3)
    };
    if body["op"] != "list" || !e.supports_paged_inventory() {
        return bridge::send(&e, body, timeout);
    }
    collect_inventory(
        Instant::now() + Duration::from_secs(30),
        |body, remaining| bridge::send(&e, body, remaining.min(timeout)),
    )
}

fn collect_inventory(
    deadline: Instant,
    mut fetch: impl FnMut(Value, Duration) -> Result<Value>,
) -> Result<Value> {
    let mut offset = 0usize;
    let mut revision = None;
    let mut data = String::new();
    loop {
        let remaining = deadline.saturating_duration_since(Instant::now());
        ensure!(!remaining.is_zero(), "Inventory deadline expired");
        let page = fetch(
            json!({"op":"list_page","offset":offset,"revision":revision}),
            remaining,
        )?;
        ensure!(Instant::now() < deadline, "Inventory deadline expired");
        let current = page["revision"]
            .as_u64()
            .ok_or_else(|| anyhow!("Invalid inventory revision"))?;
        ensure!(
            current & 1 == 0 && revision.is_none_or(|old| old == current),
            "Inventory revision changed"
        );
        ensure!(
            page["offset"].as_u64() == Some(offset as u64),
            "Inventory offset changed"
        );
        let chunk = page["chunk"]
            .as_str()
            .ok_or_else(|| anyhow!("Invalid inventory chunk"))?;
        ensure!(
            !chunk.is_empty()
                && chunk.len() <= INVENTORY_CHUNK
                && data.len().saturating_add(chunk.len()) as u64 <= config::MAX_CONFIG,
            "Inventory chunk exceeds limits"
        );
        offset += chunk.len();
        ensure!(
            page["next"].as_u64() == Some(offset as u64),
            "Invalid inventory continuation"
        );
        data.push_str(chunk);
        match page["done"].as_bool() {
            Some(true) => {
                let inventory: Value = serde_json::from_str(&data)?;
                ensure!(inventory.is_array(), "Invalid action inventory");
                return Ok(inventory);
            }
            Some(false) => revision = Some(current),
            None => bail!("Invalid inventory completion flag"),
        }
    }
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
    crate::security::require_normal_runtime()?;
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
    win::dpi_init()?;
    // HKCU Run and the user's settings are shared across interactive sessions.
    // Allow one writer per Windows account, regardless of session/logon LUID.
    let name = format!(
        "Global\\DeskImpulse-v2-{}",
        crate::security::user_sid_string()?
    );
    let mutex =
        win::Owned(unsafe { win::CreateMutexW(std::ptr::null(), 0, win::wide(name).as_ptr()) });
    let error = unsafe { win::GetLastError() };
    ensure!(mutex.0 != 0, "Single-instance mutex unavailable");
    if error == 183 {
        remote(json!({"op":"show"})).map_err(|_| anyhow!("DeskImpulse already owns this account's settings in another logon/session, or is starting"))?;
        return Ok(());
    }
    let path = config_path()?;
    let settings_lock = settings_access(&path, args.iter().any(|arg| arg == "--read-only"))?;
    let read_only = settings_lock.is_none();
    let disk = config::DiskRevision::capture(&path)?;
    let (initial, recovered) = config::load(&path)?;
    disk.verify(&path)?;
    let initial = Arc::new(initial);
    let settings = Arc::new(RwLock::new(initial.clone()));
    let (cancel, visible) = (
        Arc::new(AtomicBool::new(false)),
        Arc::new(AtomicBool::new(!args.iter().any(|a| a == "--tray"))),
    );
    let (job_tx, job_rx) = mpsc::sync_channel(8);
    let (action_tx, action_rx) = mpsc::sync_channel(16);
    let (inventory_tx, inventory_rx) = mpsc::sync_channel(4);
    let inventory_pending = Arc::new(std::sync::atomic::AtomicU8::new(0));
    let revision = Arc::new(AtomicU64::new(0));
    let shutdown = Arc::new(AtomicBool::new(false));
    let event_tx = EventBus::default();
    let event_rx = event_tx.clone();
    let mut tasks = RuntimeTasks {
        _mutex: mutex,
        _settings_lock: settings_lock,
        shutdown: shutdown.clone(),
        cancel: cancel.clone(),
        events: event_tx.clone(),
        jobs: job_tx.clone(),
        inventory: inventory_tx.clone(),
        actions: action_tx.clone(),
        theme: None,
        hot: None,
        endpoint: None,
        workers: Vec::new(),
        finished: false,
    };
    let system_dark = win::system_dark();
    let theme_events = event_tx.clone();
    let theme_stop = win::ThemeStop::new()?;
    let theme_handle = theme_stop.handle();
    tasks.theme = Some(theme_stop);
    tasks.workers.push(
        std::thread::Builder::new()
            .name("theme-notification".into())
            .spawn(move || {
                if let Err(e) = win::watch_system_theme(theme_handle, |dark| {
                    theme_events.send(Event::SystemTheme(dark)).is_ok()
                }) {
                    let _ = theme_events.send(Event::Status(format!(
                        "System theme notification unavailable: {e}"
                    )));
                }
            })?,
    );
    // Populate the nonblocking hotkey capture cache before accepting shortcuts.
    let _ = win::displays();
    let hot = Arc::new(start_hotkeys(
        action_tx.clone(),
        event_tx.clone(),
        revision.clone(),
    )?);
    tasks.hot = Some(hot.clone());
    let paused = match hot.set(initial.triggers.clone()) {
        Ok(()) => false,
        Err(e) => {
            let _ = event_tx.send(Event::Status(safe_control_error(
                &e,
                "Initial shortcut registration failed; shortcuts paused",
            )));
            true
        }
    };
    if recovered {
        let _ = event_tx.send(Event::Status("Recovered settings from backup".into()));
    }
    if initial.has_enabled_external_triggers() {
        let _ = event_tx.send(Event::Status(
            "Saved external triggers are unsupported and inactive".into(),
        ));
    }
    let _ = event_tx.send(Event::StartupVerified(startup_matches_saved(&initial)));
    let paused_state = Arc::new(AtomicBool::new(paused));
    let hot_blocked = hot.blocked.clone();
    let (endpoint, descriptor, listener) = local_server(
        action_tx.clone(),
        revision.clone(),
        settings.clone(),
        visible.clone(),
        event_tx.clone(),
        shutdown.clone(),
    )?;
    tasks.endpoint = Some(endpoint.clone());
    tasks.workers.push(listener);
    bridge::publish_endpoint(&endpoint, &descriptor)?;
    let worker_path = path.clone();
    let (control_events, control_settings, control_paused, control_revision) = (
        event_tx.clone(),
        settings.clone(),
        paused_state.clone(),
        revision.clone(),
    );
    let control_shutdown = shutdown.clone();
    tasks.workers.push(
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
                    (control_revision, control_shutdown, read_only, disk),
                )
            })?,
    );
    let inventory_events = event_tx.clone();
    let inventory_state = inventory_pending.clone();
    let inventory_shutdown = shutdown.clone();
    tasks.workers.push(
        std::thread::Builder::new()
            .name("inventory-worker".into())
            .spawn(move || {
                inventory_worker(
                    inventory_rx,
                    inventory_events,
                    inventory_state,
                    inventory_shutdown,
                )
            })?,
    );
    let (action_cancel, action_revision) = (cancel.clone(), revision.clone());
    let action_shutdown = shutdown.clone();
    tasks.workers.push(
        std::thread::Builder::new()
            .name("action-worker".into())
            .spawn(move || {
                action_worker(
                    action_rx,
                    event_tx,
                    settings,
                    action_cancel,
                    (paused_state, hot_blocked),
                    action_revision,
                    action_shutdown,
                )
            })?,
    );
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
        read_only,
        initial,
        visible,
        paused,
        system_dark,
    };
    let result = ui::run(client);
    let cleanup = tasks.finish();
    result.and(cleanup)
}

fn continue_run_rejected(
    response: Option<Sender<Outcome>>,
    events: &EventBus,
    id: &str,
    reason: &'static str,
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
            read_only: false,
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
    fn show_wakes_hidden_ui_even_when_other_events_are_queued() {
        let bus = EventBus::default();
        let wakes = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let count = wakes.clone();
        bus.set_waker(move || {
            count.fetch_add(1, Ordering::Relaxed);
        });
        bus.send(Event::Status("pending".into())).unwrap();
        bus.send(Event::Show).unwrap();
        assert_eq!(wakes.load(Ordering::Relaxed), 2);
    }

    #[test]
    fn independent_control_completions_are_not_coalesced_away() {
        let bus = EventBus::default();
        bus.send(Event::ControlFinished(
            ControlKind::Chrome,
            true,
            "registered".into(),
        ))
        .unwrap();
        bus.send(Event::ControlFinished(
            ControlKind::Export,
            false,
            "failed".into(),
        ))
        .unwrap();
        assert!(matches!(
            bus.try_recv(),
            Ok(Event::ControlFinished(ControlKind::Chrome, true, _))
        ));
        assert!(matches!(
            bus.try_recv(),
            Ok(Event::ControlFinished(ControlKind::Export, false, _))
        ));
    }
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
            read_only: false,
            initial: Arc::new(Settings::default()),
            visible: Arc::new(AtomicBool::new(false)),
            paused: false,
            system_dark: false,
        };
        assert!(c.submit(Job::Scan(1)));
        assert!(c.submit(Job::Tabs(2)));
        for n in 3..1003 {
            assert!(!c.submit(Job::Scan(n)));
            assert!(!c.submit(Job::Tabs(n)));
        }
        assert!(c.submit(Job::Pause(true)));
        assert!(matches!(control.try_recv().unwrap(), Job::Pause(true)));
        assert!(matches!(rx.try_recv().unwrap(), Job::Scan(1)));
        assert!(matches!(rx.try_recv().unwrap(), Job::Tabs(2)));
        assert!(rx.try_recv().is_err());
    }
}

#[cfg(test)]
mod shutdown_tests {
    use super::*;
    #[test]
    fn monotonic_invocation_deadline_rejects_exact_boundary() {
        let start = Instant::now();
        let deadline = start + INVOCATION_TTL;
        assert!(invocation_is_current(deadline, start));
        assert!(!invocation_is_current(deadline, deadline));
        assert!(!invocation_is_current(
            deadline,
            deadline + Duration::from_millis(1)
        ));
    }
    #[test]
    fn cli_wait_stops_on_shutdown_even_if_sender_is_alive() {
        let (_tx, rx) = mpsc::channel();
        let shutdown = AtomicBool::new(true);
        let result = wait_cli_outcome(&rx, &shutdown, Instant::now() + Duration::from_secs(310));
        assert!(result.is_err());
    }
    #[test]
    fn cli_wait_returns_completed_result_and_rejects_closed_dispatcher() {
        let (tx, rx) = mpsc::channel();
        let shutdown = AtomicBool::new(false);
        let deadline = Instant::now() + Duration::from_secs(2);
        tx.send(Outcome::success("done")).unwrap();
        assert_eq!(
            wait_cli_outcome(&rx, &shutdown, deadline).unwrap().status,
            Status::Success
        );
        drop(tx);
        assert!(wait_cli_outcome(&rx, &shutdown, deadline).is_err());
    }
    #[test]
    fn expired_cli_job_is_rejected_by_actual_dispatcher() {
        let (jobs, rx) = mpsc::sync_channel(1);
        let (reply, result) = mpsc::channel();
        jobs.try_send(QueuedAction {
            job: Job::Run(
                "test".into(),
                InvocationContext {
                    source: "cli".into(),
                    ..Default::default()
                },
                Some(reply),
            ),
            revision: 0,
            deadline: Instant::now(),
        })
        .ok()
        .unwrap();
        drop(jobs);
        action_worker(
            rx,
            EventBus::default(),
            Arc::new(RwLock::new(Arc::new(Settings::default()))),
            Arc::new(AtomicBool::new(false)),
            (
                Arc::new(AtomicBool::new(false)),
                Arc::new(AtomicBool::new(false)),
            ),
            Arc::new(AtomicU64::new(0)),
            Arc::new(AtomicBool::new(false)),
        );
        let outcome = result.try_recv().unwrap();
        assert_eq!(outcome.status, Status::Cancelled);
        assert!(outcome.message.contains("expired"));
    }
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

#[cfg(test)]
mod hotkey_transaction_tests {
    use super::*;
    #[derive(Default)]
    struct MockApi {
        registered: HashMap<i32, Hotkey>,
        fail_register: Option<Hotkey>,
        fail_remove: Option<i32>,
        fail_all_removes: bool,
    }
    impl HotkeyApi for MockApi {
        fn register(&mut self, h: &Hotkey, id: i32) -> bool {
            if self.fail_register.as_ref() == Some(h)
                || self.registered.contains_key(&id)
                || self.registered.values().any(|v| v == h)
            {
                return false;
            }
            self.registered.insert(id, h.clone());
            true
        }
        fn unregister(&mut self, id: i32) -> bool {
            if self.fail_all_removes || self.fail_remove == Some(id) {
                return false;
            }
            self.registered.remove(&id).is_some()
        }
    }
    fn trigger(key: u32) -> TriggerSpec {
        TriggerSpec {
            id: key.to_string(),
            enabled: true,
            kind: TriggerKind::Hotkey(Hotkey { modifiers: 2, key }),
            action: key.to_string(),
        }
    }
    #[test]
    fn os_hotkey_message_cutoff_handles_tick_wrap() {
        assert!(!message_is_newer(100, 100, 102));
        assert!(!message_is_newer(99, 100, 102));
        assert!(message_is_newer(101, 100, 102));
        let wrap = u64::from(u32::MAX) + 1;
        assert!(message_is_newer(2, wrap - 2, wrap + 3));
        assert!(!message_is_newer(u32::MAX - 1, wrap + 2, wrap + 3));
        assert!(message_is_newer(2, 100, wrap + 3));
        assert!(!message_is_newer(1, 0, 10000));
    }
    #[test]
    fn registration_conflict_leaves_previous_bindings_unchanged() {
        let mut api = MockApi::default();
        let mut active = HashMap::new();
        let blocked = AtomicBool::new(false);
        let mut next = 1;
        replace_hotkeys(
            &mut active,
            vec![trigger(65)],
            &mut next,
            &blocked,
            &mut api,
        )
        .unwrap();
        let original = active.clone();
        api.fail_register = Some(Hotkey {
            modifiers: 2,
            key: 66,
        });
        assert!(replace_hotkeys(
            &mut active,
            vec![trigger(66)],
            &mut next,
            &blocked,
            &mut api
        )
        .is_err());
        assert_eq!(active, original);
        assert_eq!(api.registered.len(), 1);
        assert!(!blocked.load(Ordering::Acquire));
    }
    #[test]
    fn failed_removal_restores_previous_registration_and_reports_failure() {
        let mut api = MockApi::default();
        let mut active = HashMap::new();
        let blocked = AtomicBool::new(false);
        let mut next = 1;
        replace_hotkeys(
            &mut active,
            vec![trigger(65)],
            &mut next,
            &blocked,
            &mut api,
        )
        .unwrap();
        let original = active.clone();
        let id = active.values().next().unwrap().id;
        api.fail_remove = Some(id);
        assert!(replace_hotkeys(
            &mut active,
            vec![trigger(66)],
            &mut next,
            &blocked,
            &mut api
        )
        .is_err());
        assert_eq!(active, original);
        assert_eq!(api.registered.len(), 1);
        assert!(!blocked.load(Ordering::Acquire));
    }
    #[test]
    fn failed_rollback_blocks_dispatch_and_preserves_actual_registration_tracking() {
        let mut api = MockApi::default();
        let mut active = HashMap::new();
        let blocked = AtomicBool::new(false);
        let mut next = 1;
        replace_hotkeys(
            &mut active,
            vec![trigger(65)],
            &mut next,
            &blocked,
            &mut api,
        )
        .unwrap();
        api.fail_all_removes = true;
        let error = replace_hotkeys(
            &mut active,
            vec![trigger(66)],
            &mut next,
            &blocked,
            &mut api,
        )
        .unwrap_err();
        assert!(matches!(
            error.downcast_ref::<HotkeyFailure>(),
            Some(HotkeyFailure::Rollback)
        ));
        assert!(blocked.load(Ordering::Acquire));
        assert_eq!(active.len(), 2);
        assert_eq!(api.registered.len(), 2);
        api.fail_all_removes = false;
        replace_hotkeys(
            &mut active,
            vec![trigger(65)],
            &mut next,
            &blocked,
            &mut api,
        )
        .unwrap();
        assert_eq!(active.len(), 1);
        assert_eq!(api.registered.len(), 1);
    }
    #[test]
    fn public_control_error_never_returns_raw_path_or_url() {
        let error = anyhow!("C:\\private\\secret.json https://private.test/token");
        assert_eq!(
            safe_control_error(&error, "Settings failed"),
            "Settings failed"
        );
    }
}

#[cfg(test)]
mod availability_tests {
    use super::*;
    #[test]
    fn message_loop_exit_revokes_availability_and_notifies_ui() {
        let alive = Arc::new(AtomicBool::new(true));
        let blocked = Arc::new(AtomicBool::new(false));
        let events = EventBus::default();
        drop(HotLoopGuard {
            alive: alive.clone(),
            blocked: blocked.clone(),
            events: events.clone(),
        });
        assert!(!alive.load(Ordering::Acquire));
        assert!(blocked.load(Ordering::Acquire));
        assert!(matches!(events.try_recv(), Ok(Event::Paused(true))));
    }
    #[test]
    fn registration_failure_is_effective_pause_even_if_user_did_not_pause() {
        let paused = AtomicBool::new(false);
        let blocked = AtomicBool::new(false);
        assert!(!hotkeys_unavailable(&paused, &blocked));
        blocked.store(true, Ordering::Release);
        assert!(hotkeys_unavailable(&paused, &blocked));
        blocked.store(false, Ordering::Release);
        paused.store(true, Ordering::Release);
        assert!(hotkeys_unavailable(&paused, &blocked));
        paused.store(false, Ordering::Release);
        assert!(!hotkeys_unavailable(&paused, &blocked));
    }
}

#[cfg(test)]
mod storage_selection_tests {
    use super::*;
    #[test]
    fn existing_portable_backup_is_authoritative_without_write_probe() {
        let root =
            std::env::temp_dir().join(format!("deskimpulse-storage-{}", bridge::token().unwrap()));
        fs::create_dir_all(&root).unwrap();
        let path = root.join("settings.json");
        fs::write(config::backup_path(&path), b"backup").unwrap();
        assert_eq!(
            choose_config(&root, || panic!("must not silently switch storage")).unwrap(),
            path
        );
        assert_eq!(fs::read_dir(&root).unwrap().count(), 1);
        fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn existing_local_data_is_not_abandoned_when_portable_becomes_writable() {
        let root =
            std::env::temp_dir().join(format!("deskimpulse-local-{}", bridge::token().unwrap()));
        fs::create_dir_all(&root).unwrap();
        let portable = root.join("portable");
        let local = root.join("local.json");
        fs::write(&local, b"local").unwrap();
        assert_eq!(
            choose_config_with_local(&portable, local.clone()).unwrap(),
            local
        );
        assert!(!portable.exists());
        fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn export_cannot_overwrite_live_primary_backup_or_colliding_backup_name() {
        let root =
            std::env::temp_dir().join(format!("deskimpulse-export-{}", bridge::token().unwrap()));
        fs::create_dir_all(&root).unwrap();
        let path = root.join("settings.json");
        fs::write(&path, b"primary").unwrap();
        fs::write(config::backup_path(&path), b"backup").unwrap();
        assert!(safe_export(&path, &path).is_err());
        assert!(safe_export(&config::backup_path(&path), &path).is_err());
        assert!(safe_export(&root.join("settings.txt"), &path).is_err());
        assert!(safe_export(&root.join(".").join("SETTINGS.JSON"), &path).is_err());
        assert!(safe_export(&root.join("external.json"), &path).is_ok());
        assert!(safe_export(&root.join("settings.json:stream"), &path).is_err());
        assert!(safe_export(&root.join("settings.json."), &path).is_err());
        assert_eq!(fs::read(&path).unwrap(), b"primary");
        assert_eq!(fs::read(config::backup_path(&path)).unwrap(), b"backup");
        fs::remove_dir_all(root).unwrap();
    }
}

#[cfg(test)]
mod export_publication_tests {
    use super::*;
    #[test]
    fn concurrent_destination_creation_does_not_get_overwritten() {
        let root = std::env::temp_dir().join(format!(
            "deskimpulse-export-race-{}",
            bridge::token().unwrap()
        ));
        fs::create_dir_all(&root).unwrap();
        let dest = root.join("export.json");
        let result = config::export_new(&dest, &Settings::default(), |staged, target| {
            fs::write(target, b"concurrent writer")?;
            win::atomic_publish_new(staged, target)
        });
        assert!(result.is_err());
        assert_eq!(fs::read(&dest).unwrap(), b"concurrent writer");
        assert_eq!(fs::read_dir(&root).unwrap().count(), 1);
        fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn export_uses_non_replacing_windows_publication() {
        let root = std::env::temp_dir().join(format!(
            "deskimpulse-export-publish-{}",
            bridge::token().unwrap()
        ));
        fs::create_dir_all(&root).unwrap();
        let dest = root.join("export.json");
        let settings = Settings::default();
        config::export_new(&dest, &settings, win::atomic_publish_new).unwrap();
        assert_eq!(config::read(&dest).unwrap(), settings);
        fs::write(&dest, b"existing unrelated bytes").unwrap();
        assert!(config::export_new(&dest, &settings, win::atomic_publish_new).is_err());
        assert_eq!(fs::read(&dest).unwrap(), b"existing unrelated bytes");
        assert!(!config::backup_path(&dest).exists());
        assert_eq!(fs::read_dir(&root).unwrap().count(), 1);
        fs::remove_dir_all(root).unwrap();
    }
}

#[cfg(test)]
mod startup_transaction_regression {
    use super::*;
    use std::{
        cell::{Cell, RefCell},
        ffi::OsString,
    };

    #[test]
    fn rollback_restores_actual_registry_value_not_saved_boolean() {
        let old = Some(OsString::from("old portable path"));
        let registry = RefCell::new(old.clone());
        let result = startup_transaction(
            None,
            || Ok(registry.borrow().clone()),
            |value| {
                registry.replace(value.map(|s| s.to_os_string()));
                Ok(())
            },
            || bail!("disk unavailable"),
        );
        assert!(result.is_err());
        assert_eq!(*registry.borrow(), old);
    }

    #[test]
    fn failed_write_and_failed_rollback_are_distinguished() {
        let old = Some(OsString::from("previous"));
        let registry = RefCell::new(old);
        let writes = Cell::new(0);
        let result = startup_transaction(
            None,
            || Ok(registry.borrow().clone()),
            |value| {
                writes.set(writes.get() + 1);
                if writes.get() == 1 {
                    registry.replace(value.map(|s| s.to_os_string()));
                }
                bail!("registry refused operation")
            },
            || panic!("cannot save if autostart write failed"),
        );
        assert!(matches!(
            result.unwrap_err().downcast_ref::<HotkeyFailure>(),
            Some(HotkeyFailure::StartupRollback)
        ));
        assert_eq!(writes.get(), 2);
    }

    #[test]
    fn failed_save_does_not_overwrite_unrelated_registry_edit() {
        let registry = RefCell::new(Some(OsString::from("old")));
        let external = Some(OsString::from("external edit"));
        let writes = Cell::new(0);
        let result = startup_transaction(
            None,
            || Ok(registry.borrow().clone()),
            |value| {
                writes.set(writes.get() + 1);
                registry.replace(value.map(|s| s.to_os_string()));
                Ok(())
            },
            || {
                registry.replace(external.clone());
                bail!("external settings change")
            },
        );
        assert!(matches!(
            result.unwrap_err().downcast_ref::<HotkeyFailure>(),
            Some(HotkeyFailure::StartupRollback)
        ));
        assert_eq!(writes.get(), 1);
        assert_eq!(*registry.borrow(), external);
    }

    #[test]
    fn unchanged_saved_setting_can_repair_actual_registry() {
        let registry = RefCell::new(None);
        let desired = Some(OsString::from("current"));
        startup_transaction(
            desired.clone(),
            || Ok(registry.borrow().clone()),
            |value| {
                registry.replace(value.map(|s| s.to_os_string()));
                Ok(())
            },
            || Ok(()),
        )
        .unwrap();
        assert_eq!(*registry.borrow(), desired);
    }
}

#[cfg(test)]
mod lifecycle_regression {
    use super::*;
    #[test]
    fn shutdown_sentinel_wakes_idle_consumer_and_full_queue_needs_no_extra_slot() {
        let stop = Arc::new(AtomicBool::new(false));
        let (tx, rx) = mpsc::sync_channel(1);
        let closing = stop.clone();
        let worker = std::thread::spawn(move || {
            let job = rx.recv().unwrap();
            assert!(closing.load(Ordering::Acquire));
            assert!(matches!(job, Job::Shutdown));
        });
        stop.store(true, Ordering::Release);
        tx.try_send(Job::Shutdown).unwrap();
        join_worker(worker, Instant::now() + Duration::from_secs(2)).unwrap();
        let (tx, rx) = mpsc::sync_channel(1);
        tx.try_send(Job::Scan(1)).unwrap();
        assert!(matches!(
            tx.try_send(Job::Shutdown),
            Err(mpsc::TrySendError::Full(_))
        ));
        assert!(stop.load(Ordering::Acquire));
        assert!(matches!(rx.recv().unwrap(), Job::Scan(1)));
    }
}

#[cfg(test)]
mod settings_lock_tests {
    use super::*;
    #[test]
    fn portable_settings_lock_is_exclusive_until_owner_drops() {
        let dir =
            std::env::temp_dir().join(format!("desk-impulse-lock-{}", bridge::token().unwrap()));
        let path = dir.join("settings.json");
        let first = lock_settings(&path).unwrap();
        assert!(lock_settings(&path).is_err());
        drop(first);
        drop(lock_settings(&path).unwrap());
        fs::remove_dir_all(dir).unwrap();
    }
}

#[cfg(test)]
mod inventory_failure_tests {
    use super::*;
    #[test]
    fn failed_refresh_is_a_typed_invalidation_not_generic_status() {
        assert!(matches!(
            inventory_failure(1, Some(1), "failed"),
            Event::InventoryFailed(Some(1), _)
        ));
        assert!(matches!(
            inventory_failure(4, Some(2), "failed"),
            Event::TabsFailed(2, _)
        ));
        assert!(matches!(
            inventory_failure(2, None, "failed"),
            Event::IdentifyFailed
        ));
    }
}

#[cfg(test)]
mod read_only_tests {
    use super::*;
    #[test]
    fn read_only_access_never_creates_lock_and_excludes_all_persistent_jobs() {
        let dir = std::env::temp_dir().join(format!(
            "desk-impulse-readonly-{}",
            bridge::token().unwrap()
        ));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("settings.json");
        assert!(settings_access(&path, true).is_err());
        fs::write(&path, serde_json::to_vec(&Settings::default()).unwrap()).unwrap();
        assert!(settings_access(&path, true).unwrap().is_none());
        assert!(!path.with_extension("json.lock").exists());
        assert!(writes_settings(&Job::Apply(Arc::new(Settings::default()))));
        assert!(writes_settings(&Job::Import(path.clone())));
        assert!(writes_settings(&Job::Register("example".into())));
        assert!(writes_settings(&Job::Unregister));
        assert!(!writes_settings(&Job::Export(dir.join("export.json"))));
        let lock = settings_access(&path, false).unwrap().unwrap();
        assert!(settings_access(&path, false).is_err());
        drop(lock);
        fs::remove_dir_all(dir).unwrap();
    }
}

#[cfg(test)]
mod inventory_coalescing_regressions {
    use super::*;
    #[test]
    fn late_success_cannot_replace_newer_failure_or_other_request_family() {
        let bus = EventBus::default();
        bus.send(Event::InventoryFailed(Some(3), "new".into()))
            .unwrap();
        bus.send(Event::Inventory(
            Some(2),
            vec![],
            vec![],
            Default::default(),
        ))
        .unwrap();
        bus.send(Event::Tabs(2, vec![])).unwrap();
        bus.send(Event::TabsFailed(3, "new".into())).unwrap();
        assert!(matches!(
            bus.try_recv().unwrap(),
            Event::InventoryFailed(Some(3), _)
        ));
        assert!(matches!(bus.try_recv().unwrap(), Event::TabsFailed(3, _)));
        assert!(bus.try_recv().is_err());
    }
}

#[cfg(test)]
mod inventory_page_tests {
    use super::*;
    #[test]
    fn large_unicode_inventory_is_lossless_and_every_page_fits() {
        let mut settings = Settings::default();
        settings.actions.push(ActionSpec {
            id: "large".into(),
            name: "🦀\\\"".repeat(300000),
            action: Action::Undo,
        });
        let mut cache = ActionInventoryCache::default();
        let data = cache.snapshot(&settings, 2).unwrap();
        assert!(Arc::ptr_eq(&data, &cache.snapshot(&settings, 2).unwrap()));
        let mut offset = 0usize;
        let mut rebuilt = String::new();
        loop {
            let page = inventory_page(&data, offset, 2).unwrap();
            let reply = json!({"token":"0".repeat(64),"ok":true,"result":page});
            assert!(serde_json::to_vec(&reply).unwrap().len() < bridge::MAX);
            rebuilt.push_str(page["chunk"].as_str().unwrap());
            offset = page["next"].as_u64().unwrap() as usize;
            if page["done"] == true {
                break;
            }
        }
        assert_eq!(
            serde_json::from_str::<Value>(&rebuilt).unwrap(),
            action_inventory(&settings)
        );
    }
}

#[cfg(test)]
mod startup_length_tests {
    use super::*;
    #[test]
    fn run_key_boundary_counts_full_quoted_utf16_command() {
        use std::ffi::OsStr;
        use std::os::windows::ffi::OsStrExt;
        let overhead = "\"\" --tray".encode_utf16().count();
        let name = "a".repeat(260 - overhead);
        assert_eq!(
            startup_command(OsStr::new(&name))
                .unwrap()
                .encode_wide()
                .count(),
            260
        );
        assert!(startup_command(OsStr::new(&(name + "a"))).is_err());
        assert!(startup_command(OsStr::new(&"🦀".repeat(130))).is_err());
    }
}

#[cfg(test)]
mod inventory_transport_regressions {
    use super::*;

    #[test]
    fn client_reassembles_large_snapshot_with_actual_page_producer() {
        let settings = Settings {
            actions: vec![ActionSpec {
                id: "large".into(),
                name: "Действие🦀".repeat(80_000),
                action: Action::Undo,
            }],
            ..Settings::default()
        };
        let mut cache = ActionInventoryCache::default();
        let data = cache.snapshot(&settings, 8).unwrap();
        let mut pages = 0;
        let result = collect_inventory(Instant::now() + Duration::from_secs(10), |request, _| {
            assert_eq!(request["op"], "list_page");
            if pages == 0 {
                assert!(request["revision"].is_null());
            } else {
                assert_eq!(request["revision"], 8);
            }
            pages += 1;
            inventory_page(&data, request["offset"].as_u64().unwrap() as usize, 8)
        })
        .unwrap();
        assert!(pages > 1);
        assert_eq!(result, action_inventory(&settings));
    }

    #[test]
    fn stale_revision_wrong_offset_or_incomplete_page_never_returns_inventory() {
        for second in [
            json!({"revision":4,"offset":1,"next":2,"chunk":"]","done":true}),
            json!({"revision":2,"offset":0,"next":2,"chunk":"]","done":true}),
            json!({"revision":2,"offset":1,"next":2,"chunk":"]"}),
            json!({"revision":2,"offset":1,"next":1,"chunk":"","done":true}),
        ] {
            let mut replies = [
                json!({"revision":2,"offset":0,"next":1,"chunk":"[","done":false}),
                second,
            ]
            .into_iter();
            assert!(
                collect_inventory(Instant::now() + Duration::from_secs(1), |_, _| Ok(replies
                    .next()
                    .unwrap()),)
                .is_err()
            );
        }
        assert!(collect_inventory(Instant::now(), |_, _| panic!("expired")).is_err());
    }
}
