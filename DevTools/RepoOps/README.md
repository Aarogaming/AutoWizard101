# Repository operations queue

Run from the primary checkout. All workers pass the same canonical checkout to --repo, including workers started in worktrees. SQLite state lives in its .local/repo-ops directory. This tool uses the Python standard library and has no gameplay dependency.

    python DevTools/RepoOps/live_queue.py list --repo F:/Modlists/AutoWizard101
    python DevTools/RepoOps/live_queue.py claim --repo F:/Modlists/AutoWizard101 --item P-8 --owner codex
    python DevTools/RepoOps/live_queue.py finish --repo F:/Modlists/AutoWizard101 --owner codex --token TOKEN --receipt RECORD_ROW
    python DevTools/RepoOps/live_queue.py history --repo F:/Modlists/AutoWizard101

PIPELINE.md supplies the reviewed handoff and revision. Each command synchronizes it inside the queue transaction. A claim reserves the shared live-test slot across participating workers; only claim an authorized, runnable item. Save the returned token in local session state. Keep independent offline work running. Release with the same owner/token after verified cleanup if blocked or if the handoff changes. Record the result first, finish the queue receipt while the handoff still says ready-for-live, then update Codex's pipeline fields. Finishing twice is rejected. Crashed workers retain their reservation until reconciled; elapsed time cannot prove that a controller stopped. The queue does not replace host input ownership, build coordination, or Git locks.

The existing Codex heartbeat polls the queue. Local file changes become visible to the next poll. The event history records revision changes and results for other repo tools.

## Native queue candidate

The standalone Rust CLI in `rust/` opens the existing checkout's `.local/repo-ops/queue.sqlite3`. It requires an initialized database. Disposable-copy qualification passed. Production cutover and live controller ownership are separate gates.

Syntax: `maelstrom-live-queue OP CHECKOUT [ARGS]`. Supported operations are list, history, claim ITEM OWNER, recover OWNER, finish OWNER RECEIPT, and release OWNER. For recover, finish and release, supply the previously retained claim token on standard input. Claim output contains a secret; keep it out of logs. Recover reports whether the original handoff revision is still eligible. Snapshot CHECKOUT NEW_FILE takes a consistent read-only SQLite snapshot.

To reproduce, set MAELSTROM_QUEUE_SOURCE to the canonical checkout and run cargo test --offline --locked --test recovery -- --nocapture inside this crate. The test reserves only disposable jobs in a temporary copy and refuses to disturb any existing reservation.
