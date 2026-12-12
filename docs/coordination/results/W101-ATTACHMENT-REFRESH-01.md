# Wizard101 attachment refresh and frame retry

The Bastion Idle visit sent and released its wake key and then stopped when
it could not obtain a fresh frame. The restricted shell and window enumerator
could not see the interactive desktop. A check in the interactive Windows
session found the original window and process responsive afterward. The run
did not verify whether Wizard101 returned to Idle.

Headless Wizard101 runs refresh the selected window before taking control.
If the handle is unavailable, they read it again and search for one window
from the same process and start time. The candidate is read back before use.
A handle reused by a restarted process cannot satisfy the pinned identity.
An active operation keeps its original target and cleanup requirements.

`module-observe` and `idle-cycle` also support `--auto-attach-w101` for
independent runs that should find the current client. No client or multiple
matching windows produce a waiting result without taking control. The window
report includes the process creation ticks as text for callers that use
floating-point JSON numbers.

The shared live reader rebuilds its capture once after a frame timeout. It
releases the old capture first, checks the current target and ownership,
and uses the newly observed result. Retry is withheld after cancellation,
a changed target or unconfirmed cleanup. The original action is never
sent again by the capture retry.

The read-only module probe also retries a completed observation when the
frame or UI tree has aged out. Its report includes the attempt count and
first readiness result. If the second result is stale, readiness stays
unknown.

The interactive `windows` command returned one Wizard101 window with the
original process identity in
`.local/w101-window-refresh-interactive-2245ed53/windows.json`. The first
read-only auto-attach opened it, captured the native Idle candidate, and
confirmed cleanup with zero inputs. The frame was about 451 ms old at
evaluation, above the 300 ms limit, so that command exited 2 with readiness
unknown. The receipt is `.local/w101-attach-observe-f84fa1e5/observe.json`.

The final live read-only check again attached to the original process. It
made two observation attempts. The first frame was about 381 ms old, and
the retry could not get a fresh frame within its capture budget. The
command exited 2 with zero inputs and confirmed cleanup. The receipt is
`.local/w101-attach-retry-2493bd2e/observe.json`. The live result verifies
discovery, retry and cleanup. Fresh reading at this resolution remains open.

The warnings-as-errors build and scoped formatting and analyzer checks
passed. The focused suite passed 113 tests in
`.local/attachment-retry-focused.trx`, and the full suite passed 3,877 tests
in `.local/attachment-retry-full.trx`.
## Window focus snapshot

The CLI and deck API now share the read-only window report. Each report
keeps exact creation ticks as text alongside the existing numeric field.
The foreground handle is sampled before and after enumeration. If either
reading is unavailable or they disagree, `foreground` stays unknown. The
snapshot carries no input authority.

Synthetic CLI cases passed for a stable matching handle, a stable other
window, changing focus and unavailable focus. The 144 focused checks passed
with scoped whitespace, analyzers and a warnings-as-errors build. A hidden
source CLI process then returned exit 0 in the interactive Windows session.
It identified the original Wizard101 process and reported `foreground: false`,
matching the separate Windows lookup. This check sent no game inputs.

All 4,207 native tests passed. See
`.local/20261122-native-window-focus-snapshot.trx`,
`.local/20261122-native-window-focus-snapshot-full.trx`, and
`.local/native-windows-20261122-102401/windows.json`.

