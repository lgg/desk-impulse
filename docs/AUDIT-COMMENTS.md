# Comment audit and remediation

Source review baseline: 4192e373610e307f22c050ea5997f5706bd77905. The previous nine comment blocks were individually reviewed. The runtime diagnostic allowlist and browser-to-HWND geometry matching overstated the guarantees of the implementation. They were replaced, not simply deleted.

| Finding | Remediation and evidence |
| --- | --- |
| Text-prefix diagnostic redaction | Typed diagnostic codes and status-only public projection; test supplies hostile text and private outputs across all statuses. |
| Browser geometry heuristic | Exact extension endpoint/session/tab/window placement, unique monitor-coordinate mapping, verification of resulting bounds; ambiguous target or expired request fails. No native HWND is claimed. |
| Launched process correlation | Compare PID and process birth time from the actual process handle; wait on filtered window events instead of periodically scanning; stop on process exit or cancellation. Delegated launches without verifiable correlation remain partial. |
| Test-only socket parser | Removed; malformed, truncated and oversized frame tests call the production socket parser. |
| Empty JS catches | Explicit enumeration failures and bounded reconnect/error handling; no fall-through that creates a window on arbitrary error. |
| Native calls and stale endpoints | UI invocation uses the cached foreground identity without blocking on its lock; process/endpoint identity checked before networking; bounded descriptor reads; external OS calls remain subject to Windows. |
| UTF-8 snippet back navigation | Reverse navigation uses forward page boundaries, including after edits; regression test. |
| Unsafe contracts | Added precise FFI lifetime/buffer comments, retained necessary clipboard thread-affinity explanation. |
| Strict CI failure | Removed unused multiline helper; strict warnings-as-errors and source-policy checks remain required. |

The five unproblematic or qualified comments (bounded event mailbox, Win32 identity, clipboard ownership and thread affinity, App Paths, authenticated local bridge) describe actual behavior; wording is scoped to the enforced contract. The local token is not an OS-level identity proof.

## Outstanding acceptance and capabilities

- Windows Terminal/delegated process launch: direct process identity is enforced but a delegation without a verifiable handle cannot yet be attributed to an exact native window. No arbitrary foreground/title heuristic is acceptable. Verify a supported deterministic adapter or explicitly retain partial results.
- Browser placement uses Chrome's window ID, not HWND; native-layout workflow steps that require HWND cannot consume this browser result until a supported exact adapter is added. Explicit native window selection remains available. Mixed-DPI mapping must be validated on hardware.
- UAC, driver, clipboard-owner and filesystem calls are external to our control. Worker isolation and bounded application waits are not proof that external calls themselves have hard deadlines. Real Windows interactive stress and resource measurements are outstanding.

Release gate: exact tested source tree; no synthetic success, weakened tests, skipped tests or warning suppression. See AGENTS.md. Do not mark the outstanding acceptance cases closed based solely on hosted CI.

## Post-release audit (v0.1.1 baseline)

Reviewed the source comment blocks and their adjacent implementation. The previous Win32 identity wording still implied more than Windows can guarantee: checks and external mutations are not atomic. Revalidation now occurs before state changes and before reporting verified state, and the module comment records the OS race. GDI drawing must be flushed before reading DIB memory. Hotkey removal and rollback now check actual OS results; incomplete rollback blocks dispatch. Browser inventory no longer opens a fallback after incomplete discovery, and the native host requires a bounded request deadline and rejects wrong/expired replies. The UI inventory icon cache has a hard cardinality cap; public control and inventory errors no longer forward arbitrary raw messages. New tests exercise real transaction logic through a mocked OS boundary and actual response validation. Remaining native hardware and delegated-window acceptance is still open; do not claim those tests ran.

Follow-up adds actual production-path inventory/fallback testing with loopback peers, explicit registration conflict/rollback tests, mandatory extension deadline checks, and explicit no-op workflow diagnostics. v0.1.2 release is contingent on passing CI for the final tree. A push to master can trigger publication-only recovery from a passing matching artifact without a second build.

