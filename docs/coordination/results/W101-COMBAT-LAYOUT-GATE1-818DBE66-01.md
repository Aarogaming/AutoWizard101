# W101-COMBAT-LAYOUT-GATE1-818DBE66-01 — Gate-1 static evidence for a current-build combat layout

2026-11-23. Owner-directed "proceed" on U1 (`W101-UNLOCK-INVENTORY-01`): assemble the
`818dbe66` combat-layout evidence. **Read-only decompile research only.** This is a Gate-1
evidence packet, **candidate-only — NOT a qualified layout, NOT a source edit.**

## Ownership / coordination (read first)

`tools/w101_combat_reader.py` and `tools/tests/test_w101_combat_reader.py` are owned by
**active claim `W101-COMBAT-PARTICIPANT-DIAGNOSTICS-01`**. This packet does **not** edit them;
it supplies Gate-1 evidence and a candidate spec for that owner (or a successor claim) to
implement. No overlap is taken.

**Build-pin discrepancy (must reconcile first):** `W101-BUILD-PROFILE-01.md` pins
`d410a246…`, but the installed and decompiled build is **`818dbe66…d1114`** (verified twice,
`DECOMPILE-AUDIT-01`). The four-gate pipeline must target `818dbe66`, not `d410a246`.

**What this evidence does not prove:** static decompile only. No offset was read from a
running client; no type-stub was validated live; Gate 2/3/4 not run. Offsets below are
candidate evidence for a reviewed layout, not production values.

## 1. The `_Layout` contract (9 fields) and current status

`w101_combat_reader._Layout(spell_pointer, grayed, checked, participant_pointer, spell_id,
treasure, template_type, health, pip_pointer)`. Existing layouts are for *other* builds:
`archived-wizwalker (952,1024,None,1656,272,265,312,236,False)`,
`deimos-development-df2283f (1104,1208,1028,1888,204,197,352,244,True)`. **`818dbe66` is
absent from `_LAYOUTS`** — combat field reading is locked for the current build.

