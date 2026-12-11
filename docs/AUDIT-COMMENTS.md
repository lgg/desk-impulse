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
