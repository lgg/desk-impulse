use crate::{
    locale::t,
    runtime::{Client, ControlKind, Event, Job},
    win,
};
use desk_impulse_core::{
    geometry::{self, Rect},
    *,
};
use eframe::egui::{self, Color32, RichText, Ui, Vec2};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::{
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    time::Duration,
};
use tray_icon::{
    menu::{Menu, MenuEvent, MenuItem},
    Icon, TrayIcon, TrayIconBuilder,
};
const ACCENT: Color32 = Color32::from_rgb(100, 145, 245);
const GUIDE_PAGE: usize = 5;
const ABOUT_PAGE: usize = 6;
const NAVIGATION: [(usize, &str); 7] = [
    (GUIDE_PAGE, "Getting started"),
    (0, "Actions"),
    (1, "Snippets"),
    (2, "Displays"),
    (3, "Settings"),
    (4, "Diagnostics"),
    (ABOUT_PAGE, "About"),
];

fn initial_page(settings: &Settings) -> usize {
    if settings.actions.is_empty() && settings.snippets.is_empty() {
        GUIDE_PAGE
    } else {
        0
    }
}

fn primary_button(label: &str) -> egui::Button<'static> {
    egui::Button::new(RichText::new(t(label)).color(Color32::WHITE).strong())
        .fill(Color32::from_rgb(43, 82, 170))
        .min_size(Vec2::new(0.0, 34.0))
}

fn empty_state(ui: &mut Ui, title: &str, description: &str) {
    surface(ui, |ui| {
        ui.set_min_width((ui.available_width() - 12.0).max(0.0));
        ui.add_space(12.0);
        ui.strong(t(title));
        ui.label(t(description));
        ui.add_space(12.0);
    });
}

fn action_button(ui: &mut Ui, label: impl Into<egui::WidgetText>) -> egui::Response {
    let response = ui.add(egui::Button::new(label));
    button_feedback(ui, response)
}

fn button_feedback(ui: &Ui, response: egui::Response) -> egui::Response {
    let emphasis = ui.ctx().animate_bool_with_time(
        response.id.with("feedback"),
        response.enabled() && (response.hovered() || response.has_focus()),
        0.14,
    );
    if emphasis > 0.0 && response.enabled() {
        ui.painter().rect_stroke(
            response.rect.shrink(0.5),
            8.0,
            egui::Stroke::new(
                if response.is_pointer_button_down_on() {
                    2.0_f32
                } else {
                    1.0_f32
                },
                ACCENT.gamma_multiply(emphasis),
            ),
            egui::StrokeKind::Inside,
        );
    }
    response
}

fn enabled_button(ui: &mut Ui, enabled: bool, button: egui::Button<'_>) -> egui::Response {
    let response = ui.add_enabled(enabled, button);
    button_feedback(ui, response)
}

fn surface(ui: &mut Ui, add_contents: impl FnOnce(&mut Ui)) {
    let fill = ui.visuals().window_fill;
    let stroke = ui.visuals().widgets.noninteractive.bg_stroke;
    egui::Frame::new()
        .fill(fill)
        .stroke(stroke)
        .corner_radius(12)
        .inner_margin(egui::Margin::same(16))
        .show(ui, |ui| {
            ui.set_min_width((ui.available_width() - 2.0).max(0.0));
            add_contents(ui);
        });
}

fn inventory_button(ui: &mut Ui, label: &str, pending: bool) -> bool {
    ui.horizontal(|ui| {
        if pending {
            ui.spinner();
        }
        enabled_button(
            ui,
            !pending,
            egui::Button::new(t(if pending { "Refreshing…" } else { label })),
        )
        .clicked()
    })
    .inner
}

