## Changes and evidence

- [ ] Every new/changed comment describes an enforced invariant, OS contract or explicit tradeoff; no comment excuses a defect or exaggerates a guarantee.
- [ ] Production parser/dispatcher/mutation paths are tested (not copied into test-only implementations).
- [ ] Negative tests cover cancellation, failure, stale identity and bounds where relevant.
- [ ] UI work is bounded; external blocking calls are isolated and limitations documented; no avoidable idle polling.
- [ ] No warning suppression, skipped tests, fake success or weakened gates.
- [ ] Redacted diagnostics use typed data, not raw strings.
- [ ] Outstanding native/manual acceptance is recorded in issues rather than claimed complete.
- [ ] Final CI passed on the exact source tree to publish.

Link test results and outstanding issues here.
