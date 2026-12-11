# ADR 001 — Rust / egui settings surface

Use eframe/egui for the settings window, with native Win32 services isolated behind the desktop adapter. The Rust workspace keeps domain types, geometry, validation and workflow dispatch independent of platform and UI. eframe supports Windows and macOS and does not embed Chromium or require WebView2; its immediate-mode layout and accesskit integration support resizing and keyboard navigation. Native services own the tray, foreground event hook and global hotkey registrations. Long operations belong on a bounded worker, not the rendering thread.

Trade-offs: custom-drawn controls require deliberate accessibility and visual testing; graphics initialization must be checked on Windows 10 hardware. This ADR chooses a toolkit, not proof of interactive quality.
