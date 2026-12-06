# Combat observation across hidden hands

The retained Arachna Gladiator trace returned 49 matched planning readings
with three combatants. Across another 21 reads after the hand disappeared,
it returned no matched duel. The worker previously queried the duel manager
only while its latest UI walk yielded a combatant identity.

The opt-in observer now anchors to the living player in a planning read with
one player, a complete observed roster and a matching duel. If the combatant
controls disappear, it checks the current manager using the anchored owner
and requires the same duel ID and a non-regressing round. The new observation
is reported as a separate continuity candidate with its original anchor
timestamp. Loading, ambiguous ownership, a changed duel or an anchor more
than two minutes old clears the binding. Fresh UI ownership still takes
priority. The established field and manager layouts are unchanged.

The native validator checks the distinct record and rejects expired anchors,
owners absent from the current duel, conflicting fresh bindings and an
asserted winner. A continued phase can help the Battle adapter keep watching.
It establishes neither a cast result nor a terminal battle outcome. The
live Battle entry and dispatch gates remain in place. No gameplay was
started for this change.

The retained recording is under
`.local/w101-live-combat-entry-01/entered-battle/`. The new checks exercise
loading reset, same-duel phase continuation, ownership and freshness
rejection, and the unchanged cast and outcome gates.

The warnings-as-errors native build and all 4,542 native tests passed.
The two focused Python suites passed 89 UI-tree and 17 duel-reader checks.
The native receipt is
`.local/w101-twofaces-battle-preflight-20261123-150140/duel-continuity-full.trx`.
