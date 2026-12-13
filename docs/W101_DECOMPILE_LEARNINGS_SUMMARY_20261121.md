# What we've learned from the client decompilation — and what we did with it

2026-11-21. Owner-directed session: decompiled the installed, reviewed Wizard101
client (`818dbe66…`) offline with Ghidra, then used what it revealed to improve
Maelstrom's own combat decision code. Full technical detail is in
`docs/W101_CLIENT_DECOMPILATION_20261121.md`; this is the shorter version to hand off.

## What we learned

A full static decompile of the client, followed by turning ~2,200 anonymous
functions into real named methods (using the game's own embedded debug/profiler
strings — things like `ClientBattlegroundManager::OnZoneLoaded` were already sitting
in the binary as plain text), gave us a real map of the combat engine:

- **The combat math lives in `Common\CombatResolver\`**, not `Client\` — meaning the
  client contains real, shared combat simulation code, not just a renderer that
  trusts the server blindly.
- **Five real classes drive it:** `CombatParticipant` (pips, health, auras),
  `CombatSpellEffects` (damage/heal/stun/confusion/dispel processing),
  `CombatResolver` (the actual per-round pipeline), `Duel` (targeting), and
  `ClientDuelManager` (the network message handlers that sync duel state).
- **Two real mechanics our own evaluator didn't model at all:**
  - **Wards** — a depleting damage-absorption shield, named as its own resolver
    step (`ProcessWards`, `ProcessEquipmentEffectWards`, `ProcessMultiroundWards`),
    mechanically distinct from the flat resistance stat we already had.
  - **Critical hits** — a named, separate resolution step (`ProcessCriticalHitEffect`)
    we had zero concept of.
- We did **not** recover the exact formulas, percentages, or thresholds for either —
  only that they're real, separate mechanics distinct from what we had. We're
  explicit about that boundary in the code and below.
- A `DiegoCombatObserver` class genuinely exists in the client, directly relevant to
  the `W101-DUELING-DIEGO` workstream.
- Confirms independently, from a completely different angle, something this session
  already found by tracing the code by hand: the Battle card is still registered as
  `Planned`, not wired to anything live.

## What we did about it

Used those two confirmed-but-unquantified mechanics to improve
`crates/maelstrom-core/src/combat_turn_evaluator.rs` — **new, original Rust code**,
not anything copied from the decompile. Committed as `a52188c`:

- `CombatantState` now has a `wards` field (depleting shields, stack multiplicatively,
  separate from resistance).
- `CombatTurnEvaluator` now has `critical_chance`/`critical_damage_bonus`, folded into
  damage estimates as an **expected value** (`raw × (1 + chance × bonus)`) — explicitly
  never a guaranteed roll.
- Both default to a no-op (empty wards, zero crit), so nothing that already called
  this evaluator changed behavior.
- 5 new tests, all passing: ward absorption and stacking, a warded hit correctly no
  longer reading as lethal, crit-adjusted expected damage, a borderline hit tipping
  into "lethal" once crit is modeled, and an explicit regression guard on the
  backward-compatible defaults.
- Full gates green: 17/17 on the evaluator, 353 across the whole Rust workspace,
  clippy and fmt clean.

## What this is not

- Not a verified damage formula — the numbers anyone plugs into `wards` or
  `with_critical_hit` are still their own estimate, exactly like the pre-existing
  `gear_damage_multiplier` already was.
- Not wired into anything live. The evaluator still has zero production callers —
  this makes its math more honest, not more connected.
- Not a copy of KingsIsle's code. The decompile told us *that* these mechanics exist
  and are separate from what we had; the implementation is new.

## Where to look

- `docs/W101_CLIENT_DECOMPILATION_20261121.md` — full technical handoff: every class
  found, every method name, methodology, and the Ghidra project location.
- `crates/maelstrom-core/src/combat_turn_evaluator.rs` — the module doc comment at the
  top states the same provenance note in-code.
- Commit `a52188c` on `maelstrom/rust-architecture-v1` — not pushed.