fn dashboard_style(dark: bool) -> egui::Style {
    let mut v = if dark {
        egui::Visuals::dark()
    } else {
        egui::Visuals::light()
    };
    let palette = if dark {
        [24, 32, 42, 54, 72, 235]
    } else {
        [247, 255, 237, 225, 203, 30]
    };
    let [base, surface, control, hover, border, ink] = palette.map(Color32::from_gray);
    v.panel_fill = base;
    v.window_fill = surface;
    v.extreme_bg_color = if dark {
        Color32::from_gray(18)
    } else {
        Color32::WHITE
    };
    v.faint_bg_color = surface;
    v.widgets.noninteractive.bg_fill = surface;
    v.widgets.noninteractive.weak_bg_fill = surface;
    v.widgets.noninteractive.bg_stroke = egui::Stroke::new(1.0_f32, border);
    v.widgets.noninteractive.fg_stroke = egui::Stroke::new(1.0_f32, ink);
    v.widgets.inactive.bg_fill = control;
    v.widgets.inactive.weak_bg_fill = control;
    v.widgets.inactive.bg_stroke = egui::Stroke::new(1.0_f32, border);
    v.widgets.inactive.fg_stroke = egui::Stroke::new(1.0_f32, ink);
    v.widgets.hovered.bg_fill = hover;
    v.widgets.hovered.weak_bg_fill = hover;
    v.widgets.hovered.bg_stroke = egui::Stroke::new(1.0_f32, ACCENT);
    v.widgets.hovered.fg_stroke = egui::Stroke::new(1.5_f32, ink);
    v.widgets.active = v.widgets.hovered;
    v.widgets.active.bg_fill = if dark {
        Color32::from_gray(68)
    } else {
        Color32::from_gray(208)
    };
    v.widgets.active.weak_bg_fill = v.widgets.active.bg_fill;
    v.widgets.open = v.widgets.hovered;
    for widget in [
        &mut v.widgets.noninteractive,
        &mut v.widgets.inactive,
        &mut v.widgets.hovered,
        &mut v.widgets.active,
        &mut v.widgets.open,
    ] {
        widget.corner_radius = egui::CornerRadius::same(8);
    }
    v.window_corner_radius = egui::CornerRadius::same(12);
    v.window_stroke = egui::Stroke::new(1.0_f32, border);
    v.menu_corner_radius = egui::CornerRadius::same(10);
    v.selection.bg_fill = if dark {
        Color32::from_rgb(43, 62, 100)
    } else {
        Color32::from_rgb(211, 226, 255)
    };
    v.selection.stroke = egui::Stroke::new(1.0_f32, ink);
    v.hyperlink_color = if dark {
        Color32::from_rgb(155, 190, 255)
    } else {
        Color32::from_rgb(36, 76, 158)
    };
    let mut style = egui::Style {
        visuals: v,
        animation_time: 0.16,
        ..Default::default()
    };
    style.spacing.item_spacing = Vec2::new(10.0, 10.0);
    style.spacing.button_padding = Vec2::new(13.0, 8.0);
    style.spacing.interact_size = Vec2::new(44.0, 34.0);
    style.spacing.text_edit_width = 280.0;
    style.spacing.window_margin = egui::Margin::same(14);
    for (kind, size) in [
        (egui::TextStyle::Small, 12.0),
        (egui::TextStyle::Body, 15.0),
        (egui::TextStyle::Button, 14.0),
        (egui::TextStyle::Heading, 22.0),
    ] {
        style
            .text_styles
            .insert(kind, egui::FontId::proportional(size));
    }
    style
}
const ICON: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/icon.rgba"));
fn fresh() -> String {
    crate::bridge::token().unwrap_or_else(|_| {
        format!(
            "local-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        )
    })
}
fn new_action(kind: usize, s: &Settings) -> Action {
    let display = s.display_names.keys().next().cloned().unwrap_or_default();
    match kind {
        0 => Action::Launch {
            executable: "wt.exe".into(),
            args: vec![],
            cwd: String::new(),
            mode: LaunchMode::FocusOrLaunch,
            elevated: false,
            placement: None,
        },
        1 => Action::Focus {
            window: WindowTarget::Foreground,
            toggle: false,
            placement: None,
        },
        2 => Action::Browser {
            url: "https://example.com/".into(),
            profile: None,
            mode: BrowserMode::NewTab,
            fallback: BrowserMode::NewTab,
            system: true,
            selected: None,
            placement: None,
        },
        3 => Action::Arrange {
            selection: WindowSelection {
                rule: Selection::Recent,
                count: 3,
                executable_filter: String::new(),
                include_minimized: false,
                outputs: vec![],
            },
            display: DisplayTarget::Cursor,
            layout: Layout::Columns(3),
            gap: 8,
            padding: 8,
        },
        4 => Action::Transfer {
            window: WindowTarget::Foreground,
            display,
            group: false,
            include_minimized: false,
        },
        5 => Action::Swap {
            first: display,
            second: String::new(),
            include_minimized: false,
        },
        6 => Action::CopySnippet {
            snippet: s.snippets.first().map(|x| x.id.clone()).unwrap_or_default(),
        },
        7 => Action::Command {
            executable: String::new(),
            args: vec![],
            cwd: String::new(),
            elevated: false,
        },
        8 => Action::Workflow { steps: vec![] },
        _ => Action::Undo,
    }
}
const ACTION_DESCRIPTIONS: [&str; 10] = [
    "Launch or focus an application. Configure arguments, elevation and placement.",
    "Focus, position or toggle a specific window.",
    "Open websites or find existing tabs. Exact tab controls need the Chrome companion.",
    "Arrange recent or visible windows in columns, rows or a grid.",
    "Move a window or a group of windows to another display.",
    "Swap window groups between two named displays.",
    "Copy a saved snippet to the clipboard.",
    "Run an executable with explicit arguments and optional elevation.",
    "Chain actions with conditions and controlled error handling.",
    "Restore the last supported layout or display transfer.",
];
const KINDS: [&str; 10] = [
    "Application",
    "Window",
    "Browser",
    "Arrange windows",
    "Transfer display",
    "Swap displays",
    "Copy snippet",
    "Command",
    "Workflow",
    "Undo layout",
];
fn kind(a: &Action) -> usize {
    match a {
        Action::Launch { .. } => 0,
        Action::Focus { .. } => 1,
        Action::Browser { .. } => 2,
        Action::Arrange { .. } => 3,
        Action::Transfer { .. } => 4,
        Action::Swap { .. } => 5,
        Action::CopySnippet { .. } => 6,
        Action::Command { .. } => 7,
        Action::Workflow { .. } => 8,
        Action::Undo => 9,
    }
}
fn section(ui: &mut Ui, title: &str, body: &str) {
    ui.label(RichText::new(t(title)).size(26.0).strong());
    ui.label(t(body));
    ui.add_space(16.0);
}
fn text_field(ui: &mut Ui, label: &str, value: &mut String) {
    ui.label(t(label));
    ui.add(egui::TextEdit::singleline(value).desired_width(f32::INFINITY));
}
const SNIPPET_PAGE_BYTES: usize = 16 * 1024;
fn floor_boundary(text: &str, index: usize) -> usize {
    let mut i = index.min(text.len());
    while !text.is_char_boundary(i) {
        i -= 1;
    }
    i
}
fn snippet_range(text: &str, offset: usize) -> std::ops::Range<usize> {
    let start = floor_boundary(text, offset);
    let end = floor_boundary(text, start.saturating_add(SNIPPET_PAGE_BYTES));
    start..end
}
fn previous_page(text: &str, offset: usize) -> usize {
    let mut start = 0;
    while start < offset {
        let next = snippet_range(text, start).end;
        if next >= offset || next <= start {
            return start;
        }
        start = next;
    }
    0
}
fn snippet_editor(ui: &mut Ui, id: &str, text: &mut Arc<String>, offset: &mut usize) -> bool {
    if *offset >= text.len() && *offset != 0 {
        *offset = floor_boundary(text, text.len().saturating_sub(SNIPPET_PAGE_BYTES));
    }
    let range = snippet_range(text, *offset);
    *offset = range.start;
    let mut page = text[range.clone()].to_owned();
    let mut navigation = 0i8;
    ui.label(t("Exact text"));
    if text.len() > SNIPPET_PAGE_BYTES || *offset > 0 {
        ui.horizontal_wrapped(|ui| {
            if enabled_button(
                ui,
                range.start > 0,
                egui::Button::new(t("Previous text page")),
            )
            .clicked()
            {
                navigation = -1;
            }
            ui.label(format!(
                "{}–{} / {} {}",
                range.start,
                range.end,
                text.len(),
                t("bytes")
            ));
            if enabled_button(
                ui,
                range.end < text.len(),
                egui::Button::new(t("Next text page")),
            )
            .clicked()
            {
                navigation = 1;
            }
        });
    }
    let changed = ui
        .push_id((id, range.start), |ui| {
            ui.add(
                egui::TextEdit::multiline(&mut page)
                    .desired_rows(10)
                    .desired_width(f32::INFINITY),
            )
        })
        .inner
        .changed();
    if changed && page != text[range.clone()] {
        if page.contains('\0') || text.len() - range.len() + page.len() > 4 * 1024 * 1024 {
            return false;
        }
        Arc::make_mut(text).replace_range(range.clone(), &page);
    }
    *offset = match navigation {
        -1 => previous_page(text, range.start),
        1 => snippet_range(text, range.start).end,
        _ => range.start,
    };
    true
}
fn combo<T: Clone + PartialEq>(
    ui: &mut Ui,
    id: &str,
    label: &str,
    value: &mut T,
    choices: &[(T, &str)],
) {
    ui.label(t(label));
    let shown = choices
        .iter()
        .find(|(v, _)| v == value)
        .map(|(_, l)| t(l))
        .unwrap_or_else(|| t("Select"));
    egui::ComboBox::from_id_salt(id)
        .selected_text(shown)
        .width(ui.available_width().min(420.0))
        .show_ui(ui, |ui| {
            for (v, l) in choices {
                ui.selectable_value(value, v.clone(), t(l));
            }
        });
}
fn display_name(id: &str, s: &Settings, displays: &[Display]) -> String {
    s.display_names
        .get(id)
        .cloned()
        .or_else(|| {
            displays
                .iter()
                .find(|d| d.id == id)
                .map(|d| d.label.clone())
        })
        .unwrap_or_else(|| {
            if id.is_empty() {
                t("Select display")
            } else {
                t("Disconnected display")
            }
        })
}
fn display_picker(ui: &mut Ui, id: &str, value: &mut String, s: &Settings, displays: &[Display]) {
    egui::ComboBox::from_id_salt(id)
        .selected_text(display_name(value, s, displays))
        .width(ui.available_width().min(420.0))
        .show_ui(ui, |ui| {
            for d in displays.iter().filter(|d| {
                !d.id.starts_with("session:")
                    && displays.iter().filter(|x| x.id == d.id).count() == 1
            }) {
                ui.selectable_value(value, d.id.clone(), display_name(&d.id, s, displays));
            }
            for (id, name) in &s.display_names {
                if !displays.iter().any(|d| &d.id == id) {
                    ui.selectable_value(
                        value,
                        id.clone(),
                        format!("{name} · {}", t("Disconnected")),
                    );
                }
            }
        });
}
fn target_display(
    ui: &mut Ui,
    id: &str,
    v: &mut DisplayTarget,
    s: &Settings,
    ds: &[Display],
    existing: bool,
) {
    let mut options = vec![
        (DisplayTarget::Cursor, "Cursor at invocation"),
        (DisplayTarget::Foreground, "Foreground display"),
        (DisplayTarget::Primary, "Primary display"),
    ];
    if existing {
        options.push((DisplayTarget::Existing, "Existing window display"));
    }
    options.push((
        DisplayTarget::Named(match v {
            DisplayTarget::Named(id) => id.clone(),
            _ => String::new(),
        }),
        "Named display",
    ));
    combo(ui, id, "Target display", v, &options);
    if let DisplayTarget::Named(id) = v {
        display_picker(ui, "named_target", id, s, ds);
    }
}
fn placement(ui: &mut Ui, p: &mut Option<Placement>, s: &Settings, ds: &[Display]) {
    let mut enabled = p.is_some();
    if ui.checkbox(&mut enabled, t("Smart placement")).changed() {
        *p = enabled.then_some(Placement {
            display: DisplayTarget::Cursor,
            move_existing: false,
            size: None,
            center: true,
        });
    }
    if let Some(p) = p {
        target_display(ui, "placement_display", &mut p.display, s, ds, true);
        ui.checkbox(&mut p.move_existing, t("Move reused windows"));
        ui.checkbox(&mut p.center, t("Center on invocation cursor"));
        let mut resize = p.size.is_some();
        if ui.checkbox(&mut resize, t("Set window size")).changed() {
            p.size = resize.then_some([900, 600]);
        }
        if let Some(size) = &mut p.size {
            ui.horizontal(|ui| {
                ui.add(
                    egui::DragValue::new(&mut size[0])
                        .range(100..=7680)
                        .prefix("W "),
                );
                ui.add(
                    egui::DragValue::new(&mut size[1])
                        .range(100..=4320)
                        .prefix("H "),
                );
            });
        }
    }
}
fn window_picker(
    ui: &mut Ui,
    v: &mut WindowTarget,
    windows: &[Window],
    s: &Settings,
    query: &mut String,
    icons: &std::collections::BTreeMap<String, egui::TextureHandle>,
) {
    ui.horizontal_wrapped(|ui| {
        if ui
            .selectable_label(matches!(v, WindowTarget::Foreground), t("Foreground"))
            .clicked()
        {
            *v = WindowTarget::Foreground;
        }
        if ui
            .selectable_label(matches!(v, WindowTarget::Exact(_)), t("Specific window"))
            .clicked()
            && !matches!(v, WindowTarget::Exact(_))
        {
            *v = WindowTarget::Exact(WindowId::default());
        }
        if ui
            .selectable_label(
                matches!(v, WindowTarget::Durable { .. }),
                t("Durable exact match"),
            )
            .clicked()
            && !matches!(v, WindowTarget::Durable { .. })
        {
            *v = WindowTarget::Durable {
                executable: String::new(),
                title: String::new(),
                elevated: None,
            };
        }
        if ui
            .selectable_label(matches!(v, WindowTarget::Output(_)), t("Workflow output"))
            .clicked()
            && !matches!(v, WindowTarget::Output(_))
        {
            *v = WindowTarget::Output(String::new());
        }
    });
    match v {
        WindowTarget::Exact(id) => {
            text_field(ui, "Search windows", query);
            let needle = query.to_lowercase();
            let shown = windows
                .iter()
                .find(|w| &w.id == id)
                .map(|w| w.title.clone())
                .unwrap_or_else(|| t("Select live window"));
            egui::ComboBox::from_id_salt("specific_window")
                .selected_text(shown)
                .width(ui.available_width().min(550.0))
                .show_ui(ui, |ui| {
                    for w in windows.iter().filter(|w| {
                        format!("{} {}", w.title, w.executable)
                            .to_lowercase()
                            .contains(&needle)
                    }) {
                        ui.horizontal(|ui| {
                            if let Some(icon) = icons.get(&w.executable) {
                                ui.image((icon.id(), Vec2::splat(18.0)));
                            }
                            ui.selectable_value(
                                id,
                                w.id.clone(),
                                format!(
                                    "{} · {}{}",
                                    w.title,
                                    std::path::Path::new(&w.executable)
                                        .file_name()
                                        .unwrap_or_default()
                                        .to_string_lossy(),
                                    if w.elevated == Some(true) {
                                        " · Admin"
                                    } else {
                                        ""
                                    }
                                ),
                            );
                        });
                    }
                });
        }
        WindowTarget::Durable {
            executable,
            title,
            elevated,
        } => {
            ui.label(t(
                "Match executable, exact title and elevation; ambiguity is rejected.",
            ));
            text_field(ui, "Search windows", query);
            egui::ComboBox::from_id_salt("durable_window")
                .selected_text(if title.is_empty() {
                    t("Select live window")
                } else {
                    title.clone()
                })
                .show_ui(ui, |ui| {
                    for w in windows.iter().filter(|w| {
                        format!("{} {}", w.title, w.executable)
                            .to_lowercase()
                            .contains(&query.to_lowercase())
                    }) {
                        if ui.selectable_label(false, &w.title).clicked() {
                            *executable = w.executable.clone();
                            *title = w.title.clone();
                            *elevated = w.elevated;
                        }
                    }
                });
        }
        WindowTarget::Output(id) => action_picker(ui, "output_target", id, s),
        _ => {}
    }
}
fn action_picker(ui: &mut Ui, id: &str, value: &mut String, s: &Settings) {
    let title = s
        .actions
        .iter()
        .find(|a| &a.id == value)
        .map(|a| preview_name(&a.name))
        .unwrap_or_else(|| t("Select action"));
    egui::ComboBox::from_id_salt(id)
        .selected_text(title)
        .width(ui.available_width().min(500.0))
        .show_ui(ui, |ui| {
            for a in &s.actions {
                if !matches!(a.action, Action::Workflow { .. }) {
                    ui.selectable_value(value, a.id.clone(), preview_name(&a.name));
                }
            }
        });
}
#[derive(Default)]
struct NameSearch {
    normalized: Option<Vec<String>>,
    query: Option<String>,
    indices: Vec<usize>,
}
impl NameSearch {
    fn invalidate(&mut self) {
        self.normalized = None;
        self.query = None;
    }
    fn matching<'a>(&mut self, query: &str, names: impl Iterator<Item = &'a str>) -> &[usize] {
        let normalized = self
            .normalized
            .get_or_insert_with(|| names.map(str::to_lowercase).collect());
        if self.query.as_deref() != Some(query) {
            let needle = query.to_lowercase();
            self.indices = normalized
                .iter()
                .enumerate()
                .filter_map(|(i, name)| (needle.is_empty() || name.contains(&needle)).then_some(i))
                .collect();
            self.query = Some(query.to_owned());
        }
        &self.indices
    }
}
fn preview_name(name: &str) -> String {
    let mut chars = name.chars();
    let mut result: String = chars.by_ref().take(100).collect();
    if chars.next().is_some() {
        result.push('…');
    }
    result
}
fn args_editor(ui: &mut Ui, args: &mut Vec<String>) {
    ui.label(t("Arguments · one field per argument"));
    let mut remove = None;
    let row_height = ui.spacing().interact_size.y;
    egui::ScrollArea::vertical()
        .id_salt("argument_rows")
        .max_height(240.0)
        .show_rows(ui, row_height, args.len(), |ui, range| {
            for i in range {
                let arg = &mut args[i];
                ui.push_id(i, |ui| {
                    ui.horizontal(|ui| {
                        if arg.len() > 4 * 32767 || arg.encode_utf16().count() >= 32767 {
                            ui.label(t(
                                "Oversized argument retained; remove or replace it before running",
                            ));
                            if action_button(ui, t("Clear")).clicked() {
                                arg.clear();
                            }
                        } else {
                            ui.add(
                                egui::TextEdit::singleline(arg)
                                    .desired_width((ui.available_width() - 42.0).max(80.0)),
                            );
                        }
                        if action_button(ui, "−").clicked() {
                            remove = Some(i);
                        }
                    });
                });
            }
        });
    if let Some(i) = remove {
        args.remove(i);
    }
    if action_button(ui, t("Add argument")).clicked() {
        args.push(String::new());
    }
}
fn preview(ui: &mut Ui, layout: &Layout, count: usize, gap: i32, padding: i32) {
    let w = ui.available_width().min(480.0);
    let (rect, _) = ui.allocate_exact_size(Vec2::new(w, 140.0), egui::Sense::hover());
    ui.painter()
        .rect_filled(rect, 8.0, ui.visuals().faint_bg_color);
    let area = Rect {
        x: 0,
        y: 0,
        w: 1000,
        h: 480,
    };
    if let Ok(cells) = geometry::cells(area, layout, count, gap, padding) {
        for (i, c) in cells.iter().enumerate() {
            let p = rect.min + Vec2::new(c.x as f32 / 1000.0 * w, c.y as f32 / 480.0 * 140.0);
            let r = egui::Rect::from_min_size(
                p,
                Vec2::new(c.w as f32 / 1000.0 * w, c.h as f32 / 480.0 * 140.0),
            )
            .shrink(2.0);
            ui.painter()
                .rect_filled(r, 5.0, ACCENT.gamma_multiply(0.55));
            ui.painter().text(
                r.center(),
                egui::Align2::CENTER_CENTER,
                (i + 1).to_string(),
                egui::FontId::proportional(14.0),
                ui.visuals().text_color(),
            );
        }
    } else {
        ui.label(t(
            "Layout does not fit the requested count or preview work area",
        ));
    }
}
struct EditorInventory<'a> {
    windows: &'a [Window],
    displays: &'a [Display],
    tabs: &'a [TabId],
    icons: &'a std::collections::BTreeMap<String, egui::TextureHandle>,
}
fn apply_launch_preset(
    preset: (&str, bool),
    reset: bool,
    executable: &mut String,
    args: &mut Vec<String>,
    cwd: &mut String,
    mode: &mut LaunchMode,
    elevated: &mut bool,
) {
    *executable = preset.0.into();
    *elevated = preset.1;
    *mode = LaunchMode::FocusOrLaunch;
    if reset {
        args.clear();
        cwd.clear();
    }
}

