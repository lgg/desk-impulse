<div align="center">
  <img src="assets/logo.svg" alt="DeskImpulse logo" width="144" height="144">
  <h1>DeskImpulse</h1>
  <p><strong>Your workspace. One action away.</strong></p>
  <p>Global shortcuts for applications, windows, browser tabs, display layouts and text snippets.</p>
  <p><a href="ROADMAP.md">Roadmap</a> · <a href="docs/SCOPE.md">MVP scope</a> · <a href="docs/ARCHITECTURE.md">Architecture</a> · <a href="https://github.com/lgg/desk-impulse/issues/18">Development tracker</a></p>
  <table>
    <tr><th>Windows 10 / 11</th><th>macOS</th><th>Ubuntu</th></tr>
    <tr><td>x64 Portable · In development</td><td>Planned</td><td>Planned</td></tr>
  </table>
</div>

---

## Overview

DeskImpulse is a standalone local desktop automation utility designed to turn a single global shortcut into a complete action, without opening a launcher. The first release is focused on Windows; the core and UI are designed for future platform adapters.

## Planned for v0.1.0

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

See the [complete scope](docs/SCOPE.md) and [roadmap](ROADMAP.md) for precise acceptance requirements.

## Download

The first Windows x64 portable build will be published on [GitHub Releases](https://github.com/lgg/desk-impulse/releases) when the MVP is complete. No release is available yet. macOS and Ubuntu builds are not part of v0.1.0.

## Development

The project is in planning/implementation setup. [Issue #18](https://github.com/lgg/desk-impulse/issues/18) is the authoritative MVP tracker. The first release uses GitHub-hosted Windows CI only. No Flow Launcher dependency.

## Privacy

The intended design is local-first: no accounts, telemetry, clipboard history or keylogging. Browser integration is optional for basic URL opening. Elevated actions must respect Windows permissions and explicit user consent.
