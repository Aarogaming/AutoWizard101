# Conjuration live evidence

These receipts are from November 20, 2026, Eastern time. Each retained CLI
wrapper identifies the command as `fairgrounds-visit`. The exact original
argument vector and shell exit codes were not retained. In their place, the
wrappers carry the operation ID, terminal state, success message, build pins
and operation artifact paths. Replay notes from the overnight batch describe
separate offline work.

| Run and wrapper path under repository root | Retained success line | What the evidence establishes |
| --- | --- | --- |
| 20:30, `.local/conjuration-rust-20261120-203029/match-pilot.json` | Completed — “Return to the sigil and native Idle verified.” | Operation `e73edaf560e34f7c8b98b78655443a60`. The matching receipt records three verified action receipts and score 0 → 15. |
| 20:43, `.local/conjuration-rust-20261120-204350/match-pilot.json` | Completed — “Return to the sigil and native Idle verified.” | Operation `be70147295414681a16b638906fa20df`. Two rounds completed and score reached 2,027. Before-open and after-Idle HUDs show usable bottles 2 → 3. This predates Quick Refill. |
| 20:52, `.local/conjuration-rust-20261120-205210/match-pilot.json` | Completed — “Return to the sigil and native Idle verified.” | Operation `f71749982d7a4664ba55ec6a4b76ab02`. Two rounds completed and score reached 2,027. The corresponding HUDs show usable bottles 3 → 4. This predates Quick Refill. |
| 21:39, `.local/conjuration-rust-20261120-213936/match-pilot.json` | Completed — “Return to the sigil and native Idle verified.” | Operation `665de327bcec4352890b04b683162d28`. The receipt reports 17 verified rounds and 660 action receipts by level 21. The owner reported manual assists, so this records assisted play. |
| 22:17, `.local/conjuration-quick-refill-20261120-221751/visit.json` | Completed — “All potion bottles were already usable. Native Idle verified.” | Operation `314edb18b42d475ebc305acf34bd6719`. This proves the four-full skip path and Idle cleanup. The mode has yet to gain a bottle in a live run with an empty slot. |

Each wrapper resolves its absolute artifact paths under its own
`data/operations/<operation ID>/`. Review the match receipt for score and
action checks, the visit receipt for cleanup, and the before/after images for
the bottle count. Unattended full-grid repeatability still needs a fresh
holdout with clear input attribution.

## November 22 gameplay chain and Idle recovery

`python -u .local/run-fairgrounds-deck-20261122.py potion-motion conjuration`
used the current Wizard101 window at the sigil. The preflight independently
read native Idle in the captured frame and UI tree. One Start completed the
Potion Motion card and admitted Conjuration 4.08 seconds after the Potion
Motion completion receipt. Potion Motion verified seven scoring slides,
read 1,920 on level 3, reached natural Rewards, and verified native Idle.

The Conjuration matcher verified nine cleared rounds with 210 accepted and
released flip receipts. The last HUD read was 20,192 on level 10. On that
level it ended with `positive-score-unverified` and no verified natural
result. During exit, the worker file on disk changed from the hash pinned
to the active run. The guard stopped the next observer invocation and
the deck paused with `CleanupFailed`. The command exited 1 and the deck
host exited 0. The original Conjuration card remains incomplete.

The guarded `recover-input` command exited 0. A warnings-as-errors build
with the current worker pin passed. A fresh read on that build saw the
wizard awake at the sigil with no loading. A separate CLI Idle operation
entered native Idle and independently rechecked it with zero further
inputs at 12:02:43 p.m. Eastern. Receipts are in
`.local/fairgrounds-chain-20261122-115113/`, including `qualification.json`,
`recovery-after-pin-change.json`, `post-recovery-observe.json`,
`idle-after-recovery.json`, and the two gameplay operation folders.

Potion gain was unmeasured. The run adds unattended level-10 progress
evidence and verifies recovery as a separate operation.

## Replay of the level-ten cleared slot

The last group in the saved run selected slots `0`, `24`, and `10`. The
HUD rose from 19,977 to 20,192. Two readings marked slots `0` and `10` empty
while slot `24` remained unclassified. The retained board image shows a
background spiral in all three. The same-frame Rust group comparator agreed
for slot `24` against both peers. Its mean descriptor differences were
12.71 and 7.60 on the 0–255 channel scale. The current replay fallback
requires two already-cleared peers within 16, an agreeing stationary slot
on two recent reads of the same level and score, and the existing positive
score check. It runs only on an unclassified selected slot.

The offline test combines the retained board pixels with the saved slot
labels and synthetic frame timestamps. It rejected the competing preview
artwork from board image 45, a missing peer, a repeated timestamp and a score
change between observations. The earlier run's incomplete outcome stands.

The warnings-as-errors test build, scoped formatting and analyzers, 146
focused tests, and all 4,223 native tests passed. Receipts are
`.local/20261122-conjuration-peer-clear.trx` and
`.local/20261122-conjuration-peer-clear-full.trx`.

## Staged live holdout through level 24

The coordinator copied the matching native build, Python observer and
dependencies, Rust comparator, and replay references to
`.local/fairgrounds-frozen-20261122-121214/`. A fresh read from that copy
verified native Idle and the sigil. The live deck used that same copy so
edits to the shared working tree could not change the active observer.

The staged deck cleared 23 rounds and released 831 flips. The last HUD
observation was 75,218 at level 24. The card reached its 900-second budget
without a verified natural result. The deck recorded `TimedOut` and its
host exited 0. The gameplay receipt and matcher report are in the staged
`.local/fairgrounds-chain-20261122-121339/` data root. The longer live run
passed the previous level-ten stopping point. The exact slot fallback is
tested separately in replay because the new round layout differed.

A read-only capture after timeout showed Conjuration High Scores. An owned
cleanup visit closed that verified panel with one accepted, released click
and restored native Idle. Its capture-mode wrapper exited 2 because no
board capture was requested during cleanup. A separate read-only recheck
confirmed Idle in both the frame and the UI tree at 12:31:20 p.m. Eastern.
The staged root retains `after-timeout-frame.json`, `close-after-timeout.json`,
and `idle-after-timeout-confirmation.json`. Neither cleanup receipt promotes
the timed-out gameplay card to completed.

## November 22 scheduled level-five holdout

The staged Maelstrom executable at
`.local/sorcery-late-rise-build-20261122-191444/qualification.json` ran
`fairgrounds-visit --capture-conjuration --conjuration-match-profile <pinned profile> --conjuration-play-all --conjuration-stop-level 5`.
The preflight checked the foreground target, native Idle, the Bastion sigil
and the calibrated Tiny UI geometry. The matcher cleared four boards,
released 54 flips and verified level-five entry at 5,411 points. Closing
the board led to High Scores, then the sigil. No Rewards Continue appeared
in the recorded path. The Tiny HUD recognized four usable bottles before
and after. The visit exited 2 with `rewards-unverified`; a separate frame
and UI-tree check verified native Idle at 19:22:17 Eastern.

The receipt, match evidence, closure frames and independent recheck are
under `.local/conjuration-level-five-scheduled-20261122-191956/`, operation
`28938ce3b6364d36871e1ad8507e630f`. This verifies the level milestone but
does not qualify the complete Rewards visit or Quick Refill.