fn edit_action(
    ui: &mut Ui,
    a: &mut Action,
    s: &Settings,
    inventory: EditorInventory<'_>,
    query: &mut String,
) {
    let EditorInventory {
        windows,
        displays: ds,
        tabs,
        icons,
    } = inventory;
    match a {
        Action::Launch {
            executable,
            args,
            cwd,
            mode,
            elevated,
            placement: p,
        } => {
            ui.horizontal_wrapped(|ui| {
                for (label, exe, admin) in [
                    ("Terminal", "wt.exe", false),
                    ("Admin Terminal", "wt.exe", true),
                    ("Task Manager", "taskmgr.exe", true),
                    ("Chrome", "chrome.exe", false),
                ] {
                    ui.menu_button(t(label), |ui| {
                        for (reset, description) in [
                            (true, "Apply standard preset; reset arguments and directory"),
                            (false, "Apply preset; keep custom arguments and directory"),
                        ] {
                            if action_button(ui, t(description)).clicked() {
                                apply_launch_preset(
                                    (exe, admin),
                                    reset,
                                    executable,
                                    args,
                                    cwd,
                                    mode,
                                    elevated,
                                );
                                ui.close_menu();
                            }
                        }
                    });
                }
            });
            text_field(ui, "Executable or full path", executable);
            args_editor(ui, args);
            text_field(ui, "Working directory (optional)", cwd);
            combo(
                ui,
                "launch_mode",
                "Launch policy",
                mode,
                &[
                    (LaunchMode::AlwaysNew, "Always new"),
                    (LaunchMode::FocusOnly, "Focus only"),
                    (LaunchMode::FocusOrLaunch, "Focus or launch"),
                    (LaunchMode::Toggle, "Toggle visibility"),
                ],
            );
            ui.checkbox(elevated, t("Run elevated (UAC)"));
            placement(ui, p, s, ds);
        }
        Action::Focus {
            window,
            toggle,
            placement: p,
        } => {
            window_picker(ui, window, windows, s, query, icons);
            ui.checkbox(toggle, t("Toggle visibility"));
            placement(ui, p, s, ds);
        }
        Action::Browser {
            url,
            profile,
            mode,
            fallback,
            system,
            selected,
            placement: p,
        } => {
            text_field(ui, "HTTP(S) URL", url);
            if ui
                .checkbox(system, t("Use Windows default URL handler"))
                .changed()
                && *system
            {
                *mode = BrowserMode::NewTab;
                *profile = None;
                *selected = None;
                *p = None;
            }
            if !*system {
                let previous_mode = mode.clone();
                combo(
                    ui,
                    "browser_mode",
                    "Browser policy",
                    mode,
                    &[
                        (BrowserMode::NewTab, "New tab"),
                        (BrowserMode::NewWindow, "New window"),
                        (BrowserMode::ReplaceTab, "Replace active tab"),
                        (BrowserMode::FocusOnly, "Focus exact URL only"),
                        (BrowserMode::FocusOrOpen, "Focus exact URL or open"),
                    ],
                );
                if previous_mode != *mode
                    && !matches!(mode, BrowserMode::FocusOnly | BrowserMode::FocusOrOpen)
                    && selected.take().is_some()
                {
                    ui.label(t("Pinned tab cleared for the selected creation policy"));
                }
                if *mode == BrowserMode::FocusOrOpen {
                    combo(
                        ui,
                        "fallback",
                        "Fallback",
                        fallback,
                        &[
                            (BrowserMode::NewTab, "New tab"),
                            (BrowserMode::NewWindow, "New window"),
                            (BrowserMode::ReplaceTab, "Replace active tab"),
                        ],
                    );
                }
                egui::ComboBox::from_id_salt("profile")
                    .selected_text(profile.as_deref().unwrap_or("Any connected profile"))
                    .show_ui(ui, |ui| {
                        ui.selectable_value(profile, None, t("Any connected profile"));
                        let mut profiles: Vec<_> = tabs.iter().map(|t| t.profile.clone()).collect();
                        profiles.sort();
                        profiles.dedup();
                        for p in profiles {
                            ui.selectable_value(profile, Some(p.clone()), p);
                        }
                    });
                text_field(ui, "Search tabs", query);
                let shown = selected
                    .as_ref()
                    .map(|t| t.url.as_str())
                    .unwrap_or("No pinned tab");
                egui::ComboBox::from_id_salt("tab_pick")
                    .selected_text(shown)
                    .width(ui.available_width().min(500.0))
                    .show_ui(ui, |ui| {
                        if ui
                            .selectable_label(selected.is_none(), t("No pinned tab"))
                            .clicked()
                        {
                            *selected = None;
                        }
                        for tab in tabs
                            .iter()
                            .filter(|tab| tab.url.to_lowercase().contains(&query.to_lowercase()))
                        {
                            if ui
                                .selectable_label(
                                    selected.as_ref().is_some_and(|x| {
                                        x.tab == tab.tab
                                            && x.profile == tab.profile
                                            && x.session == tab.session
                                            && x.window == tab.window
                                    }),
                                    &tab.url,
                                )
                                .clicked()
                            {
                                *selected = Some(tab.clone());
                                *profile = Some(tab.profile.clone());
                                *url = tab.url.clone();
                                *mode = BrowserMode::FocusOnly;
                            }
                        }
                    });
                placement(ui, p, s, ds);
                if p.is_some() {
                    ui.label(RichText::new(t("Placement requires an exact browser window and unique display mapping; verification may be partial.")).weak());
                }
            }
        }
        Action::Arrange {
            selection,
            display,
            layout,
            gap,
            padding,
        } => {
            combo(
                ui,
                "selection",
                "Window selection",
                &mut selection.rule,
                &[
                    (Selection::Recent, "Actual activation history"),
                    (Selection::ZOrder, "Current Z-order"),
                    (Selection::Visible, "Visible windows on target display"),
                    (Selection::WorkflowOutputs, "Specific workflow outputs"),
                ],
            );
            if selection.rule != Selection::WorkflowOutputs {
                selection.outputs.clear();
            }
            if selection.rule == Selection::WorkflowOutputs {
                let mut remove = None;
                let row_height = ui.spacing().interact_size.y;
                egui::ScrollArea::vertical()
                    .id_salt("output_rows")
                    .max_height(240.0)
                    .show_rows(ui, row_height, selection.outputs.len(), |ui, range| {
                        for i in range {
                            let id = &mut selection.outputs[i];
                            ui.push_id(i, |ui| {
                                ui.horizontal(|ui| {
                                    action_picker(ui, "layout_output", id, s);
                                    if action_button(ui, t("Remove")).clicked() {
                                        remove = Some(i);
                                    }
                                });
                            });
                        }
                    });
                if let Some(i) = remove {
                    selection.outputs.remove(i);
                }
                if action_button(ui, t("Add output")).clicked() {
                    selection.outputs.push(String::new());
                }
            }
            ui.horizontal(|ui| {
                ui.label(t("Window count"));
                ui.add(egui::DragValue::new(&mut selection.count).range(1..=64));
            });
            text_field(
                ui,
                "Executable filter (optional)",
                &mut selection.executable_filter,
            );
            ui.checkbox(
                &mut selection.include_minimized,
                t("Include minimized windows"),
            );
            target_display(ui, "layout_target", display, s, ds, false);
            let mut k = match layout {
                Layout::Columns(_) => 0,
                Layout::Rows(_) => 1,
                Layout::Grid { .. } => 2,
                Layout::Auto => 3,
            };
            let old = k;
            combo(
                ui,
                "layout_kind",
                "Layout",
                &mut k,
                &[
                    (0, "Columns"),
                    (1, "Rows"),
                    (2, "Grid"),
                    (3, "Automatic grid"),
                ],
            );
            if k != old {
                *layout = match k {
                    0 => Layout::Columns(3),
                    1 => Layout::Rows(2),
                    2 => Layout::Grid {
                        columns: 3,
                        rows: 2,
                    },
                    _ => Layout::Auto,
                };
            }
            match layout {
                Layout::Columns(n) | Layout::Rows(n) => {
                    ui.add(egui::DragValue::new(n).range(1..=64));
                }
                Layout::Grid { columns, rows } => {
                    ui.horizontal(|ui| {
                        ui.add(
                            egui::DragValue::new(columns)
                                .range(1..=8)
                                .prefix("Columns "),
                        );
                        ui.add(egui::DragValue::new(rows).range(1..=8).prefix("Rows "));
                    });
                }
                _ => {}
            }
            ui.horizontal(|ui| {
                ui.add(egui::DragValue::new(gap).range(0..=200).prefix("Gap "));
                ui.add(
                    egui::DragValue::new(padding)
                        .range(0..=200)
                        .prefix("Padding "),
                );
            });
            preview(ui, layout, selection.count, *gap, *padding);
        }
        Action::Transfer {
            window,
            display,
            group,
            include_minimized,
        } => {
            window_picker(ui, window, windows, s, query, icons);
            ui.label(t("Destination display"));
            display_picker(ui, "transfer", display, s, ds);
            ui.checkbox(group, t("Move entire display group"));
            ui.checkbox(include_minimized, t("Include minimized windows"));
        }
        Action::Swap {
            first,
            second,
            include_minimized,
        } => {
            ui.label(t("First display"));
            display_picker(ui, "first", first, s, ds);
            ui.label(t("Second display"));
            display_picker(ui, "second", second, s, ds);
            ui.checkbox(include_minimized, t("Include minimized windows"));
        }
        Action::CopySnippet { snippet } => {
            let title = s
                .snippets
                .iter()
                .find(|x| &x.id == snippet)
                .map(|x| x.name.clone())
                .unwrap_or_else(|| t("Select snippet"));
            egui::ComboBox::from_id_salt("snippet_select")
                .selected_text(title)
                .show_ui(ui, |ui| {
                    for x in &s.snippets {
                        ui.selectable_value(snippet, x.id.clone(), &x.name);
                    }
                });
            ui.label(RichText::new(t("Copies configured text only. No paste or history.")).weak());
        }
        Action::Command {
            executable,
            args,
            cwd,
            elevated,
        } => {
            text_field(ui, "Executable or full path", executable);
            args_editor(ui, args);
            text_field(ui, "Working directory (optional)", cwd);
            ui.checkbox(elevated, t("Run elevated (UAC)"));
        }
        Action::Workflow { steps } => {
            let mut remove = None;
            let mut move_step = None;
            let len = steps.len();
            for (i, step) in steps.iter_mut().enumerate() {
                ui.push_id(i, |ui| {
                    ui.group(|ui| {
                        ui.horizontal(|ui| {
                            ui.strong(format!("{} {}", t("Step"), i + 1));
                            if enabled_button(ui, i > 0, egui::Button::new("↑"))
                                .on_hover_text(t("Move step up"))
                                .clicked()
                            {
                                move_step = Some((i, i - 1));
                            }
                            if enabled_button(ui, i + 1 < len, egui::Button::new("↓"))
                                .on_hover_text(t("Move step down"))
                                .clicked()
                            {
                                move_step = Some((i, i + 1));
                            }
                            if action_button(ui, "−").clicked() {
                                remove = Some(i);
                            }
                        });
                        action_picker(ui, "step", &mut step.action, s);
                        let mut k = match step.condition {
                            Condition::Always => 0,
                            Condition::WindowExists(_) => 1,
                            Condition::DisplayExists(_) => 2,
                            Condition::UrlExists(_) => 3,
                            Condition::PreviousSucceeded => 4,
                        };
                        let old = k;
                        combo(
                            ui,
                            "condition",
                            "Condition",
                            &mut k,
                            &[
                                (0, "Always"),
                                (1, "Window exists"),
                                (2, "Display available"),
                                (3, "Exact URL exists"),
                                (4, "Previous succeeded"),
                            ],
                        );
                        if k != old {
                            step.condition = match k {
                                1 => Condition::WindowExists(WindowTarget::Foreground),
                                2 => Condition::DisplayExists(String::new()),
                                3 => Condition::UrlExists("https://example.com/".into()),
                                4 => Condition::PreviousSucceeded,
                                _ => Condition::Always,
                            };
                        }
                        match &mut step.condition {
                            Condition::WindowExists(w) => {
                                window_picker(ui, w, windows, s, query, icons)
                            }
                            Condition::DisplayExists(d) => {
                                display_picker(ui, "condition_display", d, s, ds)
                            }
                            Condition::UrlExists(url) => text_field(ui, "Exact URL", url),
                            _ => {}
                        }
                        ui.add(
                            egui::DragValue::new(&mut step.timeout_ms)
                                .range(1..=300000)
                                .suffix(" ms"),
                        );
                        ui.checkbox(&mut step.continue_on_error, t("Continue on error"));
                    });
                });
            }
            if let Some(i) = remove {
                steps.remove(i);
            } else if let Some((a, b)) = move_step {
                steps.swap(a, b);
            }
            if action_button(ui, t("Add workflow step")).clicked() {
                steps.push(Step {
                    action: String::new(),
                    condition: Condition::Always,
                    continue_on_error: false,
                    timeout_ms: 15000,
                });
            }
        }
        Action::Undo => {
            ui.label(t("Restore the previous layout or display transfer."));
        }
    }
}
#[derive(Clone)]
enum PendingSettings {
    Save(Arc<Settings>),
    Import(Arc<Settings>),
}
impl PendingSettings {
    fn submitted_draft(&self) -> &Settings {
        match self {
            Self::Save(draft) | Self::Import(draft) => draft,
        }
    }
}
fn adopt_committed_draft(
    draft: &mut Settings,
    pending: Option<&PendingSettings>,
    committed: &Settings,
) -> bool {
    if pending.is_some_and(|p| p.submitted_draft() == draft) && draft != committed {
        *draft = committed.clone();
        return true;
    }
    false
}
struct Desktop {
    client: Client,
    draft: Settings,
    saved: Arc<Settings>,
    pending: Option<PendingSettings>,
    controls: std::collections::BTreeMap<ControlKind, &'static str>,
    active_action: Option<String>,
    hwnd: win::Hwnd,
    guide_step: usize,
    import_confirm: Option<(PathBuf, Arc<Settings>)>,
    action_search: NameSearch,
    snippet_search: NameSearch,
    page: usize,
    action: Option<String>,
    snippet: Option<String>,
    snippet_page: usize,
    filter: String,
    picker_filter: String,
    windows: Vec<Window>,
    displays: Vec<Display>,
    tabs: Vec<TabId>,
    icons: std::collections::BTreeMap<String, egui::TextureHandle>,
    new_kind: usize,
    recording: Option<String>,
    record_ready: bool,
    record_new: bool,
    rebind: std::collections::BTreeMap<String, String>,
    status: String,
    history: Vec<String>,
    path: String,
    extension_id: String,
    paused: bool,
    theme: Option<bool>,
    system_dark: bool,
    quit: bool,
    quit_requested: Arc<AtomicBool>,
    quit_pending: bool,
    quit_prompt: bool,
    startup_verified: Option<bool>,
    shown: bool,
    pending_rebind: Option<(u64, String, String, Settings)>,
    next_request: u64,
    window_request: Option<u64>,
    tabs_request: Option<u64>,
    inventory_state: InventoryState,
    tabs_state: InventoryState,
    _tray: TrayIcon,
    _menu_items: [MenuItem; 3],
    brand: egui::TextureHandle,
}
impl Desktop {
    fn new(
        client: Client,
        ctx: &egui::Context,
        hwnd: win::Hwnd,
    ) -> Result<Self, Box<dyn std::error::Error + Send + Sync>> {
        let wake = ctx.clone();
        let visible = client.visible.clone();
        client.events.set_waker(move || {
            if visible.load(Ordering::Acquire) {
                win::wake_settings_window(hwnd, false);
            }
            wake.request_repaint();
        });
        let quit_requested = Arc::new(AtomicBool::new(false));
        let wake = ctx.clone();
        let visible = client.visible.clone();
        tray_icon::TrayIconEvent::set_event_handler(Some(move |event| {
            if matches!(&event, tray_icon::TrayIconEvent::DoubleClick { .. }) {
                visible.store(true, Ordering::Release);
                win::wake_settings_window(hwnd, true);
                wake.request_repaint();
            }
        }));
        let brand = ctx.load_texture(
            "brand",
            egui::ColorImage::from_rgba_unmultiplied([128, 128], ICON),
            Default::default(),
        );
        let menu = Menu::new();
        let open = MenuItem::new(t("Open DeskImpulse"), true, None);
        let pause = MenuItem::new(t("Pause / resume shortcuts"), true, None);
        let exit = MenuItem::new(t("Quit"), true, None);
        menu.append_items(&[&open, &pause, &exit])?;
        let open_id = open.id().clone();
        let pause_id = pause.id().clone();
        let exit_id = exit.id().clone();
        let wake = ctx.clone();
        let visible = client.visible.clone();
        let requested = quit_requested.clone();
        let jobs = client.jobs.clone();
        let events = client.events.clone();
        let shutdown = client.shutdown.clone();
        MenuEvent::set_event_handler(Some(move |event: MenuEvent| {
            if shutdown.load(Ordering::Acquire) {
                return;
            }
            if event.id == open_id {
                visible.store(true, Ordering::Release);
                win::wake_settings_window(hwnd, true);
                wake.request_repaint();
            } else if event.id == exit_id {
                requested.store(true, Ordering::Release);
                win::wake_settings_window(hwnd, true);
                wake.request_repaint();
            } else if event.id == pause_id && jobs.try_send(Job::TogglePause).is_err() {
                let _ = events.send(Event::Status(t("Action queue is full")));
            }
        }));
        let icon = Icon::from_rgba(ICON.to_vec(), 128, 128)?;
        let tray = TrayIconBuilder::new()
            .with_menu(Box::new(menu))
            .with_tooltip("DeskImpulse")
            .with_icon(icon)
            .build()?;
        let client_system_dark = client.system_dark;
        let draft = (*client.initial).clone();
        let paused = client.paused;
        let shown = client.visible.load(Ordering::Acquire);
        let inventory_state = if shown {
            if client.submit(Job::Scan(1)) {
                InventoryState::Pending
            } else {
                InventoryState::Failed
            }
        } else {
            InventoryState::Unloaded
        };
        let page = initial_page(&draft);
        Ok(Self {
            saved: client.initial.clone(),
            pending: None,
            controls: Default::default(),
            active_action: None,
            hwnd,
            guide_step: 0,
            import_confirm: None,
            action_search: NameSearch::default(),
            snippet_search: NameSearch::default(),
            draft,
            client,
            page,
            action: None,
            snippet: None,
            snippet_page: 0,
            filter: String::new(),
            picker_filter: String::new(),
            windows: vec![],
            displays: vec![],
            tabs: vec![],
            icons: Default::default(),
            new_kind: 0,
            recording: None,
            record_ready: false,
            record_new: false,
            rebind: Default::default(),
            status: t("Ready"),
            history: vec![],
            path: String::new(),
            extension_id: String::new(),
            paused,
            theme: None,
            system_dark: client_system_dark,
            quit: false,
            quit_requested,
            quit_pending: false,
            quit_prompt: false,
            startup_verified: None,
            shown,
            pending_rebind: None,
            next_request: 1,
            window_request: (inventory_state == InventoryState::Pending).then_some(1),
            tabs_request: None,
            inventory_state,
            tabs_state: InventoryState::Unloaded,
            _tray: tray,
            _menu_items: [open, pause, exit],
            brand,
        })
    }
    fn invalidate_windows(&mut self) {
        self.windows.clear();
        self.displays.clear();
        self.icons.clear();
        self.rebind.clear();
        self.pending_rebind = None;
        self.window_request = None;
    }

