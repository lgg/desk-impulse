# Audit #37 — v0.1.14 implementation ledger

Baseline: `bad466013de571ca2ee8d7c0c9b30a5dbb4c63bb`. All 34 issue items remain open pending validation. The rows below identify candidate implementation changes, not verified closures. No CI or release has been launched for this branch. Rust formatting/compilation and final Windows validation remain pending; actual coverage and dependency advisory results are not yet available. Some regression scenarios still need implementation or execution.

| ID | Candidate implementation | Evidence still required |
|---|---|---|
| A24 | Strict unknown-field decoding | Compatibility fixtures |
| A25 | Uncertain native Undo evidence | Native late-completion scenarios |
| A26 | Typed workflow diagnostic preservation | Continued failure and cancellation regressions |
| A27 | Bounded CLI pages and revision check | End-to-end large inventory |
| A28 | Captured Chrome monitor validation | Mixed-DPI scenario |
| A29 | Tracked browser mutation phases | Transport and post-mutation cases |
| A30 | Portable documentation paths | Extracted archive verification |
| A31 | Primary/backup revision guard | External edits at save boundaries; residual race documented |
| A32 | Recursive duplicate-key detection | Nested and schema duplicate fixtures |
| A33 | Dirty import confirmation | UI state-machine and failure cases |
| A34 | Name-search cache | Large dataset UI tests |
| A35 | Pinned supported Rust toolchain | Locked build; exact lowest compatible version not established |
| A36 | RustSec audit gate | Actual advisory review and parent dependency assessment |
| A37 | Instrumented test and coverage gate | Actual baseline and remaining UI scenario tests |
| A38 | Observer loss invalidates identities | Native observer shutdown and reuse |
| A39 | Transfer anchor checked against group snapshot | Changed-anchor regression |
| A40 | Observe already-restored state | Native and browser repeat Undo |
| A41 | Verify overlay positioning | Native positioning failure |
| A42 | Verify effective DPI awareness | Windows startup and mixed DPI |
| A43 | Reconstruct icon alpha | Mask and partial alpha cases |
| A44 | Request-scoped cancellation | Disconnect during preflight and after issuance |
| A45 | Public numeric summaries | Workflow and CLI projection |
| A46 | Unsupported external trigger label | Import and effective-state check |
| A47 | Provider pre-invoke control check | Cancelled validation test |
| A48 | Nonzero fatal GUI exit | Executable smoke case |
| A49 | Pinned-tab policy validation and editor transition | Legacy contradictory settings preserved for repair |
| A50 | Virtualized argument/output rows and launch limits | Large data editor regression |
| A51 | Explicit preset parameter choice | UI preserve/reset/cancel cases |
| A52 | Draft reconciliation and asset verification | Mocked publication failures |
| A53 | Updated Chrome placement help | Locale/help review |
| A54 | Lossless filesystem-aware executable comparison | Case-sensitive Windows paths |
| A55 | Grid capacity validation | Invalid and exact capacity fixtures |
| A56 | Bounded Chrome snapshot pages | Unicode/oversize and consistency cases |
| A57 | Full Run command UTF-16 limit | Boundary tests |

Do not merge until the code is complete, formatted, and the final strict gate succeeds. Physical Windows acceptance is separate (#29). Do not publish a release under this audit request.

## Continuation checkpoint

The follow-up implementation adds revision-aware import confirmation, a normalized
search cache, lossless draft export, explicit inactive external triggers, bounded
paged inventory snapshots, request-phase decoding, stronger native identity and
Undo evidence, monitor/overlay prerequisite tests, preset-choice tests, fatal-exit
tests, and deduplicated dependency validation without rewriting stored output
references. Release reconciliation now has isolated failure-path tests.

Observed in a standalone JavaScript fixture harness: all 43 browser scenarios and
all 5 release-reconciliation scenarios passed. The harness executes the fetched
JavaScript with mocked Chrome and Node interfaces; this is not a native Node
coverage run, Windows integration test, or release publication.

The Windows gate is configured to collect Rust line coverage, JavaScript coverage,
RustSec output, and a locked Windows dependency tree, while retaining strict format
and Clippy checks. The `paste` dependency is known to have a maintenance advisory
(RUSTSEC-2024-0436); upgrading its AccessKit/eframe parents requires compatibility
testing. Accessibility is not disabled and advisory checks are not suppressed.
The pinned supported toolchain is not a demonstrated minimum Rust version.

Remaining gate prerequisites: real rustfmt, locked Rust compilation and regression
tests, inspection of current target dependency audit results, and remaining native
and UI integration scenarios from the table. No actual coverage percentages have
been measured. Neither a CI run nor a merge nor a release was initiated at this
checkpoint. The issue remains open; a passing isolated JavaScript harness does not
close the Rust/Windows findings.
