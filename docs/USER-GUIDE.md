# User guide

## Windows portable

Extract the entire ZIP into a writable directory and run DeskImpulse.exe. The app does not require administrator privileges for ordinary operations. A first launch has no automatically registered shortcuts. Create actions, record a shortcut, and save changes. Closing the settings window leaves the tray application running; use Quit in the tray to exit. Pause disables global registrations.

Existing portable settings or their backup take precedence even when the directory becomes read-only. Otherwise existing LocalAppData settings are retained. For a fresh installation, DeskImpulse-data/settings.json beside the executable is preferred when writable; otherwise %LOCALAPPDATA%/DeskImpulse/settings.json is used. The backup is settings.json.bak. Browser and instance metadata remain in LocalAppData regardless of portable configuration location. Import validates schema, references and shortcut conflicts. Exports contain configured text, commands and URLs: treat them as private files. Export to a new file: export never replaces an existing destination or rotates a backup. Live settings and recovery backup names are also reserved.

## Snippets

Open Snippets, create a named multiline entry, then Bind shortcut. In Actions record the desired modifier/key combination and save. The action copies the configured Unicode text, without pasting, reading existing clipboard contents, opening a launcher, or storing clipboard history. Disable, edit or remove shortcut bindings in Actions. Delete dependent actions before deleting a snippet.

## Applications and windows

Choose a launch recipe or enter an executable, each argument separately, and an optional working directory. Select always-new, focus-only, focus-or-launch or toggle. Elevated launches request Windows UAC; no bypass or general privileged helper is installed. Windows may block activation/placement of elevated or unrelated windows; the application reports failures rather than silently manipulating another window. The standard Terminal recipe without custom arguments opens a new window with the default profile and a temporary verification tab. It uses the console-owner relationship to identify the window even if the launcher exits. Keep the matching DeskImpulseTerminalProbe.exe beside DeskImpulse.exe. Custom commands are passed unchanged; when the launched process delegates and no exact receipt is available, the action reports partial.

Refresh windows for the picker. Specific-window bindings are session-scoped, including process start and window generation; Durable exact match explicitly uses executable/title/elevation and refuses ambiguous matches. Smart placement uses invocation cursor/foreground context, the work area and verified native geometry. If the cursor display cannot be determined, cursor-targeted placement fails; an explicit display target uses the work-area center.

## Browser

Default handler opens HTTP(S) URLs without changing Windows association or routing. For exact matching, install the unpacked Chrome companion from browser/chrome and register its exact ID in Settings; reload the extension. See browser/chrome/README.md. Choose profile, URL policy, optional pinned session tab, and fallback. If Chrome is not connected, or discovery contains an unreadable or invalid endpoint descriptor, advanced actions return an error instead of choosing a potentially incorrect profile. Browser placement addresses the exact Chrome window ID through the extension; a unique display-coordinate mapping and verified bounds are required. No native HWND is inferred. Ambiguous placement reports partial.

## Layouts and displays

Refresh inventory, identify monitors and assign names to unique stable device IDs. If a named display disappears, operations fail rather than use a different display. The Displays screen permits explicit rebinding of a disconnected name and updates its dependent action references. A monitor without a stable identity is not eligible for persistent naming.

Choose actual activation history (since start), current Z-order, visible windows on target display or specific workflow output handles. Configure count, columns/rows/grid, padding and gap. Move or swap display groups using initial geometry snapshots; Undo restores the previous layout as far as Windows permits. Inaccessible, non-resizable or minimum-size-constrained windows may produce partial results.

## Workflows and CLI

Create individual actions first; create a Workflow with ordered steps, conditions, timeouts and stop/continue policy. Layouts can refer to outputs of earlier window-producing actions. The worker processes a bounded queue. Cancellation is cooperative; a Windows UAC prompt or a Chrome call may not be immediately interruptible. Cancelling an ordinary command attempts to terminate its launched child; elevated process cancellation cannot be guaranteed.

With DeskImpulse running, use `DeskImpulse.exe --list` and `DeskImpulse.exe --run ACTION_ID`. A local authenticated Windows named pipe with a random token accepts only list, show and configured action IDs. It does not expose an elevated shell endpoint. Exit codes distinguish successful and incomplete action results.