    fn request_rebind(&mut self, old: String, new: String) {
        let base = self.draft.clone();
        self.invalidate_windows();
        self.next_request = self.next_request.wrapping_add(1);
        let request = self.next_request;
        if self.client.submit(Job::ScanRebind(request)) {
            self.pending_rebind = Some((request, old, new, base));
            self.window_request = Some(request);
            self.inventory_state = InventoryState::Pending;
            self.status = t("Verifying current display topology");
        } else {
            self.inventory_state = InventoryState::Failed;
            self.status = t("Action queue is full");
        }
    }

    fn refresh_windows(&mut self) {
        // Already accepted ordinary scan: do not invalidate or pretend a second
        // request was queued. A manual refresh explicitly cancels pending rebind.
        if self.window_request.is_some() && self.pending_rebind.is_none() {
            return;
        }
        self.invalidate_windows();
        self.next_request = self.next_request.wrapping_add(1);
        let request = self.next_request;
        if self.client.submit(Job::Scan(request)) {
            self.window_request = Some(request);
            self.inventory_state = InventoryState::Pending;
        } else {
            self.inventory_state = InventoryState::Failed;
            self.status = t("Action queue is full");
        }
    }

    fn refresh_tabs(&mut self) {
        if self.tabs_request.is_some() {
            return;
        }
        self.tabs.clear();
        self.next_request = self.next_request.wrapping_add(1);
        let request = self.next_request;
        if self.client.submit(Job::Tabs(request)) {
            self.tabs_request = Some(request);
            self.tabs_state = InventoryState::Pending;
        } else {
            self.tabs_state = InventoryState::Failed;
            self.status = t("Action queue is full");
        }
    }

    fn submit(&mut self, job: Job) {
        if self.recording.is_some()
            && matches!(&job, Job::Apply(_) | Job::Import(_) | Job::ExportDraft(..))
        {
            self.status = t("Finish or cancel shortcut recording first");
            return;
        }
        if self.client.read_only && crate::runtime::writes_settings(&job) {
            self.status = t("Read-only settings: persistent changes are disabled");
            return;
        }
        let control = job.control_kind();
        if control.is_some_and(|kind| self.controls.contains_key(&kind)) {
            self.status = t("Operation already in progress");
            return;
        }
        let pending = match &job {
            Job::Apply(s) => Some(PendingSettings::Save(s.clone())),
            Job::Import(_) => Some(PendingSettings::Import(Arc::new(self.draft.clone()))),
            _ => None,
        };
        if pending.is_some() && self.pending.is_some() {
            self.status = t("A settings transaction is already running");
            return;
        }
        if !self.client.submit(job) {
            self.status = t("Action queue is full");
        } else {
            if pending.is_some() {
                self.pending = pending;
            }
            if let Some(kind) = control {
                self.controls.insert(kind, kind.pending_label());
            }
            self.status = t("Working…");
        }
    }
    fn dirty(&self) -> bool {
        self.draft != *self.saved
    }
    fn theme(&mut self, ctx: &egui::Context) {
        let dark = match self.draft.theme {
            Theme::Dark => true,
            Theme::Light => false,
            Theme::System => self.system_dark,
        };
        if self.theme == Some(dark) {
            return;
        }
        self.theme = Some(dark);
        ctx.set_theme(if dark {
            egui::Theme::Dark
        } else {
            egui::Theme::Light
        });
        ctx.set_style(dashboard_style(dark));
    }
    fn events(&mut self, ctx: &egui::Context) {
        for index in 0..32 {
            let Ok(event) = self.client.events.try_recv() else {
                break;
            };
            if index == 31 {
                ctx.request_repaint();
            }
            match event {
                Event::Show => {
                    if self.shown {
                        ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
                    }
                }
                Event::SystemTheme(dark) => self.system_dark = dark,
                Event::Applied(s) => {
                    self.action_search.invalidate();
                    self.snippet_search.invalidate();
                    adopt_committed_draft(&mut self.draft, self.pending.as_ref(), &s);
                    self.pending = None;
                    self.saved = s;
                    if self.quit_pending && self.dirty() {
                        self.quit_pending = false;
                        self.quit_prompt = true;
                        self.status = t("Saved; newer edits are still unsaved");
                    } else {
                        self.status = if self.saved.has_enabled_external_triggers() {
                            t("Saved; external triggers are unsupported and inactive")
                        } else {
                            t("Saved")
                        };
                    }
                }
                Event::Status(s) => self.status = s,
                Event::ApplyFailed(s) => {
                    self.pending = None;
                    self.quit_prompt |= self.quit_pending;
                    self.quit_pending = false;
                    self.status = s;
                }
                Event::ControlFinished(kind, success, message) => {
                    self.controls.remove(&kind);
                    if success && kind == ControlKind::Chrome {
                        self.tabs.clear();
                        self.tabs_state = InventoryState::Unloaded;
                    }
                    self.status = t(&message);
                }
                Event::ActionStarted(id) => {
                    self.active_action = Some(id);
                    self.status = t("Action running…");
                }
                Event::Outcome(id, out) => {
                    if self.active_action.as_ref() == Some(&id) {
                        self.active_action = None;
                    }
                    let name = self
                        .saved
                        .actions
                        .iter()
                        .find(|a| a.id == id)
                        .map(|a| a.name.clone())
                        .unwrap_or_else(|| t("Action"));
                    let msg = format!("{} · {:?} · {}", name, out.status, out.message);
                    self.status = msg.clone();
                    self.history.insert(0, msg);
                    self.history.truncate(100);
                }
                Event::Inventory(request, w, d, icons) => {
                    if !inventory_reply_matches(request, self.window_request) {
                        continue;
                    }
                    self.window_request = None;
                    self.inventory_state = InventoryState::Ready;
                    self.windows = w;
                    self.displays = d;
                    self.rebind
                        .retain(|old, new| eligible_rebind(&self.draft, &self.displays, old, new));
                    self.icons.retain(|exe, _| icons.contains_key(exe));
                    for (exe, bytes) in icons
                        .into_iter()
                        .filter(|(_, bytes)| bytes.len() == 24 * 24 * 4)
                    {
                        self.icons.entry(exe.clone()).or_insert_with(|| {
                            ctx.load_texture(
                                format!("window-{exe}"),
                                egui::ColorImage::from_rgba_unmultiplied([24, 24], &bytes),
                                Default::default(),
                            )
                        });
                    }
                    self.status = t("Inventory refreshed");
                    if let Some((_, old, new, base)) = self.pending_rebind.take() {
                        match verified_rebind(&self.draft, &base, &self.displays, &old, &new) {
                            Ok(candidate) => {
                                self.draft = candidate;
                                self.action_search.invalidate();
                                self.snippet_search.invalidate();
                                self.status = t("Display rebound; save changes to apply");
                            }
                            Err(error) => self.status = error.to_string(),
                        }
                    }
                }
                Event::InventoryFailed(request, message) => {
                    if !inventory_reply_matches(request, self.window_request) {
                        continue;
                    }
                    self.invalidate_windows();
                    self.inventory_state = InventoryState::Failed;
                    self.status = t(&message);
                }
                Event::TabsFailed(request, message) => {
                    if self.tabs_request != Some(request) {
                        continue;
                    }
                    self.tabs_request = None;
                    self.tabs.clear();
                    self.tabs_state = InventoryState::Failed;
                    self.status = t(&message);
                }
                Event::Tabs(request, tabs) => {
                    if self.tabs_request != Some(request) {
                        continue;
                    }
                    self.tabs_request = None;
                    self.tabs_state = InventoryState::Ready;
                    self.tabs = tabs;
                    self.status = t("Browser tabs refreshed");
                }
                Event::StartupVerified(verified) => self.startup_verified = Some(verified),
                Event::IdentifyFailed => {
                    self.controls.remove(&ControlKind::Identify);
                    self.refresh_windows();
                    self.status = t("Display identification failed; refresh required");
                }
                Event::Paused(v) => {
                    self.paused = v;
                    self.status = t(if v {
                        "Shortcuts paused"
                    } else {
                        "Shortcuts active"
                    });
                }
            }
        }
    }
    fn create_action(&mut self, action_kind: usize) {
        let id = fresh();
        let action = new_action(action_kind, &self.draft);
        self.action_search.invalidate();
        self.draft.actions.push(ActionSpec {
            id: id.clone(),
            name: t(KINDS[action_kind]),
            action,
        });
        self.action = Some(id);
        self.navigate(0);
        self.filter.clear();
        self.picker_filter.clear();
        self.status = t("Action created; configure it and save changes");
    }

    fn controls_busy(&self, kind: ControlKind) -> bool {
        self.controls.contains_key(&kind)
    }

    fn browse_json(&mut self, save: bool) {
        match win::choose_json_file(self.hwnd, save) {
            Ok(Some(path)) => match path.into_os_string().into_string() {
                Ok(path) => self.path = path,
                Err(_) => self.status = t("Selected path cannot be represented as text"),
            },
            Ok(None) => {}
            Err(error) => self.status = error.to_string(),
        }
    }

