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

## Follow-up — remaining diagnostics and final gate

Changes after `22c5d67` exercise continued workflow failures and cancellation
without losing earlier safe effects (A26/A45); distinguish uncertain browser
mutations from known rejection (A29); preserve unrelated Windows Run registry
edits during failed settings transactions (A31/A57); prevent persisting a
placeholder shortcut during recording (A33); exercise the real CLI page producer
and consumer with Unicode, bad offsets, revisions and a global deadline (A27);
and test case-sensitive and unrepresentable image identity (A54).

Dependency preflight: the tracked lockfile contains 446 package records.
The RustSec advisory-db tree contains 76 advisories whose package name occurs in
that lockfile; name matches are not vulnerability counts. The targeted
version comparison verified that locked anyhow 1.0.105, serde_json 1.0.157,
url 2.5.9, bytes 1.12.2, event-listener 5.4.2, memmap2 0.9.12,
rand 0.8.8, tokio 1.54.1 and webbrowser 1.2.8 satisfy the inspected fixes,
and arrayref 0.3.9 is outside the inspected compromised version.
This is not a comprehensive execution of RustSec.

The lockfile contains quick-xml 0.30.0 (via zbus_xml 4.0.0), affected
by RUSTSEC-2026-0194 and RUSTSEC-2026-0195; quick-xml 0.41.0
satisfies both fixes. The D-Bus dependency chain suggests a non-Windows
path, but the actual Windows resolution must confirm it. Do not ignore
these advisories globally. The gate retains the scanner report and a
separate classification based on Cargo's locked target-filtered metadata,
including build and dev dependencies. A vulnerability, unsoundness or yanked
dependency in the reachable target graph blocks validation. Maintenance
warnings are retained for review; they are not described as fixed.

In addition to paste (RUSTSEC-2024-0436), rustybuzz (RUSTSEC-2026-0206)
and ttf-parser (RUSTSEC-2026-0192) have unmaintained advisories with no
patched versions. The current build chain includes resvg/usvg and the
AccessKit UI dependency. Do not remove accessibility or change the rendering
stack merely to conceal warnings; parent upgrades need a separately verified
locked dependency resolution and native regression testing.

Four new audit-classification fixture scenarios passed in an isolated
JavaScript harness. It is not a real cargo-audit run. The previously passing
43 browser and 5 release scenarios were not rerun here. The candidate still
requires actual rustfmt, Clippy, locked Rust tests, measured coverage and the
Windows build. The native toolchain is unavailable in the current environment,
and no CI, merge or publication was initiated.
