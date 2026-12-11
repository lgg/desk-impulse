# Roadmap

## v0.1.0 — Windows x64 Portable

Master tracker: [#18](https://github.com/lgg/desk-impulse/issues/18). Scope: [docs/SCOPE.md](docs/SCOPE.md). Architecture: [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md). GitHub Issues are the source of truth for status; this file is the execution map, not a duplicate checklist.

| Phase | Issue | Deliverable | Dependencies |
| --- | --- | --- | --- |
| Foundation | [#1](https://github.com/lgg/desk-impulse/issues/1) | Rust workspace, platform/action contracts, UI ADR | — |
| Foundation | [#2](https://github.com/lgg/desk-impulse/issues/2) | Hotkeys and invocation snapshot | #1 |
| Native | [#3](https://github.com/lgg/desk-impulse/issues/3) | Window picker, identity, focus and MRU | #1 |
| Native | [#4](https://github.com/lgg/desk-impulse/issues/4) | App launch and elevation | #1, #3 |
| Native | [#5](https://github.com/lgg/desk-impulse/issues/5) | Smart cursor placement | #2, #3 |
| Browser | [#6](https://github.com/lgg/desk-impulse/issues/6) | Exact URL and browser adapter | #1, #4, #5 |
| Layouts | [#7](https://github.com/lgg/desk-impulse/issues/7) | Selection rules and layouts | #3, #5 |
| Layouts | [#8](https://github.com/lgg/desk-impulse/issues/8) | Named displays, transfer and swap | #3, #5 |
| Actions | [#9](https://github.com/lgg/desk-impulse/issues/9) | Text snippets and clipboard | #1, #2 |
| Actions | [#10](https://github.com/lgg/desk-impulse/issues/10) | Workflows, conditions and CLI | #1; wire remaining actions as ready |
| Experience | [#11](https://github.com/lgg/desk-impulse/issues/11) | Premium UI, themes, locale resources, logo | Start with #1; integrate all actions |
| Experience | [#12](https://github.com/lgg/desk-impulse/issues/12) | Config, tray, portable lifecycle, diagnostics | #1; integrate throughout |
| Extensibility | [#13](https://github.com/lgg/desk-impulse/issues/13) | Plugin and voice contracts | #1, #10 |
| Release | [#14](https://github.com/lgg/desk-impulse/issues/14) | Audit, Windows CI, public portable release | #1–#13 |

Work autonomously across the full code scope before final CI. Run local/targeted checks as available; avoid repeated hosted runs for intermediate commits. After code/docs complete, use GitHub-hosted Windows x64, fix failures and rerun only needed jobs. Merge final tested code to master and publish v0.1.0 with portable ZIP and SHA256. Update issue status with evidence. No untested claims, no placeholder implementation and no macOS/Linux CI.

## Later releases (not MVP blockers)

| Issue | Feature |
| --- | --- |
| [#15](https://github.com/lgg/desk-impulse/issues/15) | GitHub-backed plugin manager: install, update, rollback, permissions |
| [#16](https://github.com/lgg/desk-impulse/issues/16) | Local voice commands / Whisper / Handy integration where supported |
| [#17](https://github.com/lgg/desk-impulse/issues/17) | Native macOS and Ubuntu platform adapters and release jobs |

