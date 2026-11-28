# Supervised Twoface's Lair Battle visit

The scoped CLI binds an exact Wizard101 client, a previously reviewed
solo wizard owner, the Twoface's Lair prompt and the current client
geometry. Entry, combat and return run under one scheduler lease and one
foreground control scope. The start and focus recovery use the existing
visible countdown. The visit never sends a second entry input after an
ambiguous receipt. It continues observing under the same lease.

The combat adapter pairs the current UI tree with a fresh frame and
waits for reader restoration before dispatch. The first policy uses
reviewed Fire Dragon and Scald cards against a verified solo roster. A
Pass requires the visual button and an independently enabled tree
control. An accepted click, later planning hand and Victory each have
separate evidence. The result reader requires the centered Victory
banner while the same owned duel remains bound. Unknown and handless
scenes do not establish an outcome.

The exterior walk uses the three reversed measured segments from the
Twoface's Lair prompt to the Mini Game Sigil. It requires a fresh Bastion
landing and same-wizard pose evidence, checks movement after each pulse,
and verifies the exact destination prompt and native Idle. The local
archive confirms a connection between `Khrysalis/Interiors/KR_Z00_TwoFaced`
and `Khrysalis/KR_Z00_Hub`, but the small interior `portals.xml` lists no
doorway records. The current return stage withholds movement while an
interior exit or arrival is unresolved.

The first 99 focused tests passed with the recorded Arachna hand and the
Albino Lasher victory and negative frames loaded. The receipt is
`.local/twofaces-visit-01/paired-focused.trx`. The first live launch found
Wizard101 behind TeamViewer. That launch sent no game input.

After wiring the existing quiet-focus option into the visit, all 4,556
native tests passed with both recorded fixtures enabled. The build ran
with warnings as errors. See `.local/twofaces-visit-01/full.trx`.

The selected client matched the current window and process. Windows
declined the quiet activation request. The controller waited without
game input and showed the countdown once focus returned. Its first
owned read reported a menu while a later frame showed the Idle banner
and the exact sigil. It withheld entry. The operation directory is
`.local/twofaces-visit-01/live-155725/operations/14a134da6b79473487dae85322cf8fa6/`.

A separate fresh read resolved the prompt. The next countdown and one
released X entered the lair. The scene showed Luke SkyWalker near the
entrance with Razele the TwoFaced visible ahead and no active battle.
The run released its lease at that safe staging point. See
`.local/twofaces-visit-01/live-160540/visit-receipt.json` and the first and
fifth paired frames in the operation's `02-battle/turn-001/` folders.
The separately observed pose was `(13.67630, 565.33032, 0.20361)` with
heading `3.151628`. The zone reader confirmed
`Khrysalis/Interiors/KR_Z00_TwoFaced` and the same wizard registry key
as the earlier exterior approach. See
`.local/twofaces-visit-01/interior-210655.json`.

The interior resume sent six short forward pulses and confirmed every
release. The wizard advanced along the measured corridor before the
game moved him into the battle ring. The next frame showed Luke,
Razele and Leaf Shield in the same solo fight. The reader matched the
wizard and enemies in planning round 1. No cast was sent because the
planning cues in the active 720p layout disagreed with the previous
layout. Its turn deadline also raised a cleanup hold despite the final
worker receipt confirming that the observer restored and disconnected.
See `.local/twofaces-visit-01/live-161220/`.

Maelstrom rechecked and restored input ownership through its ordinary
quiet recovery. The updated cue recognized the saved 720p layout and
the worker's normal cancellation stopped raising the cleanup hold.
The first resumed round still correctly withheld input because two
card borders were missing. The partial hand repair uses only witnessed
card rectangles with a consistent full-row layout. It keeps the
unseen slots out of the dispatched control set. See
`.local/twofaces-visit-01/live-161716/` and `review-resume-hand-005.json`.