    fn actions(&mut self, ui: &mut Ui) {
        section(
            ui,
            "Actions & shortcuts",
            "One shortcut. One intentional action.",
        );
        ui.horizontal_wrapped(|ui| {
            egui::ComboBox::from_id_salt("new_type")
                .selected_text(t(KINDS[self.new_kind]))
                .show_ui(ui, |ui| {
                    for (i, k) in KINDS.iter().enumerate() {
                        ui.selectable_value(&mut self.new_kind, i, t(k));
                    }
                });
            if enabled_button(ui, true, primary_button("New action")).clicked() {
                self.create_action(self.new_kind);
            }
            if inventory_button(ui, "Refresh windows", self.window_request.is_some()) {
                self.refresh_windows();
            }
            if inventory_button(
                ui,
                "Refresh tabs",
                self.tabs_request.is_some() || self.controls_busy(ControlKind::Chrome),
            ) {
                self.refresh_tabs();
            }
        });
        if let Some(message) = self.inventory_state.hint() {
            ui.label(t(message));
        }
        if let Some(message) = self.tabs_state.hint() {
            ui.label(format!("{}: {}", t("Browser tabs"), t(message)));
        }
        ui.label(t(ACTION_DESCRIPTIONS[self.new_kind]));
        ui.label(t(
            "Choose a type, create an action, configure it, record a shortcut, then save.",
        ));
        if self.draft.actions.is_empty() {
            empty_state(
                ui,
                "Create your first action",
                "Launch an app, focus a window, open a website or arrange your desktop with one shortcut.",
            );
            if action_button(ui, t("Explore action types")).clicked() {
                self.navigate(GUIDE_PAGE);
            }
            return;
        }
        text_field(ui, "Search actions", &mut self.filter);
        let filtered = self.action_search.matching(
            &self.filter,
            self.draft.actions.iter().map(|a| a.name.as_str()),
        );
        if filtered.is_empty() {
            empty_state(
                ui,
                "No matching actions",
                "Change or clear the search to find other actions.",
            );
        }
        let mut first = std::collections::HashMap::new();
        for trigger in self
            .draft
            .triggers
            .iter()
            .filter(|trigger| trigger.enabled && matches!(trigger.kind, TriggerKind::Hotkey(_)))
        {
            first
                .entry(trigger.action.as_str())
                .or_insert(&trigger.kind);
        }
        let row_height = ui
            .text_style_height(&egui::TextStyle::Body)
            .max(ui.spacing().interact_size.y);
        egui::ScrollArea::vertical()
            .id_salt("action-list")
            .max_height(240.0)
            .show_rows(ui, row_height, filtered.len(), |ui, range| {
                for &index in &filtered[range] {
                    let a = &self.draft.actions[index];
                    let hot = match first.get(a.id.as_str()) {
                        Some(TriggerKind::Hotkey(h)) => h.label(),
                        _ => String::new(),
                    };
                    if ui
                        .selectable_label(
                            self.action.as_ref() == Some(&a.id),
                            format!(
                                "{}  ·  {}  {}",
                                preview_name(&a.name),
                                t(KINDS[kind(&a.action)]),
                                hot
                            ),
                        )
                        .clicked()
                    {
                        self.action = Some(a.id.clone());
                    }
                }
            });
        let Some(id) = self.action.clone() else {
            empty_state(
                ui,
                "Select an action",
                "Choose an item above to edit its behavior and shortcuts.",
            );
            return;
        };
        let Some(index) = self.draft.actions.iter().position(|a| a.id == id) else {
            self.action = None;
            empty_state(
                ui,
                "Select an action",
                "Choose an item above to edit its behavior and shortcuts.",
            );
            return;
        };
        ui.separator();
        let mut duplicate = false;
        let mut delete = false;
        let mut run = false;
        ui.heading(t("1 · Action details"));
        ui.label(t("Action name"));
        if ui
            .add(
                egui::TextEdit::singleline(&mut self.draft.actions[index].name)
                    .desired_width(f32::INFINITY),
            )
            .changed()
        {
            self.action_search.invalidate();
        }
        let mut edited = std::mem::replace(
            &mut self.draft.actions[index].action,
            Action::Workflow { steps: Vec::new() },
        );
        ui.horizontal_wrapped(|ui| {
            duplicate = action_button(ui, t("Duplicate")).clicked();
            delete = action_button(ui, t("Delete")).clicked();
            run = enabled_button(
                ui,
                self.saved
                    .actions
                    .iter()
                    .any(|a| a.id == id && !a.action.requires_workflow())
                    && self.active_action.is_none(),
                egui::Button::new(t("Run saved action")),
            )
            .clicked();
        });
        ui.label(t(
            "Run saved action uses the saved version, not unsaved edits.",
        ));
        ui.heading(t("2 · Configure behavior"));
        ui.label(t(ACTION_DESCRIPTIONS[kind(&edited)]));
        edit_action(
            ui,
            &mut edited,
            &self.draft,
            EditorInventory {
                windows: &self.windows,
                displays: &self.displays,
                tabs: &self.tabs,
                icons: &self.icons,
            },
            &mut self.picker_filter,
        );
        self.draft.actions[index].action = edited;
        ui.separator();
        ui.heading(t("3 · Global shortcuts"));
        ui.label(t("Record a shortcut, enable it, then save changes. Use Pause to temporarily disable all shortcuts."));
        let mut remove = None;
        let mut rec = None;
        let mut is_new = false;
        for trigger in self.draft.triggers.iter_mut().filter(|x| x.action == id) {
            ui.push_id(&trigger.id, |ui| {
                ui.horizontal_wrapped(|ui| {
                    if let TriggerKind::Hotkey(h) = &trigger.kind {
                        ui.checkbox(&mut trigger.enabled, t("Enabled"));
                        if action_button(ui, h.label()).clicked() {
                            rec = Some(trigger.id.clone());
                        }
                    } else {
                        ui.label(t("Unsupported external trigger; not active"));
                    }
                    if action_button(ui, t("Remove")).clicked() {
                        remove = Some(trigger.id.clone());
                    }
                });
            });
        }
        if let Some(x) = remove {
            self.draft.triggers.retain(|t| t.id != x);
        }
        if enabled_button(
            ui,
            self.recording.is_none(),
            primary_button("Record shortcut"),
        )
        .clicked()
        {
            let trigger_id = fresh();
            self.draft.triggers.push(TriggerSpec {
                id: trigger_id.clone(),
                enabled: false,
                kind: TriggerKind::Hotkey(Hotkey {
                    modifiers: 9,
                    key: 65,
                }),
                action: id.clone(),
            });
            rec = Some(trigger_id);
            is_new = true;
        }
        if let Some(x) = rec {
            self.recording = Some(x);
            self.record_ready = false;
            self.record_new = is_new;
            win::RECORDING.store(true, Ordering::Release);
        }
        if duplicate {
            let mut a = self.draft.actions[index].clone();
            a.id = fresh();
            a.name = format!("{} · {}", a.name, t("Copy"));
            self.action = Some(a.id.clone());
            self.action_search.invalidate();
            self.draft.actions.push(a);
        }
        if delete {
            self.action_search.invalidate();
            match self.draft.remove_action(&id) {
                Ok(()) => self.action = None,
                Err(_) => {
                    self.status = t("Remove this action from dependent workflows and layouts first")
                }
            }
        }
        if run {
            self.submit(Job::RunUi(id, win::capture_ui_invocation()));
        }
    }
    fn snippets(&mut self, ui: &mut Ui) {
        section(
            ui,
            "Snippets",
            "Copy exact text, code or multiline content without opening a launcher.",
        );
        if enabled_button(ui, true, primary_button("New snippet")).clicked() {
            let id = fresh();
            self.snippet_search.invalidate();
            self.draft.snippets.push(Snippet {
                id: id.clone(),
                name: t("New snippet"),
                text: Arc::new(String::new()),
            });
            self.snippet = Some(id);
            self.snippet_page = 0;
            self.filter.clear();
            self.status = t("Snippet created; enter its text and save changes");
        }
        if self.draft.snippets.is_empty() {
            empty_state(
                ui,
                "Create your first snippet",
                "Save frequently used text or code. Bind a shortcut to copy it without opening this window.",
            );
            return;
        }
        text_field(ui, "Search snippets", &mut self.filter);
        let filtered = self.snippet_search.matching(
            &self.filter,
            self.draft.snippets.iter().map(|s| s.name.as_str()),
        );
        if filtered.is_empty() {
            empty_state(
                ui,
                "No matching snippets",
                "Change or clear the search to find other snippets.",
            );
        }
        let row_height = ui
            .text_style_height(&egui::TextStyle::Body)
            .max(ui.spacing().interact_size.y);
        egui::ScrollArea::vertical()
            .id_salt("snippet-list")
            .max_height(200.0)
            .show_rows(ui, row_height, filtered.len(), |ui, range| {
                for &index in &filtered[range] {
                    let s = &self.draft.snippets[index];
                    if ui
                        .selectable_label(
                            self.snippet.as_ref() == Some(&s.id),
                            preview_name(&s.name),
                        )
                        .clicked()
                    {
                        self.snippet = Some(s.id.clone());
                        self.snippet_page = 0;
                    }
                }
            });
        let Some(id) = self.snippet.clone() else {
            empty_state(
                ui,
                "Select a snippet",
                "Choose a snippet above to edit its name, exact text and shortcut.",
            );
            return;
        };
        let Some(i) = self.draft.snippets.iter().position(|s| s.id == id) else {
            self.snippet = None;
            empty_state(
                ui,
                "Select a snippet",
                "Choose a snippet above to edit its name, exact text and shortcut.",
            );
            return;
        };
        ui.separator();
        ui.label(t("Snippet name"));
        if ui
            .add(
                egui::TextEdit::singleline(&mut self.draft.snippets[i].name)
                    .desired_width(f32::INFINITY),
            )
            .changed()
        {
            self.snippet_search.invalidate();
        }
        if !snippet_editor(
            ui,
            &id,
            &mut self.draft.snippets[i].text,
            &mut self.snippet_page,
        ) {
            self.status = t("Snippet exceeds 4 MiB or contains NUL; edit not applied");
        }
        ui.label(t("Bind shortcut creates or opens a copy-snippet action. Save the action and shortcut to activate it."));
        let (mut dup, mut del, mut bind) = (false, false, false);
        ui.horizontal_wrapped(|ui| {
            dup = action_button(ui, t("Duplicate")).clicked();
            del = action_button(ui, t("Delete")).clicked();
            bind = action_button(ui, t("Bind shortcut")).clicked();
        });
        if dup {
            let mut s = self.draft.snippets[i].clone();
            s.id = fresh();
            s.name = format!("{} · {}", s.name, t("Copy"));
            self.snippet = Some(s.id.clone());
            self.snippet_page = 0;
            self.snippet_search.invalidate();
            self.draft.snippets.push(s);
        }
        if del {
            if self
                .draft
                .actions
                .iter()
                .any(|a| matches!(&a.action,Action::CopySnippet{snippet} if snippet==&id))
            {
                self.status = t("Remove actions referencing this snippet first");
            } else {
                self.snippet_search.invalidate();
                self.draft.snippets.remove(i);
                self.snippet = None;
            }
        }
        if bind && !del {
            let existing = self
                .draft
                .actions
                .iter()
                .find(|a| matches!(&a.action,Action::CopySnippet{snippet} if snippet==&id))
                .map(|a| a.id.clone());
            let action = existing.unwrap_or_else(|| {
                let action = fresh();
                let name = self.draft.snippets[i].name.clone();
                self.action_search.invalidate();
                self.draft.actions.push(ActionSpec {
                    id: action.clone(),
                    name,
                    action: Action::CopySnippet { snippet: id },
                });
                action
            });
            self.action = Some(action);
            self.page = 0;
            self.filter.clear();
        }
    }
    fn displays(&mut self, ui: &mut Ui) {
        section(
            ui,
            "Displays",
            "Name physical displays and use their identity in shortcuts.",
        );
        ui.horizontal(|ui| {
            if inventory_button(
                ui,
                "Refresh displays",
                self.window_request.is_some() || self.controls_busy(ControlKind::Identify),
            ) {
                self.refresh_windows();
            }
            if enabled_button(
                ui,
                self.inventory_state == InventoryState::Ready
                    && !self.displays.is_empty()
                    && !self.controls_busy(ControlKind::Identify),
                egui::Button::new(t("Identify displays")),
            )
            .clicked()
            {
                self.submit(Job::Identify(self.displays.clone()));
            }
        });
        if let Some(message) = self.inventory_state.hint() {
            ui.label(t(message));
            return;
        }
        if self.displays.is_empty() {
            empty_state(
                ui,
                "No displays detected",
                "Refresh displays to check the current monitor topology.",
            );
        }
        ui.label(t("Use Identify displays to match these numbers to your physical monitors. Give each display a name and save."));
        if !self.displays.is_empty() {
            let l = self.displays.iter().map(|d| d.area.x).min().unwrap_or(0);
            let top = self.displays.iter().map(|d| d.area.y).min().unwrap_or(0);
            let r = self
                .displays
                .iter()
                .map(|d| d.area.x.saturating_add(d.area.w))
                .max()
                .unwrap_or(1);
            let b = self
                .displays
                .iter()
                .map(|d| d.area.y.saturating_add(d.area.h))
                .max()
                .unwrap_or(1);
            let scale = (ui.available_width().min(550.0) / r.saturating_sub(l).max(1) as f32)
                .min(200.0 / b.saturating_sub(top).max(1) as f32);
            let (rect, _) = ui.allocate_exact_size(
                Vec2::new(
                    r.saturating_sub(l) as f32 * scale,
                    b.saturating_sub(top) as f32 * scale,
                ),
                egui::Sense::hover(),
            );
            for (i, d) in self.displays.iter().enumerate() {
                let rr = egui::Rect::from_min_size(
                    rect.min
                        + Vec2::new(
                            d.area.x.saturating_sub(l) as f32 * scale,
                            d.area.y.saturating_sub(top) as f32 * scale,
                        ),
                    Vec2::new(d.area.w as f32 * scale, d.area.h as f32 * scale),
                )
                .shrink(3.0);
                if !rr.is_positive() {
                    continue;
                }
                ui.painter()
                    .rect_filled(rr, 10.0, ui.visuals().selection.bg_fill);
                ui.painter().rect_stroke(
                    rr,
                    10.0,
                    ui.visuals().widgets.inactive.bg_stroke,
                    egui::StrokeKind::Inside,
                );
                ui.painter().text(
                    rr.center(),
                    egui::Align2::CENTER_CENTER,
                    format!("{}", i + 1),
                    egui::FontId::proportional(20.0),
                    ui.visuals().text_color(),
                );
            }
        }
        for (i, d) in self.displays.iter().enumerate() {
            ui.push_id(&d.id, |ui| surface(ui, |ui| { ui.strong(format!("{} · {} × {} · {} DPI",i+1,d.area.w,d.area.h,d.dpi));ui.label(&d.label);
            if d.id.starts_with("session:"){ui.label(t("Display identity is ambiguous; naming is disabled until a stable device ID is available."));return;}
            let mut name=self.draft.display_names.get(&d.id).cloned().unwrap_or_default();
            ui.add(egui::TextEdit::singleline(&mut name).hint_text(t("Custom display name")).desired_width(f32::INFINITY));
            if name.trim().is_empty(){self.draft.display_names.remove(&d.id);}else{self.draft.display_names.insert(d.id.clone(),name);}
        }));
        }
        let missing: Vec<_> = self
            .draft
            .display_names
            .iter()
            .filter(|(id, _)| !self.displays.iter().any(|d| &d.id == *id))
            .map(|(id, name)| (id.clone(), name.clone()))
            .collect();
        for (id, name) in missing {
            ui.push_id(&id, |ui| {
                ui.label(format!("{name} · {}", t("Disconnected")));
                let value = self.rebind.entry(id.clone()).or_default();
                if !eligible_rebind(&self.draft, &self.displays, &id, value) {
                    value.clear();
                }
                egui::ComboBox::from_id_salt("rebind")
                    .selected_text(display_name(value, &self.draft, &self.displays))
                    .show_ui(ui, |ui| {
                        for d in self.displays.iter().filter(|d| {
                            !d.id.starts_with("session:")
                                && !self.draft.display_names.contains_key(&d.id)
                        }) {
                            ui.selectable_value(value, d.id.clone(), &d.label);
                        }
                    });
                if enabled_button(
                    ui,
                    eligible_rebind(&self.draft, &self.displays, &id, value),
                    egui::Button::new(t("Rebind display and dependent actions")),
                )
                .clicked()
                {
                    let new = value.clone();
                    self.request_rebind(id.clone(), new);
                }
            });
        }
    }
    fn settings(&mut self, ui: &mut Ui) {
        section(
            ui,
            "Settings",
            "Local-first. No accounts, telemetry or clipboard history.",
        );
        surface(ui, |ui| {
            combo(
                ui,
                "theme",
                "Appearance",
                &mut self.draft.theme,
                &[
                    (Theme::System, "System"),
                    (Theme::Light, "Light"),
                    (Theme::Dark, "Dark"),
                ],
            );
            ui.checkbox(&mut self.draft.autostart, t("Start with Windows"));
            if self.startup_verified == Some(false) {
                ui.label(t(
                "Saved autostart and the Windows Run entry do not match or could not be verified.",
            ));
                if enabled_button(
                    ui,
                    self.pending.is_none() && !self.dirty() && !self.client.read_only,
                    egui::Button::new(t("Repair saved autostart")),
                )
                .clicked()
                {
                    self.submit(Job::Apply(self.saved.clone()));
                }
            }
            ui.label(t("Configuration location"));
            ui.monospace(self.client.path.display().to_string());
            if action_button(ui, t("Copy configuration path")).clicked() {
                ui.ctx().copy_text(self.client.path.display().to_string());
                self.status = t("Configuration path copied");
            }
        });
        surface(ui, |ui| {
            ui.heading(t("Chrome companion"));
            ui.label(t(
                "Optional integration for exact tab matching and browser window controls.",
            ));
            ui.label(t(
                "1. Open chrome://extensions in Chrome and enable Developer mode.",
            ));
            if action_button(ui, t("Copy Chrome extensions address")).clicked() {
                ui.ctx().copy_text("chrome://extensions".into());
                self.status = t("Address copied");
            }
            ui.label(t(
                "2. Choose Load unpacked and select browser/chrome next to DeskImpulse.exe.",
            ));
            if action_button(ui, t("Copy extension folder path")).clicked() {
                match std::env::current_exe()
                    .ok()
                    .and_then(|path| path.parent().map(|dir| dir.join("browser/chrome")))
                {
                    Some(path) if path.is_dir() => {
                        ui.ctx().copy_text(path.display().to_string());
                        self.status = t("Extension folder path copied");
                    }
                    _ => {
                        self.status =
                            t("Extension folder is missing; extract the entire portable ZIP")
                    }
                }
            }
            ui.label(t(
                "3. Copy the extension ID below, register the host, then reload the extension.",
            ));
            ui.label(t("4. Refresh tabs to verify the connection. Unregister the host to disable the integration."));
            if let Some(message) = self.tabs_state.hint() {
                ui.label(t(message));
            } else {
                ui.label(format!("{}: {}", t("Browser tabs"), self.tabs.len()));
            }
            text_field(ui, "Extension ID", &mut self.extension_id);
            ui.horizontal_wrapped(|ui| {
                if enabled_button(
                    ui,
                    !self.client.read_only
                        && !self.controls_busy(ControlKind::Chrome)
                        && self.tabs_request.is_none()
                        && self.extension_id.len() == 32
                        && self
                            .extension_id
                            .bytes()
                            .all(|b| (b'a'..=b'p').contains(&b)),
                    egui::Button::new(t("Register native host")),
                )
                .clicked()
                {
                    self.submit(Job::Register(self.extension_id.clone()));
                }
                if enabled_button(
                    ui,
                    !self.client.read_only
                        && !self.controls_busy(ControlKind::Chrome)
                        && self.tabs_request.is_none(),
                    egui::Button::new(t("Unregister native host")),
                )
                .clicked()
                {
                    self.submit(Job::Unregister);
                }
                if inventory_button(
                    ui,
                    "Refresh tabs",
                    self.tabs_request.is_some() || self.controls_busy(ControlKind::Chrome),
                ) {
                    self.refresh_tabs();
                }
            });
        });
        surface(ui, |ui| {
            ui.heading(t("Import / export"));
            ui.label(t(
                "Exports include private snippet text and action parameters. Keep them private.",
            ));
            ui.label(t(
                "Exports always create a new file; existing files are never overwritten.",
            ));
            text_field(ui, "JSON file path", &mut self.path);
            ui.horizontal_wrapped(|ui| {
                if action_button(ui, t("Browse import file")).clicked() {
                    self.browse_json(false);
                }
                if action_button(ui, t("Choose export destination")).clicked() {
                    self.browse_json(true);
                }
            });
            ui.horizontal_wrapped(|ui| {
                if enabled_button(
                    ui,
                    !self.client.read_only
                        && self.pending.is_none()
                        && !self.controls_busy(ControlKind::Export)
                        && !self.path.trim().is_empty(),
                    egui::Button::new(t("Import")),
                )
                .clicked()
                    && !self.path.trim().is_empty()
                {
                    let path = PathBuf::from(&self.path);
                    if self.dirty() {
                        self.import_confirm = Some((path, Arc::new(self.draft.clone())));
                    } else {
                        self.submit(Job::Import(path));
                    }
                }
                if enabled_button(
                    ui,
                    !self.path.trim().is_empty() && !self.controls_busy(ControlKind::Export),
                    egui::Button::new(t("Export")),
                )
                .clicked()
                {
                    self.submit(Job::Export(PathBuf::from(&self.path)));
                }
                if enabled_button(
                    ui,
                    self.dirty()
                        && !self.path.trim().is_empty()
                        && !self.controls_busy(ControlKind::Export),
                    egui::Button::new(t("Export valid draft")),
                )
                .clicked()
                    && !self.path.trim().is_empty()
                {
                    self.submit(Job::ExportDraft(
                        PathBuf::from(&self.path),
                        Arc::new(self.draft.clone()),
                    ));
                }
            });
        });
        ui.separator();
        if action_button(ui, t("About DeskImpulse")).clicked() {
            self.navigate(ABOUT_PAGE);
        }
        if action_button(ui, t("Quit DeskImpulse")).clicked() {
            self.request_quit(ui.ctx());
        }
    }
    fn diagnostics(&mut self, ui: &mut Ui) {
        section(
            ui,
            "Diagnostics",
            "Recent action outcomes. No snippet contents, URL history or captured keystrokes.",
        );
        ui.horizontal_wrapped(|ui| {
            if enabled_button(
                ui,
                !self.history.is_empty(),
                egui::Button::new(t("Clear results")),
            )
            .clicked()
            {
                self.history.clear();
            }
            if enabled_button(
                ui,
                self.active_action.is_some(),
                egui::Button::new(t("Cancel active action")),
            )
            .clicked()
            {
                self.client.cancel.store(true, Ordering::Release);
                self.status = t("Cancellation requested");
            }
        });
        if self.active_action.is_some() {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(t("Action running…"));
            });
        }
        if self.history.is_empty() {
            empty_state(
                ui,
                "No action results yet",
                "Run a saved action to see its actual outcome here.",
            );
        }
        for row in &self.history {
            ui.group(|ui| {
                ui.label(row);
            });
        }
    }
    fn cancel_recording(&mut self) {
        if self.record_new {
            if let Some(id) = &self.recording {
                self.draft.triggers.retain(|trigger| &trigger.id != id);
            }
        }
        self.recording = None;
        self.record_new = false;
        win::RECORDING.store(false, Ordering::Release);
    }

    fn hide_to_tray(&mut self, ctx: &egui::Context) {
        self.cancel_recording();
        self.client.visible.store(false, Ordering::Release);
        self.shown = false;
        ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
    }

    fn request_quit(&mut self, ctx: &egui::Context) {
        self.cancel_recording();
        self.import_confirm = None;
        if self.quit || self.quit_pending {
            return;
        }
        if needs_quit_confirmation(self.dirty(), self.pending.is_some()) {
            self.quit_prompt = true;
            self.client.visible.store(true, Ordering::Release);
            ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
            ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
            ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
        } else {
            self.quit = true;
            self.client.stop();
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
        ctx.request_repaint();
    }

    fn navigate(&mut self, page: usize) {
        if self.page != page {
            self.page = page;
            self.filter.clear();
            self.picker_filter.clear();
        }
    }

    fn guide(&mut self, ui: &mut Ui) {
        section(
            ui,
            "Getting started",
            "Set up your desktop, one shortcut at a time.",
        );
        let steps = [
            (
                0,
                "01  Create an action",
                "Select an action type, configure its behavior and record a global shortcut.",
                "Configure actions",
            ),
            (
                1,
                "02  Save reusable text",
                "Create snippets and bind shortcuts to copy the exact content.",
                "Configure snippets",
            ),
            (
                2,
                "03  Name your displays",
                "Identify your monitors and name them for precise window placement.",
                "Configure displays",
            ),
            (
                3,
                "04  Personalize DeskImpulse",
                "Choose a theme, configure startup and optionally connect Chrome.",
                "Open settings",
            ),
            (
                4,
                "05  Verify your shortcuts",
                "Save changes, run an action and inspect the confirmed outcome.",
                "Open diagnostics",
            ),
        ];
        let step = self.guide_step.min(steps.len() - 1);
        let (page, heading, body, button) = steps[step];
        surface(ui, |ui| {
            ui.label(format!(
                "{} {} / {}",
                t("Setup step"),
                step + 1,
                steps.len()
            ));
            ui.add(
                egui::ProgressBar::new((step + 1) as f32 / steps.len() as f32)
                    .desired_width(ui.available_width()),
            );
            ui.add_space(8.0);
            ui.heading(t(heading));
            ui.label(t(body));
            if enabled_button(ui, true, primary_button(button)).clicked() {
                self.navigate(page);
            }
            ui.horizontal_wrapped(|ui| {
                if enabled_button(ui, step > 0, egui::Button::new(t("Previous step"))).clicked() {
                    self.guide_step -= 1;
                }
                if enabled_button(
                    ui,
                    step + 1 < steps.len(),
                    egui::Button::new(t("Next step")),
                )
                .clicked()
                {
                    self.guide_step += 1;
                }
                if step + 1 == steps.len() && action_button(ui, t("Open workspace")).clicked() {
                    self.navigate(0);
                }
            });
        });
        let saved_shortcuts = self
            .saved
            .triggers
            .iter()
            .filter(|trigger| trigger.enabled && matches!(trigger.kind, TriggerKind::Hotkey(_)))
            .count();
        ui.horizontal_wrapped(|ui| {
            ui.label(format!(
                "{}: {}",
                t("Saved actions"),
                self.saved.actions.len()
            ));
            ui.label(format!(
                "{}: {}",
                t("Enabled saved shortcuts"),
                saved_shortcuts
            ));
            ui.label(format!(
                "{}: {}",
                t("Saved snippets"),
                self.saved.snippets.len()
            ));
        });
        if self.dirty() {
            ui.label(t(
                "Your draft is not saved yet. Save changes to activate the configured shortcuts.",
            ));
        }
        ui.add_space(8.0);
        ui.heading(t("Explore all action types"));
        for (i, label) in KINDS.iter().enumerate() {
            surface(ui, |ui| {
                ui.strong(t(label));
                ui.label(t(ACTION_DESCRIPTIONS[i]));
                if action_button(ui, t("Create this action")).clicked() {
                    self.new_kind = i;
                    self.create_action(i);
                }
            });
        }
    }

    fn about(&mut self, ui: &mut Ui) {
        section(ui, "About", "Your workspace. One action away.");
        surface(ui, |ui| {
            ui.horizontal(|ui| {
                ui.image((self.brand.id(), Vec2::splat(72.0)));
                ui.vertical(|ui| {
                    ui.label(RichText::new("DeskImpulse").size(30.0).strong());
                    ui.label(format!("v{}", env!("CARGO_PKG_VERSION")));
                    ui.label(t("Windows 10 / 11 · x64 Portable"));
                });
            });
            ui.label(t(
                "Local-first desktop automation. No account, telemetry or clipboard history.",
            ));
            ui.hyperlink_to(t("Star on GitHub"), "https://github.com/lgg/desk-impulse");
            ui.hyperlink_to(
                t("Release notes"),
                "https://github.com/lgg/desk-impulse/releases/latest",
            );
            ui.hyperlink_to(
                t("User guide"),
                "https://github.com/lgg/desk-impulse/blob/master/docs/USER-GUIDE.md",
            );
            ui.hyperlink_to(
                t("Report an issue"),
                "https://github.com/lgg/desk-impulse/issues",
            );
        });
        ui.add_space(12.0);
        ui.label(t("Rust · egui · native Windows integration"));
    }

    fn recorder(&mut self, ctx: &egui::Context) {
        let Some(id) = self.recording.clone() else {
            return;
        };
        if !self.draft.triggers.iter().any(|trigger| trigger.id == id)
            || !self.shown
            || !ctx.input(|i| i.viewport().focused.unwrap_or(true))
        {
            if self.record_new {
                self.draft.triggers.retain(|t| t.id != id);
            }
            self.recording = None;
            self.record_new = false;
            win::RECORDING.store(false, Ordering::Release);
            return;
        }
        let mut done = false;
        let mut captured = false;
        egui::Modal::new(egui::Id::new("record-shortcut")).show(ctx, |ui| {
            ui.set_max_width(420.0);
            ui.heading(t("Record shortcut"));
            ui.label(t("Press a modifier and a key. Escape cancels."));
            if action_button(ui, t("Cancel")).clicked() {
                done = true;
            }
            if done {
                return;
            }
            if !self.record_ready {
                if !win::any_record_key() {
                    self.record_ready = true;
                }
            } else if win::escape_pressed() {
                done = true;
            } else if let Some(key) = win::record_key() {
                let duplicate = self.draft.triggers.iter().any(|x| {
                    x.id != id && x.enabled && matches!(&x.kind,TriggerKind::Hotkey(h) if h==&key)
                });
                if duplicate {
                    self.status = t("Shortcut already assigned");
                    self.record_ready = false;
                } else if let Some(trigger) = self.draft.triggers.iter_mut().find(|x| x.id == id) {
                    trigger.kind = TriggerKind::Hotkey(key);
                    trigger.enabled = true;
                    done = true;
                    captured = true;
                }
            }
        });
        if done {
            if self.record_new && !captured {
                self.draft.triggers.retain(|t| t.id != id);
            }
            self.recording = None;
            self.record_new = false;
            win::RECORDING.store(false, Ordering::Release);
        }
        if self.recording.is_some() {
            ctx.request_repaint_after(Duration::from_millis(25));
        }
    }
}
impl eframe::App for Desktop {
    fn update(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        self.events(ctx);
        if self.quit_pending && self.pending.is_none() {
            self.quit = true;
            self.client.stop();
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            return;
        }
        if self.quit_requested.swap(false, Ordering::AcqRel) {
            self.request_quit(ctx);
        }
        if ctx.input(|i| i.viewport().close_requested()) && !self.quit {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            if !self.quit_prompt && !self.quit_pending {
                self.hide_to_tray(ctx);
            }
        }
        let visible = self.client.visible.load(Ordering::Acquire);
        if self.shown != visible {
            ctx.send_viewport_cmd(egui::ViewportCommand::Visible(visible));
            if visible {
                ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
                self.refresh_windows();
            }
            self.shown = visible;
        }
        if !visible || self.quit {
            return;
        }
        self.theme(ctx);
        if ctx.input_mut(|input| input.consume_key(egui::Modifiers::COMMAND, egui::Key::S))
            && self.dirty()
            && self.pending.is_none()
            && self.recording.is_none()
            && !self.client.read_only
            && !self.quit_prompt
            && self.import_confirm.is_none()
        {
            self.submit(Job::Apply(Arc::new(self.draft.clone())));
        }
        let dirty = self.dirty();
        let wide = ctx.input(|i| i.screen_rect().width()) > 820.0;
        egui::TopBottomPanel::top("titlebar").show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.image((self.brand.id(), Vec2::splat(24.0)));
                ui.strong("DeskImpulse");
                let maximized = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
                let drag_width = (ui.available_width() - 174.0).max(0.0);
                let (_, drag) = ui.allocate_exact_size(
                    Vec2::new(drag_width, 32.0),
                    egui::Sense::click_and_drag(),
                );
                if drag.double_clicked() {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(!maximized));
                } else if drag.drag_started() {
                    ctx.send_viewport_cmd(egui::ViewportCommand::StartDrag);
                }
                if action_button(ui, "−")
                    .on_hover_text(t("Minimize"))
                    .clicked()
                {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true));
                }
                if action_button(ui, if maximized { "❐" } else { "□" })
                    .on_hover_text(t("Maximize or restore"))
                    .clicked()
                {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(!maximized));
                }
                if action_button(ui, "×")
                    .on_hover_text(t("Hide to tray"))
                    .clicked()
                {
                    self.hide_to_tray(ctx);
                }
            });
        });
        egui::TopBottomPanel::top("header").show(ctx, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.label(
                    RichText::new(t(if self.paused {
                        "Shortcuts paused"
                    } else {
                        "Shortcuts active"
                    }))
                    .strong(),
                );
                ui.separator();
                if self.client.read_only {
                    ui.label(t("Read-only settings: persistent changes are disabled"));
                }
                if enabled_button(
                    ui,
                    !self.controls_busy(ControlKind::Pause),
                    egui::Button::new(t(if self.paused { "Resume" } else { "Pause" })),
                )
                .clicked()
                {
                    self.submit(Job::Pause(!self.paused));
                }
                if self.pending.is_some() {
                    ui.spinner();
                    ui.label(t("Saving or importing…"));
                }
                if enabled_button(
                    ui,
                    dirty
                        && self.pending.is_none()
                        && self.recording.is_none()
                        && !self.client.read_only,
                    primary_button("Save changes"),
                )
                .clicked()
                {
                    self.submit(Job::Apply(Arc::new(self.draft.clone())));
                }
                if enabled_button(
                    ui,
                    dirty && self.pending.is_none() && self.recording.is_none(),
                    egui::Button::new(t("Discard changes")),
                )
                .clicked()
                {
                    self.draft = (*self.saved).clone();
                    self.action_search.invalidate();
                    self.snippet_search.invalidate();
                }
            });
            if !wide {
                ui.horizontal_wrapped(|ui| {
                    for (page, name) in NAVIGATION {
                        if ui.selectable_label(self.page == page, t(name)).clicked() {
                            self.navigate(page);
                        }
                    }
                });
            }
        });
        if wide {
            egui::SidePanel::left("nav")
                .default_width(196.0)
                .resizable(false)
                .show(ctx, |ui| {
                    ui.add_space(18.0);
                    ui.label(RichText::new(t("Workspace")).small().strong());
                    for (page, name) in NAVIGATION {
                        let response = ui.add_sized(
                            [ui.available_width(), 38.0],
                            egui::Button::new(t(name)).selected(self.page == page),
                        );
                        if button_feedback(ui, response).clicked() {
                            self.navigate(page);
                        }
                    }
                });
        }
        egui::TopBottomPanel::bottom("status").show(ctx, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.label(&self.status);
                if self.window_request.is_some()
                    || self.tabs_request.is_some()
                    || !self.controls.is_empty()
                    || self.active_action.is_some()
                {
                    ui.spinner();
                }
                for label in self.controls.values() {
                    ui.label(t(label));
                }
                if dirty {
                    ui.label(RichText::new(t("Unsaved")).color(ACCENT));
                }
            });
        });
        egui::CentralPanel::default().show(ctx, |ui| {
            egui::ScrollArea::vertical()
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    ui.set_max_width(1120.0);
                    ui.add_space(18.0);
                    match self.page {
                        0 => self.actions(ui),
                        1 => self.snippets(ui),
                        2 => self.displays(ui),
                        3 => self.settings(ui),
                        4 => self.diagnostics(ui),
                        GUIDE_PAGE => self.guide(ui),
                        _ => self.about(ui),
                    }
                });
        });
        if !self.quit_prompt && self.import_confirm.is_none() && self.recording.is_none() {
            resize_edges(ctx);
        }
        self.recorder(ctx);
        if let Some((_, confirmed_draft)) = &self.import_confirm {
            let unchanged = confirmed_draft.as_ref() == &self.draft;
            let mut decision = None;
            egui::Modal::new(egui::Id::new("confirm-import")).show(ctx, |ui| {
                ui.set_max_width(420.0);
                ui.heading(t("Confirm import"));
                ui.label(t(
                    "Import replaces unsaved changes. Cancel to save them first.",
                ));
                if !unchanged {
                    ui.label(t("Draft changed; cancel and confirm the import again."));
                }
                if enabled_button(
                    ui,
                    unchanged && self.pending.is_none(),
                    egui::Button::new(t("Discard draft and import")),
                )
                .clicked()
                {
                    decision = Some(true);
                }
                if action_button(ui, t("Cancel")).clicked() {
                    decision = Some(false);
                }
            });
            if let Some(confirm) = decision {
                if let Some((path, draft)) = self.import_confirm.take() {
                    if confirm && draft.as_ref() == &self.draft {
                        self.submit(Job::Import(path));
                    }
                }
            }
        }
        if self.quit_prompt || self.quit_pending {
            egui::Modal::new(egui::Id::new("confirm-exit")).show(ctx, |ui| {
                ui.set_max_width(420.0);
                ui.heading(t("Confirm exit"));
                if self.pending.is_some() {
                    ui.label(t("Settings are being saved."));
                    if enabled_button(
                        ui,
                        !self.quit_pending,
                        egui::Button::new(t("Wait and quit")),
                    )
                    .clicked()
                    {
                        self.quit_pending = true;
                        self.quit_prompt = false;
                    }
                } else {
                    ui.label(t("Unsaved settings will be lost if discarded."));
                    if enabled_button(
                        ui,
                        !self.client.read_only && self.recording.is_none(),
                        egui::Button::new(t("Save and quit")),
                    )
                    .clicked()
                    {
                        self.submit(Job::Apply(Arc::new(self.draft.clone())));
                        if self.pending.is_some() {
                            self.quit_pending = true;
                            self.quit_prompt = false;
                        }
                    }
                    if action_button(ui, t("Discard and quit")).clicked() {
                        self.quit = true;
                        self.client.stop();
                        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                    }
                }
                if action_button(ui, t("Cancel")).clicked() {
                    self.quit_pending = false;
                    self.quit_prompt = false;
                }
            });
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum InventoryState {
    Unloaded,
    Pending,
    Ready,
    Failed,
}
impl InventoryState {
    fn hint(self) -> Option<&'static str> {
        match self {
            Self::Unloaded => Some("Refresh inventory to select current items"),
            Self::Pending => Some("Refreshing inventory…"),
            Self::Failed => Some("Inventory unavailable; refresh before selecting items"),
            Self::Ready => None,
        }
    }
}

