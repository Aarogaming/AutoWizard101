# AutoWizard negative contracts

| Contract | Production boundary and test |
| --- | --- |
| Concurrent pollers queue one job per revision | The SQLite poller checks and inserts in one write statement. `--verify-github-poll-contracts` races six workers against a temporary database, checks that a later poll leaves a completed job intact, and avoids serving HTTP. |
| Poll wait jitter stays within 10% | The same check exercises 101 intervals from the production jitter calculation. Paired offsets cancel for an unchanged configured interval. Network latency and OS scheduling still affect elapsed time. |
| Missing required template variable exits with status 2 | The Toolkit `selftest` checks that an absent or whitespace-only `ux init --framework` reports `FRAMEWORK` and does not create output. |
| Stalled OCR preserves capture diagnostics | The encoded-frame menu recognizer has a bounded wait and returns an unknown state, no controls or facts, and an OCR timeout reason tied to the captured frame. Real caller cancellation still propagates. The regression injects a pending OCR read into that path. |

The server and Toolkit self-tests passed. Their Release builds passed with
warnings treated as errors. Native combat, UI tree and menu checks passed
107 tests with the OCR regression included. Receipts are under `.local/` in
`github-poll-contracts.txt`, `toolkit-required-variable-selftest.txt`, and
`combat-participant-and-ocr-contracts.trx`.

The duplicate rule covers polling. Webhook delivery behavior is a separate
policy. The OCR test covers recognition from encoded frames.
