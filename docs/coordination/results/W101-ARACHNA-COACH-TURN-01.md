# Solo Arachna battle readiness

The 115-second read-only observation ended with the wizard facing the
Arachna Gladiators near Old Cob. The capture produced 5,744 verified video
frames, 115 UI trees, and no planning hand. The command exited 0.
Both observer windows confirmed hook restoration and cleanup. Maelstrom
sent no game input, so the clip establishes the starting position and
available encounter.

The Rust response's caster, card instance and target can now supply the
existing turn runner's planner callback. The adapter checks the reply
against the submitted Rust context and the current native snapshot. It
resolves targeted advice by subject identity and keeps the existing
post-selection target check. Area advice requests a card selection only
and leaves outcome verification to the same runner. It requires a live
enemy control and does not assign a target seat to an area spell.

The two-enemy scheduler test uses inert controls and independently
supplied action observations. It confirms that the first targeted spell
goes to the second enemy and the next spell to the first. The runner
rechecks its plan on a new read before each selection and uses one
scheduler lease for both rounds. This is an offline integration check.
The active Battle card still lacks live selected-card and target
confirmation and a live action observation tied to the caster, spell,
target and round. Without that binding, there is no live Battle runtime
to take over after walking into the Gladiators.

## Client layout follow-up

The existing typed participant reader starts from `CombatantDataControl`.
Recovering that structure can help cross-check the connection to the
participant object and visible status. The card reader starts from
`SpellCheckBox`, follows its spell pointer to `GraphicalSpell`, then
follows the template pointer. Trace those types for card members, and
pair the field evidence with captured card-state changes. Recovered
structures and live cast confirmation answer different questions.

## Sequence requested by the owner

Start from native Idle with the countdown. Walk forward into the
Gladiators. After a verified battle exit, travel to the Bastion and
approach the minigame sigil. Use qualified runs to refill four usable
potions, measuring the actual charges. The owner also authorizes Team Up
volunteering for training and ordinary potion use between visits. The
one-time app reminder records this sequence.

Conjuration previously verified usable potion gains from two to three
and from three to four in standard visits. That evidence predates Quick
Refill. Read the actual usable charges before and after each run rather
than using score or Rewards alone as a refill result. See
[the Conjuration live receipts](W101-CONJURATION-LIVE-EVIDENCE-01.md).

Local receipts include `.local/w101-arachna-solo-01/capture-command.json`,
`encounter/encounter.json`, `turn-focused.trx`, and `native-full.trx`
under that evidence directory. All 4,504 native tests passed. Whitespace
and analyzer checks passed. No live approach, cast, travel, Team Up, or
potion action ran in this check.
