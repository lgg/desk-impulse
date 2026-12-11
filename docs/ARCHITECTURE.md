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

The v0.1.8 layout mutation response separates exact observed browser identity/bounds from the matched flag. A confirmed partial move records its original and observed geometry for guarded Undo, but does not publish a successful workflow output. Partial restoration updates the observed bounds for another guarded attempt. A lost response or unverifiable identity is not treated as an owned mutation. Native display enumeration returns a Result, rejects partial scans and requires confirmed DPI; no synthetic 96-DPI fallback is used for placement.

The changed mutation contract uses a separate layout_set_v2 operation. A mismatched desktop/native host/companion version rejects the unsupported mutation before moving a window; it cannot silently discard the new recovery contract.

## Guarded layout Undo

One in-memory batch owns the ordered native and Chrome recovery entries plus the original native display topology. Commit only a nonempty batch of confirmed changes, independently of whether every requested layout cell matched. Before a native move, re-read exact HWND/process/generation, geometry, display and window state; compare with the planned snapshot. After an acknowledged Win32 mutation, re-read the same identity and record only changed state. A failed preflight, missing post-mutation snapshot or reused identity cannot authorize a recovery entry. Chrome uses the existing versioned mutation receipt with observed bounds. Undo walks the batch in reverse, checks topology and the last observed state, removes only fully restored entries, and updates the guard after confirmed partial restoration. Unknown or externally changed state remains unverified and is never guessed. Win32 identity/geometry checks are not atomic with the mutation, and asynchronous OS operations or lost replies may leave effects that cannot be safely undone.

## Checked window and display snapshots

Both full and PID-filtered window inventories share the checked EnumWindows scanner. A failed enumeration rejects its partial list; callers must propagate failure before deciding uniqueness, starting a fallback launch, or publishing inventory. Eligible windows are still subject to the existing visibility and accessibility rules; successful enumeration is not proof that every desktop window is accessible. Arrange, Transfer and Swap resolve every target against a single checked display inventory, calculate coordinates from it and pass that exact inventory into execution and Undo. Recheck topology before mutation and after native placement; no system snapshot or cross-process operation is atomic. Native preserved minimized/maximized geometry uses the outer restored rectangle (workspace coordinates converted to screen coordinates), including Undo; normal layout uses visible bounds. Both final geometry and destination display must match; state alone cannot establish success.

## Terminal delegated-launch identity

The default bare Windows Terminal recipe uses explicit new-window and two new-tab actions in one documented Terminal command line. The first tab retains the default profile; the second runs the packaged console probe, then the first is selected. Terminal's ConPTY implementation establishes a real owner relation between the pseudoconsole proxy HWND and the hosting Terminal window. The helper obtains its own console HWND via GetConsoleWindow and GA_ROOTOWNER, verifies the Terminal host class, and reports console HWND, owner HWND, PID and creation FILETIME in a versioned, bounded, one-shot loopback receipt. DeskImpulse independently verifies the live owner relation, class, exact HWND/PID/process birth, current generation, executable family and requested elevation; rejects all pre-launch top-level handles (not just eligible visible windows); and rechecks before returning an Output::Window. The launcher PID may have exited or may be unavailable. No window-list difference, title, focus or timing heuristic grants ownership. This relies on a cooperative Terminal console-owner implementation and a trusted same-user portable directory. The ephemeral token authenticates a request within that local trust boundary; it is not OS-level peer authentication. No general privileged helper, public service or injected code. The receiver checks cancellation, bounded frames, one overall deadline and version consistency. User custom arguments and explicit paths retain the previous direct path. Unsupported configurations return partial after confirmed launch and never supply a guessed handle. A Win32 identity/owner check cannot be atomic with subsequent focus/placement, and a user moving/closing the probe or window can invalidate the receipt.

Upstream references: [Microsoft Terminal command-line arguments](https://learn.microsoft.com/en-us/windows/terminal/command-line-arguments), [Microsoft identity platform console/Terminal owner example](https://learn.microsoft.com/en-us/entra/identity-platform/scenario-desktop-acquire-token-wam), [Terminal ConPTY owner implementation](https://github.com/microsoft/terminal/blob/main/src/winconpty/winconpty.cpp). Actual supported OS/Terminal configurations require interactive acceptance.
