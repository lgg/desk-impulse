# v0.1.1 source audit

Baseline: v0.1.0. Reviewed domain schema, workflow dispatch, configuration, layout math, Windows backend, runtime/hotkeys, UI, native browser host, extension and release workflow against S01–S17.

| Scope | Findings and corrective work | Evidence |
| --- | --- | --- |
| S01/S08 | Registration ID rollover, unavailable event hook, queued paused shortcut, recording cancellation | Native RegisterHotKey conflict/release test; manual global activation remains |
| S02–S05 | Normal Chrome App Paths resolution, toggle placement regression, verification of activation and bounded window positioning, cursor outside destination | Actual Win32 window identity regression; mixed-DPI/UAC and delegated Terminal correlation remain |
| S06–S07 | Stale native reply, focus verification, duplicate connection, pinned identity validation, newly created vs existing window | Node browser API mock tests and real protocol framing tests; actual installed Chrome remains |
| S09–S11 | Integer overflow, unstable display IDs, invalid target and size, selection/layout bounds | Geometry non-overlap across 1–64 windows and invalid input tests; real physical displays remain |
| S12 | Cancellation immediately before clipboard mutation, snippet persistence/validation | Unicode serialization regression; native clipboard interaction remains |
| S13/S16 | Late success and cancelled action, failed output leakage, previous-step condition, invalid output targets | Workflow failure, cancellation, timeout, provider and trigger tests |
| S14/S15 | Save completion could overwrite newer edits, rollback failure hidden, file size race, stale temp files | Config recovery and failure injection; interactive UI/tray remains |
| S17 | Version consistency, checked revision, new release without rebuilding after merge | Windows workflow and published artifact |

No ignored tests, fake-success placeholders, TODO/FIXME/HACK annotations or continue-on-error settings were found in baseline application source and workflow. The previous narrow test suite was insufficient to prove interactive acceptance; new tests assert failure paths and real OS API behavior where feasible. Clippy correctness is a minimum gate, not evidence that all style lints pass. A source audit and hosted tests do not establish that all real-world native scenarios work. In particular Terminal delegated launch identification is deliberately conservative; it reports partial instead of moving a potentially unrelated HWND. Physical display/UAC/actual Chrome and UI acceptance issues remain open.
