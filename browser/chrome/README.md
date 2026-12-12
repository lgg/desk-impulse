# Chrome companion

1. Open chrome://extensions, enable Developer mode, choose Load unpacked and select this directory.
2. Copy the extension ID into DeskImpulse's browser host setup and register explicitly. The host is registered only for the current Windows user, with that exact Chrome origin.
3. Reload the extension. Each Chrome profile gets a persistent random profile ID. The extension exposes tab inventory and the supported actions over Chrome native messaging. The host uses a local authenticated Windows named pipe with a random token and per-logon descriptor in the user's LocalAppData directory. Remote clients and mismatched Windows security contexts are rejected. This is not a remote debugging interface.
4. To remove it, unregister the host in settings and remove the extension in Chrome.

Basic URL opening does not require the extension and uses the existing Windows default URL handler. Exact matching uses standard URL parsing and retains query order and fragments. Tab IDs are session-scoped and revalidated against window and URL. No browser history access is requested.

Limitations to verify: physical window placement after new Chrome window creation, exact focus across profiles, and native host startup/reconnect on installed Chrome versions. Extension loading is manual; no store publication is claimed.

If connection attempts stop after five retries, click the DeskImpulse extension icon to reconnect. The companion does not retry indefinitely when the native host is unavailable.

If an invalid or unreadable bridge descriptor prevents discovery, close Chrome profiles and DeskImpulse, then restart them. If a damaged descriptor persists, inspect the JSON descriptors under %LOCALAPPDATA%/DeskImpulse/ipc/<session-and-logon>/bridge and remove only the confirmed abandoned or damaged descriptor with the corresponding native host stopped. Do not remove settings or the native-host manifest. Discovery intentionally refuses to select another profile while metadata cannot be verified.

The v0.1.7 companion supports exact-window workflow layout and verified Undo for normal Chrome windows fully contained in a uniquely mapped work area. Reload the companion after upgrading. No browser-to-native HWND inference is used; stale sessions, changed tabs, ambiguous displays and changed geometry fail safely.

Update both the desktop executable and companion together for v0.1.8: the layout mutation response now reports observed bounds and whether the requested cell was fully verified. Confirmed partial geometry can be undone safely; missing identity or geometry cannot be guessed.

The desktop uses one ordered guarded Undo batch for native and browser layout changes. Rejected/no-op requests with no confirmed or uncertain effects preserve previous recovery. An uncertain browser mutation retains its original snapshot and a retry guard when available; exact observation can establish restoration or a safe guarded retry, but cannot authorize arbitrary geometry. Both components should be updated together; [latest published portable release](https://github.com/lgg/desk-impulse/releases/latest) is the authoritative download.

Reload the companion together with the matching native host. Mixed workflow layout uses the versioned exact browser state request (`layout_state_v1`) before snapshot preparation; older companions cannot perform that operation. Excluded minimized browser windows are skipped and included non-normal windows are rejected explicitly. Smart placement rechecks mapped work area and normal window state after mutation.

The tracked layout request distinguishes pre-mutation rejection from observed effects and uncertain results. Observation may be retried without replaying the mutation. A lost transport reply remains uncertain on the desktop. Update the desktop/native host and companion together. If native-host registration or revocation fails, resolve the reported permissions or file conflict and retry setup/unregister; effective authorization requires both the manifest and the registered path.

### v0.1.14 candidate protocol

The host advertises paged inventory support; the desktop checks snapshot IDs, offsets and completion before using the inventory. Older hosts retain the original inventory path. Mutation receipts distinguish rejection before issuance from uncertain or observed outcomes. Request-scoped cancellation stops subsequent mutations when observed, but cannot undo a mutation already sent to Chrome. Recheck actual browser state before repeating an uncertain operation. The candidate protocol still requires final Windows/Chrome validation.
