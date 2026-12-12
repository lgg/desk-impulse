use crate::geometry::Rect;
use anyhow::{bail, ensure, Result};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, HashSet},
    sync::Arc,
};

pub const SCHEMA: u32 = 1;
pub const PROTOCOL: u32 = 1;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WindowId {
    pub handle: u64,
    pub pid: u32,
    pub started: u64,
    #[serde(default)]
    pub generation: u64,
}
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Window {
    pub id: WindowId,
    pub title: String,
    pub executable: String,
    pub display: String,
    pub rect: Rect,
    pub elevated: Option<bool>,
    pub minimized: bool,
    pub maximized: bool,
    pub resizable: bool,
}
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Display {
    pub id: String,
    pub label: String,
    pub area: Rect,
    pub work: Rect,
    pub dpi: u32,
    pub primary: bool,
}
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct InvocationContext {
    pub timestamp_ms: u64,
    pub cursor: [i32; 2],
    pub foreground: Option<WindowId>,
    pub cursor_display: Option<Display>,
    pub foreground_display: Option<Display>,
    pub source: String,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum TriggerKind {
    Hotkey(Hotkey),
    External(String),
}
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Hotkey {
    pub modifiers: u32,
    pub key: u32,
}
impl Hotkey {
    pub fn validate(&self) -> Result<()> {
        ensure!(
            self.modifiers != 0 && self.modifiers & !15 == 0,
            "A modifier is required"
        );
        ensure!(
            matches!(self.key, 0x30..=0x39 | 0x41..=0x5a | 0x70..=0x87 | 0x21..=0x28 | 0x20 | 0x2d | 0x2e),
            "Unsupported key"
        );
        Ok(())
    }
    pub fn label(&self) -> String {
        let mut p = Vec::new();
        for (m, n) in [(8, "Win"), (2, "Ctrl"), (1, "Alt"), (4, "Shift")] {
            if self.modifiers & m != 0 {
                p.push(n.to_owned());
            }
        }
        p.push(match self.key {
            0x30..=0x39 | 0x41..=0x5a => char::from_u32(self.key).unwrap_or('?').to_string(),
            0x70..=0x87 => format!("F{}", self.key - 0x6f),
            0x20 => "Space".into(),
            0x21 => "Page Up".into(),
            0x22 => "Page Down".into(),
            0x23 => "End".into(),
            0x24 => "Home".into(),
            0x25 => "Left".into(),
            0x26 => "Up".into(),
            0x27 => "Right".into(),
            0x28 => "Down".into(),
            0x2d => "Insert".into(),
            0x2e => "Delete".into(),
            _ => format!("VK {}", self.key),
        });
        p.join("+")
    }
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TriggerSpec {
    pub id: String,
    pub enabled: bool,
    pub kind: TriggerKind,
    pub action: String,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Snippet {
    pub id: String,
    pub name: String,
    pub text: Arc<String>,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Theme {
    System,
    Light,
    Dark,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum LaunchMode {
    AlwaysNew,
    FocusOnly,
    FocusOrLaunch,
    Toggle,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum DisplayTarget {
    Cursor,
    Foreground,
    Existing,
    Primary,
    Named(String),
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Placement {
    pub display: DisplayTarget,
    pub move_existing: bool,
    pub size: Option<[i32; 2]>,
    pub center: bool,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Selection {
    Recent,
    ZOrder,
    Visible,
    WorkflowOutputs,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WindowSelection {
    pub rule: Selection,
    pub count: usize,
    pub executable_filter: String,
    pub include_minimized: bool,
    #[serde(default)]
    pub outputs: Vec<String>,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub enum Layout {
    Columns(usize),
    Rows(usize),
    Grid { columns: usize, rows: usize },
    Auto,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum BrowserMode {
    NewTab,
    NewWindow,
    ReplaceTab,
    FocusOnly,
    FocusOrOpen,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TabId {
    pub profile: String,
    #[serde(default)]
    pub session: String,
    pub window: i64,
    pub tab: i64,
    pub url: String,
    #[serde(default)]
    pub window_bounds: Option<Rect>,
    #[serde(default)]
    pub focused: bool,
    #[serde(default)]
    pub created_window: bool,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub enum WindowTarget {
    Foreground,
    Exact(WindowId),
    Durable {
        executable: String,
        title: String,
        elevated: Option<bool>,
    },
    Output(String),
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Condition {
    Always,
    WindowExists(WindowTarget),
    DisplayExists(String),
    UrlExists(String),
    PreviousSucceeded,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Step {
    pub action: String,
    pub condition: Condition,
    pub continue_on_error: bool,
    pub timeout_ms: u64,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum Action {
    CopySnippet {
        snippet: String,
    },
    Launch {
        executable: String,
        args: Vec<String>,
        cwd: String,
        mode: LaunchMode,
        elevated: bool,
        placement: Option<Placement>,
    },
    Focus {
        window: WindowTarget,
        toggle: bool,
        placement: Option<Placement>,
    },
    Browser {
        url: String,
        profile: Option<String>,
        mode: BrowserMode,
        fallback: BrowserMode,
        system: bool,
        selected: Option<TabId>,
        placement: Option<Placement>,
    },
    Arrange {
        selection: WindowSelection,
        display: DisplayTarget,
        layout: Layout,
        gap: i32,
        padding: i32,
    },
    Transfer {
        window: WindowTarget,
        display: String,
        group: bool,
        include_minimized: bool,
    },
    Swap {
        first: String,
        second: String,
        include_minimized: bool,
    },
    Undo,
    Command {
        executable: String,
        args: Vec<String>,
        cwd: String,
        elevated: bool,
    },
    Workflow {
        steps: Vec<Step>,
    },
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ActionSpec {
    pub id: String,
    pub name: String,
    pub action: Action,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Status {
    Success,
    Partial,
    Failed,
    Unsupported,
    Cancelled,
    Timeout,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum LayoutWindow {
    Native(WindowId),
    Browser(TabId),
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Output {
    Window(WindowId),
    Tab(TabId),
    Browser {
        tab: TabId,
        window: Option<WindowId>,
    },
    Windows(Vec<WindowId>),
    Layout(Vec<LayoutWindow>),
    ExitCode(i32),
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum DiagnosticCode {
    LaunchUnverified,
    TerminalElevationConflict,
    BrowserPlacementUnverified,
    BrowserFocusUnverified,
    WindowFailed,
    ClipboardFailed,
    ClipboardCleared,
    ClipboardCopiedCloseFailed,
    ClipboardClearedCloseFailed,
    LaunchFailed,
    BrowserFailed,
    BrowserOutcomeUnknown,
    CommandFailed,
    CommandUnverified,
    LayoutFailed,
    LayoutOutcomeUnknown,
    WorkflowFailed,
    WorkflowSkipped,
    WindowPlacementUnverified,
    LaunchFocusUnverified,
    WindowRestoredFocusUnverified,
}
impl DiagnosticCode {
    fn public_message(self) -> &'static str {
        match self {
            Self::LaunchUnverified => {
                "Windows accepted launch; window identity could not be established"
            }
            Self::TerminalElevationConflict => {
                "Terminal default profile requests elevation; select an elevated launch explicitly"
            }
            Self::BrowserFocusUnverified => "Browser tab verified; focus could not be verified",
            Self::BrowserPlacementUnverified => {
                "Browser action completed; placement could not be verified"
            }
            Self::WindowFailed => {
                "Window operation failed; check the selected window and permissions"
            }
            Self::ClipboardFailed => "Clipboard operation failed; check availability",
            Self::ClipboardCleared => "Clipboard was cleared, but Windows refused the new text",
            Self::ClipboardCopiedCloseFailed => {
                "Text copied, but Windows could not close the clipboard"
            }
            Self::ClipboardClearedCloseFailed => {
                "Clipboard cleared, but copying and closing failed"
            }
            Self::LaunchFailed => {
                "Application launch or focus failed; check executable and permissions"
            }
            Self::BrowserFailed => {
                "Browser action failed; check extension, profile and permissions"
            }
            Self::BrowserOutcomeUnknown => "Browser mutation may have occurred; verify the tab or window before repeating",
            Self::CommandFailed => "Command failed; check executable and permissions",
            Self::CommandUnverified => {
                "Windows accepted command; process completion could not be verified"
            }
            Self::LayoutFailed => "Layout operation failed or was incomplete",
            Self::LayoutOutcomeUnknown => "Layout effects unverified; Undo evidence retained, unverified windows will not be moved",
            Self::WorkflowFailed => "Workflow did not complete successfully",
            Self::WorkflowSkipped => "Workflow skipped; no step conditions matched",
            Self::WindowPlacementUnverified => {
                "Window selected or launched; placement could not be verified"
            }
            Self::WindowRestoredFocusUnverified => "Window restored; foreground activation could not be verified",
            Self::LaunchFocusUnverified => {
                "Application launched; foreground activation could not be verified"
            }
        }
    }
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LayoutSummary {
    pub verified: usize,
    pub changed: usize,
    pub failed: usize,
    pub remaining: usize,
    pub unknown: usize,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Outcome {
    pub status: Status,
    pub message: String,
    pub output: Option<Output>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub diagnostic: Option<DiagnosticCode>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub details: Vec<DiagnosticCode>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub layouts: Vec<LayoutSummary>,
}
impl Outcome {
    pub fn new(status: Status, message: impl Into<String>) -> Self {
        Self {
            status,
            message: message.into(),
            output: None,
            diagnostic: None,
            details: Vec::new(),
            layouts: Vec::new(),
        }
    }
    pub fn success(message: impl Into<String>) -> Self {
        Self::new(Status::Success, message)
    }
    pub fn with_diagnostic(mut self, code: DiagnosticCode) -> Self {
        self.diagnostic = Some(code);
        self
    }
    pub fn redacted(&self) -> Self {
        let mut message: String = match self.status {
            Status::Cancelled => "Action cancelled; side effects may have occurred".into(),
            Status::Timeout => "Action timed out; side effects may have occurred".into(),
            Status::Unsupported => "Action unsupported".into(),
            Status::Success if self.diagnostic == Some(DiagnosticCode::WorkflowSkipped) => {
                DiagnosticCode::WorkflowSkipped.public_message().into()
            }
            Status::Success => "Action completed".into(),
            Status::Partial | Status::Failed => match (&self.output, self.diagnostic) {
                (Some(Output::ExitCode(code)), _) => format!("Process exit code: {code}"),
                (_, Some(code)) => code.public_message().into(),
                _ => {
                    if self.status == Status::Partial {
                        "Action partially completed".into()
                    } else {
                        "Action failed".into()
                    }
                }
            },
        };
        let mut details = self.details.clone();
        if let Some(code) = self.diagnostic {
            if !details.contains(&code) {
                details.push(code);
            }
        }
        for code in &details {
            let text = code.public_message();
            if !message.contains(text) {
                message.push_str("; ");
                message.push_str(text);
            }
        }
        for layout in &self.layouts {
            message.push_str(&format!(
                "; {} verified/restored, {} changed, {} failed, {} remaining, {} unknown",
                layout.verified, layout.changed, layout.failed, layout.remaining, layout.unknown
            ));
        }
        Self {
            status: self.status.clone(),
            message,
            output: None,
            diagnostic: self.diagnostic,
            details,
            layouts: self.layouts.clone(),
        }
    }
    pub fn with_layout(mut self, summary: LayoutSummary) -> Self {
        self.layouts.push(summary);
        self
    }
    pub fn with_output(mut self, output: Output) -> Self {
        self.output = Some(output);
        self
    }
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ProviderDescriptor {
    pub namespace: String,
    pub version: String,
    pub protocol: u32,
    pub action_ids: Vec<String>,
    pub capabilities: Vec<String>,
    pub permissions: Vec<String>,
    pub parameter_schema: serde_json::Value,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CommandIntent {
    pub alias: String,
    pub parameters: BTreeMap<String, serde_json::Value>,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ExtensionManifest {
    pub provider: String,
    pub version: String,
    pub protocol_min: u32,
    pub protocol_max: u32,
    pub os: String,
    pub arch: String,
    pub artifact: String,
    pub sha256: String,
    pub capabilities: Vec<String>,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Settings {
    pub schema: u32,
    pub theme: Theme,
    pub actions: Vec<ActionSpec>,
    pub triggers: Vec<TriggerSpec>,
    pub snippets: Vec<Snippet>,
    pub display_names: BTreeMap<String, String>,
    pub autostart: bool,
}
impl Default for Settings {
    fn default() -> Self {
        Self {
            schema: SCHEMA,
            theme: Theme::System,
            actions: vec![],
            triggers: vec![],
            snippets: vec![],
            display_names: BTreeMap::new(),
            autostart: false,
        }
    }
}
pub fn exact_url(a: &str, b: &str) -> bool {
    match (url::Url::parse(a), url::Url::parse(b)) {
        (Ok(a), Ok(b)) => a == b,
        _ => false,
    }
}
pub fn valid_web_url(s: &str) -> bool {
    url::Url::parse(s).is_ok_and(|u| {
        matches!(u.scheme(), "http" | "https")
            && u.host().is_some()
            && u.username().is_empty()
            && u.password().is_none()
    })
}
fn validate_display_target(target: &DisplayTarget) -> Result<()> {
    if let DisplayTarget::Named(id) = target {
        ensure!(
            !id.is_empty() && !id.starts_with("session:"),
            "Stable named display required"
        );
    }
    Ok(())
}
fn validate_placement(p: &Placement) -> Result<()> {
    validate_display_target(&p.display)?;
    if let Some([w, h]) = p.size {
        ensure!(
            (100..=7680).contains(&w) && (100..=4320).contains(&h),
            "Invalid placement dimensions"
        );
    }
    Ok(())
}
fn validate_window_target(target: &WindowTarget, settings: &Settings) -> Result<()> {
    match target {
        WindowTarget::Exact(id) => ensure!(
            id.handle != 0 && id.pid != 0 && id.started != 0 && id.generation != 0,
            "Select a live window"
        ),
        WindowTarget::Durable {
            executable, title, ..
        } => ensure!(
            !executable.trim().is_empty() && !title.is_empty(),
            "Select a durable window"
        ),
        WindowTarget::Output(id) => ensure!(
            settings
                .actions
                .iter()
                .any(|a| &a.id == id && a.action.produces_native_window()),
            "Workflow output must come from a native-window producing action"
        ),
        _ => {}
    }
    Ok(())
}
impl Action {
    fn produces_native_window(&self) -> bool {
        matches!(self, Self::Launch { .. } | Self::Focus { .. })
    }
    fn produces_layout_windows(&self) -> bool {
        self.produces_native_window()
            || matches!(
                self,
                Self::Arrange { .. }
                    | Self::Transfer { .. }
                    | Self::Swap { .. }
                    | Self::Browser { system: false, .. }
            )
    }
    pub fn requires_workflow(&self) -> bool {
        match self {
            Self::Focus {
                window: WindowTarget::Output(_),
                ..
            }
            | Self::Transfer {
                window: WindowTarget::Output(_),
                ..
            } => true,
            Self::Arrange { selection, .. } => {
                selection.rule == Selection::WorkflowOutputs && !selection.outputs.is_empty()
            }
            _ => false,
        }
    }

    // Only the dependency graph is deduplicated. Persisted output order is unchanged.
    fn output_dependencies(&self) -> HashSet<&str> {
        match self {
            Self::Focus {
                window: WindowTarget::Output(id),
                ..
            }
            | Self::Transfer {
                window: WindowTarget::Output(id),
                ..
            } => HashSet::from([id.as_str()]),
            Self::Arrange { selection, .. } if selection.rule == Selection::WorkflowOutputs => {
                selection.outputs.iter().map(String::as_str).collect()
            }
            _ => HashSet::new(),
        }
    }
    pub fn references_action(&self, id: &str) -> bool {
        let target_ref =
            |target: &WindowTarget| matches!(target, WindowTarget::Output(output) if output == id);
        match self {
            Self::Focus { window, .. } | Self::Transfer { window, .. } => target_ref(window),
            Self::Arrange { selection, .. } => selection.rule == Selection::WorkflowOutputs && selection.outputs.iter().any(|output| output == id),
            Self::Workflow { steps } => steps.iter().any(|step| {
                step.action == id
                    || matches!(&step.condition, Condition::WindowExists(window) if target_ref(window))
            }),
            _ => false,
        }
    }
}
impl Settings {
    pub fn has_enabled_external_triggers(&self) -> bool {
        self.triggers
            .iter()
            .any(|trigger| trigger.enabled && matches!(trigger.kind, TriggerKind::External(_)))
    }

    pub fn remove_action(&mut self, id: &str) -> Result<()> {
        ensure!(
            !self
                .actions
                .iter()
                .any(|a| a.id != id && a.action.references_action(id)),
            "Remove this action from dependent workflows and layouts first"
        );
        let index = self
            .actions
            .iter()
            .position(|a| a.id == id)
            .ok_or_else(|| anyhow::anyhow!("Action not found"))?;
        self.actions.remove(index);
        for action in &mut self.actions {
            if let Action::Arrange { selection, .. } = &mut action.action {
                if selection.rule != Selection::WorkflowOutputs {
                    selection.outputs.retain(|output| output != id);
                }
            }
        }
        self.triggers.retain(|trigger| trigger.action != id);
        Ok(())
    }

    pub fn validate(&self) -> Result<()> {
        ensure!(self.schema == SCHEMA, "Unsupported settings schema");
        ensure!(
            self.actions.len() <= 1000
                && self.triggers.len() <= 1000
                && self.snippets.len() <= 1000,
            "Too many items"
        );
        let mut ids = HashSet::new();
        for (id, name) in self
            .actions
            .iter()
            .map(|a| (&a.id, &a.name))
            .chain(self.snippets.iter().map(|a| (&a.id, &a.name)))
        {
            ensure!(
                !id.is_empty() && id.len() <= 128 && ids.insert(id),
                "Invalid or duplicate ID"
            );
            ensure!(!name.trim().is_empty(), "Name is required");
        }
        let mut keys = HashSet::new();
        for t in &self.triggers {
            ensure!(
                !t.id.is_empty() && t.id.len() <= 128 && ids.insert(&t.id),
                "Duplicate trigger ID"
            );
            ensure!(
                self.actions.iter().any(|a| a.id == t.action),
                "Missing trigger action"
            );
            ensure!(
                !t.enabled
                    || self
                        .actions
                        .iter()
                        .any(|a| a.id == t.action && !a.action.requires_workflow()),
                "Workflow-only action cannot have an enabled standalone shortcut"
            );
            if let TriggerKind::Hotkey(h) = &t.kind {
                h.validate()?;
                if t.enabled {
                    ensure!(keys.insert(h), "Duplicate active hotkey");
                }
            }
        }
        ensure!(
            self.snippets
                .iter()
                .map(|s| s.text.len() as u64)
                .sum::<u64>()
                <= crate::config::MAX_CONFIG,
            "Total snippet size exceeds settings limit"
        );
        for s in &self.snippets {
            ensure!(
                !s.text.contains('\0') && s.text.len() <= 4 * 1024 * 1024,
                "Snippet has NUL or exceeds 4 MiB"
            );
        }
        let mut names = HashSet::new();
        for (id, name) in &self.display_names {
            ensure!(
                !id.is_empty()
                    && !id.starts_with("session:")
                    && !name.trim().is_empty()
                    && names.insert(name.trim().to_lowercase()),
                "Duplicate or empty display name"
            );
        }
        let layout_producers: HashSet<_> = self
            .actions
            .iter()
            .filter(|a| a.action.produces_layout_windows())
            .map(|a| a.id.as_str())
            .collect();
        for a in &self.actions {
            match &a.action {
                Action::Launch { placement, .. }
                | Action::Focus { placement, .. }
                | Action::Browser { placement, .. } => {
                    if let Some(p) = placement {
                        validate_placement(p)?;
                    }
                }
                _ => {}
            }
            match &a.action {
                Action::Focus { window, .. } => validate_window_target(window, self)?,
                Action::CopySnippet { snippet } => ensure!(
                    self.snippets.iter().any(|s| &s.id == snippet),
                    "Missing snippet"
                ),
                Action::Launch {
                    executable,
                    args,
                    cwd,
                    ..
                }
                | Action::Command {
                    executable,
                    args,
                    cwd,
                    ..
                } => ensure!(
                    !executable.trim().is_empty()
                        && !executable.contains('\0')
                        && !cwd.contains('\0')
                        && args.iter().all(|s| !s.contains('\0')),
                    "Invalid executable or arguments"
                ),
                Action::Browser {
                    url,
                    fallback,
                    mode,
                    system,
                    profile,
                    selected,
                    placement,
                } => {
                    ensure!(valid_web_url(url), "HTTP or HTTPS URL required");
                    ensure!(
                        matches!(
                            fallback,
                            BrowserMode::NewTab | BrowserMode::NewWindow | BrowserMode::ReplaceTab
                        ),
                        "Invalid fallback"
                    );
                    if let Some(tab) = selected {
                        ensure!(
                            matches!(mode, BrowserMode::FocusOnly | BrowserMode::FocusOrOpen),
                            "Pinned tab requires a focus policy"
                        );
                        ensure!(
                            tab.tab >= 0
                                && tab.window >= 0
                                && !tab.profile.is_empty()
                                && !tab.session.is_empty()
                                && exact_url(&tab.url, url)
                                && profile.as_ref().is_none_or(|p| p == &tab.profile),
                            "Pinned tab identity or URL mismatch"
                        );
                    }
                    if *system {
                        ensure!(
                            *mode == BrowserMode::NewTab
                                && profile.is_none()
                                && selected.is_none()
                                && placement.is_none(),
                            "Default handler only supports basic opening"
                        );
                    }
                }
                Action::Arrange {
                    selection,
                    layout,
                    gap,
                    padding,
                    ..
                } => {
                    ensure!(
                        selection.rule != Selection::WorkflowOutputs
                            || (!selection.outputs.is_empty()
                                && selection
                                    .outputs
                                    .iter()
                                    .all(|id| layout_producers.contains(id.as_str()))),
                        "Workflow layout requires valid outputs"
                    );
                    ensure!(
                        (1..=64).contains(&selection.count)
                            && (0..=200).contains(gap)
                            && (0..=200).contains(padding),
                        "Invalid layout limits"
                    );
                    if let Action::Arrange { display, .. } = &a.action {
                        validate_display_target(display)?;
                        ensure!(
                            *display != DisplayTarget::Existing,
                            "Layout cannot use an unspecified existing window"
                        );
                    }
                    let n = match layout {
                        Layout::Columns(n) | Layout::Rows(n) => *n,
                        Layout::Grid { columns, rows } => columns.saturating_mul(*rows),
                        Layout::Auto => 1,
                    };
                    ensure!((1..=64).contains(&n), "Invalid layout dimensions");
                    if matches!(layout, Layout::Grid { .. }) {
                        ensure!(
                            n >= selection.count,
                            "Grid has fewer cells than requested windows"
                        );
                    }
                }
                Action::Swap { first, second, .. } => ensure!(
                    !first.is_empty()
                        && !second.is_empty()
                        && !first.starts_with("session:")
                        && !second.starts_with("session:")
                        && first != second,
                    "Select two distinct displays"
                ),
                Action::Transfer {
                    display, window, ..
                } => {
                    ensure!(
                        !display.is_empty() && !display.starts_with("session:"),
                        "Stable target display required"
                    );
                    validate_window_target(window, self)?;
                }
                Action::Workflow { steps } => {
                    ensure!(
                        !steps.is_empty() && steps.len() <= 64,
                        "Workflow requires 1–64 steps"
                    );
                    let mut preceding = HashSet::new();
                    for step in steps {
                        // The engine clears the previous output of this same action before its condition.
                        preceding.remove(step.action.as_str());
                        match &step.condition {
                            Condition::WindowExists(w) => validate_window_target(w, self)?,
                            Condition::DisplayExists(d) => {
                                ensure!(!d.is_empty(), "Condition display required")
                            }
                            Condition::UrlExists(url) => {
                                ensure!(valid_web_url(url), "Condition URL invalid")
                            }
                            _ => {}
                        }
                        ensure!(
                            (1..=300_000).contains(&step.timeout_ms),
                            "Invalid step timeout"
                        );
                        let target = self
                            .actions
                            .iter()
                            .find(|x| x.id == step.action)
                            .ok_or_else(|| anyhow::anyhow!("Missing workflow action"))?;
                        if matches!(target.action, Action::Workflow { .. }) {
                            bail!("Nested workflows are not supported");
                        }
                        if let Condition::WindowExists(WindowTarget::Output(id)) = &step.condition {
                            ensure!(preceding.contains(id.as_str()), "Workflow condition references an output without a preceding producer");
                        }
                        ensure!(
                            target
                                .action
                                .output_dependencies()
                                .iter()
                                .all(|id| preceding.contains(id)),
                            "Workflow action references an output without a preceding producer"
                        );
                        preceding.insert(step.action.as_str());
                    }
                }
                _ => {}
            }
        }
        self.validate_output_graph()?;
        Ok(())
    }

    fn validate_output_graph(&self) -> Result<()> {
        // Kahn's algorithm avoids recursion on imported action graphs.
        let mut remaining = BTreeMap::<&str, usize>::new();
        let mut consumers = BTreeMap::<&str, Vec<&str>>::new();
        for action in &self.actions {
            let dependencies = action.action.output_dependencies();
            remaining.insert(action.id.as_str(), dependencies.len());
            for source in dependencies {
                consumers
                    .entry(source)
                    .or_default()
                    .push(action.id.as_str());
            }
        }
        let mut ready: Vec<_> = remaining
            .iter()
            .filter(|(_, n)| **n == 0)
            .map(|(id, _)| *id)
            .collect();
        let mut visited = 0;
        while let Some(id) = ready.pop() {
            visited += 1;
            for consumer in consumers.get(id).into_iter().flatten() {
                let count = remaining
                    .get_mut(consumer)
                    .ok_or_else(|| anyhow::anyhow!("Missing output dependency"))?;
                *count -= 1;
                if *count == 0 {
                    ready.push(consumer);
                }
            }
        }
        ensure!(
            visited == self.actions.len(),
            "Cyclic workflow output dependencies"
        );
        Ok(())
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn exact_query_fragment_order() {
        assert!(exact_url("https://EXAMPLE.com", "https://example.com/"));
        assert!(!exact_url(
            "https://example.com/?a=1&b=2",
            "https://example.com/?b=2&a=1"
        ));
        assert!(!exact_url(
            "https://example.com/#a",
            "https://example.com/#b"
        ));
    }
    #[test]
    fn unicode_roundtrip() {
        let mut s = Settings::default();
        s.snippets.push(Snippet {
            id: "s".into(),
            name: "test".into(),
            text: Arc::new("  привет\r\n🦀\n ".into()),
        });
        let t: Settings = serde_json::from_str(&serde_json::to_string(&s).unwrap()).unwrap();
        assert_eq!(s.snippets[0].text, t.snippets[0].text);
        assert!(t.validate().is_ok());
    }
    #[test]
    fn invalid_hotkey() {
        assert!(Hotkey {
            modifiers: 0,
            key: 65
        }
        .validate()
        .is_err());
    }
}

impl Settings {
    pub fn rebind_display(&mut self, old: &str, new: &str) -> Result<()> {
        ensure!(
            old != new
                && !new.is_empty()
                && !new.starts_with("session:")
                && !self.display_names.contains_key(new),
            "Target display is not eligible for rebinding"
        );
        let name = self
            .display_names
            .remove(old)
            .ok_or_else(|| anyhow::anyhow!("Saved display name is missing"))?;
        self.display_names.insert(new.to_owned(), name);
        fn replace(id: &mut String, old: &str, new: &str) {
            if id == old {
                *id = new.into();
            }
        }
        fn target(t: &mut DisplayTarget, old: &str, new: &str) {
            if let DisplayTarget::Named(id) = t {
                replace(id, old, new)
            }
        }
        for a in &mut self.actions {
            match &mut a.action {
                Action::Launch { placement, .. }
                | Action::Focus { placement, .. }
                | Action::Browser { placement, .. } => {
                    if let Some(p) = placement {
                        target(&mut p.display, old, new)
                    }
                }
                Action::Arrange { display, .. } => target(display, old, new),
                Action::Transfer { display, .. } => replace(display, old, new),
                Action::Swap { first, second, .. } => {
                    replace(first, old, new);
                    replace(second, old, new);
                }
                Action::Workflow { steps } => {
                    for step in steps {
                        if let Condition::DisplayExists(id) = &mut step.condition {
                            replace(id, old, new);
                        }
                    }
                }
                _ => {}
            }
        }
        Ok(())
    }
}
#[cfg(test)]
mod rebind_tests {
    use super::*;
    #[test]
    fn explicit_rebind() {
        let mut s = Settings::default();
        s.display_names.insert("old".into(), "Office".into());
        s.actions.push(ActionSpec {
            id: "move".into(),
            name: "Move".into(),
            action: Action::Transfer {
                window: WindowTarget::Foreground,
                display: "old".into(),
                group: false,
                include_minimized: false,
            },
        });
        s.rebind_display("old", "new").unwrap();
        assert_eq!(s.display_names.get("new").unwrap(), "Office");
        assert!(matches!(&s.actions[0].action,Action::Transfer{display,..}if display=="new"));
        assert!(s.validate().is_ok());
    }
}

#[cfg(test)]
mod audit_validation {
    use super::*;
    #[test]
    fn rejects_incomplete_window_and_placement() {
        let mut s = Settings::default();
        s.actions.push(ActionSpec {
            id: "a".into(),
            name: "A".into(),
            action: Action::Focus {
                window: WindowTarget::Exact(WindowId::default()),
                toggle: false,
                placement: None,
            },
        });
        assert!(s.validate().is_err());
        s.actions[0].action = Action::Focus {
            window: WindowTarget::Foreground,
            toggle: false,
            placement: Some(Placement {
                display: DisplayTarget::Cursor,
                move_existing: true,
                size: Some([-1, 300]),
                center: true,
            }),
        };
        assert!(s.validate().is_err());
    }
    #[test]
    fn rejects_missing_workflow_window_target() {
        let mut s = Settings::default();
        s.actions.push(ActionSpec {
            id: "a".into(),
            name: "A".into(),
            action: Action::Focus {
                window: WindowTarget::Output("missing".into()),
                toggle: false,
                placement: None,
            },
        });
        assert!(s.validate().is_err());
    }
}

#[cfg(test)]
mod snapshot_tests {
    use super::*;
    #[test]
    fn cloned_settings_share_large_snippet_until_edited() {
        let mut settings = Settings::default();
        settings.snippets.push(Snippet {
            id: "big".into(),
            name: "big".into(),
            text: Arc::new("🦀".repeat(1024 * 1024)),
        });
        let mut draft = settings.clone();
        assert!(Arc::ptr_eq(
            &settings.snippets[0].text,
            &draft.snippets[0].text
        ));
        assert_eq!(settings, draft);
        Arc::make_mut(&mut draft.snippets[0].text).replace_range(..4, "test");
        assert_ne!(settings, draft);
        assert!(settings.snippets[0].text.starts_with("🦀"));
        let json = serde_json::to_value(&settings).unwrap();
        assert!(json["snippets"][0]["text"].is_string());
    }
}

#[cfg(test)]
mod diagnostic_tests {
    use super::*;
    #[test]
    fn arbitrary_messages_and_outputs_never_enter_public_diagnostics() {
        for status in [
            Status::Success,
            Status::Partial,
            Status::Failed,
            Status::Unsupported,
            Status::Cancelled,
            Status::Timeout,
        ] {
            let out = Outcome::new(
                status.clone(),
                "Window closed: C:\\secret\\private.txt https://private.test/token",
            )
            .with_output(Output::Tab(TabId {
                profile: "secret".into(),
                session: "private".into(),
                tab: 1,
                window: 1,
                url: "https://private.test/token".into(),
                window_bounds: None,
                focused: true,
                created_window: false,
            }));
            let clean = out.redacted();
            assert_eq!(clean.status, status);
            assert!(clean.output.is_none());
            assert!(!clean.message.contains("private"));
            assert!(!clean.message.contains("secret"));
        }
        let out = Outcome::new(Status::Partial, "sensitive error")
            .with_diagnostic(DiagnosticCode::LaunchUnverified)
            .redacted();
        assert_eq!(
            out.message,
            DiagnosticCode::LaunchUnverified.public_message()
        );
    }
}

#[cfg(test)]
mod deletion_dependency_tests {
    use super::*;
    fn action(id: &str, action: Action) -> ActionSpec {
        ActionSpec {
            id: id.into(),
            name: id.into(),
            action,
        }
    }
    #[test]
    fn refuses_all_output_reference_kinds_without_mutating_draft() {
        let refs = [
            Action::Focus {
                window: WindowTarget::Output("source".into()),
                toggle: false,
                placement: None,
            },
            Action::Transfer {
                window: WindowTarget::Output("source".into()),
                display: "display".into(),
                group: false,
                include_minimized: false,
            },
            Action::Workflow {
                steps: vec![Step {
                    action: "other".into(),
                    condition: Condition::WindowExists(WindowTarget::Output("source".into())),
                    continue_on_error: false,
                    timeout_ms: 1000,
                }],
            },
            Action::Workflow {
                steps: vec![Step {
                    action: "source".into(),
                    condition: Condition::Always,
                    continue_on_error: false,
                    timeout_ms: 1000,
                }],
            },
            Action::Arrange {
                selection: WindowSelection {
                    rule: Selection::WorkflowOutputs,
                    count: 1,
                    executable_filter: String::new(),
                    include_minimized: false,
                    outputs: vec!["source".into()],
                },
                display: DisplayTarget::Primary,
                layout: Layout::Auto,
                gap: 0,
                padding: 0,
            },
        ];
        for dependent in refs {
            let mut s = Settings {
                actions: vec![
                    action("source", Action::Undo),
                    action("other", Action::Undo),
                    action("dependent", dependent),
                ],
                ..Settings::default()
            };
            let before = s.clone();
            assert!(s.remove_action("source").is_err());
            assert_eq!(s, before);
            s.remove_action("dependent").unwrap();
            s.remove_action("source").unwrap();
            assert_eq!(s.actions.len(), 1);
        }
    }
}

#[cfg(test)]
mod workflow_validation_regressions {
    use super::*;
    fn action(id: &str, action: Action) -> ActionSpec {
        ActionSpec {
            id: id.into(),
            name: id.into(),
            action,
        }
    }
    fn step(id: &str) -> Step {
        Step {
            action: id.into(),
            condition: Condition::Always,
            continue_on_error: false,
            timeout_ms: 1000,
        }
    }
    #[test]
    fn workflow_requires_earlier_compatible_producer() {
        let mut s = Settings {
            actions: vec![
                action(
                    "producer",
                    Action::Focus {
                        window: WindowTarget::Foreground,
                        toggle: false,
                        placement: None,
                    },
                ),
                action(
                    "consumer",
                    Action::Focus {
                        window: WindowTarget::Output("producer".into()),
                        toggle: false,
                        placement: None,
                    },
                ),
                action(
                    "flow",
                    Action::Workflow {
                        steps: vec![step("consumer"), step("producer")],
                    },
                ),
            ],
            ..Settings::default()
        };
        assert!(s.validate().is_err());
        s.actions[2].action = Action::Workflow {
            steps: vec![step("producer"), step("consumer")],
        };
        assert!(s.validate().is_ok());
        s.actions[0].action = Action::Undo;
        assert!(s.validate().is_err());
    }
    #[test]
    fn inactive_layout_refs_do_not_prevent_deletion() {
        let mut s = Settings {
            actions: vec![
                action("producer", Action::Undo),
                action(
                    "layout",
                    Action::Arrange {
                        selection: WindowSelection {
                            rule: Selection::Recent,
                            count: 1,
                            executable_filter: String::new(),
                            include_minimized: false,
                            outputs: vec!["producer".into()],
                        },
                        display: DisplayTarget::Primary,
                        layout: Layout::Auto,
                        gap: 0,
                        padding: 0,
                    },
                ),
            ],
            ..Settings::default()
        };
        assert!(s.validate().is_ok());
        s.remove_action("producer").unwrap();
        let Action::Arrange { selection, .. } = &s.actions[0].action else {
            panic!("layout expected")
        };
        assert!(selection.outputs.is_empty());
    }
}

#[cfg(test)]
mod dependency_graph_tests {
    use super::*;
    #[test]
    fn cyclic_dependencies_rejected_but_acyclic_workflow_only_actions_can_be_edited() {
        let action = |id: &str, target: &str| ActionSpec {
            id: id.into(),
            name: id.into(),
            action: Action::Focus {
                window: WindowTarget::Output(target.into()),
                toggle: false,
                placement: None,
            },
        };
        let mut s = Settings {
            actions: vec![action("one", "two"), action("two", "one")],
            ..Settings::default()
        };
        assert!(s.validate().is_err());
        s.actions[1].action = Action::Focus {
            window: WindowTarget::Foreground,
            toggle: false,
            placement: None,
        };
        assert!(s.validate().is_ok());
        assert!(s.actions[0].action.requires_workflow());
        s.triggers.push(TriggerSpec {
            id: "shortcut".into(),
            enabled: true,
            kind: TriggerKind::External("consumer".into()),
            action: "one".into(),
        });
        assert!(s.validate().is_err());
        s.triggers[0].enabled = false;
        assert!(s.validate().is_ok());
    }
}

#[cfg(test)]
mod audit_policy_tests {
    use super::*;

    #[test]
    fn grid_capacity_is_validated() {
        let mut settings = Settings::default();
        settings.actions.push(ActionSpec {
            id: "grid".into(),
            name: "Grid".into(),
            action: Action::Arrange {
                selection: WindowSelection {
                    rule: Selection::Recent,
                    count: 6,
                    executable_filter: String::new(),
                    include_minimized: false,
                    outputs: vec![],
                },
                display: DisplayTarget::Primary,
                layout: Layout::Grid {
                    columns: 2,
                    rows: 2,
                },
                gap: 0,
                padding: 0,
            },
        });
        assert!(settings.validate().is_err());
        if let Action::Arrange { selection, .. } = &mut settings.actions[0].action {
            selection.count = 4;
        }
        assert!(settings.validate().is_ok());
    }
}

#[cfg(test)]
mod pinned_policy_regression {
    use super::*;

    #[test]
    fn creation_modes_cannot_use_a_pinned_tab() {
        let mut settings = Settings::default();
        settings.actions.push(ActionSpec {
            id: "tab".into(),
            name: "Tab".into(),
            action: Action::Browser {
                url: "https://example.com/".into(),
                profile: Some("Default".into()),
                mode: BrowserMode::FocusOnly,
                fallback: BrowserMode::NewTab,
                system: false,
                selected: Some(TabId {
                    profile: "Default".into(),
                    session: "session".into(),
                    window: 1,
                    tab: 2,
                    url: "https://example.com/".into(),
                    window_bounds: None,
                    focused: false,
                    created_window: false,
                }),
                placement: None,
            },
        });
        assert!(settings.validate().is_ok());
        for creation in [
            BrowserMode::NewTab,
            BrowserMode::NewWindow,
            BrowserMode::ReplaceTab,
        ] {
            if let Action::Browser { mode, .. } = &mut settings.actions[0].action {
                *mode = creation;
            }
            assert!(settings.validate().is_err());
        }
    }
}

#[cfg(test)]
mod external_trigger_compatibility_tests {
    use super::*;

    #[test]
    fn imported_external_trigger_is_preserved_and_flagged_as_inactive() {
        let mut settings = Settings::default();
        settings.actions.push(ActionSpec {
            id: "action".into(),
            name: "Action".into(),
            action: Action::Undo,
        });
        settings.triggers.push(TriggerSpec {
            id: "external".into(),
            enabled: true,
            kind: TriggerKind::External("future-provider".into()),
            action: "action".into(),
        });
        assert!(settings.has_enabled_external_triggers());
        let decoded = crate::config::decode(&serde_json::to_vec(&settings).unwrap()).unwrap();
        assert_eq!(decoded, settings);
        assert!(decoded.has_enabled_external_triggers());
        settings.triggers[0].enabled = false;
        assert!(!settings.has_enabled_external_triggers());
    }
}

#[cfg(test)]
mod large_output_graph_tests {
    use super::*;

    #[test]
    fn repeated_output_references_preserve_settings_but_use_one_graph_edge() {
        let settings = Settings {
            actions: vec![
                ActionSpec {
                    id: "producer".into(),
                    name: "Producer".into(),
                    action: Action::Focus {
                        window: WindowTarget::Foreground,
                        toggle: false,
                        placement: None,
                    },
                },
                ActionSpec {
                    id: "consumer".into(),
                    name: "Consumer".into(),
                    action: Action::Arrange {
                        selection: WindowSelection {
                            rule: Selection::WorkflowOutputs,
                            count: 1,
                            executable_filter: String::new(),
                            include_minimized: false,
                            outputs: vec!["producer".into(); 100_000],
                        },
                        display: DisplayTarget::Primary,
                        layout: Layout::Auto,
                        gap: 0,
                        padding: 0,
                    },
                },
            ],
            ..Settings::default()
        };
        assert!(settings.actions[1].action.requires_workflow());
        assert_eq!(settings.actions[1].action.output_dependencies().len(), 1);
        assert!(settings.validate().is_ok());
        let bytes = serde_json::to_vec(&settings).unwrap();
        assert_eq!(crate::config::decode(&bytes).unwrap(), settings);
    }
}
