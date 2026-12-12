# Architecture and implementation contracts

## Boundaries

Rust workspace with portable domain core and target-specific adapters. Choose UI toolkit via a short ADR before implementation (Windows 10 support, actual responsive UI, accessibility, macOS compatibility, packaging footprint). No Electron. Proposed logical crates/modules: core, config, platform, platform-windows, app-ui, browser-bridge, integration-protocol; implementation may consolidate modules while retaining boundaries. OS-dependent code uses target cfg and capability checks. macOS/Ubuntu are unsupported for now, with explicit errors; do not build dummy native backends or add CI jobs.

```text
Hotkey | CLI | future voice | future external trigger
                  |
            Trigger dispatcher
                  |
           Invocation context
                  |
    Action engine / workflow executor
       |          |        |       |
     Apps     Windows   Browser  Clipboard
       |          |        |       |
          platform / provider contracts
                  |
        Windows backend (MVP)
```

## Contracts

- TriggerSpec: stable ID, kind, hotkey or other trigger settings, enabled state, target action ID.
- InvocationContext: timestamp, cursor physical coordinates, foreground window identity (handle + PID + process start), cursor/foreground display identity, DPI and work area, source. Snapshot immediately on trigger; UI must not change foreground first.
- ActionSpec: versioned tagged typed action, stable ID, parameters validated against provider metadata; conditions and workflow edges.
- ActionOutcome: success/partial/failed/unsupported/cancelled/timeout plus typed output handles, safe diagnostics. Do not equate dispatch with completed native action.
- ProviderDescriptor: namespace, stable action IDs, version, parameter schema, capabilities, permissions. Registry supports built-in adapters first; future out-of-process extensions use versioned IPC, explicit trust, capability negotiation and validated inputs.
- CommandIntent: typed action alias/ID and parameters, independent of voice recognition. Resolve ambiguity explicitly, confirm risky actions where appropriate. Voice/ASR providers later consume this contract; no mic or model in MVP.

## Windows backend

RegisterHotKey with no-repeat and checked registration/rollback transactions; Windows does not provide an atomic multi-hotkey update. No low-level input logging. EVENT_SYSTEM_FOREGROUND event hook for actual window recency; Z-order only as distinct fallback/rule. Enumerate top-level windows with stable live identity and filters; distinguish desktop visibility, own UI, shell, elevation and minimized state. Avoid unbounded polling. QueryDisplayConfig or appropriate system APIs for display identity; use per-monitor DPI-aware geometry, physical screen coordinates and work area. For display swaps capture both groups before moves; clamp and preserve relative position/state; Undo retains original and observed snapshots only for acknowledged native mutations followed by a confirmed change to the same window identity. Failed or unchanged attempts do not replace the previous batch.

Launch and focus with native OS APIs; new-window correlation is bounded and based on pre/post snapshots plus event/process identity. A failed or ambiguous match must not manipulate unrelated windows. Normal process stays normal; explicit UAC for elevation; restricted authenticated helper only if required. No arbitrary privileged IPC or elevation bypass.

## Browser bridge

Default opening uses system URL handler. Advanced Chromium operations use a minimal companion extension and native messaging or an equivalently secure supported channel. Local, authenticated and validated communication; package/setup/remove host registration explicitly. Preserve exact URL query/fragment semantics, document canonicalization, avoid title heuristics; deterministic duplicates and optional profile targeting. Never expose a public debugging port. Handle disconnected bridge gracefully.

## Clipboard snippets

First-class ActionSpec CopySnippet references a stable snippet ID. Platform clipboard API writes Unicode text only on explicit action; preserve configured multiline text/whitespace, handle contention with bounded retry, never auto-paste, read historical clipboard, monitor changes, or log snippet contents. Local persistence and explicit export notice.

## UI and persistence

UI owns presentation only; worker tasks execute native calls, scans, browser waits, file writes and clipboard retries. Bounded async execution, cancellation, no locks held across UI callbacks. Theme system/light/dark, dark background #000, warm accent #D97742/#FFB272, contrast-safe neutral text. Shared reusable components, responsive spacing, locale JSON (English only), accessible keyboard handling. Config schema migrations and atomic replace, backup/recovery, local portable location with documented writable fallback for fresh installs; never silently switch away from existing settings or a recovery backup. Single instance + tray lifecycle. Local-only diagnostics redact sensitive content.

## Future extensions

Document a release manifest shape (provider ID, version, protocol range, OS/arch artifact, checksum, declared capabilities) and safe installation/update/rollback boundaries. Do not auto-load arbitrary DLLs, implement marketplace/updater, or promise compatibility without validation. Example built-in/local adapter and mock non-keyboard trigger demonstrate extensibility.

## Test and release

Unit tests for pure rules, geometry, display mapping, identity, exact URL, clipboard payload, workflows and config. Windows integration/smoke tests as feasible, manual physical multi-monitor/UAC/browser checklist. Final GitHub-hosted Windows x64 only, no macOS/Linux CI, release portable ZIP and SHA256. A new platform requires native implementation and validation, not just another runner.