| Field | Read from | 818dbe66 evidence | Status |
| --- | --- | --- | --- |
| `participant_pointer` | control + off → participant | **1888 (0x760)** — `UpdateHealth` null-checks `*(this+0x760)` (`classdump-CombatantDataControl.c:2265`); matches deimos | **evidenced (CDC struct, 124 fields, recovered)** |
| `health` | participant + off | **252 (0xFC)** — `ModifyHealth` | **evidenced** |
| `spell_pointer` | control + off → spell | **1704 (0x450)** — **CDC struct field** (`CombatantDataControl_RuntimeFields`, recovered via FillOutStructureHelper; CDC methods don't read it, so the client reads it via its own path — deimos 1104 match) | **recovered struct (deimos-match semantics)** |
| `grayed` | control + off (byte) | **1226 (0x4B8)** — CDC struct field; reader reads 1 byte (deimos 1208 match) | **recovered struct** |
| `checked` | control + off (byte) | deimos 1028; not separately in CDC struct | **UNKNOWN** |
| `spell_id` | spell + off | not located (spell struct unrecovered) | **UNKNOWN** |
| `treasure` | spell + off | not located | **UNKNOWN** |
| `template_type` | spell + off | not located | **UNKNOWN** |

**PipState internal layout (this build, differs from deimos read order):** `schoolPips[7]`
at **+0x48**, regular at **+0x50**, power at **+0x51**, struct size 82 (ends 0x52). The
reader's deimos school ordering (schools from 0x52) **does not hold here** — a reviewed
818dbe66 layout must read schools at +0x48 (`DECOMPILE-AUDIT-01` §3.2). Pip cap = **7**
(helper `return 7`, `shared-helpers-decompiled-3.c`).

## 2. New control-side member map (this pass)

`CombatantDataControl` has only **2** recovered methods (constructor + `UpdateHealth`).
`UpdateHealth` reads these control members (byte offsets, `param_1` is `longlong`):

| Offset | Dec | Likely role |
| --- | --- | --- |
| 0x470 | 1136 | health-display sub-control |
| 0x480 | 1152 | health-display sub-control |
| 0x5f8 | 1528 | sub-control (null-checked) |
| 0x608 | 1544 | sub-control |
| 0x618 | 1560 | sub-control |
| 0x628 | 1576 | sub-control |
| **0x760** | **1888** | **dereferenced pointer → participant candidate** |
| 0x900 | 2304 | sub-control |

Constructor stores its `char param_3` at byte **1834 (0x72A)** (`classdump:311`) — a flag
member, identity unknown. The constructor's bulk writes are 16-byte-strided SSO/string
clears (indices 0x92…0xc5 → bytes 1168…1576), **not** the card fields.

**Conclusion:** the card fields (`spell_pointer`, `grayed`, `checked`) are **not** accessed
by the control's own two methods. They are read/written by other code operating on a
`CombatantDataControl*` (window update loop or a base-class accessor). Neither archived
(0x3B8/0x400) nor deimos (0x450/0x4B8) candidate offsets appear in the class dump — consistent
with a build shift. **Do not guess these offsets.**

## 3. Type-stub evidence (Gate-1 class-name confirmation)

All reader-expected type names exist in the registered binary (`DECOMPILE-AUDIT-01` §3):
`CombatParticipant` (6 hits), `ClientCombatParticipant` (2, the `_DIAGNOSTIC_TYPES` alternate),
`SpellTemplate` (27), `TieredSpellTemplate` (2), `GraphicalSpell` (6), `SpellCheckBox` (3),
`PipCount` (3), `CombatantDataControl` (2). The `_verify_type` stub path (vtable → function →
`48 8d 0d` LEA at +63 → name at +70) is the validation mechanism a reviewed layout must pass.

## 4a. Card-field trace result (this pass)

Decompiled all 20 `CombatPlanningPhaseWindow` methods (`classdump-CombatPlanningPhaseWindow.c`).
**The 6 card fields are not raw control offsets findable by name or candidate-offset search.**
`ShowSpellSelection` reads only window-`this` members (0x2f0/0x300/0x310/0x410/0x498).
`EnablePlayers` (sets card enabled/grayed state) accesses card state via **vtable virtual calls**
— `(**(code **)(*plVar22 + 0x10))(plVar22)` — and reads `lVar13 + 0x164`, not a spell/grayed/checked byte.
Reader semantics (`w101_combat_reader.py:291–332`): `grayed`/`checked` = **1-byte flags on the control**,
`spell_pointer` = 8-byte pointer on the control, `spell_id`/`treasure` = on the spell, `template_type` = on the template.
Because the binding goes through virtual calls, static offset extraction needs a **vtable-slot trace**
(decompile each card-control method, map which virtual slot reads which member) — the §4 plan refined below.

### 4b. Vtable pass result

`CombatantDataControl` vtable = `PTR_FUN_142b02990` (`classdump-CombatantDataControl.c:234`); all 32 slots decompiled (`classdump-CDC-vtable.c`). The 6 setters are **not** in CDC's own slots — they are reads/vtable-calls with varying `this`-casts (some `longlong` byte-offset, some `undefined8*` index-form); slot 26 is a RawInput handler reading input flags, not grayed/checked. Conclusion: the card fields live on a **base class**, not CDC's own vtable. Next step = **class-hierarchy trace** (find the base that owns spell_pointer/grayed/checked, then its setters). Base-class constructor candidate: `FUN_1407a1a70(param_1 + 1, …)` (`classdump-CombatantDataControl.c:370`) builds a base subobject at byte 8; it is **unnamed** in the partial dumps, so the offsets require decompiling `FUN_1407a1a70` + its vtable (next bounded Ghidra pass).

**Systematic resolution (this pass):** `CombatantDataControl` has **no recovered struct/data-type** (0 `SELF` rows from `DumpControlFields`; only functions + vtable exist). So the card fields are not extractable from Ghidra data types for this class. The proven fix = run **struct recovery** (`FillOutStructureHelper`, the technique that yielded `CombatParticipant` 50 fields) on `CombatantDataControl` to materialize its fields and offsets. This replaces hierarchy guessing with the established recovery pipeline.

### 4c. Struct recovery result (this pass)

Ran `RecoverControlStruct.java` (FillOutStructureHelper on both CDC methods, used 2/2).
**`CombatantDataControl_RuntimeFields` = 124 fields, size 2308** (`/RecoveredRuntimeStructs/`). Key offsets recovered:

| Offset | Dec | Reader field | deimos layout | Match? |
| --- | --- | --- | --- | --- |
| **0x450** | 1104 | `spell_pointer` (8B) | 1104 | **exact** |
| **0x4b8** | 1208 | `grayed` (read as 1B) | 1208 | **exact** |
| **0x760** | 1888 | `participant_pointer` (8B) | 1888 | **exact** (also independently evidenced via UpdateHealth deref) |
| 0x404 | 1028 | `checked` (read as 1B) | 1028 | **absent** from recovered struct |

**Honest status:** three of the control-side offsets (`spell_pointer` 0x450, `grayed` 0x4b8, `participant_pointer` 0x760) now exist as recovered struct fields and **coincide exactly with the deimos layout** — strong (not yet semantic) evidence they are the same fields on `818dbe66`. No 1-byte fields were recovered (the `grayed`/`checked` bools are read as bytes; `checked` 0x404 did not materialize). Remaining to confirm Gate-1: (a) semantic trace that `0x450`/`0x4b8` are read as spell-pointer/grayed (not just coincident offsets), (b) the `checked` offset, (c) spell-side `spell_id`/`treasure`/`template_type` (recover the `GraphicalSpell`/`SpellTemplate` struct next).

### 4d. Spell-side struct recovery attempt (this pass) — blocked, narrower than 4c

Tried the same `FillOutStructureHelper` technique from §4c on `GraphicalSpell` and
`SpellCheckBox` directly: `RecoverControlStruct.java GraphicalSpell` and
`...java SpellCheckBox` both returned `NO_METHODS` — Ghidra's class-recovery pass has
not bound any decompiled function to either class's namespace. `DumpGraphicalSpellMethods.java`/
`DumpSpellCheckBoxMethods.java` (address-range dumps) found 35 and 28 candidate functions
near those classes, but all are anonymous `FUN_xxxxxxxx` — none are RTTI-attributed.
A targeted symbol-table search (new read-only script `ListSymbolsByName.java`, added to
the shared Ghidra `scripts/` folder alongside the existing `DumpControlFields.java` etc.)
confirms the gap precisely: `GraphicalSpell` and `SpellCheckBox` each have exactly **one**
Ghidra symbol — their `RTTI_Type_Descriptor` label — and **no vtable symbol, no bound
method**. This is a materially deeper gap than `CombatantDataControl` had (which already
carried a recovered vtable + 2 bound methods before §4c's struct recovery ran). The struct-recovery
shortcut that worked in §4c cannot work here until either (a) a deeper RTTI/class-recovery
pass binds these classes' methods, or (b) the §4 xref trace below locates their vtable/constructor
manually, the same way §4b found `CombatantDataControl`'s own vtable and `FUN_1407a1a70`'s
base-subobject constructor. Confirms (does not weaken) the existing §4 plan's framing — the
6 unknown offsets are not reachable by a one-shot recovery; they need the dedicated trace.

## 4. Precise remaining-work plan (to complete Gate 1)

The 6 unknown offsets need a dedicated **xref trace** against `w101-client.rep` (read-only),
not member-order guessing:

1. **spell_pointer:** find functions that read a pointer member from a `CombatantDataControl*`
   and pass it to `GraphicalSpell`/`SpellCheckBox` typed access. Xref the `GraphicalSpell`
   vtable/type-stub callers; identify the control offset they load it from.
2. **grayed / checked:** find the bool members read alongside the spell pointer in card-update
   code (the reader reads `grayed` and `checked` flags near the spell binding). Xref
   `SpellCheckBox` state accessors.
3. **spell_id / treasure / template_type:** from the `GraphicalSpell`/`SpellTemplate` object,
   trace `SpellTemplate` ID load, the treasure-card flag, and the `TieredSpellTemplate`
   runtime-type discrimination (the reader's `template_type`).
4. **Confirm participant_pointer target:** validate that `*(control+0x760)` carries the
   `CombatParticipant`/`ClientCombatParticipant` type stub (static vtable trace; live
   confirmation is Gate 3/4, not authorized here).
5. Record each offset with its exact decompile citation (function @ address, line) — the
   Gate-1 audit requires named class + offset evidence, not plausibility.

## 5. Gate-2 synthetic-fixture plan (for the reader-owner)

Once offsets are evidenced, the owner adds an `818dbe66` entry to `_LAYOUTS` and extends
`test_w101_combat_reader.py` with synthetic fixtures: a fake participant blob (owner@112,
health@252/max@256, pipState-ptr@152 → PipState with schoolPips@+0x48), a fake control
(spell_pointer/grayed/checked), and a fake spell (id/treasure/template_type), asserting the
reader extracts each field and **fails closed** (`_Rejected`) on type mismatch, short read,
bad pointer alignment, and read-budget exhaustion. The pip-order regression (schools@+0x48,
not +0x52) must be a named test. Gate 2 = 100% pass before any live read.

## 5b. Candidate layout for `818dbe66` (assembled from this pass)

```
_Layout(
    spell_pointer   = 0x450  (1704)   # CDC struct (recovered); deimos=1104 ✓
    grayed          = 0x4B8  (1226)   # CDC struct (recovered); deimos=1208 ✓
    checked         = 0x404  (1028)   # deimos baseline; NOT recovered on 818dbe66 → confirm
    participant_pointer = 0x760 (1888)# CDC struct + live UpdateHealth; deimos=1888 ✓
    spell_id        = 0xCC   (204)    # deimos baseline; not recovered on 818dbe66 → trace
    treasure        = 0xC5   (197)    # deimos baseline; not recovered → trace
    template_type   = 0x160  (352)    # deimos baseline; not recovered → trace
    health          = 0xFC   (252)    # evidenced (ModifyHealth)
    pip_pointer     = True            # evidenced (pipState@152)
)
```
Truth labels: `spell_pointer/grayed/participant_pointer` = **recovered CDC struct (strong)**;
`spell_id/treasure/template_type/checked` = **deimos baseline (uncertain, build may shift)**;
`health/pip_pointer` = **evidenced**. Deimos values as baseline only — the pollState shift
(+0x48) already proved fields shift between builds, so spell-side must be traced on 818dbe66.
Remaining trace: spell-side (`spell_id`/`treasure`/`template_type`) via the spell-object reads +
`checked`. Then Gate 2 (synthetic fixtures).

**Spell-side trace (last gap) — concrete plan:** The client WRITES `CDC+0x450` (the reader reads it at runtime). The decompile's equivalent of the reader's `spell_id = get(spell + spell_id)` is a read of `*(uint*)(deref(CDC+0x450) + X)` — find the decompile function that derefs a CDC+0x450 pointer and reads the spell id/treasure. Steps: (1) `grep` the decompile for `*(longlong *)(<X> + 0x450)` (the CDC spell-pointer load) — several `+0x450` hits exist; (2) for the one in a combat-window function, read the function and find `*(uint*)(lVar + 0xNN)` reads from the deref'd spell; that `NN` = the 818dbe66 `spell_id`. Repeat for `treasure` (deimos 0xC5) and `template_type` (deimos 0x160); (3) cross-check the type-stub for the spell object (`typed(spell, ...)` in the reader → observed type) against the decompile's spelled struct. Fallback if empty: run FillOutStructureHelper on the spell-reading window function's spell param (many window methods take the spell as a param). Then `checked` (deimos 0x404): grep CDC struct for +0x404 / a bool read.

## 6. Status and handoff

- **Evidenced (participant-side):** health 252, max 256, owner 112, pipState-ptr 152,
  pip_pointer True, schoolPips@+0x48, pip cap 7. Solid Gate-1 partial.
- **Candidate:** participant_pointer 1888 (matches deimos; target-type confirmation pending).
- **Unknown (6):** spell_pointer, grayed, checked, spell_id, treasure, template_type —
  require the §4 xref trace.
- **Not done:** no source edit (reader owned by `W101-COMBAT-PARTICIPANT-DIAGNOSTICS-01`),
  no Gate 2/3/4, no live read, no qualification.
- **Handoff:** this packet + the §4 plan go to the reader-owner claim. Reconcile the
  `d410a246`→`818dbe66` build pin in `W101-BUILD-PROFILE-01` first.

## 7. Evidence index

- `classdump-CombatantDataControl.c:2265,2463,2499` (0x760 deref), `:311` (param_3 @ byte1834),
  constructor writes (16-byte-strided clears); UpdateHealth member reads (0x470…0x900).
- `combat-quest-decompiled.c:2291+` (`ModifyHealth`, field_fc/field_70), `:2408+` (`AddPip`,
  pipState->regularPips), `:2465+` (`AddSchoolPip`, schoolPips/field_378).
- `apply-pipstate.log` (PipState size 82, field_98→pipState); `shared-helpers-decompiled-3.c`
  (`return 7`).
- `_LAYOUTS`: `tools/w101_combat_reader.py:52–62`; type-stub `_verify_type` path.
- Build pin: `DECOMPILE-AUDIT-01.md` §1 (818dbe66 verified); `W101-BUILD-PROFILE-01.md`
  (d410a246 pin, four gates).
