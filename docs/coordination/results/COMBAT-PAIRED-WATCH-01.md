# Auto-quest and Battle integration audit

The deck host can observe the active quest, parse an Assault objective and distinguish the current prompt from the destination. The Rust progression conductor and C# step dispatcher cover navigation, dialogue, sigil entry and combat in offline dungeon replay. The production Battle card still blocks general live dispatch in `JobDeckHost.BattleBlock`. The dispatcher factory is exercised by the full dungeon replay. A live binding for a specific movement or combat operation does not demonstrate an assembled Palace run.

The supervised encounter path already uses `W101LiveBattleReading`, first consulting the existing combat planner and then the general combat fact adapter. Its Twoface and Sea Chicken entry and recovery checks depend on the encounter. For a Palace run, bind the verified entry, the local wizard and a fresh planning hand, then verify battle exit and journal advancement separately.

## Recording and review

The optional native command `--watch-w101-combat-paired HANDLE PID START_TICKS WATCH_SECONDS NEW_OUTPUT WORKSPACE` uses the existing combat trigger. The watcher lends its capture source to the paired encounter recorder. A clip records video and sequential backend quest and combat observations. The existing 30-minute clip ceiling still applies. A timer expiry is recorded separately from a verified exit.

On verified exit, a completed paired recording queues the same offline Battle card used by `--replay-battle-card`. Reviews run serially outside the capture callback. The encounter manifest and video are under `clip-NNN/training`. Inspect `clip.json` for exit and pairing evidence and `review.json` for the review report or failure. When the encounter exceeds the deck's 32-file pin limit, each observer window is reviewed in order. The ordered report index preserves the individual receipts. Neither recording nor review sends gameplay input.

## Evidence

The saved trigger sequence matched all eleven labeled frames, including two starts and a verified exit. The recorded Twoface mentor encounter replayed 623 backend trees and 177 planning-hand observations. All 177 lacked a bound round. A separate recorded Twoface opening hand produced a Fireblade recommendation. Neither replay demonstrated a cast or a victory. Evidence for this audit is under `.local/quest-battle-audit-20261128-011723`.

The newer Night Orb round check independently isolates player identity as a second issue. Sixty trees contained seven planning observations from round 6. Each had three player characters and no local-owner binding. The deck replay marked all seven unbound and issued zero proposals. Preserve a same-session local character identity alongside the duel and round when recording multiplayer training.

The roster-order check placed the three players in all six orders across those seven observed hands. The Battle card withheld all 42 derived cases. In a separate round-2 frame, a previously reviewed 4,654 HP globe and 4,654/5,073 nameplate supplied the visual identity cue. Replaying its four combatants in all 24 orders kept the Rust coach's Wild Blade on the same caster. The visual harness used reviewed labels, preserved the frame hash and withheld missing or ambiguous cues. It also used isolated single-enemy and synthetic area-target probes. These are variations of existing observations. They do not establish a new live hand or automatic OCR accuracy. The evidence is under `.local/quest-battle-audit-20261128-011723/nightorb-order-check`.

The worker obtains profile/resource identity at the end of an observer window when explicitly requested. Its planning rows do not contain that character key by default. A multiplayer binding therefore needs evidence from the same planning hand before the recorder can hand a local caster to Rust. The Battle card includes a reason for unavailable ownership and preserves the rest of a recording when a player ID or duel ID is missing.

The walkthrough recorder added in `90770a86` offers a routed recording and distillation capability. Its Zander fixture supplies positions and dialogue and verifies a route plan. A completed guided walk still needs independent position and journal evidence. Grounded poses should be prerequisites for promoting route anchors.

## Quest and training checks

The quest dispatcher checks that a Battle runner is configured before it approaches a fight from outside a dungeon. To record sigil entry it verifies the bound exterior, the interaction prompt, the released input and a fresh reading from the expected interior. Replay covered a ten-second countdown followed by loading and a settled landing at twelve seconds. The Palace still needs its own confirmed entrance and interior binding.

Walkthrough training now requires fresh position and zone evidence for both motion samples and recorded key events. A measured coordinate of zero is valid. An absent coordinate leaves a gap in the training trace. The combined quest, walkthrough, recording and Battle replay run passed 108 focused tests. See `.local/quest-battle-audit-20261128-011723/integration.log`.