The partial-hand replay passed. In live round 10, the initial and
revalidation observations both selected Fire Dragon instance
`4414950`. The click was rejected before reaching either transport.
The combat input adapter expected its standalone target ID format
while the live visit uses the control scope's PID and creation
timestamp binding. The repair accepts the latter exclusively under
the named visit operation. The 260 focused checks, including rejection
of a different operation or process generation, passed. See
`.local/twofaces-visit-01/target-binding-focused.trx`.

The last resume showed Luke at 463 health during an enemy animation,
then the game returned him to the Bastion World Gate at 84 health with
no active combat. This is consistent with defeat. No successful cast or
victory was observed. See `.local/twofaces-visit-01/live-162540/`.
An independent Idle-only operation then verified native Idle twice.
The fresh pose read confirmed the same wizard at `(440, -7048, -44)`
facing `3.300000` in Bastion. The observed defeat landing differs from
the archive candidate for the interior's normal exit. See
`.local/twofaces-visit-01/world-gate-idle-212722.json` and
`.local/twofaces-visit-01/world-gate-pose-212756.json`.

The scoped return mode started from the observed World Gate landing.
The Bastion archive matched that landing to `From SilentMarket` and
supplied the route through vertices `268` to `275` and `558`. The initial
stair connector's conservative box check cleared under both tested
rotation conventions. The live walker re-observes pose and combat state
after every short pulse. The 414 focused build, navigation, combat and
Idle checks passed. See `.local/twofaces-visit-01/gate-return-focused.trx`.

The live World Gate return succeeded on all ten route legs. The
controller recorded 68 observations and 53 released movement pulses,
including 40 forward pulses. The last check confirmed the exact
`Mini Game Sigil` prompt, native Idle and position
`(21.71743, -1761.81055, -227.89850)`. The saved Idle frame shows health
back at 5,034 with the same potion indicators. See
`.local/twofaces-visit-01/live-163140/visit-receipt.json`.

## Supervised CLI modes

```text
Maelstrom.exe --w101-twofaces-battle WORKSPACE HWND PID START_TICKS WIZARD_OWNER NEW_OUTPUT [--from-minigame|--resume-interior|--return-from-gate|--flee-active]
```

The default starts at the exact exterior Twoface's Lair prompt.
`--from-minigame` adds the outbound walk. `--resume-interior` requires a
fresh verified landing in the named interior. `--return-from-gate`
qualifies only the scoped walk from the observed World Gate landing to
the minigame sigil. `--flee-active` resumes only the named solo visit
or its verified Bastion landing. A verified World Gate landing after an
owned duel also invokes that return inside the visit. A verified return to Idle
does not change the combat outcome. Create `stop.request` in the output
directory to request a graceful stop.

## Fresh second encounter

The full-health retry used the verified outbound waypoints from the
Mini Game Sigil and entered the named duel after the countdown. The
same scheduler handled movement, entry and the first two confirmed
combat inputs. The first physical foreground click sent Pass and
released the button. The next successful click selected Fire Dragon
instance `6083511`. The paired capture shows Luke's Fire Dragon
animation and mana declining from 543 to 536. Later same-duel readings
showed Leaf Shield removed from the roster and Razele's health falling
from 18,880 to 15,635 and then 15,081. See
`.local/twofaces-visit-01/live-163930/` and
`.local/twofaces-visit-01/live-164611/`.

The hover repair recognizes the white Pass label and parks the cursor
after releasing a click so a hovered card does not obscure the next
read. Its 281 focused checks passed, including the actual white Pass
frame. See `.local/twofaces-visit-01/hover-controller-focused.trx`.

The next recorded hand needed targeting or an enchant. The saved
manual Fireblade frame at 39.350 seconds in
`.local/combat-turn-5e3c900f/replay-39350.jpg` verifies the target text
and green avatar highlight after selection. The corresponding UI tree
still reports an unknown selected card and exposes the same enabled
controls as ordinary planning. The live policy withheld targeted
actions while it continued monitoring the duel. A live targeted cast
still requires an independent selection and avatar binding.

## Terminal recovery

The last paired combat frame before the landing still showed Razele at
15,081 health and Luke at 173 of 5,034. The native Flee confirmation was
visible. There was no receipt for confirming it. The next operation
verified the same client in Bastion at the World Gate without an active
hand or duel. This establishes a terminal exit without victory. The
evidence does not distinguish a defeat from a separately confirmed flee.