Browser placement uses the exact Chrome extension session, tab and window ID on the original authenticated endpoint. It maps Win32 display geometry to Chrome display coordinates only when the mapping is unique, and checks the requested bounds after mutation. No browser-to-HWND mapping is inferred from coordinates or focus. Browser workflow outputs contain the typed tab identity but no native HWND unless a future verified platform contract provides one. Native window operations requiring that HWND reject the missing output. Direct application correlation uses process birth time and window-change notifications; delegated launches without a verifiable process identity are partial, never attributed to unrelated windows.

Mixed workflow layout uses an ordered typed LayoutWindow list (native WindowId or exact Chrome TabId). The Chrome adapter snapshots normal windows on a uniquely mapped display, checks expected bounds immediately before changing the exact browser window ID, and verifies the returned identity and geometry. No native Chrome HWND is inferred. Native Chrome output mixed with companion Chrome output is rejected rather than risking duplicate layout. Original layout snapshots require normal, non-spanning browser windows and unique display mapping. Verified or confirmed partial moves can be undone only while the same tab, window, session, observed geometry and native topology remain valid. Windows Terminal's documented --window new option is used for the default empty-argument recipe; delegation can still prevent an exact HWND result. Custom argument lists are preserved.

The v0.1.8 layout mutation response separates exact observed browser identity/bounds from the matched flag. A confirmed partial move records its original and observed geometry for guarded Undo, but does not publish a successful workflow output. Partial restoration updates the observed bounds for another guarded attempt. A lost response retains an uncertain recovery entry, not authorization to move a window. A fresh exact snapshot can resolve it only as already restored or matching a verified retry guard. Native display enumeration returns a Result, rejects partial scans and requires confirmed DPI; no synthetic 96-DPI fallback is used for placement.

The changed mutation contract uses a separate layout_set_v2 operation. A mismatched desktop/native host/companion version rejects the unsupported mutation before moving a window; it cannot silently discard the new recovery contract.

## Guarded layout Undo

One in-memory batch owns the ordered native and Chrome recovery entries plus the original native display topology. Commit only a nonempty batch of confirmed changes or uncertain browser effects, independently of whether every requested layout cell matched. Before a native move, re-read exact HWND/process/generation, geometry, display and window state; compare with the planned snapshot. After an acknowledged Win32 mutation, re-read the same identity and record only changed state. A failed native preflight, missing native post-mutation snapshot or reused identity cannot authorize a native recovery mutation. Chrome uses a tracked versioned mutation receipt distinguishing rejection, observed bounds and uncertain effects. Unknown transport outcomes are retained but are not permission to move unverified geometry. Undo walks the batch in reverse, checks topology and the last observed state, removes only fully restored entries, and updates the guard after confirmed partial restoration. Unknown or externally changed state remains unverified and is never guessed. Win32 identity/geometry checks are not atomic with the mutation, and asynchronous OS operations or lost replies may leave effects that cannot be safely undone.

## Checked window and display snapshots

Both full and PID-filtered window inventories share the checked EnumWindows scanner. A failed enumeration rejects its partial list; callers must propagate failure before deciding uniqueness, starting a fallback launch, or publishing inventory. Eligible windows are still subject to the existing visibility and accessibility rules; successful enumeration is not proof that every desktop window is accessible. Arrange, Transfer and Swap resolve every target against a single checked display inventory, calculate coordinates from it and pass that exact inventory into execution and Undo. Recheck topology before mutation, after native and browser placement, and after Undo; no system snapshot or cross-process operation is atomic. Native preserved minimized/maximized geometry uses the outer restored rectangle (workspace coordinates converted to screen coordinates), including Undo; normal layout uses visible bounds. Both final geometry and destination display must match; state alone cannot establish success.

## Terminal delegated-launch identity

The supported standard Terminal recipe (registered per-user App Execution Alias or an exact registered stable/preview/Canary package image, no custom arguments) requests a new window with the default profile and a temporary helper tab. The helper observes its console owner relation and uses UI Automation on that exact HWND to verify two tabs, a selected non-helper first tab and a unique named second helper tab. It rechecks the same UIA elements and owner during the bounded receipt/acknowledgement handshake. The desktop independently verifies owner/class/HWND/PID/process birth, pre-launch handle exclusion, package path, privilege and session. Known default-profile elevation conflicts are rejected before normal launch; explicit elevation requires the high token linked to the desktop's normal token. Settings and custom arguments are not modified. Other executable paths and arbitrary custom arguments retain direct process correlation. Unsupported or ambiguous delegation produces partial without guessed identity. UIA, profile fragments, UAC, actual helper closure and the unavoidable race with later window mutations require native acceptance.

