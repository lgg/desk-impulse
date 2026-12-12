# Windows verification and release gate

## Automated checks

The single Windows x64 workflow requires a tracked Cargo.lock, checks immutable source revision and formatting, then runs strict Clippy with -D warnings, workspace tests (including native Win32 hotkey and window identity checks), JavaScript syntax and browser operation tests, locked release build and executable self-test. A portable ZIP, SHA256 and tested source tree identifier are produced only after checks pass. Publication reuses the tested artifact and rejects a tree mismatch, avoiding a second compilation.

This document does not assert that any run has passed. The authoritative evidence is the linked GitHub Actions run and the published artifact.

## Interactive acceptance checklist (not yet executed)

- Clean Windows 10/11 installation: extracted portable app, light/dark/system appearance, small/large settings, keyboard navigation, tray hide/show, pause/resume, single instance and clean exit.
- Register, reassign and conflict-test hotkeys with two displays and a closed settings window. Confirm no repeating action while held and previous registration retained on conflict.
- Copy Unicode, CRLF, whitespace and multiline code through a snippet shortcut; test busy clipboard, restart, duplicate, delete, import/export and no focus/paste/history side effects.
- Normal/elevated Windows Terminal and Task Manager, UAC rejection, singleton/delegated launch behavior, exact selected HWND, reuse protection, foreground restrictions and cursor placement.
- Mouse, Alt+Tab and taskbar activation history vs Z-order; 2/3/4 columns, 6/8/10 grids, min-size and non-resizable constraints, undo and partial failures.
- Physical dual-display swap both directions, mixed DPI/resolution/orientation, negative origins, work areas, disconnect/reconnect, identical monitors and explicit remapping.
- Chrome unpacked setup, profile selection, exact query/fragment/order match, duplicates, pinned tab closure/restart, replace/new tab/new window, default handler preservation, disconnected bridge and native placement.
- Workflow output handles, cancellation, timeout, failure policy, CLI execution, redacted diagnostics and responsiveness with blocked native actions.
- Confirm true black dark canvas, warm accent, logo, tray and accessibility; capture actual screenshots only after interactive validation.

Hosted Windows is not proof of interactive desktop, physical displays, UAC or installed Chrome. Record actual observed results before closing acceptance issues. No macOS/Linux builds or fake manual evidence.

## Known technical limitations requiring verification

Window foreground restrictions and elevation/UIPI are OS-enforced. Native window correlation refuses ambiguity; Terminal aliases and delegated launches may report a failed correlation despite the external application opening. Chrome placement addresses the extension's exact window ID and refuses an ambiguous display-coordinate mapping; mixed-DPI physical acceptance is still required. Browser outputs do not claim a native HWND. Display device identity depends on Windows reporting a unique active monitor interface. The source does not claim that every graphics driver or virtual-desktop configuration is supported.

## Responsiveness regression gate

The theme watcher uses registry change notifications rather than periodic repaint. The hidden viewport returns before drawing. Active IPC reads have absolute deadlines; cancellation is checked during active browser reads. Browser reconnect attempts are bounded; clicking the extension icon reconnects explicitly. Slow-peer and cancellation tests verify the read path. Physical resource measurements and real UAC/Chrome responsiveness remain to be measured.

Control/action queue saturation and settings revision invalidation are covered by dispatch regressions. Tray-only startup defers inventory loading until the UI is opened.

Third-pass regressions cover 10,000-event backpressure, duplicate inventory submissions and native registry persistence. Verify idle CPU and private working set on real hardware, including a stalled external app and Chrome disconnect; the hosted suite does not measure those conditions.

Fourth pass: check cancellation during window placement/focus, shutdown with queued hotkeys and a connected IPC client, and clipboard ownership transfer to/from other apps. Automated tests cover the shutdown flag and the private clipboard owner message loop; physical clipboard contention remains manual.

Fifth pass: test save-in-progress quit, repeated refresh, browser native pipe failure, and short IPC calls during long CLI execution. Bounded serialization and overlapping browser operations have automated regressions. Clippy warnings are errors in the new gate.

Sixth pass: verify large Unicode snippets with page navigation, exact clipboard copy and import/export; test 1,000 actions/snippets, filtering and scrolling. Automated headless egui frames, shared-string and concurrent mailbox tests do not substitute for real native window/GPU measurement.

