# Mutation Chamber B entry, turn and battle outcome

Observed on November 19, 2026 (America/New_York) on the reviewed `818dbe66` client. The owner manually handled dialogue, deck selection, combat and the ending. Maelstrom sent only the one separately requested sigil X. The window recorder collected no audio or input events. Each game-window clip ran with a single owned backend operation at a time, and the follow-up observers confirmed hook restoration and cleanup.

## Sigil entry

The first passive clip caught native Idle outside the sigil. After the owner signaled readiness, the second passive clip and UI trees established the exact prompt `Mutation Chamber B`. Neither clip showed entry.

The new source CLI command `interact-once --prompt "Mutation Chamber B"` requires the exact target window, observation and UI-tree opt-ins, and separate `--enable-module-actions`. It uses the shared scheduler and control scope, waits through the countdown, checks recent stable prompt evidence, then admits one addressed 40 ms X pulse with a mandatory release. It observes one follow-up state. It sends no wake, movement, menu confirmation, dialogue or combat command.

The live receipt records accepted and released X at roughly 6.8 seconds into the paired sigil clip. The pre-pulse hook verified the exact prompt. The immediate follow-up verified prompt disappearance. The later observer saw 14 loading samples between approximately 18 and 21 seconds. The clip shows the game entry countdown and arrival inside the chamber. The user independently confirmed entry. The action receipt deliberately records only a post-pulse UI change and leaves arrival to that later evidence. Windows reported the action countdown window visible. Its retained render does not independently establish what the owner saw.

Scoped formatting and analyzer verification passed. The warnings-as-errors C# test run passed 75 cases with filter `FullyQualifiedName~W101InteractOnceTests|FullyQualifiedName~MaelstromCliTests|FullyQualifiedName~W101ModuleInputTests`. Receipt `.local/diagnostics/sigil-5edd709b.trx`.

## One complete manual turn

| Approximate video time | Screen evidence | Backend comparison |
| --- | --- | --- |
| 30–32 s | The combat hand appears. Fireblade, Sharpened Blade, Colossal and Reshuffle are readable. The enchantment prompt appears as the owner works with Sharpened Blade. | One-second observations start seeing the planning hand at 30.18 s. Candidate names include the four visible spell names, two Fireblade instances, and two internal wand template names. |
| 33–38 s | One ordinary Fireblade displays +35%. The strengthened Fireblade displays +45% by about 38 s. | Sharpened Blade disappears from candidate rows after 32.21 s. The hand list gets shorter over subsequent samples. File evidence does not assign each removed card to a discard or establish an enchantment identity from the backend. |
| 39–41 s | The selected card stays highlighted while the UI asks the player to select a target. The hand then closes. | 39.30 s still shows the hand. 40.29 s shows planning UI without the hand. From 41.30 s onward neither is visible. The selected-card field never becomes known. |
| 47.4 s | The game shows the +45% Fireblade buff during spell resolution. | No matching buff or duel phase field was qualified by the backend. |

The turn clip contains 3,374 decoded frames over about 60.1 seconds and zero queue drops. The observer returned 60 trees, zero failures and 10 visible-hand observations. It reported 33 participant type mismatches and zero accepted combatants. Backend card presence supports recognition of the visible hand. It does not confirm a selected card, a target or that card's effect.

## Battle ending

A separate passive clip shows the finishing animation and a readable `VICTORY!` at 17.5 seconds, together with `GOAL COMPLETE: COLLECT TRUE ESSENCE`. The observer completed with 58 trees and two tree failures, then restored and disconnected cleanly. No tree showed the hand or a qualified duel phase. Sixteen showed dialogue. The transition into dialogue is supporting context, while the game banner is independent victory evidence.

Keep hand visibility, target selection, the observed effect and battle outcome separate in future replay. The evidence supports a visual targeting cue and an independent visual victory cue. It leaves participant data, backend selection and backend victory as unqualified fields. The turn and ending clips are separate windows with no claim of uninterrupted video between them.

## Local evidence

- Sigil `.local/combat-sigil-34c9bf63/`. See `interaction.json`, `sigil-interaction.json`, `sigil-after.json`, the follow-up combat observer trace, and `video/capture.mp4`.
- Turn `.local/combat-turn-5e3c900f/`. See `hand-and-effect.jpg`, `fireblade-effect.jpg`, the combat observer trace and `video/capture.mp4`.
- Ending `.local/combat-turn-f9ad7da4/`. See `victory-17.5.jpg`, the combat observer trace and `video/capture.mp4`.

Backend UTC samples are aligned approximately to the visual source clock using the local UTC/monotonic anchor and source frame timestamps saved in each run. This is a phase comparison at roughly one backend sample per second.