The recovery now recognizes the recorded Flee question and both button
faces. It requires fresh wizard, solo roster and low-health evidence
before accepting the prompt. The main visit can use that recovery under
the existing scheduler lease and preserves the terminal combat outcome.
The fixture verifies the visible control independently of dispatch. See
`.local/twofaces-visit-01/live-165854/` and
`.local/twofaces-visit-01/flee-confirmation-focused.trx`.

The second World Gate walk took 54 released inputs, including 40
forward pulses across 66 reads. The final coordinates were
`(18.39745, -1870.82935, -227.89850)`. At this point the exact Mini Game
Sigil prompt was already visible, while the return still attempted to
align with another waypoint. The revised return accepts that exact
prompt on the last qualified approach and rechecks the destination
before handing off to Idle. See `.local/twofaces-visit-01/live-170626/`.

Escape initially produced an Options reading while the game kept
showing an unchanged outdoor frame in both capture sources. Maximizing
the window refreshed that surface. The next Maelstrom attempt selected
Idle and recorded a released click, a fresh Idle state, and the visible
banner over the exact sigil. The borderless banner sits higher than the
old crop. The new bounded foreground reader verifies that banner with
fresh native state and leaves sigil evidence to the independent landing
reader. The first verified endpoint run recorded zero movement in the
new checkpoint mode. Its final read independently confirmed native Idle
and the Mini Game Sigil at the same coordinates. See
`.local/twofaces-visit-01/minigame-idle-recovered-221944/` and
`.local/twofaces-visit-01/live-172426/visit-receipt.json`.

The final source passed 314 focused checks and all 4,565 native tests
with the real 720p combat, Flee prompt, sigil arrival and borderless
Idle evidence enabled. Scoped whitespace and analyzer checks passed.
See `.local/twofaces-visit-01/borderless-idle-focused.trx` and
`.local/twofaces-visit-01/final-supervised-full.trx`.

## Interior candidate evidence

The current installed interior archive (SHA-256
`c99a96cc9d65f5f9d3fe72351b8678117f62259cca3ab28e497c86ef5a0be4e2`)
contains a uniquely named `TeleportVol_Teleport location` centered at
`(-0.87138, 3.55919, 0.04913)`. Its exact enter event is shared with a
`StartZone` trigger, consistent with the confirmed Fireglobe exit record
structure. The trigger's shape is unresolved. The collision review
found a low, continuous floor from navigation vertex 33 to 25 and an
obstacle envelope near the end. The bounded candidate approach from
`(-40.577, 330, 0.203)` toward `(-30.914, 225, 0.205)` stays short of that
envelope. The candidate must be checked from a current settled interior
pose, release on observed loading, and verify a fresh Bastion landing.

Bastion's archive labels `(-1200.687, -1821.447, -278.128)` as
`from TwoFace`. This is 169 planar units from the nearest measured
return waypoint, outside the currently admitted exterior connector.
The archived connections give a place to measure from once a live exit
is observed.

## Windowed 1440p retest

The new outbound connector starts from a verified Mini Game Sigil prompt
and the actual settled position. A prior wake attempt opened Options
without updating the foreground capture. Minimizing and restoring the
window brought the render surface back without changing its 2544 × 1372
window dimensions. After paired UI and screen recognition, Maelstrom
closed Options and walked to the exact Twoface's Lair sigil. It released
the entry action, crossed the loading boundary and verified the active
duel inside. See `.local/twofaces-visit-01/live-183808/`.

On round 1 it selected Fireblade and verified Luke's targeting highlight
before sending the target click. Round 2's Fire Dragon lowered Razele
from 18,880 to 17,190 and then 15,831 HP. Leaf Shield fell from 3,730 to
329 HP and disappeared from the live roster. The opener and subsequent
same-duel runs shared duel ID `2428566099064065624`. The targeted inputs
and next hand are recorded. Fireblade damage attribution was unverified.