Comment audit gate: verify that exact browser placement does not touch another window, that ambiguous mapping and stale sessions fail before mutation, and that raw OS/bridge data does not enter action diagnostics. Verify Terminal delegated launch separately; no PID heuristic is permitted. Automated tests cover the production IPC reader, diagnostic redaction, Unicode navigation, expired browser requests and display mapping.

Post-release follow-up: inject hotkey removal and rollback failures, verify dispatch blocks after incomplete rollback, check window identity before and after state changes, confirm GDI icon rendering, and simulate missing browser profile responses. Physical Win32 and mixed-DPI acceptance remains separate.

Second post-release audit: verify UI reports registration blocked after rollback or message-loop failure, including already queued hotkeys; toggle with a concurrent focus change and verify no restore occurs after a successful minimize; verify registration upgrade/unregister and native-host reconnect using the single manifest. Inject backup and final replacement failures. When the foreground event has not yet been observed, the shortcut must fail safely instead of selecting another window.

Third post-release audit: exercise stopping the theme watcher with no theme changes; verify concurrent instance/browser discovery never reads a partially written descriptor; test clipboard clearing followed by write rejection, and config startup with unreadable or corrupt files. Verify workflows with no completed steps report failure rather than partial success.

Fourth post-release audit: preserve newer-schema settings and older backup on downgrade; disconnect the native host during browser discovery and verify no subsequent Chrome mutation; verify actual active tab at completion and retry Undo after state restoration failure.

Fifth post-release audit: test portable directory becoming read-only, existing local data after permission changes, export path and backup collisions, future-schema backup preservation and duplicate browser profile IDs. No silent storage switching or ambiguous explicit profile selection.

Sixth post-release audit: exercise export to an existing unrelated file (including a concurrent destination creation), confirm no backup or staging file remains; reject duplicate and incomplete pinned Chrome identity before focus mutation.

Seventh post-release audit: stress repeated HWND creation/destruction and cache rollover; ensure old session pins cannot select a newly observed window. Verify queued invocation expiration after slow context resolution, CLI invalid ID handling, and actual v0.1.3 version alignment. Test on a physical Windows machine before claiming real resource or responsiveness guarantees.

Targeted reliability pass (v0.1.4): simulate a tab switching during window lookup, substituted tab ID, an incomplete inventory containing a candidate, display-discovery resize, restored normal bounds and rejected final geometry. Tests exercise the actual browser dispatcher and loopback inventory path. The final manual validation may be dispatched on master or the audit branch; publishing still requires the exact tested source tree. No physical Windows acceptance is implied.

For the explicitly requested deferred-CI audit cycle, merge commits may skip CI and remain unpublished. After the last audit, dispatch Windows x64 Portable on master with publish=false; once that exact tree passes, dispatch publish=true to reuse the artifact without rebuilding. Do not treat an untested merged candidate as a release.

Runtime reliability pass (v0.1.5): change the wall clock while a CLI action is queued; delay context resolution and ensure no expired request is dispatched; change settings during CLI capture; quit with a pending CLI reply; check the instance descriptor is not published after listener thread creation failure. Automated monotonic boundary and CLI response tests complement physical acceptance. No native stress results are claimed.

## v0.1.6 audit candidate

The published v0.1.5 tag points to master 754a7b194ed1b1581ea500d0ba46126b5c1e538e; final CI 48846205522 passed 88 Rust and 19 JavaScript tests, and publication run 48852039307 succeeded. The new candidate is not yet validated. Regressions cover invalid endpoint descriptors, proven stale process identity, cursor lookup failure and explicit-target placement. On master, an existing artifact can be promoted without rebuilding only when its tested tree matches and its ZIP checksum verifies; otherwise run the full unchanged gate. PR validation is retained. The artifact retains the original tested commit ID; tree equality is the promotion invariant. Physical multi-monitor, UAC, actual Chrome and resource measurements are still pending. Delegated Terminal launch and exact Chrome native HWND output are unresolved functionality, not completed by this audit.

Artifact reuse also checks the successful run's head tree and the original tested commit's tree through GitHub before accepting the stored ZIP/checksum. The exact-tree reuse branch must be exercised separately from the fresh-build branch before claiming the new deduplication behavior has been verified.

## v0.1.7 workflow candidate

Validate native and exact Chrome outputs in an ordered two-column workflow, duplicate tab outputs of one Chrome window, no foreground requirement for layout, stale/changed tab and session, ambiguous display mapping, mixed DPI, refused geometry, normal-window precondition and Undo after layout. Undo must refuse external geometry changes. Test default Windows Terminal launch when windowingBehavior would otherwise attach to an existing window, custom arguments, normal/elevated direct and delegated launches; a delegated launch remains partial without an exact native identity. No physical Windows tests or final CI run are claimed for this candidate.

