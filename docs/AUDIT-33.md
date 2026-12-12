# Independent post-merge remediation (Issue #33)

Base: `ec8766adab881bcce16dbe98c9fe849eba945004`. Version remains the unpublished v0.1.13. Source changes are separate from physical Windows acceptance.

| ID | Root-cause correction | Regression / evidence |
|---|---|---|
| A01 | Parse actual enabled alias payload, verify registered package and exact image, scope elevation settings, preserve custom args, recheck alias before use | Alias parser and malformed record tests; installed package manual acceptance |
| A02 | Global account singleton plus exclusive persistent settings lock in canonical directory, reject reparse settings/backup/lock | Native lock ownership test; cross-session manual acceptance |
| A03 | Authenticated result survives best-effort bounded ACK failure; action deadlines remain independent | Successful, rejected, malformed reply regression |
| A04 | Disconnect/rearm stale named pipe before accept; preserve live name anchor | Early disconnect before arming and repeated native churn tests |
| A05 | Chrome README describes authenticated pipes and current per-logon descriptor path | Documentation review |
| A06 | Resolve/deduplicate/prepare workflow outputs lazily through eligible count | Production helper tests with filtered and missing excess/required outputs |
| A07 | Typed exact browser state before layout; skip excluded minimized, explicitly reject unsupported included states | Rust eligibility and JS exact state/no-mutation tests |
| A08 | Verify Chrome mapped work area, normal state, bounds, and native topology after smart placement | JS post-update mapping/state tests; physical display QA |
| A09 | Invalidate inventories on request/failure; fresh correlated rebind scan and unchanged draft gate | Typed failure, correlation and draft eligibility regressions |
| A10 | Validate compatible output producers and preceding dependency order, expose worker validation message | Core forward/type and valid ordered workflow regression |
| A11 | Inactive layout references do not block deletion; prune them on delete/mode change | Core inactive reference deletion regression, active guard retained |

Pre-CI verification: core Rust 33/33 (isolated assembled crate via Rust Playground), Chrome mock-API 31/31 (Chromium harness, not Node), changed Rust files formatted by official formatter. Final hosted Windows workflow must pass strict lint, tests and packaging before merge. Physical Windows/Chrome/Terminal/UAC and cross-session acceptance remains #29. No intermediate remote CI or changed CI gates. The AppExecLink payload layout is version-specific; unexpected versions are rejected (see [FSCTL_GET_REPARSE_POINT](https://learn.microsoft.com/windows/win32/api/winioctl/ni-winioctl-fsctl_get_reparse_point)).
