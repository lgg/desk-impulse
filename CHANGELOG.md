# v0.1.15 — redesign candidate

- Retain native Rust/egui; add shared light/dark styling, larger controls and clear empty states.
- Add Getting started, guided feature setup and About, custom window chrome and pending feedback for inventory/settings.
- Restore hidden/minimized settings window on explicit tray Open or Quit so the event loop can process the request and preserve unsaved changes.
- Interactive Windows acceptance remains required.

# v0.1.14 — published

- Use version-independent portable ZIP and SHA256 filenames for permanent GitHub latest-download links; verify the latest release identity after publication.

- Harden settings parsing, revision checks and import confirmations; preserve incompatible settings rather than silently rewriting them.
- Improve native identity, display checks, uncertain Undo outcomes and browser cancellation/diagnostics.
- Add bounded inventory paging, editor search caching and explicit preset/pinned-tab behavior.
- Add dependency audit and coverage collection to the final validation workflow; preserve documentation in Portable archives and verify release assets before publication.
- Validation is pending. See [audit implementation ledger](docs/AUDIT-37.md); this entry does not indicate a successful build or release.

# DeskImpulse v0.1.13 (audit candidate)

### Independent control audit (#35; candidate)

- Preserve incompatible and unreadable settings and their backups; only invalid JSON or absent primary permits recovery from a validated backup. Support authoritative read-only settings without allowing persistent edits.
- Resolve exact application images for reuse and direct launch, including unpackaged Terminal; preserve the verified registered alias recipe. Report a verified window restore with denied foreground activation as partial.
- Correlate inventory results to request generations, reject cyclic/standalone workflow-output dependencies, capture foreground monitor identity at invocation, and identify displays in the UI snapshot's order.
- Preserve uncertain Chrome mutation receipts for guarded recovery, verify topology after mixed layout and Undo, and reconcile native-host manifest/registry publication with explicit rollback and revocation failure diagnostics.
- Regression coverage added for A12–A23. Final Windows validation and physical acceptance are separate gates; no release publication is asserted by this entry.

### Independent post-merge audit (#33)

- Resolve the actual enabled Terminal alias from its bounded AppExecLink metadata and registered package; verify the exact package host for reuse, custom arguments and receipts. Check only that package's default-profile elevation settings. Reject unknown alias formats rather than guessing.
- Serialize desktop persistence per Windows account across sessions; hold an exclusive settings-directory lock for the runtime lifetime. Keep IPC authentication and descriptor discovery per logon/session. Preserve a verified result despite a failed transport ACK; recover named-pipe instances after immediate client disconnect.
- Prepare ordered workflow outputs only until the eligible deduplicated count is reached; filter excluded minimized Chrome windows without mutation, and reject unsupported included browser states explicitly. Recheck Chrome and native display topology and browser state after smart placement.
- Invalidate failed/pending inventories, require a correlated fresh scan before display rebinding, validate structurally compatible preceding workflow producers, and remove inactive layout dependencies when changing selection mode. Updated Chrome companion documentation.


- Replace production loopback TCP IPC with local Windows named pipes, user DACLs, kernel peer PID and effective token verification, session/logon isolation and bounded cancellable overlapped I/O. Reject legacy protocol endpoints; restart old hosts after upgrade.
- Verify both Terminal tabs on the actual owner HWND, including the selected user tab, before accepting a version-matched helper receipt. Support the standard registered alias and explicit registered Terminal package paths without custom arguments; reject known automatic elevation conflicts and verify UAC linked-token identity.
- Include all accumulated v0.1.12 audit fixes below. Unsupported delegation remains partial without a guessed HWND. See the audit matrix and manual Windows QA; native validation and release publication require evidence.

# DeskImpulse v0.1.12 (unverified audit candidate)

- Require a normal desktop runtime and check live loopback TCP ownership, process birth, user, session and integrity on IPC requests; reject mismatched or unobservable peers. This remains a TCP-based check, not a kernel-authenticated named-pipe transport.
- Recheck the Terminal host's user and session; pass a specified starting directory to the default tab, and keep explicit executable paths on the direct launch path.
- Use only the created tab identity returned by Chrome, distinguish clipboard close failures from success, and correct workspace coordinates for tool windows.
- Cancel recording when the draft shortcut disappears. Add regression cases for the affected decisions.
- Verify smart positioning after mutation, bound workflow preparation, guard action deletion across all output dependencies, prune proven stale Chrome descriptors by handle, report unobservable shell command completion as partial, and reject stale display rebinding choices.
- Verify actual autostart registry state, restore the exact prior Run value on failure, report mismatch in Settings and allow retry without editing the saved configuration.
- Own runtime worker and IPC client lifetimes, wake idle queues on shutdown, join before releasing hotkeys/clipboard and instance ownership, and fail nonzero on uninterruptible shutdown.
- Resolve stable monitor names from active CCD topology rather than a GDI enumeration guess; refuse clone/missing/duplicate identities and check topology around display enumeration.
- This is an incomplete audit candidate; see docs/AUDIT-2026-12-12.md. No new Windows CI or physical acceptance claimed.