fn inventory_reply_matches(request: Option<u64>, pending: Option<u64>) -> bool {
    request.is_some() && request == pending
}

fn verified_rebind(
    draft: &Settings,
    base: &Settings,
    displays: &[Display],
    old: &str,
    new: &str,
) -> anyhow::Result<Settings> {
    anyhow::ensure!(
        draft == base && eligible_rebind(draft, displays, old, new),
        "Display topology or draft changed; refresh and select again"
    );
    let mut candidate = draft.clone();
    candidate.rebind_display(old, new)?;
    candidate.validate()?;
    Ok(candidate)
}

fn eligible_rebind(settings: &Settings, displays: &[Display], old: &str, new: &str) -> bool {
    !new.is_empty()
        && !new.starts_with("session:")
        && old != new
        && settings.display_names.contains_key(old)
        && !settings.display_names.contains_key(new)
        && !displays.iter().any(|d| d.id == old)
        && displays.iter().filter(|d| d.id == new).count() == 1
}

fn resize_edges(ctx: &egui::Context) {
    use egui::{CursorIcon, ResizeDirection as D};
    if ctx.input(|input| input.viewport().maximized.unwrap_or(false)) {
        return;
    }
    let rect = ctx.input(|input| input.screen_rect());
    let edge = 5.0;
    let corner = 12.0;
    let zones = [
        (
            D::North,
            CursorIcon::ResizeVertical,
            egui::Rect::from_min_max(
                rect.min + Vec2::new(corner, 0.0),
                egui::pos2(rect.max.x - corner, rect.min.y + edge),
            ),
        ),
        (
            D::South,
            CursorIcon::ResizeVertical,
            egui::Rect::from_min_max(
                egui::pos2(rect.min.x + corner, rect.max.y - edge),
                rect.max - Vec2::new(corner, 0.0),
            ),
        ),
        (
            D::West,
            CursorIcon::ResizeHorizontal,
            egui::Rect::from_min_max(
                rect.min + Vec2::new(0.0, corner),
                egui::pos2(rect.min.x + edge, rect.max.y - corner),
            ),
        ),
        (
            D::East,
            CursorIcon::ResizeHorizontal,
            egui::Rect::from_min_max(
                egui::pos2(rect.max.x - edge, rect.min.y + corner),
                rect.max - Vec2::new(0.0, corner),
            ),
        ),
        (
            D::NorthWest,
            CursorIcon::ResizeNwSe,
            egui::Rect::from_min_size(rect.min, Vec2::splat(corner)),
        ),
        (
            D::NorthEast,
            CursorIcon::ResizeNeSw,
            egui::Rect::from_min_size(
                egui::pos2(rect.max.x - corner, rect.min.y),
                Vec2::splat(corner),
            ),
        ),
        (
            D::SouthWest,
            CursorIcon::ResizeNeSw,
            egui::Rect::from_min_size(
                egui::pos2(rect.min.x, rect.max.y - corner),
                Vec2::splat(corner),
            ),
        ),
        (
            D::SouthEast,
            CursorIcon::ResizeNwSe,
            egui::Rect::from_min_size(rect.max - Vec2::splat(corner), Vec2::splat(corner)),
        ),
    ];
    for (index, (direction, cursor, zone)) in zones.into_iter().enumerate() {
        egui::Area::new(egui::Id::new(("resize-edge", index)))
            .order(egui::Order::Foreground)
            .movable(false)
            .fixed_pos(zone.min)
            .show(ctx, |ui| {
                let (_, response) = ui.allocate_exact_size(zone.size(), egui::Sense::drag());
                let response = response.on_hover_cursor(cursor);
                if response.drag_started() {
                    ctx.send_viewport_cmd(egui::ViewportCommand::BeginResize(direction));
                }
            });
    }
}

