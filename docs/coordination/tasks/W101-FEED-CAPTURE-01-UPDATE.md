# W101-FEED-CAPTURE-01-UPDATE — status update for the Codex feed-capture handoff

2026-11-23. Addendum to `docs/coordination/tasks/W101-FEED-CAPTURE-01.md` (unchanged, still the
primary brief and still governs all the same hard boundaries and not-authorized items). This
file only adds what's changed since that handoff, and why the packet-feed path is now the
higher-priority one.

## 1. The capture-driver blocker is cleared

Npcap is installed and running (`Get-Service -Name npcap` → `Running`/`System`). See
`docs/coordination/results/W101-NPCAP-INSTALL-STATUS-01.md` for the install evidence. Re-check
that service status yourself before relying on it — don't trust this note's timestamp.

## 2. New evidence: the memory-offset path for cards/participants is confirmed still locked

Independent of the feed-capture work, two things happened in parallel that strengthen the case
for the packet-feed path specifically:

- A live `ui-tree-watch` read against the running `818dbe66` client (see
  `docs/coordination/results/W101-LIVE-BACKEND-READ-01.md`) got a real live quest
  (`"Accompany Old Cob in The Hive"`) but the combat reader fell back to the old `deimos`
  layout and did **zero** card/participant reads on current-build `818dbe66`.
- Gate-1 static decompile (`docs/coordination/results/W101-COMBAT-LAYOUT-GATE1-818DBE66-01.md`
  §4d/§5b) confirms why: `GraphicalSpell` and `SpellCheckBox` have **no Ghidra-bound methods or
  vtable at all** on this build (only an RTTI type-descriptor label each) -- the struct-recovery
  technique that worked for the control side (`spell_pointer`/`grayed`/`participant_pointer`, all
  confirmed) cannot reach `spell_id`/`treasure`/`template_type` without a much deeper manual xref
  trace. This is independently verified, not a guess: `RecoverControlStruct.java GraphicalSpell`
  and `...SpellCheckBox` both return `NO_METHODS`, confirmed by a symbol-table search that found
  only each class's `RTTI_Type_Descriptor` label.

**So:** the memory-offset route to card data (`SpellID`/`IsTreasureCard`/etc.) is not close on
this build, and the DML feed (`W101-PACKET-MAP-01.md`) gives the same fields directly from
`MSG_CombatHand`/`MSG_CombatMoveSelection`. The feed path isn't just an alternative anymore --
right now it's the only one of the two that's actually close to producing card data on
`818dbe66`.

## 3. Everything else in the original handoff is unchanged

Same hard boundaries (passive/read-only only, no injection, no traffic modification, owner's
explicit go before any capture, exact target identity + countdown + cancellation), same "not
authorized" list, same acceptance bar (exact commands/exit codes, PCAP + SHA-256, cross-check
against an independent observation, no "qualified" claim from one capture). This note doesn't
add or remove any of that -- it only says the driver blocker is gone and gives the fresh reason
the feed path is worth prioritizing.