# DeskImpulse v0.1.11

- Standard Windows Terminal launches without custom arguments now request a new window with the user's default profile and a temporary verification tab. Its console helper obtains the exact Terminal HWND through the Win32 console owner relation, including when the launcher delegates to an existing Terminal process.
- Confirm the receipt against a fresh loopback token, helper version, pre-launch top-level handle inventory, live owner relation, process birth, executable family and requested elevation. Never infer identity from title, foreground, timing or the difference between window lists.
- Direct/custom launches retain their original process-identity path and custom arguments. Unsupported console-owner behavior or failed verification remains partial; no guessed window is moved.
- Package and verify the version-matched console helper in the portable ZIP. Add regression tests for direct and delegated correlation, stale/wrong identities, token/transport, pre-existing windows, cancellation and timeout.

[Release availability](https://github.com/lgg/desk-impulse/releases/tag/v0.1.11) is determined by the published tag and assets. Interactive Terminal/UAC acceptance remains in issue #29.

# DeskImpulse v0.1.10

- Reject incomplete Win32 window enumeration in action selection, launch correlation, conditions and inventory publication.
- Resolve layout targets and calculate movement geometry from one checked display snapshot; preserve that snapshot through execution and Undo.
- Verify the final monitor and restored geometry of minimized/maximized native windows instead of accepting state alone. Use outer restoration coordinates for preserved non-normal windows and their Undo.
- Add regression cases for scan failure, target resolution, monitor and geometry verification.

[Release availability](https://github.com/lgg/desk-impulse/releases/tag/v0.1.10) is determined by the published tag and assets.

# DeskImpulse v0.1.9

- Use one guarded Undo batch for native and browser layout changes, with original and observed state. No-op or unsuccessful requests with no confirmed change retain the previous batch.
- Verify native identity and geometry before and after mutations; record acknowledged, observed partial changes and update the retry guard after incomplete restoration.
- Reject stale geometry and changed monitor topology before restoration. Restore in reverse operation order.
- Use GitHub Releases as the live publication-status authority rather than embedding transient candidate status in the README or scope.

[Release availability](https://github.com/lgg/desk-impulse/releases/tag/v0.1.9) is determined by the published tag and assets, not this changelog entry.

# DeskImpulse v0.1.8

Published 2026-12-11. Windows CI 48872513254 passed 99 Rust and 28 JavaScript tests; publication 48874451947 promoted the verified artifact.

- Keep confirmed partial Chrome layout geometry for safe Undo, including partial restoration and post-update display verification failure.
- Reject incomplete native monitor enumeration and unverified DPI instead of treating fallback geometry as authoritative.
- Reconcile documentation with the published v0.1.7 release.

# DeskImpulse v0.1.7

Published 2026-12-11. Windows CI run 48862286292 passed 96 Rust and 25 JavaScript tests; publication run 48864598467 reused the verified artifact.

- Arrange native and Chrome workflow outputs together through typed window references, with no browser-to-HWND inference.
- Verify browser session, tab, window, display mapping and bounds before/after layout; restore verified browser geometry through Undo.
- Default Windows Terminal launch requests a new window explicitly with its documented CLI; custom arguments are unchanged. Delegated HWND correlation remains unresolved.
- Add mixed-output, stale identity, geometry and undo regression tests.

# DeskImpulse v0.1.6

Unpublished audit candidate.

- Reject unreadable or malformed Chrome endpoint descriptors instead of silently reporting complete discovery; exclude only proven stale process identities.
- Preserve missing cursor information in native and Chrome placement; explicit display targets use the work-area center as a safe fallback.
- Reuse an existing checksum-verified artifact for the exact tested source tree on master, preserving strict PR checks and avoiding a duplicate build.
- Clarify the released MVP status, outstanding native limitations and acceptance requirements.

# DeskImpulse v0.1.5

Unpublished runtime reliability candidate; supersedes v0.1.4.

- Use monotonic invocation deadlines across queueing and native context resolution, including CLI requests.
- Capture the settings revision before resolving CLI/hotkey context; recheck freshness at dispatch.
- Bound shutdown waiting for CLI replies and publish the instance descriptor only after listener thread creation.
- Verify IPC deadline/cancellation after frame parsing and the final socket write.

# DeskImpulse v0.1.4

Unpublished targeted reliability candidate; supersedes v0.1.3.

- Reject incomplete Chrome inventory before choosing even a found matching tab.
- Recheck active tab identity immediately before native browser window focus and reject substituted active tab identities.
- Preserve fresh/restored normal browser geometry and verify the final returned bounds.
- Add targeted browser and loopback regression tests; allow explicit final CI on the audit branch without intermediate automatic builds.

# DeskImpulse v0.1.3

Final candidate after the accumulated unpublished v0.1.2 audits.

- Bound native window observation identities and invalidate old observations on creation/destruction; reject expired UI invocations after resolving context.
- Keep clipboard startup diagnostics private and reject invalid CLI action IDs.
- Verify the executable, workspace, companion and release package version agree.

## Accumulated v0.1.2 candidate changes (not separately released)

Post-release comment and reliability audit.

- Publish exports without replacing existing files or rotating backups; reject incomplete or duplicate pinned browser tab identities.

- Preserve existing configuration location and recovery data, protect live files from export collisions, and reject ambiguous explicit browser profile selection.

- Check OS hotkey removal and rollback; block dispatch after incomplete rollback.
- Revalidate native window state, avoid geometry overflow, synchronize GDI drawing before reading pixels.
- Reject incomplete browser inventory before fallback, stale/expired requests and mismatched native replies.
- Bound icon cache and endpoint discovery; redact control errors and report intentionally skipped workflows explicitly.
- Add production-path negative regressions for hotkeys, IPC, browser placement and replacement.
- Synchronize effective shortcut availability, use observed focus effects, consolidate native host authorization, and refuse unsafe settings overwrite when the previous file is unreadable.
- Protect newer configuration schemas from downgrade writes, reject subsequent browser mutations after disconnect, and correctly report partial Undo.

---

# DeskImpulse v0.1.1

Code audit, responsiveness and reliability update.

- Replace coordinate-based browser HWND guessing with exact Chrome window placement and checked display mapping; use event-driven process-window correlation and typed redacted diagnostics.
- Test real IPC framing, Unicode page navigation and stale browser requests; enforce comment and FFI quality rules.

- Virtualize long lists, bound visible snippet editing work with UTF-8 pages, share immutable large snippet strings, and reuse per-scan Win32 metadata.

- Share applied configuration snapshots, stream bounded JSON writes, skip unchanged hotkey registration and reuse cached application icons.
- Protect settings saves during normal quit, reserve IPC capacity for short commands and bound native Chrome pipe writes.

- Give clipboard owner a real Win32 message loop; preserve shutdown cancellation across queued actions and check cancellation during native window verification.

- Bound and coalesce UI notifications; eliminate idle forwarding thread and tray pointer-motion wakes.
- Deduplicate inventory requests and isolate them from settings and actions; use native registry writes and lower-cost window identity queries.
- Fail closed on expired hotkey registration requests.

- Isolate action execution from settings/control operations; invalidate queued actions on settings changes; defer window scans until settings are opened.

- Remove full configuration cloning during UI rendering and action execution; skip rendering when hidden and use theme-change notifications.
- Bound IPC read duration, make active browser reads cancellable, cap reconnect attempts and avoid unbounded child-process wait.

- Reject late or cancelled action results and invalid workflow output handles.
- Validate missing window targets, display identities and placement dimensions before saving.
- Fix geometry overflow and add exhaustive non-overlap regressions.
- Protect pending edits from asynchronous saves; report failed settings rollback.
- Prevent placement from restoring windows intentionally minimized by toggle.
- Resolve registered Windows application paths; verify foreground and placement rather than relying on dispatch.
- Verify browser focus and distinguish newly created windows, reject stale native responses and prevent duplicate connection handshakes.
- Extend automated coverage with negative paths, real Win32 hotkey registration/window identity, browser operation tests, config recovery and native messaging framing.
- Publish the tested portable artifact without recompilation.

Physical dual-monitor, UAC, actual installed Chrome and UI acceptance remain separate from automated code verification; see docs/WINDOWS-QA.md.

# DeskImpulse v0.1.0

First Windows 10/11 x64 portable release target. This entry describes the intended implementation; publication is gated on successful Windows checks.

- Unified global shortcuts for apps, windows, browser operations, layouts, display transfers, text snippets and workflows.
- Rust domain model, native Win32 services, responsive egui settings, local JSON and tray lifecycle.
- Chrome native messaging companion for exact URL and selected-tab operations.
- Local CLI and extension/voice-ready contracts.
- No installer, telemetry, clipboard history, automatic paste, macOS/Ubuntu backend, marketplace or speech engine.

Review [Windows QA](docs/WINDOWS-QA.md) for limitations and the distinction between automated and physical-hardware verification. Browser and UAC behavior remains subject to OS restrictions. Download the portable ZIP and verify its SHA256 companion.
