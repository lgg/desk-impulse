<div align="center">
  <img src="assets/logo.svg" alt="DeskImpulse logo" width="144" height="144">
  <h1>DeskImpulse</h1>
  <p><strong>Your workspace. One action away.</strong></p>
  <p>Global shortcuts for applications, windows, browser tabs, display layouts and text snippets.</p>
  <p><a href="ROADMAP.md">Roadmap</a> · <a href="docs/SCOPE.md">MVP scope</a> · <a href="docs/ARCHITECTURE.md">Architecture</a> · <a href="https://github.com/lgg/desk-impulse/issues/18">Development tracker</a></p>
  <table>
    <tr><th>Windows 10 / 11</th><th>macOS</th><th>Ubuntu</th></tr>
    <tr><td><a href="https://github.com/lgg/desk-impulse/releases/latest">x64 Portable · latest release</a><br><a href="https://github.com/lgg/desk-impulse/releases/latest/download/DeskImpulse-windows-x64-portable.zip">Download ZIP (v0.1.14+)</a> · <a href="https://github.com/lgg/desk-impulse/releases/latest/download/DeskImpulse-windows-x64-portable.zip.sha256">SHA256</a></td><td>Planned</td><td>Planned</td></tr>
  </table>
</div>

---

## Overview

DeskImpulse is a standalone local desktop automation utility designed to turn a single global shortcut into a complete action, without opening a launcher. The first release is focused on Windows; the portable Rust core and UI are separated from the native adapter.

## Getting started

Open the Getting started page for the configuration steps and all ten action types. Changes remain a draft until saved. The custom title bar hides the window to the tray; use Settings → Quit DeskImpulse or the tray Quit action to exit completely. About links to the repository, documentation and release notes.

## MVP scope

| Area | Target behavior |
| --- | --- |
| Hotkeys | Record, edit and manage global shortcuts in a responsive settings UI. |
| Applications | Focus an existing app or launch it, with explicit normal/elevated modes. |
| Windows | Bind a particular window, place windows near the cursor and toggle visibility. |
| Browser | Open URLs, find exact URL matches, bind tabs and choose tab/window behavior. |
| Layouts | Arrange recent or visible windows into columns, rows or grids. |
| Displays | Name displays, transfer windows and swap window groups between displays. |
| Snippets | Copy configured multiline text or code to the clipboard by shortcut; no clipboard history. |
| Workflows | Execute ordered actions with conditions, timeouts and explicit outcomes. |
| Experience | System/light/dark appearance, local settings, tray operation and English UI with locale resources. |

See the [user guide](docs/USER-GUIDE.md), [complete scope](docs/SCOPE.md), [roadmap](ROADMAP.md) and [QA checklist](docs/WINDOWS-QA.md) for behavior, limitations and acceptance evidence.

## Download

[GitHub Releases](https://github.com/lgg/desk-impulse/releases) is the authoritative source for the Windows x64 portable ZIP and SHA256. The [latest release](https://github.com/lgg/desk-impulse/releases/latest) shows the current published version and its assets. Starting with v0.1.14, the stable asset names are [DeskImpulse-windows-x64-portable.zip](https://github.com/lgg/desk-impulse/releases/latest/download/DeskImpulse-windows-x64-portable.zip) and [DeskImpulse-windows-x64-portable.zip.sha256](https://github.com/lgg/desk-impulse/releases/latest/download/DeskImpulse-windows-x64-portable.zip.sha256). These stable links are available from the published v0.1.14 onward; earlier releases retain their original filenames. This source tree targets v0.1.15; a source version alone does not establish publication. Review the QA evidence and release notes. Extract the entire archive and run DeskImpulse.exe. Keep the matching DeskImpulseTerminalProbe.exe beside it for the supported Windows Terminal launch recipe. The desktop, CLI, Chrome host and Terminal probe use local authenticated named pipes; fully exit older DeskImpulse instances and Chrome native hosts before upgrading, then reload the matching companion. One running desktop per Windows account owns HKCU startup and settings; a persistent exclusive lock also protects a shared portable directory. If the authoritative settings directory is read-only, run with `--read-only` (access-denied or write-protected storage also enters read-only mode automatically); persistent changes are disabled rather than redirected. See the [recovery instructions](docs/USER-GUIDE.md). No installer or Flow Launcher dependency.

## Development

Rust workspace; Windows-specific code under crates/desktop, platform-independent models and rules under crates/core. The [UI ADR](docs/ADR-001-ui.md) records the toolkit choice. The supported build toolchain is Rust 1.100.1, pinned for the Windows x64 gate (not a claim that older versions cannot work). Run cargo fmt, strict cargo clippy, RustSec audit, instrumented cargo llvm-cov tests, Node tests with coverage, and the locked Windows release build. The final workflow uses GitHub-hosted Windows x64 only and publishes an already tested artifact after merge. [Issue #18](https://github.com/lgg/desk-impulse/issues/18) is the authoritative MVP tracker. Review actual run evidence and interactive test limitations before marking scope complete.

## Privacy

Local-first: no accounts, telemetry, clipboard history or keylogging. Snippet content is written only on explicit action; exports can contain private text and action parameters. Browser integration is optional for basic URL opening. Elevated actions respect Windows permissions and explicit UAC consent.