Upstream references: [Microsoft Terminal command-line arguments](https://learn.microsoft.com/en-us/windows/terminal/command-line-arguments), [Microsoft identity platform console/Terminal owner example](https://learn.microsoft.com/en-us/entra/identity-platform/scenario-desktop-acquire-token-wam), [Terminal ConPTY owner implementation](https://github.com/microsoft/terminal/blob/main/src/winconpty/winconpty.cpp). Actual supported OS/Terminal configurations require interactive acceptance.


## Local IPC security

Production desktop, Chrome host and Terminal receipt transports use local non-inheritable overlapped named pipes with a current-user DACL and remote-client rejection. Descriptor discovery is scoped by Windows session and logon authentication LUID. The client verifies the kernel-reported server PID and process birth before sending its token; the server validates the connected PID, primary token and effective token obtained by impersonating the pipe client at identification level. Normal endpoints require matching normal medium-integrity account/session/logon contexts. The Terminal receipt alone admits a verified explicit UAC linked token and exact helper image. Same-user same-integrity processes are not a hostile security boundary. Bounded I/O cancels and drains each exact overlapped operation before releasing its buffers. Legacy endpoints are not used; stale descriptors in the active namespace are safely disposed by handle. Old namespace directories may remain after logoff or upgrade.

## Post-merge audit #33: exact selection and persistence ownership

A global account-SID-scoped singleton prevents concurrent desktop writers of HKCU Run and the user's settings in separate Windows sessions. IPC descriptors and authentication remain per logon/session; a second desktop cannot use an endpoint in another logon. An exclusive lifetime handle on `settings.json.lock` in the canonical settings directory prevents concurrent writers of the same portable directory, including different accounts when the directory is shared. The persistent lock filename is not removed on exit; Windows releases the handle. Settings, backup and lock must be regular non-reparse files. This is a cooperative application-instance contract, not protection against arbitrary external file editing or old uncooperative builds. Exit old instances before upgrading.

Terminal resolves `wt` using the enabled per-user AppExecLink's bounded version-3 payload (family, entry point and executable). The target must belong to a registered Terminal package and the exact host image must match; recheck the alias before focus or launch and match the actual receipt host. Unknown payload versions or unverifiable aliases fail closed. Only the resolved package's settings are inspected for known default-profile elevation conflicts. Explicit registered paths and custom argument lists keep their requested executable/arguments; custom delegation without a verified direct owner remains partial.

The authenticated IPC reply is authoritative once received; transport ACK is best-effort, bounded and never changes an already received reply into a retryable failure. Action cancellation/deadlines still apply independently. The overlapped listener disconnects and rearms a stale instance on an immediate client-close race; keep a name anchor during replacement. The Windows suite includes early disconnect before arming and repeated connect/disconnect regressions.

Workflow output expansion, deduplication and eligibility checks are lazy through the selected count. A missing required output before that count still fails; absent excess outputs are not visited. Chrome state is queried using `layout_state_v1` on the exact tab; excluded minimized browser windows are skipped, included minimized or other unsupported non-normal states explicitly fail. Chrome placement verifies the final state, work area and mapped display, and the desktop rechecks native topology. The matching companion and native host are required. Model validation rejects incompatible producer types or forward/self dependencies within a workflow; conditional preceding producers are allowed and runtime still handles missing results. Inactive layout output references no longer block deletion.

The UI clears selectable inventories on refresh and failure, shows their availability, and never commits a display rebind using an unrelated scan. A rebind request has a dedicated correlation ID; the worker produces a fresh verified inventory and the UI checks the unchanged draft and eligibility before committing the draft transaction. Subsequent execution still checks live identities and topology.

## Independent control audit #35 contracts

The primary settings path is authoritative. Read failures and unsupported or semantically invalid data are distinct from invalid JSON; the latter and absent primary may fall back to a validated backup. The read-only runtime rejects persistent jobs and does not bypass a conflicting writer lock. Inventory mailbox coalescing is generation-aware per family, including failures; stale results cannot publish or commit rebinding. Workflow-output dependency cycles and standalone invocation of dependent actions are rejected.

Direct application selection uses the same resolved absolute image for reuse and launch correlation; package aliases retain exact package verification. A verified restoration without foreground activation is a typed partial effect. Captured monitor identity comes from a checked topology cache and cheap foreground-window geometry at invocation; later context resolution checks topology rather than re-reading the moved window's monitor. Identify operates on the UI's ordered snapshot and rejects topology drift.

Native-host registration stages the new manifest, snapshots previous state, verifies publication of the manifest and registry value, and attempts verified rollback on failure. Incomplete rollback triggers revocation attempts and a repair diagnostic. Registry and filesystem operations are not one atomic OS transaction; effective authorization checks both resources. Unregistration attempts both revocation resources and reports incomplete cleanup. Tracked browser mutation requests never replay the mutation during observation retry; only exact fresh observations can authorize guarded recovery.

## v0.1.14 candidate: audit hardening

Settings use a duplicate-aware recursive parser, strict field checks, semantic validation and primary/backup revision guards before publication. Revision checks are not a cross-process compare-and-swap against non-cooperating writers. Native Undo distinguishes rejected, observed and uncertain transitions; uncertain evidence never grants permission to mutate a different or unverified window. Browser requests carry mutation phases and request-specific cancellation; cancellation cannot undo an operation already issued to Chrome. Browser and CLI inventories have bounded pages and completeness/revision checks. Public diagnostic details retain typed codes and numeric layout summaries independently of private payloads. The supported Windows compiler is conservatively pinned, not asserted to be the oldest compatible Rust release. See [audit implementation ledger](AUDIT-37.md) for validation status.