Candidate static regression evidence: 25 browser test cases passed in a V8 harness with mocked Chrome and a minimal Node assertion/URL adapter, including five new workflow tests. Four new Rust tests cover default Terminal launch arguments, mixed output ordering/deduplication, topology and loopback endpoint identity; not executed on Windows. The native/Chrome mixed workflow still needs a real two-window acceptance run. The remaining delegated Terminal acceptance is specifically: launch while another Terminal process is active, verify ownership without title, timing, position or foreground heuristics, then move exactly that window. If ownership cannot be established, the partial result is intentional.

## Historical v0.1.7 and v0.1.8 release evidence

The earlier candidate entries are historical checkpoints. v0.1.7 was published on 2026-12-11 at commit 3ba7ce0cb3f78114ba7fb4d1417f919145e8bcfa: CI run 48862286292 passed 96 Rust and 25 JavaScript tests (121 total), strict formatting/Clippy, release build and package self-tests; publication run 48864598467 reused the exact artifact. See https://github.com/lgg/desk-impulse/releases/tag/v0.1.7. v0.1.8 was subsequently validated and published (see evidence below). Regressions cover partial browser geometry and safe restoration, post-update mapping failure, incomplete native display scan and invalid DPI. Physical Windows multi-monitor, UAC, actual Chrome and delegated Terminal acceptance remain open. After completing code, validate the exact master revision once; publish only its verified artifact.

Static candidate verification: all 28 browser tests passed in a V8 harness with mocked Chrome and a minimal Node assertion/URL adapter, including three new cases and a strengthened partial-geometry case. Three new Rust tests exercise the production partial Undo record constructor, DPI validation and inventory rejection. At that historical checkpoint, Rust formatting/Clippy/tests, official Node tests and build were pending; the subsequent CI completed them. Actual Windows acceptance remains open. The versioned layout_set_v2 protocol refuses older mutation requests before changing any window. Both companion and native host should be updated together.

