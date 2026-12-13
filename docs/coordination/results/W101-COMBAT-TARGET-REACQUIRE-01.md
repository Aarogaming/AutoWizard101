# Reacquiring a selected spell’s recipient

The Battle turn used to end on the first post-selection read that omitted its intended target. In a staged party roster another enemy could occupy the same rectangle while the intended combatant was missing. The existing identity check correctly withheld that click, but the turn could never recover when the original target returned in a different place.

Battle now holds the pending target action while refreshing the same duel, round, wizard and selected spell. A missing combatant may reappear at new bounds. The existing checks still require the exact subject, role, enabled status and positive alive evidence before the second click. Observation, timeout and input budgets still apply. Submission or resolution closes the targeting opportunity for the rest of the round. A later flicker cannot reopen it. Victory or defeat is reported independently of whether Luke cast the spell. In a continuing Battle, a fresh next hand for the living wizard can proceed with the previous turn unattributed.

## Replay

The scheduled Combat Review card and bundled Rust coach reproduced these two decisions from saved hands with input disabled. The scheduler tests reused their card, caster, recipient, duel and round IDs. The temporary disappearance, substitute occupant, shifted bounds, action confirmations and terminal frames are staged.

| Recording | Round | Card instance | Recipient |
| --- | ---: | ---: | --- |
| Raid | 2 | Wand `5309818` | Enemy `2441513947993977929` |
| Night Orb | 1 | Wild Blade `4880430` | Luke `1688849862594384` |

Both staged returns dispatched exactly one card selection and one target selection at the new bounds. Four additional cases kept the target missing until victory, defeat, the next hand, or the read limit. Each sent only the card selection and credited zero casts. Before the change, all six regressions failed. A seventh rehearsal ran the parent Battle card through a disappearing enemy, animation, stale target panel, next hand, verified second action, victory and Idle. It reported the first action as unattributed and the simulated battle outcome as `Unknown`.

The Release test run passed 143 cases with `FullyQualifiedName~W101CombatTurnOperationTests|FullyQualifiedName~W101CombatBattleOperationTests|FullyQualifiedName~W101PartyReviewCardTests|FullyQualifiedName~W101QuestCombatAdmissionTests`. Local receipts are `.local/party-target-refresh/before.trx` and `final.trx`. Run `python .local/quest-owner-20261128/review_party.py` for the archived coach reports. The executor’s targeted controls in this build still cover self and enemy. Single-ally healing is advisory. Live target reacquisition, cast outcomes and cleanup require separate qualification.
