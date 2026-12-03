# Repository operations queue

Run from the primary checkout. All workers pass the same canonical checkout to --repo, including workers started in worktrees. SQLite state lives in its .local/repo-ops directory. This tool uses the Python standard library and has no gameplay dependency.

    python DevTools/RepoOps/live_queue.py list --repo F:/Modlists/AutoWizard101
    python DevTools/RepoOps/live_queue.py claim --repo F:/Modlists/AutoWizard101 --item P-8 --owner codex
    python DevTools/RepoOps/live_queue.py finish --repo F:/Modlists/AutoWizard101 --owner codex --token TOKEN --receipt RECORD_ROW
    python DevTools/RepoOps/live_queue.py history --repo F:/Modlists/AutoWizard101

PIPELINE.md supplies the reviewed handoff and revision. Each command synchronizes it inside the queue transaction. A claim reserves the shared live-test slot across participating workers; only claim an authorized, runnable item. Save the returned token in local session state. Keep independent offline work running. Release with the same owner/token after verified cleanup if blocked or if the handoff changes. Record the result first, finish the queue receipt while the handoff still says ready-for-live, then update Codex's pipeline fields. Finishing twice is rejected. Crashed workers retain their reservation until reconciled; elapsed time cannot prove that a controller stopped. The queue does not replace host input ownership, build coordination, or Git locks.

The existing Codex heartbeat polls the queue. Local file changes become visible to the next poll. The event history records revision changes and results for other repo tools.