Published v0.1.8: exact master/tag a0332f0180a5348639c8271124fc991a9db34036, CI 48872513254 (99 Rust + 28 JavaScript tests, strict formatting/Clippy, release build and package verification), publication 48874451947. [Release](https://github.com/lgg/desk-impulse/releases/tag/v0.1.8).

## Unified Undo regression acceptance

Exercise no-op and failed native/Chrome/mixed layouts after a successful batch, confirmed partial native moves and state-only changes, external geometry changes or reused HWND before Undo, missing post-operation identity, failed preflight before any acknowledged OS mutation, partial restore and guarded retry. Confirm mixed entries restore in reverse order, original topology is enforced, and no unconfirmed mutation replaces the earlier recovery batch. The eight added Rust tests exercise production state/receipt decisions with injected observations; run the exact-source CI and actual interactive Windows acceptance before claiming validation. [Current release and asset status](https://github.com/lgg/desk-impulse/releases/latest) is maintained by GitHub; these sections record historical evidence, not live release status.

## Published v0.1.9 evidence and checked snapshot acceptance

Published v0.1.9: exact tested master/tag 3c9d008312849fc47588f1e6c698d1253e5d045d, CI 48879469306 (107 Rust and 28 JavaScript tests, strict fmt/Clippy, portable build and self-test), publication 48880783191 reused the verified artifact. [Release](https://github.com/lgg/desk-impulse/releases/tag/v0.1.9).

For the checked-snapshot audit, four new Rust regression tests exercise production scan completion, placement geometry, target lookup and preserved window geometry verification. The existing topology regression also covers DPI changes and duplicate displays. Interactive acceptance: force enumeration failure or monitor changes before planning and between moves, ensure no fallback launch from an incomplete scan; transfer and swap normal, minimized and maximized windows with different work areas, negative coordinates and scaling; verify restored outer rectangle, destination, window state, non-resizable fit and guarded Undo. Distinguish eligibility exclusions and accessibility limits from enumeration failure. Actual interactive acceptance remains open. See GitHub Actions and Releases for exact revision validation and publication.

## Published v0.1.10 evidence and Terminal owner-receipt acceptance

Published v0.1.10: exact tested master/tag 6afd9b0b6c600faf8f55b5b78a4a57c967feb95a, [CI 48887436989](https://github.com/lgg/desk-impulse/actions/runs/48887436989) (111 Rust and 28 JavaScript tests), [publication 48889282600](https://github.com/lgg/desk-impulse/actions/runs/48889282600). Earlier candidate notes are historical checkpoints. Current release availability is maintained by GitHub.

For v0.1.11 test the default Terminal recipe on Windows 10/11 with actual stable and available preview Terminal versions. Test no prior Terminal, several existing windows in one process, separate normal/elevated hosts, background Terminal, always-new and reuse, launch delegation, profile elevation and UAC denial, custom arguments and explicit paths, paths containing spaces, non-closing profile, helper missing or version mismatch, cancelled/expired receipt, wrong or reused HWND, closing/moving the probe, simultaneous unrelated window creation and one shortcut launching Terminal + Chrome then arranging the exact returned windows. Verify requested elevation, no movement of existing windows, no settings changes, no listener after completion, correct default shell, focus and temporary-tab behavior. If the owner relation is unsupported, verify a safe partial outcome without a window output. The new automated tests exercise the production receipt matching, transport and direct correlation logic with external observations injected; they do not prove interactive behavior. The final CI must compile both executables and verify both versions in the extracted ZIP. Issue #29 owns actual manual evidence.


Audit candidate v0.1.12: exercise same-user normal CLI and browser host, lower/higher-integrity and other-user requests, restricted tokens, separate Windows sessions, wrong endpoint process identity and peer disconnection. Verify elevated desktop startup is refused but explicit UAC launch still works. Test the default Terminal tab with a non-default directory and explicit paths without injected arguments; test Chrome window creation when the active tab changes immediately. Exercise clipboard close failure and WS_EX_TOOLWINDOW restoration with taskbars at the top/left; delete a shortcut while its recorder is open. No manual results have been recorded.

Recovered audit findings 15–20: test monitor changes after placement, workflows with failing excess outputs beyond the selected count, all output dependency deletion paths, crashed Chrome host descriptors and live replacements, accepted ShellExecuteEx without a process handle, and disconnected/renamed display rebinding targets. No native results claimed.

CCD acceptance: compare active physical target device paths on Windows 10/11, clone mode, unplug/replug, identical models, remote/virtual display and changed device interface path. Named targeting requires one available physical target mapped to a unique GDI source; unsupported/ambiguous mappings are session-only. Do not silently migrate old IDs.

Audit candidate v0.1.13: repeat the above acceptance on the named-pipe transport. Verify same-user normal CLI and Chrome requests, wrong PID/birth, lower/higher integrity, restricted/AppContainer, different logon/session and remote-client rejection; disconnect mid-frame, timeout then reuse, shutdown during pending accept/read/write. Verify the supported registered alias and explicit package paths, first user tab selected and unique temporary helper, helper-only window, UIA unavailable, changed tabs, known profile elevation conflict, UAC linked token and denial, no unintended movement. Old native hosts must be restarted; there is no TCP fallback. Physical Windows acceptance remains #29.

## Independent audit #33 (A01–A11)

- A01: install Stable and Preview/Canary concurrently; switch the enabled wt alias, verify the exact chosen host and settings family for reuse/new/custom launch; test malformed/unknown alias metadata and explicit registered paths. Alias payload parsing is covered by an automated regression; actual installed package behavior is manual.
- A02: start in two Windows sessions/logons of the same account, then try two accounts sharing one portable directory; confirm only one settings writer, no cross-logon IPC, and lock release after normal/crash exit. Exclusive file handle regression runs on Windows. Do not mix older builds during this test.
- A03–A04: disconnect after a verified reply and before ACK; verify observed result persists. Close a pipe client before ConnectNamedPipe is armed, repeat rapid connect/disconnect and then complete a valid read. Confirm real Chrome and CLI reconnect on Windows.
- A06–A08: request fewer outputs than configured (late missing, duplicate and filtered outputs); include/exclude minimized Chrome, reject unsupported included states without moving; change browser state or display mapping during smart placement, and check mixed-DPI native topology changes.
- A09–A11: fail a refresh after success, confirm list becomes unavailable; change topology and draft during rebind, ensure only matching fresh request can commit; save forward/invalid producer references and valid conditional prior producers; change layout mode and remove inactive former producers.
- Additional manual investigation: minimized-from-maximized restore behavior across transfer/swap/Undo remains #29, not claimed fixed by #33.

Pre-CI independent evidence for the code candidate: 33/33 core Rust tests in the Rust Playground (source modules assembled as a single test crate) and 31/31 Chrome mock-API tests in a BrowserOS Chromium harness. Native tests, strict Clippy and portable packaging are gated by final Windows CI. These prechecks are not native acceptance.

## Independent control audit #35 (A12–A23)

- A12–A16: preserve unreadable, newer-schema and semantically invalid settings and backups; recover only from valid backup for missing/invalid JSON primary; test explicit and automatic read-only modes, competing lock, stale success/failure scan and rebind generations, cyclic and standalone workflow dependencies and valid conditional producers.
- A13/A20/A23: test unpackaged and registered Terminal, two different applications with the same executable filename, App Paths, direct/elevated launch and denied foreground activation after a verified restoration; verify no guessed or unrelated window is moved.
- A17/A18: disconnect before and after a Chrome mutation, lose the observation reply, retry observation and Undo after reconnect; verify rejected/observed/unknown effects, no replay, unchanged guard and topology changes during mixed layout and restoration.
- A19: inject manifest stage/replacement, registry write/verification, rollback and unregister failures; verify actual manifest bytes, registry value, effective authorization and actionable repair diagnostics.
- A21/A22: move the foreground window between capture and execution, change topology during capture/identify/Undo, reorder monitor enumeration, and confirm the overlay numbers follow the UI snapshot rather than a fresh enumeration.

Automated regressions are in the source; final Windows compile, strict lint, test and package checks must pass on the exact candidate tree. Interactive Windows/Chrome/UAC and real monitor acceptance remain pending in #29; no physical results are claimed.

## v0.1.14 candidate validation additions

Before merging, run the final locked Windows x64 workflow, including formatting, Clippy, RustSec, instrumented Rust tests, Node tests with coverage and Portable archive verification. Record actual coverage, advisory findings and exact artifact/tree identity. Exercise external edits during save, dirty import and failed import, observer loss, mixed-DPI overlays, disappearing/reused windows, uncertain Undo, cancellation during Chrome preflight and after mutation, large paged inventories, NTFS case-sensitive directories, and preset transitions. Verify release-resume behavior with mocked or isolated release state; do not publish a release as part of audit remediation. Physical acceptance remains tracked separately. No new test or coverage result is asserted here.

For the dependency gate, inspect both the complete scanner JSON and the target-resolved classification, including build and dev dependencies. Preserve diagnostic artifacts even when validation fails. Review maintenance advisories individually; a lockfile name match alone is not proof of Windows reachability. Verify CLI large-inventory cancellation/deadline and case-sensitive executable identity on Windows. The source-level regression fixtures do not replace physical acceptance.

## Stable download filenames (v0.1.14 onward)

The ZIP and SHA256 assets are named `DeskImpulse-windows-x64-portable.zip` and `DeskImpulse-windows-x64-portable.zip.sha256` in packaging, artifact reuse and publication. Check the archive name in the SHA256 companion. After explicit publication, verify the release is stable, the latest API returns the same release ID/tag, both assets match their tested hashes, and the permanent [ZIP](https://github.com/lgg/desk-impulse/releases/latest/download/DeskImpulse-windows-x64-portable.zip) and [SHA256](https://github.com/lgg/desk-impulse/releases/latest/download/DeskImpulse-windows-x64-portable.zip.sha256) links download the matching pair. Existing releases retain historical names; direct latest downloads begin working with the first publication using the stable names.

## v0.1.15 redesign acceptance (pending interactive verification)

- Inspect all seven pages, all ten action editors, dialogs, popups and long text in light/dark/system themes at 100%, 150% and 200% scaling.
- Confirm title bar drag, double-click maximize/restore, minimize, resize, close-to-tray and tray reopen.
- Verify tray Quit from visible, hidden and minimized states; clean exit must remove the process and icon, dirty exit must prompt; Save and quit must await successful persistence, discard and cancel must behave distinctly.
- Verify accepted/rejected async operations, refresh spinners, disabled states, shortcut recording, Chrome setup, import/export and all links.
- Check keyboard navigation and readable contrast. Do not equate passing automated tests with visual acceptance.

Automated redesign regressions exercise all ten action editors at narrow/wide sizes and both themes, navigation identities, control-completion coalescing and hidden-window wake delivery. These are not a substitute for inspecting rendered pixels or invoking the actual tray menu on Windows.