The hotkey loop also rejects OS messages posted before the latest registration transaction using wrap-safe Windows tick comparisons; an ambiguous same-tick message is discarded. The outer settings transaction blocks dispatch if restoring previously committed bindings fails, including after a disk or startup failure. Workflow results cannot expose a previous output after a repeated action fails. Publication uses a master-push or explicit dispatch path, not two competing merge/close and push jobs.

## Second post-release audit

The prior v0.1.2 candidate passed 55 Rust and 11 JavaScript tests. Reviewed comment guarantees again. Event coalescing bounds event count, not individual payload sizes; wording now accurately scopes that invariant. Effective hotkey pause combines desired pause and registration failure, and queued hotkeys recheck both. Focus returns the observed activated/minimized effect, eliminating a separate racy foreground precheck; failures after a completed selection/launch return typed partial outcomes. Native host registration uses one bounded manifest as the authorization source; it replaces the manifest atomically and revokes legacy ID-file authorization on register/remove, with explicit file removal failures. Hotkey invocation uses cached observed identity rather than a synchronous process query on the clipboard-owner message loop; if history has not observed the window, the foreground context is absent rather than guessed. Settings save refuses to overwrite a primary file when the previous bytes could not be read, and final replacement failures are tested. Physical Windows resource/stress acceptance remains open.

## Third post-release audit

Rechecked all source comment blocks and bypass markers. The registry-theme watcher had no explicit shutdown signal: it now waits for either change or a manual-reset stop event, with a native wait regression. Endpoint descriptors are published atomically, and native-reader overflow fails closed instead of blocking the reader indefinitely. Clipboard clearing followed by a failed SetClipboardData is reported as partial rather than a failure with no known effect. Window scan results recheck PID before publication. Configuration startup no longer treats failed existence checks as missing settings; only two explicit NotFound results permit defaults. Workflow status distinguishes actually completed steps from attempts, and an earlier test expecting partial for an entirely unsuccessful workflow was corrected to require failure (not weakened). Native API side-effect races and interactive acceptance remain outstanding.

## Fourth post-release audit

The prior candidate passed strict Clippy, 64 Rust and 11 JavaScript tests, and packaged portable EXE verification (run 48836832260). Rechecked all 14 Rust/JS source files and their comment blocks; no common bypass markers were found. An unsupported settings schema was previously treated like corruption, allowing an older backup to replace newer data. Startup and save now reject that typed error without changing either file; regression exercises the actual load/save paths. Undo counts confirmed geometry changes even when restoring the previous window state fails. Browser requests carry a private connection-liveness guard at each mutation checkpoint; disconnection rejects subsequent operations, but cannot undo a Chrome API call already issued. Exact tab reads verify the tab ID, and the final result refreshes tab state after the asynchronous window query. Native host does not accept a buffered response once its reader has signaled disconnect. Tests use actual production decision paths with OS/Chrome boundaries mocked where necessary. Physical tests, delegated launch and native browser window identity remain outstanding.

## Fifth post-release audit

Reviewed all 14 Rust/JS files for comment contracts and forbidden markers again, including config, runtime, browser bridge, layout, UI and FFI. Existing portable configuration (including recovery backup) must remain authoritative even when the directory becomes read-only; existing local settings are retained if no portable data exists. The fresh-install write probe uses a random unique name and closes before removal. Export rejects direct or derived backup collisions with live configuration. Backup rotation refuses unsupported or unreadable existing backup data. Explicit profile selection fails if two live endpoints claim the same profile ID, rather than silently choosing one. Corrected stale User Guide browser HWND wording and architecture claims of atomic hotkey updates and verified-only Undo. Added tests for portable storage selection, export collision, future backup and duplicate profile rejection. Native physical acceptance and exact delegated-window correlation remain open.

## Sixth post-release audit

