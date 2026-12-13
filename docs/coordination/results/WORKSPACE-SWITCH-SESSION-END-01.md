# WORKSPACE-SWITCH-SESSION-END-01 — `adapter-select` ends the old session

Owner request, 2026-12-05. Offline only. Not registered in `claims.json` (coordinator-owned).

## For Codex

This edits `deck_pipe_server.rs`, which your active `MC-OBSERVED-RESUME-01` claim lists. The owner
directed the fix after being told of the claim. The file had no uncommitted changes. Rebase any
isolated copy of it.

## Change

When `adapter-select` names a workspace other than the selected one, the host first releases the
input lease, disconnects the window (`switch_target(None)`), clears the deck, resources and fetch
quest sessions, then loads the new pack. Pause and stop latches are unchanged. If the lease release
fails or `input-recovery-required.txt` exists, the selection is refused and the old workspace stays
selected, with its session already ended. Reselecting the same workspace and a rejected manifest
change nothing. A caller must `connect` again after a switch.

## Onboard follow-up

`onboard-start` that changes workspace now runs the same cleanup and loads the new knowledge before
selecting it. A lease held under the old workspace does not count toward Play there, so Play into a
new workspace is refused with nothing changed: select it, acquire a lease, then onboard. A blocked
onboard changes nothing unless cleanup or the knowledge load itself fails. Clean detached worktree:
`maelstrom-platform` lib with `w101-builtin` 255 passed, 1 ignored.

## Not covered

- The Intent domain and queued scheduler operations are not cleared.
- Observations carry no workspace id, so a late patch from the old target is not rejected by epoch.
- A knowledge-table failure after cleanup leaves the old workspace selected with its session ended.

## Evidence

Clean detached worktree: `maelstrom-platform` lib with `w101-builtin` 254 passed, 1 ignored,
including `switching_workspace_ends_the_old_session_and_refuses_without_confirmed_cleanup`.
No live run.