Chrome placement uses the companion's exact browser window ID and requires the system.display permission (reload the updated extension). Ambiguous display mappings report a partial outcome instead of moving a different native window. Browser action output is a typed tab, not a native HWND. Workflow Arrange supports companion browser outputs directly; native-only Focus and Transfer still require an explicit native window identity. A delegated application launch that cannot be correlated by process identity or the standard Terminal console-owner receipt reports partial completion instead of moving an unrelated window.

For workflow layouts, select Specific workflow outputs and choose the preceding native launch/focus actions and Chrome companion actions. The published v0.1.7 supports both in one layout without guessing a native Chrome HWND. Chrome windows must be normal, fully inside one work area, with an unchanged session and tab identity; the companion must be updated. Mixed native Chrome and companion Chrome outputs are refused. Undo restores verified browser moves only if their applied geometry is unchanged. For Windows Terminal, the standard launch recipe requests a new window and obtains the actual HWND from the verification tab. On unsupported Terminal versions or settings, identity may remain unavailable; select an existing exact window or use a direct launch in that case.

Browser executable filtering in mixed layouts uses the companion provider label chrome.exe, not an inferred full executable path. The current native and browser display mappings are checked again before each mixed layout mutation. A browser move whose resulting bounds could not be verified is reported as failed or incomplete, not as an undoable success.

Undo tracks the most recent layout batch with confirmed changes, whether native, Chrome or mixed. A failed or unchanged layout leaves the previous Undo available. Undo requires unchanged observed geometry/state, exact live identity and the original display topology. It restores in reverse order and retains incomplete entries for guarded retry. Externally changed windows or unverified effects are not blindly restored. Native actions requiring display geometry refuse incomplete monitor enumeration or unverified DPI. See [release availability](https://github.com/lgg/desk-impulse/releases/latest) for the current published build.

A failed window enumeration is reported as an error instead of being treated as an empty list. Layout actions calculate their targets from one monitor snapshot and reject a detected topology change. Transfer and Swap verify the restored rectangle and destination monitor even when preserving minimized/maximized state. Results can remain partial on Windows when an operation was issued but the final state cannot be verified.

### Terminal verification behavior

This path applies to a new launch of the standard registered Windows Terminal alias or an explicit registered Terminal package image, without custom arguments. Reuse does not create a verification tab. The helper uses a bounded authenticated named-pipe receipt and verifies the selected first user tab and unique temporary second tab on the same live Terminal window. It does not execute user commands, install anything, modify settings, or expose an elevated command endpoint. Known default-profile elevation conflicts require an explicit elevated launch. UAC and linked-token checks are mandatory. The default profile and settings are not changed. The helper tab normally closes on exit if permitted by the profile; otherwise close it manually. Unsupported paths/custom arguments retain direct correlation and are not rewritten. Unsupported or ambiguous delegation returns partial, not a guessed HWND. After upgrading, restart DeskImpulse and Chrome native hosts and reload the matching companion.

### Audit #33 behavior

Only one desktop runtime per Windows account can own settings and autostart, even across interactive sessions. A second same-logon launch opens the running desktop; another logon/session reports that the account's instance is unavailable rather than writing shared state. The persistent `settings.json.lock` beside active settings is normal; do not delete it while running. Exit every older DeskImpulse desktop before upgrading. Portable settings and backup must be regular files, not symbolic links or other reparse files.

For `wt.exe`, DeskImpulse uses the enabled Windows App Execution Alias and exact registered Terminal package; Stable, Preview and Canary are not interchangeable. An unrecognized alias fails without guessing. Explicit registered paths identify their own package. Known default-profile elevation conflicts are checked only for the selected package; custom arguments are not rewritten.

Workflow references must name compatible earlier producers. Conditional producers can still be skipped; a required missing output fails at execution. Layout selection stops after the requested eligible count, ignoring excess missing outputs. With Include minimized windows off, excluded minimized Chrome candidates are skipped; when included, browser layout still requires restoring the selected browser window to normal first. Refresh failed inventory before selecting windows, tabs or displays. Display rebind triggers a dedicated fresh scan before modifying the draft. Save the verified draft explicitly.