Rechecked all 14 Rust/JS files, comment contracts and forbidden markers. Export reused the settings save/backup rotation path, which could replace an unrelated existing file. Export now stages bounded JSON and uses a Windows atomic move without replace permission; no export backup is created. The same staging implementation is used by normal save. Existing destination bytes and temporary-file cleanup are covered by a native regression. Backup validation now runs even when the primary is missing. Pinned Chrome tab selection requires complete relevant discovery and a unique matching endpoint/session/tab/window identity before any focus mutation; two loopback tests exercise duplicate exact identities and incomplete discovery. Added six regression cases, retained all prior tests. Backup staging cleanup is armed only after successful exclusive creation; a failed create cannot delete another writer's temporary file. The native export tests include destination creation after staging. Physical resource/stress acceptance, delegated Terminal and browser HWND identity remain open.

## Seventh post-release audit — v0.1.3 candidate

The v0.1.2 candidate was not publicly released. Bump all release surfaces to v0.1.3 without publishing an obsolete intermediate artifact. Rechecked 14 Rust/JS files, comments and common bypass markers. Bound the observed HWND generation table (eviction invalidates older identities instead of reusing them); CREATE as well as DESTROY invalidates cached observations. This does not make Win32 observation and mutation atomic. Resolve invocation context with an end-of-resolution expiry check. Keep clipboard startup errors free of raw OS text and reject oversized CLI IDs. Add cache/expiry regressions and version-consistency CI gates. No test suppression. Physical native acceptance, Terminal delegation, exact Chrome HWND workflow integration and actual CPU/RAM/GPU measurements remain open. Further static review has diminishing returns; use targeted fault injection and interactive stress next.

Native and socket framing now serialize through a bounded writer rather than allocating the entire escaped JSON and checking its length afterward. Two regressions exercise exact escaped-byte boundaries and refusal to emit an oversized native frame header or body.

### v0.1.3 candidate verification correction

The first candidate build (run 48841626484) failed with Rust E0382 because the foreground field was moved before the final expiry check. The resolver now takes that field without partially moving its seed; deterministic tests exercise expiry both before and after context resolution and verify a fresh context. CI checks the immutable PR head SHA, rejects formatting drift, and no longer writes formatting commits back to the branch. This removes a source-revision mismatch and permits read-only build permissions. The corrected candidate still requires a successful exact-tree Windows build and native acceptance.

## Targeted reliability audit — v0.1.4 candidate

The Chrome focus operation could focus a window after its selected tab ceased to be active during the window lookup. Replacement also failed to verify the returned active tab ID. Recheck the exact returned identity before focusing, and reject a substituted tab before replacement. Placement now derives bounds from fresh window geometry, including the actual restored normal size, and verifies the returned final bounds rather than a separate earlier read. Full relevant inventory is required before selecting a matching tab, not only before creating a fallback. Added six production-path regressions. Chrome API calls are still not atomic with external changes. Version surfaces are aligned; intermediate commit skips CI by request, and explicit final dispatch can validate master or the audit branch. Physical Windows acceptance, Terminal delegation, exact Chrome HWND integration and resource measurements remain open.

The previous v0.1.3 tree passed full hosted Windows CI (48842657127); it is not evidence for v0.1.4. The 19 browser tests passed in a V8 harness with mocked Chrome and a minimal URL/test/assert adapter; official Node and native Windows checks still require final CI. User-requested deferred-CI merge is an unpublished intermediate audit state, not a release gate waiver.

## Runtime reliability pass — v0.1.5 candidate

The CLI invocation used wall-clock expiry and captured settings revision after native context resolution. All queued actions now carry a monotonic deadline; CLI capture begins before native resolution and snapshots revision first, with another expiry check immediately before engine dispatch. The active CLI reply wait observes shutdown even while its sender is alive. Instance publication follows successful listener thread creation. Socket framing rechecks deadlines after parsing and after the final write; an already issued write cannot be revoked. Added four deterministic runtime regressions, including an expired CLI job through the actual dispatcher. Hosted checks intentionally deferred. Physical acceptance, exact Terminal and Chrome HWND integration, and resource profiling are still outstanding.

