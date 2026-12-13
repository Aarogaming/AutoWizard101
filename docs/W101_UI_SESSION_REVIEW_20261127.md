# UI-tree session worker review — 2026-11-27

**Decision:** `tools/w101_ui_session.py` at SHA-256
`0b798b1e98797a62fd13b7493bb7d917373dd8784d70f2bee535d81e26a2ed98` is reviewed and pinned in
`W101UiTreeSession.ReviewedSha256`. Reviewer: Claude, by the owner's delegation ("review it, that's your
job"). Any change to the file breaks the pin and needs a new review.

**Scope.** The worker keeps one attached client for a session of UI-tree reads instead of attaching,
hooking and restoring per read. It reuses the reviewed `validate_request` and `observe` from
`tools/w101_ui_tree.py` (unchanged, still pinned separately). It sends no input, writes no game files and
sends nothing over the network; the only client writes are the reviewed root-window hook's own install and
restore, as in the single-shot worker. It is not wired into any live operation; a supervised live run
should measure it before it is.

## Findings and fixes

| # | Finding | Severity | Fix | Test |
|---|---|---|---|---|
| 1 | A failed attach could leave partial hook bytes: the reviewed scope marks itself touched before writing, but the session wrapper skipped restore unless the open had succeeded | Critical | A failed open restores at once, as a single-shot read does; the next read starts a fresh client; a failed restore marks the read `cleanup_failed` | `test_a_failed_attach_restores_its_partial_hook_immediately`, `test_a_failed_restore_after_a_failed_attach_is_reported` |
| 2 | An exception while serving (for example a broken stdout when the parent dies mid-read) skipped the restore | Critical | Any failure in the serve loop restores the hook before the worker exits | `test_a_broken_stdout_still_restores_the_hook` |
| 3 | A held hook could sit idle for up to 10 minutes | Medium | Idle limit cut to 2 minutes (C# and Python) | `test_idle_limit_is_two_minutes` |
| 4 | No per-read output budget (the single-shot worker caps traces at 4 MB) | Low | Same 4 MB budget per read | `test_trace_output_is_bounded_per_read` |
| 5 | C# `allowUnreviewed` could also run the real worker | Medium | `allowUnreviewed` refuses the real worker file; it runs fakes only | `TheRealWorkerNeedsItsReviewedDigestAndNeverRunsUnreviewed` |
| 6 | C# reads had no timeout of their own | Low | Each read waits at most its window + setup budget + 15 s (capped at 120 s) | covered by the session tests |

The five Python tests for findings 1–4 fail against the pre-review worker and pass against the reviewed one.

## Properties confirmed

- **Honest reporting:** while the hook is held, every read reports `sessionHookHeld: true`,
  `hookRestored: false`, `cleanupConfirmed: false`; only the closing record says whether it was restored,
  and a failed restore is reported, never hidden. C# treats a worker that exits or is killed without a
  closing record as `HookRestored: false`.
- **Every way out restores:** close, parent gone, idle timeout, stop file, target change, session limits
  (1 hour, 10,000 reads), unknown or malformed messages, and any internal failure.
- **Bounded reads:** pose context (supervised-only) and resource context (it swaps hooks) are refused;
  every read must match the session's target, source digest and context flags.
- **Pinning:** line endings are fixed in `.gitattributes` so a fresh checkout keeps the reviewed bytes.

## Residual limits

- If the worker process is killed outright (task manager, a forced kill after the 8 s close timeout), it
  cannot restore the hook; the client reports `HookRestored: false` and the caller must latch recovery, as
  with the single-shot worker's forced-stop path.
- The live per-read saving is unmeasured; offline, a read costs the reviewed 1 s observation window.
