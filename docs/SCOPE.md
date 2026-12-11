# DeskImpulse — v0.1.0 scope

Status: see [the latest published Windows portable release](https://github.com/lgg/desk-impulse/releases/latest) and its release evidence. Source version and release availability are separate. Physical acceptance remains open. The standard Terminal recipe has an explicit console-owner receipt implementation; custom delegated commands and hosts without the owner relation remain fail-closed. Browser workflow layout uses exact browser window IDs rather than HWND inference. Standalone local-first Windows 10/11 x64 Portable Rust app; no dependency on Flow Launcher. English UI only for v0.1.0, with all user-facing strings externalized into locale resources. macOS/Ubuntu are planned, not supported in this release.

## Product experience

The user presses a shortcut, the configured action happens with no launcher popup, no unexpected focus changes, and no UI freeze. Unified management of shortcuts for apps, windows, browser tabs, displays, layouts, snippets and workflows. A premium, minimal settings experience: black dark canvas (#000), light neutral theme, restrained warm amber/copper impulse accent, system appearance detection and explicit System/Light/Dark override. No blue accent default, cluttered checkbox walls, unnecessary background polling or modal confirmation on routine successful actions.

## Required behaviors

| ID | Scenario and acceptance |
| --- | --- |
| S01 | Record, edit, duplicate, delete, enable/disable shortcuts; reject conflicts with readable feedback, retain previous working registration on failure. All actions can be configured in GUI. |
| S02 | Launch an app with executable/args and working directory; always-new, focus-only, focus-or-launch and toggle; normal/elevated rules distinguish actual privileges, explicitly prompt via UAC when needed. |
| S03 | Windows Terminal and Task Manager recipes: if matching window is open, focus it; otherwise launch as requested. Respect OS singleton/elevation constraints; show honest errors instead of false success. |
| S04 | Select a concrete open window in a searchable picker and bind a shortcut; validate window identity and handle closure/reuse without selecting unrelated windows. |
| S05 | Choose target monitor from cursor at invocation, foreground, named monitor, existing window monitor, or primary. Place new/reused windows near cursor, clamp within work area, adapt all edges and mixed DPI, configurable existing-window move and size. |
| S06 | Open URL through system handler (existing default URL router remains intact) or selected Chromium browser; choose new tab in last active window, current tab replacement, or new window. |
| S07 | Focus exact existing URL including parameters/fragment, otherwise open according to rule; tab picker, selected tab and profile targeting, deterministic duplicate handling. Chrome first; optional companion extension/native messaging for advanced browser actions; do not pretend unsupported operations work. |
| S08 | Track actual foreground activation events (including mouse, Alt+Tab, taskbar, launcher) from app startup; deduplicated MRU and separate current Z-order; no keyboard/clipboard monitoring. |
| S09 | Columns (2,3,4,N), rows, grid NxM or auto; choose last N active windows, Z-order, visible eligible windows on selected display, filters; handle 6/8/10 windows, DPI, minimum sizes and partial errors; undo. |
| S10 | Detect displays, visualize arrangement, identify/confirm and assign persistent names; report missing display without silently choosing another, explicit rebind if identity ambiguous. |
| S11 | Transfer active/selected/window group to another display; exchange all eligible windows on two displays in both directions from one initial snapshot, preserving relative geometry/state as practical; undo and partial error report. |
| S12 | Create/edit/name/search/duplicate/delete snippets, multiline plain text and code; hotkey copies exact configured text to OS clipboard including Unicode/whitespace, no auto-paste, no history, no capture of existing clipboard, no focus stealing. Snippets are persisted, import/exportable and usable in workflows. |
| S13 | Compose multiple ordered actions, await real completion, conditions, cancellation, timeout, error policy, typed output handles for further steps; run explicit command/args; CLI invokes same engine. |
| S14 | Local JSON settings, schema migration, atomic writes, safe import/export and recovery, single instance, tray controls, optional autostart, pause/resume, bounded redacted diagnostics. |
| S15 | Responsive and visually polished native UI in both themes; system changes and overrides, accessible keyboard navigation, hotkey recorder, window/tab pickers, display diagram, layout previews and context-sensitive editors; no blocking operations on UI thread. |
| S16 | Extensible typed action/provider registry, platform boundaries, versioned schema and non-keyboard trigger contract; architecture ready for plugin manager and voice without implementing either in MVP. |
| S17 | GitHub-hosted Windows x64 build, automated tests, portable ZIP with required bridge/extension assets and notices, SHA256, actual public v0.1.0 release; no Windows installer, macOS/Linux builds or self-hosted runner. |

## Example shortcuts

Illustrative only, configurable and not silently registered by default.

| Shortcut | Action |
| --- | --- |
| Win+Alt+T | Focus or launch elevated Windows Terminal, place near cursor. |
| Win+Alt+M | Focus or launch Task Manager. |
| Win+Alt+G | Exact URL GitHub tab, otherwise open according to rule. |
| Win+Alt+C | Exact URL ChatGPT tab, otherwise open according to rule. |
| Win+Alt+2 / 3 / 4 | Arrange last N active windows into columns. |
| Win+Alt+6 | Arrange six visible eligible windows into a grid. |
| Win+Alt+S | Swap windows between two named displays. |
| Win+Alt+R | Move foreground window to named work display. |
| Win+Alt+1 | Focus selected open window. |
| Win+Alt+V | Copy configured text/code snippet to clipboard. |

## Outside MVP

GitHub-backed third-party plugin installation/update/catalog, speech recognition or microphone capture, Whisper/Handy implementation, native macOS/Ubuntu adapters and CI jobs, clipboard history, automatic paste, cloud accounts/sync. Architectural contracts for future extensions/voice/platforms are mandatory; implementations are later issues #15–#17.

## Release gate

All #1–#14 functional deliverables complete, no placeholder success or TODO hiding a missing MVP capability. Local and automated tests plus documented interactive Windows checklist; clearly distinguish verified tests from unexecuted hardware-dependent tests. Do not claim a hosted CI runner validates physical displays/UAC/interactive browser behavior. Publish only verified artifacts from final tested code, and report any genuine blocker.