## v0.1.6 release audit

Endpoint enumeration formerly discarded all descriptor errors. It now distinguishes a provably exited or replaced process from invalid metadata and unverified process access. Invalid discovery fails closed. Native and browser placement no longer use a failed cursor lookup as a real point at the origin. Master validation can reuse a successful identical-tree artifact after checking its ZIP checksum; PR tests remain strict. Added regression tests; not run on Windows in this pass. The previously documented delegated Terminal and browser HWND constraints remain open until a verifiable native identity contract and real acceptance are available.

## v0.1.7 native workflow pass

Chrome layout no longer depends on a fabricated HWND: exact session/profile/tab/window identity and a verified Chrome display mapping drive normal-window layout directly. Undo uses the original snapshot only for a verified change and checks applied geometry before restoration. Windows Terminal default launch explicitly requests a new window; the documented CLI has no returned HWND, so delegated correlation remains open. See https://learn.microsoft.com/en-us/windows/terminal/command-line-arguments and https://developer.chrome.com/docs/extensions/reference/api/windows. Added production-path regression cases. CI deferred by request.

Further static review preserved the original native-only layout path, added mixed-layout topology rechecks before each mutation and verifies Chrome topology before and after each window update. The 25 browser test cases passed using a mock V8 harness (not Node CLI or real Chrome); Rust and native acceptance remain unexecuted. Unverified browser moves are not included in Undo, and a newer attempted mixed layout cannot leave unrelated older Undo entries active.

## v0.1.8 targeted audit

The previously rejected partial Chrome move now returns a verified identity and observed geometry separately from matched status. Undo records only confirmed changes, checks the original topology and observed bounds, and updates the guard after partial restoration. Missing or unverifiable replies remain explicit failures. Native monitor enumeration fails closed on callback failure or invalid display metadata; DPI must be confirmed before native placement. Published v0.1.7 evidence and current candidate status are reconciled in the documentation. Remote CI deferred by request.

Rechecked affected call sites and added explicit mutation contract versioning, a production Undo record test and browser tests for partial restore retry and rejection of the old operation. Mock V8: 28/28 passed. No remote CI or real Windows tests in this pass.

## v0.1.9 unified Undo audit

The historical v0.1.8 candidate passed hosted CI 48872513254 (127 tests) and publication 48874451947. The next audit fixes replacement of the previous Undo by a failed/no-op batch and recording native windows on failure without observed change. One ordered batch now holds native and Chrome recovery entries and original topology; native recovery requires an acknowledged OS mutation plus a matching live identity and actual state difference. Preflight and postflight are separate observations, not atomic. Guarded partial restoration updates the observed state; missing observations are not converted into success. Current documentation uses the latest-release URL, with immutable version-specific evidence recorded separately. Eight new Rust regression tests, CI deferred by request.

## v0.1.10 checked-snapshot audit

The v0.1.9 release passed 135 automated tests (48879469306) and publication 48880783191. This audit consolidates both native enumeration paths into a checked scanner, propagates failure in selection and launch decisions, resolves all layout coordinates using the same display inventory used by the execution guard, and verifies preserved native state geometry instead of bypassing geometry checks. Four regression cases added. No check suppression. CI deferred by request; physical Windows acceptance remains open.

## v0.1.11 Terminal owner-receipt implementation

The v0.1.10 release passed 139 automated tests and exact-artifact publication. The remaining standard Terminal launch case is implemented using its own console-session root owner rather than choosing an HWND from candidate windows. The helper reports a versioned nonce-bound receipt; the parent independently verifies owner and live identity, excludes pre-existing HWNDs and never guesses after failure. The helper is bundled, bounded and cannot accept remote commands. Custom arguments and explicit paths retain direct identity correlation. A temporary tab is an explicit design tradeoff, and unsupported or non-closing profiles are documented. Final hosted CI and actual interactive acceptance remain outstanding; no test suppression added.
