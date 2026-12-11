# Project execution instructions

Read ROADMAP.md, docs/SCOPE.md, docs/ARCHITECTURE.md and issue #18 plus each issue #1–#14 before implementation. This is a standalone Rust Windows-first application, not a Flow Launcher plugin. Deliver the entire MVP, including snippets, not a scaffold. Keep all user-facing text externalizable in English locale resources. Match the visual brand and support System/Light/Dark with a true black dark canvas and restrained warm accent.

Work autonomously, minimize interim reports, complete all code before launching full hosted CI. Local checks and targeted tests are encouraged; no repeated CI for small intermediate commits. GitHub-hosted Windows x64 only; no self-hosted, macOS/Linux jobs or installer. Build and publish the versioned Windows portable ZIP and SHA256 only after checks pass on the final source tree. Never claim a build, release or interactive test succeeded without evidence. Close issues with commit/test evidence; distinguish unavailable manual hardware tests.

Do not implement #15–#17 in v0.1.0 beyond the required extensible contracts. Do not use fake success, TODOs that mask missing features, unsafe elevated IPC, clipboard history, auto-paste, telemetry, or public debugging ports. Do not change the default URL handler. Keep README and changelog truthful and version aligned. If a capability is constrained by Windows, report the limitation explicitly and provide safe behavior.

## Mandatory code quality and comment policy

- Comments explain non-obvious intent, invariants, OS contracts or tradeoffs; code and tests must enforce every claimed guarantee. Never use a comment to excuse a workaround, missing feature, unverified identity, swallowed error, fake success, or a test exemption. Remove or refactor the flawed implementation, not merely the comment.
- All unsafe FFI must have a reviewable safety contract (ownership, lifetime, thread affinity, bounds and error handling). Use named constants and typed errors where practical. Do not equate heuristic matching with identity; fail closed if exact identity cannot be established.
- No production-path duplication in tests: exercise the actual parser, state machine, dispatcher and mutation path. Mocks are for external dependencies only. Add failure, cancellation, stale identity and boundary regression tests. No ignored tests, suppressing lints, broad catches, or weakening assertions to get CI green.
- Separate UI from blocking operations; prefer events to background polling, bound queues and waits, keep cancellations and shutdown explicit, reuse resources. Any unavoidable external blocking call must have a documented scope and an honest acceptance test; do not claim hard deadlines where OS APIs cannot guarantee them.
- Redact diagnostics structurally using typed status/codes, never by trusting text prefixes or success/partial messages. Never expose raw private paths, URLs, snippet contents or provider errors in history or CLI action diagnostics.
- Review every source comment and nearby implementation before release, and record remaining platform limitations as explicit open issues with measurable acceptance criteria. No unsupported capability may masquerade as success. Strict Clippy warnings-as-errors and all tests must pass before publishing the artifact for the exact merged tree. Record real native stress/CPU/RAM evidence separately; do not substitute hosted compilation for physical validation.

The CI source-policy scan catches common forbidden Rust bypass attributes and unfinished macros. Passing that scan does not certify comment semantics; reviewers must inspect the associated implementation and evidence.

For every OS transaction, check both the forward operation and rollback result; if rollback cannot be proved, block affected execution rather than reporting previous state retained. Reject incomplete discovery before fallback creation. A cross-process identity check is not atomic with the subsequent mutation; never imply otherwise in comments or release notes. Tests may mock OS calls but must invoke the production transaction/decision path.

Distinguish desired state from effective state after an OS failure; queued work must recheck effective availability. Do not separately predict a side effect that a native operation can report directly. Keep authorization metadata in one bounded atomic record; report cleanup failures and do not infer authorization from a stale duplicate file. A bounded event count is not a byte-size bound.

A worker waiting on an OS event needs an explicit shutdown wake, not a future unrelated event. Publish discovery records atomically. Distinguish missing files from access/metadata errors, and count confirmed work rather than attempted steps when reporting partial completion. If a destructive step succeeded and a subsequent write failed, report the confirmed partial side effect.

Do not treat an unsupported configuration schema as recoverable corruption: refuse downgrade writes and preserve primary and backup bytes. On connection loss, recheck liveness before subsequent external mutations, without claiming that already-issued operations can be revoked. Confirmed geometry changes count as partial completion even when restoring the window state fails.

Preserve established configuration location across permission changes. Protect the active settings and recovery backup from export path collisions and future-schema backup rotation. Explicit browser profile selection must not silently choose between duplicate live identities. Audit user-facing documentation for obsolete guarantees along with source comments.

Export is a separate create-new operation, not a settings save or backup rotation; never overwrite arbitrary existing files without an explicit overwrite contract. Enforce non-replacement at the actual publication API, not only a preflight check. Pinned external identities require complete relevant discovery and uniqueness before mutation.