The first right-click released cleanly, but writing its receipt failed
on a default JSON value. After that repair the next same-duel run
independently verified two discards, Primordial and Empowerment, each
by checking the exact same-round hand before and after. See
`.local/twofaces-visit-01/live-184804/`.

Repeated Power Link target clicks at the arena model did not consume the
spell. The repaired target binding uses Razele's exact live health
control, cross-checked against his participant identity and displayed
health. The 296 focused checks include a real 1440p targeting frame and
a removed-label negative. In the live resume of the same duel at round
24, the new target click was accepted and released. Power Link was gone
from the round 25 hand. Razele stayed at 15,831 HP, so the effect could
not be attributed. See `.local/twofaces-visit-01/boss-health-target-final.trx`
and `.local/twofaces-visit-01/live-185712/`.

The low-health recovery sent Flee in round 26 and confirmed release.
The larger window exposed two independent visual-recognition faults in
the confirmation dialog. OCR padding exceeded the pixel budget, and
isolated border rows looked like breaks in the Yes and No button faces.
The revised reader passed replay of the actual 1440p prompt, including
the exact Yes position. The live recovery never recorded a confirmed
Yes click. Luke was at 160 / 5,034 health in his last captured planning
hand. A later read saw loading, and then a fresh read saw the same
wizard out of combat at `(-260, -7560, 0)` in Bastion.
See `.local/twofaces-visit-01/live-190047/`,
`.local/twofaces-visit-01/live-190342/` and
`.local/twofaces-visit-01/interior-000404.json`.

The alternate arrival is outside the former World Gate prompt
catchment. Archive vertices 266–268 and sampled floor heights provide
a connector from the actual landing to the measured walk. Floor
support was checked at 41 stations across each original segment and
at offsets up to 50 units. The connector subdivides the nonlinear
ramp using the sampled floor heights. The return rejects other
spawn poses, retains its normal floor and progress bounds and
refreshes position before retrying an unacknowledged released pulse.

The first two turn attempts produced no verified movement. The next
runner crossed the lower connector and stopped at the ramp after an
unverified heading update. The repaired admission independently read
the same settled checkpoint at `(63.73269, -7226.81299, 0)` twice
and resumed from the appropriate route leg. The completed walk logged
66 reads, 10 reached route legs and 50 accepted and released movement
pulses. Maelstrom confirmed the exact Mini Game Sigil and independently
verified native Idle at `(0.53668, -1866.09204, -227.89850)`.
See `.local/twofaces-visit-01/live-191242/visit-receipt.json`.
The restored window retained the windowed 1440p geometry.

The visit exercised the live runner, verified Fire Dragon's effect and
qualified the alternate Bastion return through native Idle. It required
supervised repairs across several process runs in the same duel.
An automated victory and the normal victory exit remain open.

The final focused suite passed 301 checks and the full native suite
passed 4,602 with the retained combat replay fixtures enabled. See
`.local/twofaces-visit-01/defeat-pad-resume-focused.trx` and
`.local/twofaces-visit-01/twoface-recursive-final-full.trx`.

## Pre-entry combat audit

The temporary preparation snapshot is
`.local/most-recent-player-stats.json`. The 8:25 p.m. Eastern character
sheet and independent same-client registry check confirmed Fire Luke
SkyWalker at level 107, with 5,034/5,034 health, 543/543 mana,
107/107 energy, 176,149/450,000 gold and four usable potions. The sheet
also showed +72% Fire damage, +22% Fire accuracy, and 30% Fire and Life
resist. These stats came from the screen. The current resource layout
still reported `stats-layout-unreviewed`. The independent follow-up
found the same wizard in native Idle with the Mini Game Sigil prompt.
The screenshot and later identity receipt are retained under
`.local/w101-combat-prep-live-20261123-202459/` and
`.local/twofaces-visit-01/character-sheet-identity-012625.json`.
The snapshot keeps the equipped deck, card inventories, other combat
modifiers, and current pip state unqualified. Another wizard shares
the name, so reuse requires a fresh registry identity and context.