fn needs_quit_confirmation(dirty: bool, pending: bool) -> bool {
    dirty || pending
}

pub fn run(client: Client) -> anyhow::Result<()> {
    let initial = client.visible.load(Ordering::Acquire);
    let icon = Arc::new(egui::IconData {
        rgba: ICON.to_vec(),
        width: 128,
        height: 128,
    });
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1100.0, 760.0])
            .with_min_inner_size([600.0, 460.0])
            .with_decorations(false)
            .with_visible(initial)
            .with_icon(icon),
        ..Default::default()
    };
    eframe::run_native(
        "DeskImpulse",
        options,
        Box::new(move |cc| {
            let RawWindowHandle::Win32(handle) = cc
                .window_handle()
                .map_err(|error| anyhow::anyhow!("Settings window handle unavailable: {error:?}"))?
                .as_raw()
            else {
                return Err(anyhow::anyhow!("Expected a Win32 settings window").into());
            };
            Ok(Box::new(Desktop::new(
                client,
                &cc.egui_ctx,
                handle.hwnd.get(),
            )?))
        }),
    )
    .map_err(|e| anyhow::anyhow!("{e}"))
}

#[cfg(test)]
mod ui_load_tests {
    use super::*;

    #[test]
    fn first_launch_and_navigation_are_consistent() {
        assert_eq!(initial_page(&Settings::default()), GUIDE_PAGE);
        let mut pages = NAVIGATION.map(|(page, _)| page);
        pages.sort_unstable();
        assert_eq!(pages, [0, 1, 2, 3, 4, 5, 6]);
        assert_eq!(KINDS.len(), ACTION_DESCRIPTIONS.len());
    }

