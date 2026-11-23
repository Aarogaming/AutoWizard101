# Bastion training loop

The owner identified a dungeon sigil next to the Bastion's Mini Game Sigil.
The training loop starts by restocking three missing usable potions at
Fairgrounds. After a verified defeat or flee, the loop may use one potion
once the same wizard is outside combat and safe, a charge is available, and
health or mana is below maximum. It must verify both the charge use and the
resource recovery. Refill before the next dungeon attempt. A full belt skips
the refill. The dungeon sigil name, exact prompt and return route still need
current evidence.

## Battle ownership

The optional battle finalizer retains the existing scheduler job and input
lease when the turn budget ends. It stops issuing combat inputs and watches
for a fresh terminal observation of the same wizard and encounter. Loading,
missing evidence and temporary loss of readiness do not trigger an Idle
action. The finalizer uses the existing Safe Harbor policy to authorize
recovery after independent evidence shows combat has ended. A newer, separate
observation must verify safe native Idle. If the terminal or recovery cannot
be verified within budget, the report requires a handoff. User takeover
prevents further action. Battle action attribution, terminal outcome and
recovery are recorded separately.

All 136 focused native checks passed, including bounded monitoring across
loading or temporarily lost readiness, a foreign encounter, explicit user
takeover, and an Idle action without a confirming observation. Scoped
whitespace and analyzer checks passed. The test receipt is
`.local/w101-bastion-training-01/focused-final.trx`. The full offline native
suite passed all 4,522 tests in `full-final.trx` in the same directory.
The local combat checkpoint is `7a9950d`.

This is an offline scheduler integration. The current live combat reader has
no independently qualified terminal signal or matching Safe Harbor binding.
Standalone combat entry remains disabled. Qualify the live runner in an
already-active named solo battle before allowing the adjacent dungeon sigil
or any other automatic fight entry.

## Live staging read

On November 23 the window inventory found the Wizard101 client open behind
another app. A six-second Maelstrom UI observer reported the stable
`Mini Game Sigil` prompt, an awake wizard and no load, dialogue or open menu.
It restored the hook and disconnected without input. The resource reader
returned `stats-layout-unreviewed`, leaving the current potion count unknown
in that read. The receipt is `.local/w101-bastion-training-01/observation.json`.

The foreground refill attempt verified an exact baseline of one usable
bottle out of four from the Tiny HUD. The sigil interaction and selection
of Conjuration were accepted and released. The client showed a loading
screen and the owner reported an expired session. The visit returned exit
2 before instructions or Play, with no verified potion gain or Idle.
Receipts are `.local/w101-bastion-training-01/refill.json` and the linked
visit and refill artifacts. The owner restarted the client.

The fresh process restored and disconnected its read-only hook, but the
first observation had no quest objective or interaction prompt. That
observation did not qualify the new session for a refill. See
`.local/w101-bastion-training-01/restarted-observation.json`.
A later fresh observation verified the Mini Game Sigil with no loading
and confirmed observer cleanup. The retry waited for foreground focus and
reached the Conjuration board after its countdown. See
`.local/w101-bastion-training-01/restart-ready-observation.json`.

The retry reached level 5 at 5,626. After the board close, a fresh frame
showed High Scores. The route then closed High Scores and observed the
sigil, with no Rewards screen or Continue receipt in between. The final
read verified native Idle and an exact potion count of 1/4, unchanged
from the start. The retry returned exit 2 (`rewards-unverified`). Its
wrapper and artifact paths are in
`.local/w101-bastion-training-01/retry-refill.json`. The earlier level-five
trial did observe Rewards and Continue, so the new result establishes
inconsistent reward outcomes for the same cutoff. A fresh attempt should
test a natural ending instead of repeating this early exit unchanged.

The existing 20-minute heartbeat was reactivated and updated with the refill
order, exact one-potion rule and the dungeon entry gate. It prioritizes any
unresolved return to Idle and skips new visits while a previous operation is
active. It does not count read-only checks as client upkeep.

**What this evidence does not prove**

The offline checks do not qualify taking or winning a live battle. The
staging read does not verify the adjacent dungeon or a potion gain.