| Stage | Reusable evidence or implementation | Missing for a reliable loop |
| --- | --- | --- |
| Analyze wizard | Registry-bound wizard identity, observed school, current HUD, and an independent Idle check | A verified equipped loadout and combat stats, including per-school damage, resist, pierce and pip settings |
| Analyze encounter | The local 1,851-entry boss dataset has an exact Razele entry. Its Life school, Bastion zone and 18,880 HP agree with live receipts. The same live encounter showed Leaf Shield with 3,730 HP. | A product binding by zone and encounter identity. The retained Razele entry has no cheat rules, so those rules remain unknown. The existing name resolver has a substring fallback that should not admit a battle target. |
| Pick and verify deck | Existing deck-profile tags and planning actions, local card catalogue and legacy deck-builder reference. | A reader for the equipped deck and its card counts, a planner that uses cards the wizard owns, and a verified out-of-combat equip step. The documented profile switching policy is not a working live path. |
| Build combat plan | Live hand candidates include exact spell instance and template IDs, school, accuracy, castability, treasure/enchant status and decoded effects. The live solo planner binds these values to fresh card pixels and roster. Rust has a tested evaluator and a coach path for curated inputs. | Numeric regular, school and shadow costs for the live instance, known active wards, charms and ongoing effects, verified encounter rules, and a reliable join from archive templates to the actual deck and instance. The Rust coach does not decide the supervised live Twoface's Lair run. |
| Play and verify | The supervised CLI sends fresh scoped inputs. Fire Dragon's damage, hand changes and a defeat-return have live evidence. | A live producer of actor, spell, target and outcome for each cast. The turn runner's action evidence field is populated by tests, while its live reader can advance a verified round without attributing the prior action. A disappearing card alone cannot distinguish damage, a fizzle or another outcome. |
| Repeat | The scheduler owns the scoped visit and the Fairgrounds visits can refill potions. The named visit has verified recovery from both Bastion landings. | The normal victory exit and a full supervised battle without an owner handoff. The native deck's `PrepareBattle` still rejects dispatch, so a successful Fairgrounds card cannot automatically start the next battle today. |

The existing MCP `plan_combat_turn` takes explicit player, enemy and
hand facts and returns one proposal. It is suitable for offline
comparisons with the recommended plan. It cannot fill missing stats,
choose an equipped deck or verify a live action.

Round 31 of the saved duel confirms seven Life pips in the ordinary
slots and two shadow pips. Luke had 160 HP, and the hand showed
Reshuffle, Primordial, Empowerment, Sharpened Blade and Wild Blade.
Pile capacity says nothing about the affordability of a particular
Fire spell. The new planner prioritizes a reviewed playable attack
at pip capacity, a strong direct attack over setup when its unmodified
damage covers the observed roster, and verified hand cycling when no
supported attack can be played. It protects the known eligible heal
and blade combinations. It still uses live castability and fresh
card controls to authorize input. On the reviewed Wild Blade variant
it recognizes both +45% school-specific effects.

The scheduler wrapper previously returned a successful stage's state
when ownership disappeared at the next boundary. The visit now reports
interruption, preserves whether a terminal outcome was actually seen,
and records pending battle and Idle verification separately. Entry
readiness, same-owner outcome recovery and Idle must each be observed
before a routine can start another encounter.

The build order is wizard and loadout observation, exact boss and
roster matching, an offline deck recommendation with an explicit
usable-card count, and a per-round planner with reviewed outcomes.
The existing scheduler can then own the deck confirmation, sigil,
turns, terminal scene and safe return. A repeat policy can launch the
next battle or Fairgrounds visit after those observations agree. The
current audit keeps the equipped deck and the live outcome producer as
the first missing dependencies.

The pip-capacity and ownership changes passed 304 focused checks and
4,605 native checks. Scoped whitespace and analyzer validation passed.
See `.local/twofaces-visit-01/pip-capacity-and-ownership-focused.trx`
and `.local/twofaces-visit-01/combat-preparation-final-full.trx`.
These changes were tested offline.

### Live visit checkpoints and pane benchmark