    #[test]
    fn all_action_editors_render_at_multiple_widths_and_themes() {
        let settings = Settings::default();
        let icons = std::collections::BTreeMap::new();
        for dark in [true, false] {
            for width in [600.0, 1100.0] {
                for index in 0..KINDS.len() {
                    let context = egui::Context::default();
                    context.set_theme(if dark {
                        egui::Theme::Dark
                    } else {
                        egui::Theme::Light
                    });
                    context.set_style(dashboard_style(dark));
                    let mut action = new_action(index, &settings);
                    let mut query = String::new();
                    let input = egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            Vec2::new(width, 760.0),
                        )),
                        ..Default::default()
                    };
                    let output = context.run(input, |ctx| {
                        egui::CentralPanel::default().show(ctx, |ui| {
                            edit_action(
                                ui,
                                &mut action,
                                &settings,
                                EditorInventory {
                                    windows: &[],
                                    displays: &[],
                                    tabs: &[],
                                    icons: &icons,
                                },
                                &mut query,
                            );
                        });
                    });
                    assert!(!output.shapes.is_empty(), "editor {index} did not render");
                }
            }
        }
    }

    #[test]
    fn both_themes_use_readable_text_and_distinct_surfaces() {
        for dark in [true, false] {
            let style = dashboard_style(dark);
            assert_ne!(style.visuals.panel_fill, style.visuals.extreme_bg_color);
            assert_ne!(
                style.visuals.widgets.inactive.bg_fill,
                style.visuals.widgets.hovered.bg_fill
            );
            assert!(style.spacing.interact_size.y >= 32.0);
            let fg = i32::from(style.visuals.widgets.noninteractive.fg_stroke.color.r());
            let bg = i32::from(style.visuals.panel_fill.r());
            assert!((fg - bg).abs() >= 170);
        }
    }
    #[test]
    fn pages_cover_exact_unicode_bytes_without_splitting_characters() {
        let text = "a🦀\r\nПривет".repeat(10000);
        let mut cursor = 0;
        let mut rebuilt = String::new();
        while cursor < text.len() {
            let range = snippet_range(&text, cursor);
            assert!(range.len() <= SNIPPET_PAGE_BYTES);
            assert!(range.end > cursor);
            rebuilt.push_str(&text[range.clone()]);
            cursor = range.end;
        }
        assert_eq!(rebuilt, text);
    }
    #[test]
    fn previous_page_matches_forward_boundaries_after_unicode_edit() {
        let mut text = "a🦀é\r\n".repeat(20000);
        text.replace_range(..1, "абв");
        let mut starts = vec![0];
        while *starts.last().unwrap() < text.len() {
            starts.push(snippet_range(&text, *starts.last().unwrap()).end);
        }
        for pair in starts.windows(2) {
            assert_eq!(previous_page(&text, pair[1]), pair[0]);
        }
    }
    #[test]
    fn idle_headless_egui_frames_do_not_clone_or_mutate_large_snippet() {
        let original = Arc::new("🦀\r\n".repeat(200000));
        let mut text = original.clone();
        let mut offset = 0;
        let ctx = egui::Context::default();
        for _ in 0..5 {
            let _ = ctx.run(egui::RawInput::default(), |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    assert!(snippet_editor(ui, "large", &mut text, &mut offset));
                });
            });
            assert!(Arc::ptr_eq(&text, &original));
        }
        assert_eq!(offset, 0);
    }
}

#[cfg(test)]
mod quit_regression {
    use super::needs_quit_confirmation;
    #[test]
    fn only_a_clean_idle_draft_may_exit_without_confirmation() {
        assert!(!needs_quit_confirmation(false, false));
        assert!(needs_quit_confirmation(true, false));
        assert!(needs_quit_confirmation(false, true));
        assert!(needs_quit_confirmation(true, true));
    }
}

#[cfg(test)]
mod rebind_selection_tests {
    use super::*;
    #[test]
    fn stale_or_duplicate_display_cannot_receive_rebinding() {
        let mut s = Settings::default();
        s.display_names.insert("old".into(), "Old".into());
        let target = Display {
            id: "new".into(),
            ..Default::default()
        };
        assert!(eligible_rebind(
            &s,
            std::slice::from_ref(&target),
            "old",
            "new"
        ));
        assert!(!eligible_rebind(&s, &[], "old", "new"));
        assert!(!eligible_rebind(
            &s,
            &[target.clone(), target.clone()],
            "old",
            "new"
        ));
        s.display_names.insert("new".into(), "Already named".into());
        assert!(!eligible_rebind(&s, &[target], "old", "new"));
    }
}

#[cfg(test)]
mod rebind_verification_tests {
    use super::*;
    #[test]
    fn rebind_requires_fresh_eligible_inventory_and_unchanged_draft() {
        let mut s = Settings::default();
        s.display_names.insert("old".into(), "Desk".into());
        let target = Display {
            id: "new".into(),
            ..Default::default()
        };
        assert!(verified_rebind(&s, &s, &[], "old", "new").is_err());
        let actual = verified_rebind(&s, &s, std::slice::from_ref(&target), "old", "new").unwrap();
        assert_eq!(
            actual.display_names.get("new").map(String::as_str),
            Some("Desk")
        );
        let mut changed = s.clone();
        changed.display_names.insert("other".into(), "Other".into());
        assert!(verified_rebind(&changed, &s, &[target], "old", "new").is_err());
    }
}

#[cfg(test)]
mod inventory_generation_tests {
    use super::*;
    #[test]
    fn unrelated_refresh_cannot_authorize_pending_rebind() {
        assert!(!inventory_reply_matches(None, Some(2)));
        assert!(!inventory_reply_matches(Some(1), Some(2)));
        assert!(!inventory_reply_matches(Some(2), None));
        assert!(inventory_reply_matches(Some(2), Some(2)));
        assert!(!inventory_reply_matches(None, None));
        assert!(InventoryState::Failed.hint().is_some());
        assert!(InventoryState::Ready.hint().is_none());
    }
}

#[cfg(test)]
mod search_cache_tests {
    use super::*;
    #[test]
    fn search_rebuilds_only_on_query_or_name_revision() {
        let mut cache = NameSearch::default();
        let names = ["First", "Действие", "third"];
        assert_eq!(cache.matching("ДЕЙ", names.iter().copied()), &[1]);
        assert_eq!(
            cache.matching("ДЕЙ", std::iter::from_fn(|| panic!("must not scan"))),
            &[1]
        );
        assert_eq!(
            cache.matching(
                "third",
                std::iter::from_fn(|| panic!("must not normalize again"))
            ),
            &[2]
        );
        cache.invalidate();
        assert!(cache.matching("ДЕЙ", ["new"].into_iter()).is_empty());
        assert_eq!(preview_name(&"🦀".repeat(1000)).chars().count(), 101);
    }
}

#[cfg(test)]
mod settings_transaction_regressions {
    use super::*;

    #[test]
    fn import_adopts_only_the_confirmed_draft_and_keeps_later_edits() {
        let original = Settings::default();
        let mut draft = original.clone();
        draft.theme = Theme::Dark;
        let pending = PendingSettings::Import(Arc::new(draft.clone()));
        let mut imported = original;
        imported.autostart = true;
        let mut unchanged = draft.clone();
        assert!(adopt_committed_draft(
            &mut unchanged,
            Some(&pending),
            &imported
        ));
        assert_eq!(unchanged, imported);
        draft.theme = Theme::Light;
        let later = draft.clone();
        assert!(!adopt_committed_draft(
            &mut draft,
            Some(&pending),
            &imported
        ));
        assert_eq!(draft, later);
        assert!(!adopt_committed_draft(&mut draft, None, &imported));
        assert_eq!(draft, later);
    }

    #[test]
    fn save_ack_never_replaces_newer_draft() {
        let mut draft = Settings::default();
        let submitted = Arc::new(draft.clone());
        let pending = PendingSettings::Save(submitted.clone());
        draft.autostart = true;
        assert!(!adopt_committed_draft(
            &mut draft,
            Some(&pending),
            &submitted
        ));
        assert!(draft.autostart);
    }

    #[test]
    fn large_unicode_inventory_is_cached_across_queries() {
        let names: Vec<_> = (0..1000)
            .map(|i| format!("{i} {}", "Действие🦀".repeat(256)))
            .collect();
        let mut cache = NameSearch::default();
        assert_eq!(
            cache
                .matching("ДЕЙСТВИЕ", names.iter().map(String::as_str))
                .len(),
            1000
        );
        assert_eq!(
            cache.matching("999 ", std::iter::from_fn(|| panic!("must not scan"))),
            &[999]
        );
        cache.invalidate();
        assert_eq!(cache.matching("", ["new"].into_iter()), &[0]);
    }
}

#[cfg(test)]
mod preset_regressions {
    use super::*;

    #[test]
    fn standard_preset_resets_only_when_explicitly_requested() {
        let mut executable = "old.exe".to_owned();
        let mut args = vec!["custom".to_owned()];
        let mut cwd = "old-directory".to_owned();
        let mut mode = LaunchMode::AlwaysNew;
        let mut elevated = false;
        apply_launch_preset(
            ("wt.exe", true),
            false,
            &mut executable,
            &mut args,
            &mut cwd,
            &mut mode,
            &mut elevated,
        );
        assert_eq!(executable, "wt.exe");
        assert_eq!(args, ["custom"]);
        assert_eq!(cwd, "old-directory");
        assert_eq!(mode, LaunchMode::FocusOrLaunch);
        assert!(elevated);
        apply_launch_preset(
            ("wt.exe", false),
            true,
            &mut executable,
            &mut args,
            &mut cwd,
            &mut mode,
            &mut elevated,
        );
        assert!(args.is_empty() && cwd.is_empty());
        assert!(!elevated);
    }
}
