# Battle continuation on a verified next round

The battle runner can continue under the same scheduler lease when a
fresh observation confirms the same duel, the next consecutive planning
round and the same living wizard after the final input was accepted and
released. The runner plans the new turn from fresh evidence. It neither
retries the previous input nor credits its spell or pass when action
attribution is missing. The standalone one-turn adapter still requires
action attribution to complete.

The battle receipt counts unattributed turns separately. A later victory
can authorize the independently verified Safe Harbor and Idle sequence.
An observed victory with an unattributed turn leaves the automated battle
result unverified.

Two scheduler tests cover a missed action observation followed by a fresh
turn, observed victory and verified Idle, and refusal to continue when a
new round has no confirmed living wizard. The warnings-as-errors build,
scoped whitespace and analyzer checks, all 286 focused native tests, and
all 4,544 native tests passed. The receipts are `round-handoff-focused.trx`
and `round-handoff-full.trx` in
`.local/w101-twofaces-battle-preflight-20261123-150140/`.

Battle still needs a live turn runtime that can verify card and target
selection, observe the terminal result and own recovery. Sigil entry
remains blocked until that runtime is connected and qualified.

The current CLI rechecked the exact foreground client. Its five-second
observer exited 0 with the Twoface's Lair prompt visible, loading false,
native Idle true and confirmed observer cleanup. No game input was sent.
See `.local/twofaces-round-handoff-20261123/observe.json` for the receipt
and links to the UI and combat-readiness artifacts.