The supervised visit updates `twofaces-visit.json` before entry, battle,
the verified gate recovery or victory return, and completion. The
operation ID and timestamp make the checkpoint readable while Maelstrom
is running. A saved sigil dispatch still leaves outcome verification
pending when the entry stage is interrupted. Possible movement during
entry leaves Idle verification pending until it is independently
confirmed. The checkpoint grants no scheduler or dispatch authority.

The existing native screen grid was benchmarked with two retained combat
frames per resolution and 24 warm trials per frame and mode. Reading only
the center column (sectors 2, 5 and 8) changed the combined crop and CPU
buffer-read median from 1.12 to 0.37 ms at 1282 × 759, and from 4.33 to
1.46 ms at 2544 × 1372. Logical ARGB bytes fell from 13,961,472 to
4,653,824 per read at the larger size. All nine separate sectors retained
the full byte count. The held-out odd-size crop recovered 64 of 64 source
pixels across the sector boundary. Live capture, OCR, encoding and DPI
costs remain unmeasured. See
`.local/w101-saved-pane-benchmark-20261123-202612-b1dd7ff4/benchmark.json`.

### Deck capture and display recovery

The supervised command has a `--capture-loadout` mode. Supply the
verified 64-character wizard key in place of the numeric combat owner
ID. The mode uses the same control scope and countdown, requires the
same wizard at the Bastion Mini Game Sigil, and opens the card pack
with `P` after two consistent complete UI trees. It reads a foreground
window frame, closes the book based on newly observed UI state, and
independently checks native Idle. The frame is a candidate for reviewing
the deck and does not qualify a card pool or authorize an equip action.

The first attempt rejected a two-second-old opening observation. The
second attempt opened and closed the book in the current UI tree and
restored Idle, while the window capture still showed the previous Idle
image. The separate wake attempt exposed the same disagreement in
Options. Temporarily maximizing the window refreshed the display. A
supervised selection of the visibly labeled Idle button followed by
an independent Maelstrom read confirmed native Idle, closed Options,
the same sigil, and observer disconnect. Source receipts are in
`.local/w101-deck-evidence-01/`, including
`idle-verified-after-window-refresh-014801.json`.

The 8:58 p.m. retry showed `SPELL DECK` and `Boss Deck` in the actual
captured pixels. Both `P` actions released, the next tree showed the
closed book, and an independent Idle check completed. The provisional
caption rule expected `Main Deck` and consequently recorded Unknown,
even though the frame and OCR were saved. The rule now checks for the
actual `SPELL DECK` header. The original live receipt is retained
unchanged at `.local/w101-deck-evidence-01/live-205825/visit-receipt.json`.
The displayed name does not independently verify the equipped deck,
main and treasure spell identities, or per-pool copy counts. No fight
started during this capture pass.

The focused Options fallback reuses the existing OCR classifier, the
same-owner backend menu state, the observed title, and the ordered
Idle/Help/OK row. It supports the retained 2560 × 1440 Tiny UI image
when whole-window OCR misses Idle and OK. The stale Idle image produces
no action control. The original general recognizer stays first for
other layouts.

The full native run completed with exit code 0 and 4,621 passing tests,
including replay of the recorded spellbook, deck title, solo battle
hand, and both Options recovery images. Scoped whitespace and analyzer
checks passed. The project board validated 30 workstreams. The separate
strict claim-evidence audit still reports historical missing paths,
uncommitted registry entries, and incomplete release notes. See
`.local/w101-deck-evidence-01/deck-evidence-final-full.trx`.

The final live run at 9:03 p.m. Eastern exited 0 with
`deck-frame-saved-and-idle-verified`. Both the machine reading and visual
review showed the `SPELL DECK` header and `Boss Deck` name. The report
records the closed book and independently verified native Idle. See
`.local/w101-deck-evidence-01/live-210311/visit-receipt.json` and its
separate `idle/idle-recheck/idle-cycle.json` artifact. Windows remained
maximized after the rendering recovery. The game still showed its
2560 × 1440 resolution and fullscreen off. The run did not enter a
duel or edit a deck.
