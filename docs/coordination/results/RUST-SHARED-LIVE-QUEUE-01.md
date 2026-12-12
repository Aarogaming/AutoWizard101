# RUST-SHARED-LIVE-QUEUE-01

PASS on a disposable, transactionally consistent copy of the shared SQLite queue from checkout 9736a2ae. Candidate executable SHA-256 6747CF18109013B017CAEB3451E19DD60A4DB38E33A7D030A8289F32B8402FE9.

Command: cargo test --offline --locked --test recovery -- --nocapture with MAELSTROM_QUEUE_SOURCE=F:/Modlists/AutoWizard101. Each operation launched a new Rust process. Six existing ready revision hashes matched. The first claim survived restart with the original owner, token and revision. A competing claim, bad token, wrong owner, missing receipt and duplicate finish were rejected. The history consumer received exactly one finish and its receipt. The second reservation became stale after a handoff revision change. Finish was rejected, owner release succeeded, and list showed the new revision eligible and the controller free. Test completed in 0.61 s. Receipt: C:/Users/aarog/.codex/visualizations/2026/10/30/01a18afe-7c09-7500-af76-c80a05ab85de/shared-queue-rust/test.log.

Scope was offline. No canonical queue mutation or gameplay. Next gate: review independent simultaneous-process contention and crash during transaction, then qualify installed caller and native gate before changing the production scheduler. Remaining legacy caller: DevTools/RepoOps/test_queue.py invokes live_queue.py; DevTools/RepoOps/README.md also retains the old CLI examples.
