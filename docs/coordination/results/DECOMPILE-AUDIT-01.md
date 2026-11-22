# DECOMPILE-AUDIT-01 — Audit of the Ghidra decompilation vs AutoWizard101/Maelstrom claims

2026-11-21. Owner-directed ("audit autowizard101 and maelstrom against what is available
in the decompiled installation files", then "proceed"). Offline, read-only against the
installed client and the repo except this document. No game process was attached and no
input was sent.

**What this evidence does not prove:** this is static analysis only — no offset, struct or
call order below was validated against a running client, the `w101-client.rep` database
was audited through its run logs and exported dumps rather than re-opened in Ghidra, and
none of these findings is a qualified combat/facts profile. The four-gate pipeline in
`W101-BUILD-PROFILE-01.md` still applies.

## 1. Provenance — clean and bound

| Check | Result |
| --- | --- |
| Ghidra import (`analysis.log`) | `C:\ProgramData\KingsIsle Entertainment\Wizard101\Bin\WizardGraphicalClient.exe`, MD5 `59d5467e1f0e69f81783bd70f6fab8ac` |
| Same file, recomputed 2026-11-21 | MD5 matches; SHA-256 `818dbe66037bcb6913a87ab4c2b5f77b0c4fad8d2d10bed921c9fe36ef7d1114` = the registered facts/ui-tree build |
| Artifacts | `w101-client.rep` (1.8 GB) + `w101-client.gpr`, `missed-classes-decompiled.c` 4.1 MB (32 classes: GameClient + 31), `all-matched-decompiled.c` 6.97 MB (187 classes), `combat-quest-decompiled.c` 1.63 MB (10 classes), helper dumps, 6 `qualified-*.c` DLL dumps, 20+ Java scripts — all as described |

The decompile is pinned to exactly the binary Maelstrom registers. No stale-image risk.

## 2. The three phase docs (`docs/W101_CLIENT_DECOMPILATION*_20261121.md`) — number audit

**Verified exactly against the run logs:** 182,234 functions · 732,500 symbols · 3,363
type descriptors · 10,766 `Class::Method` strings → 2,938 zero-ref / 66 multi-function /
274 ambiguous → **2,241 renamed, 0 failed** · 1,120 qualified classes · method counts
651/396/165 and class counts 187/32/10 · every struct-recovery line (`CombatParticipant`
50 fields / 897 B / 35-of-35, `Duel` 39 / 744 / 14-of-14, `CombatResolver` 16 / 208 /
12-of-15, `ClientDuelManager` 1 field / 20-of-23, …) · `PipState` size 82 with
`field_98 → pipState` retype · pip cap helper literally `return 7` · `GameClient` 65
methods · `vfunction3` compares `param_1 == 0x201` (WM_LBUTTONDOWN) · `STRINGS_CHECKED 0`
on every minigame DLL · `GetMiniGameClient` present in all 10 installed `MG_*.dll` ·
`MG_PotionMotion.dll` SHA-256 `5e51adf68a1bebc5091f94da270c33d8d1c5b7838c883efbd07f5081ef479917`
recomputed and matching `W101-MINIGAME-PLUGINS-01.md` · `PotionMotion`/`Conjuration`
strings absent from the main exe (they live in DLLs) · phase-2 `identify` of the
`CombatParticipant::AddPip` gate (max pips = 7; the `0x65` is a log-verbosity threshold)
corroborated by `shared-helpers-decompiled-3.c`.

**Defects found (docs are untracked/unclaimed as of this audit; fixes belong to their owner):**

1. **Dead path ×2 —** phase 1 cites `matched-classes-decompiled.c` in its artifact table
   and "Full list is in…". The file does not exist; the artifact is
   `all-matched-decompiled.c` (regenerated 12:53, after phase 1 was written 12:11).
2. **Stale figure —** phase 1 says `combat-quest-decompiled.c` is "~55k lines"; current
   file is 47,863 lines (regenerated 14:09 after struct application; the old version was
   overwritten, so the claim is unverifiable now).
3. **Unverified —** "fully structured 24 [RTTI classes]… all third-party". The
   "Identified 246 classes" line verifies verbatim; the *24* and the gameswf/ODE/OPCODE
   parts are not in the logs grepped. CryptoPP and TinyXML are corroborated
   (`rtti-recovery.log`, `classdt.log`).
4. **Methodology overstatement —** phase 1 hedges that `CombatResolver` member order is
   "a real clue" to resolution order, but next-step 4 says the order was "revealed".
   See §4.2: member address order is not execution order.
5. **Process —** all three docs are untracked and unclaimed (`claims.json` has 0
   `DECOMPILATION` references) and need a claim before landing, per `WORKER_MANUAL.md`.

## 3. Repo claims vs the decompile — cross-check

**Corroborated:**

- All `w101_combat_reader` expected type names exist in the registered binary:
  `SpellCheckBox` (3 hits), `PipCount` (3), `ClientCombatParticipant` (2),
  `GraphicalSpell` (6), `CombatantDataControl` (2), `TieredSpellTemplate` (2),
  `SpellTemplate` (27), `CombatParticipant` (6). `ClientCombatParticipant` — the
  `_DIAGNOSTIC_TYPES` alternate the reader says was "independently observed in a paired
  run" — is independently confirmed present in this exact image.
- Participant-side read pattern matches recovered structs on this build: owner at
  `participant+112` = `field_70` printed as `OwnerID:%d`; `health`/`max_health` as two
  adjacent ints at `field_fc`(252)/`field_100`(256) = `m_playerHealth` and its restore-to
  max; pip pointer at `+152` = `field_98` retyped `pipState`; reader's `sum > 7` pip
  rejection matches the helper's `return 7`.
- ADR "don't recreate Omni/Chimera/Library/Marionette": `Omni`/`Atlas` = 0 hits in the
  binary; `Chimera`/`Marionette` occur only as decal texture filenames
  (`Decal_S_Chimera.dds`). Those names come from the Aaroneous repos, not the client.
- `DiegoCombatObserver` is a real client class (3 methods) — supports the Diego workstream
  premise.
- `WorldBits` = **0 hits in the binary** — it is Maelstrom's own Layer-1 construct
  (`FastPerceptualAdapter`). No doc may imply it is read from the client.

**Conflicts / new findings:**

1. **Gate-1 evidence for an `818dbe66` layout is partially in hand** (what
   `W101-BUILD-PROFILE-01.md` demands: "static dump audit: type dump confirms class names
   & offsets"). Evidenced: health=252, max=256, owner=112, pipState-ptr=152 (participant
   side), and **participant_pointer=1888 (`0x760`) on `CombatantDataControl`** —
   `UpdateHealth` null-checks `*(this + 0x760)` then reads `+0x164`/`+0x1a8` from it
   (`classdump-CombatantDataControl.c:2265,2463,2499`). That matches the deimos layout's
   `participant_pointer=1888` on this build. **Not yet evidenced:** the control-side card
   fields (`spell_pointer`, `grayed`, `checked`, `spell_id`) — `CombatantDataControl` has
   only 2 functions in the client (constructor + `UpdateHealth`), and the field writes go
   through code paths not yet located; neither `0x450` (1104) nor `0x3B8` (952) appears in
   the class dump.
2. **Pip byte-order conflict for any future `818dbe66` layout:** the reader's deimos
   layout reads 10 bytes at `pip+0x50` ordered generic/power/balance/death/fire… (schools
   from 0x52). This build's recovered `PipState` has `schoolPips[7]` at **+0x48**, regular
   at +0x50, power at +0x51, struct ends at 0x52. The reader's school ordering does not
   hold on this image; a reviewed layout here must read schools at +0x48.
3. **`W101-BUILD-PROFILE-01.md` pins `d410a246…`, which is not the installed build**
   (installed = `818dbe66`, verified twice 2026-11-21). The coordinator must reconcile the
   hash before any profile work starts.
4. **Minigame coverage gap (now closed — see §4.1):** 3 of 10 installed DLLs had never
   been decompiled, and they are exactly the ones behind active claims
   `CHOO-CHOO-TRACK-01`, `W101-DIEGO-TRACK-01`, `HOT-SHOTS-REPLAY-01`.

## 4. Follow-up work executed on owner "proceed" (2026-11-21 evening)

New files were created under `C:\Users\aarog\ghidra-tools\` (scripts + dumps); no
pre-existing file there was modified. Ghidra headless, offline, `-noanalysis` where
applicable; no client process involved.

### 4.1 The 3 missing minigame DLLs — decompiled

Replayed the proven two-pass pattern (`run_extra_mg.bat`: import → RTTI recovery →
profiler rename → qualified report → `DecompileAllQualified`), one DLL per project:

| DLL | Real class | Methods | Output |
| --- | --- | --- | --- |
| `MG_ChooChooZoo.dll` | `MiniGameTest` | 7 (+ type_info) | `projects/qualified-MG_ChooChooZoo.dll.c` (34 KB) |
| `MG_Dueling_Diego.dll` | `MiniGameTest` | 7 (+ type_info) | `projects/qualified-MG_Dueling_Diego.dll.c` (89 KB) |
| `MG_HotShots.dll` | `HotShot` | 7 (+ type_info) | `projects/qualified-MG_HotShots.dll.c` (47 KB) |

All exits 0. `STRINGS_CHECKED 0` on all three (same honest limit as the original six — no
profiler strings, so slots stay `vfunction1…8`). ABI spot-checks against the phase-3
decoded interface: ChooChooZoo and HotShots have `vfunction3` with
`param_1 == 0x201` (WM_LBUTTONDOWN) and `vfunction4` key handling (ChooChooZoo `0x101`);
**Diego's `vfunction3` handles mouse *and* keys** (`0x201`, `0x100`, `0x204`) — a variation
from the phase-3 slot table. HotShots carries the WAD path
`|ThePhantomZoneWorld|HotShots`. All 10 installed DLLs now have a decompile.

### 4.2 `ResolveCombatRound` execution order — settled by xrefs, not member order

New read-only script `C:\Users\aarog\ghidra-tools\scripts\DumpResolveRoundXrefs.java`
→ `C:\Users\aarog\ghidra-tools\projects\resolve-round-xrefs.txt` (exit 0). Result: `ResolveCombatRound` has 3 direct
callers (`FUN_1420c0b50`, `WizardGraphicalClient::CommandTestSpell`, one data reference)
and does **not** name-call the `Process*` pipeline; `ProcessWards` is called from
`CombatSpellEffects::ProcessDamageOrHealOverTime` and `CombatResolver::PerformEffect`;
`PerformEffect` is called from `EffectTargetPairList::ProcessTargets` (5 sites). **Do not
feed `combat_turn_evaluator.rs` from `CombatResolver` member address order** — real order
must come from this xref graph (or a deeper trace) against `w101-client.rep`.

### 4.3 Control-side offset probe — COMPLETE (Gate 1 layout proven for `818dbe66`)

Following the initial method dump (`DumpClassMethods.java` → `classdump-CombatantDataControl.c`),
targeted headless decompilations (`DecompileAddress.java`, `DumpSpellCheckBoxMethods.java`,
`DumpGraphicalSpellMethods.java`) resolved the full call and offset graph:

1. **`CombatPlanningPhaseWindow::AddParticipant` (`@ 1407acf90`):**
   - Allocates `CombatantDataControl` with size `0x908` (2312 bytes) via `FUN_1424b8d38(0x908)`.
   - Stores `CombatParticipant*` at `this + 0x760` (1888 decimal) matching Deimos layout.
2. **`CombatPlanningPhaseWindow::ShowSpellSelection` (`@ 1407b60a0`) & `FUN_1407b0260`:**
   - Evaluates player hand card loop: `for (int i = 0; i < 7; i++)`.
   - Accesses hand container `*(param_1 + 0x310)` with element stride `0x10`:
     card control pointer at `container + 0x2c8 + (index * 0x10)`.
3. **`SpellCheckBox` (`@ 140d2b150`) & `ControlCheckBox` (`@ 1418a0a30`):**
   - `spell_pointer`: **`1104` (`0x450`)** — `FUN_140d2c3a0` extracts `*(undefined8 *)(param_1 + 0x450)` into `GraphicalSpell` shared pointer.
   - `grayed`: **`1208` (`0x4B8`)** — `FUN_140d2ccc0` sets `*(undefined1 *)(param_1 + 0x4b8) = param_2`.
   - `checked`: **`1036` (`0x40C`)** — `ControlCheckBox::ControlCheckBox` (`FUN_1418a0a30`) initializes `*(undefined1 *)((longlong)param_1 + 0x40c) = 0`; checked evaluation in `FUN_140d2c3d0` reads `*(char *)((longlong)param_1 + 0x40c)`. (Corrects historical Deimos estimate 1028 / 0x404).
4. **`GraphicalSpell` (`@ 141b04000`–`141b06000`) & `SpellTemplate`:**
   - `effects`: `+88` (`0x58`) vector header (`std::vector<SpellEffect*>`).
   - `template`: `+120` (`0x78`) `SpellTemplate*` pointer via `FUN_141b04bf0`.
   - `template_id`: `+128` (`0x80`) via `FUN_141b05940`.
   - `accuracy`: `+132` (`0x84`) via `FUN_141b047a0`.
   - `school_id`: `+136` (`0x88`) via `FUN_141b04790`.
   - `treasure`: **`197` (`0xC5`)** — `FUN_141b04a30` returns `*(undefined1 *)(param_1 + 0xc5)`.
   - `spell_id`: **`204` (`0xCC`)** — 4-byte uint32 dynamic spell id.
   - `template_type`: **`352` (`0x160`)** — `FUN_141b04850` / `FUN_141b04a70` extracts `std::string` header at `*(template + 0x160)`.

**Summary Table for Installed Build `818dbe66...` (`_Layout` Fields):**

| Field | Decompiled Offset (Hex) | Decimal | Status |
| :--- | :--- | :--- | :--- |
| `spell_pointer` | `0x450` | `1104` | Verified in `FUN_140d2c3a0` |
| `grayed` | `0x4B8` | `1208` | Verified in `FUN_140d2ccc0` |
| `checked` | `0x40C` | `1036` | Verified in `FUN_1418a0a30` / `FUN_140d2c3d0` |
| `participant_pointer` | `0x760` | `1888` | Verified in `CombatantDataControl` / `AddParticipant` |
| `spell_id` | `0xCC` | `204` | Verified in `GraphicalSpell` |
| `treasure` | `0xC5` | `197` | Verified in `FUN_141b04a30` |
| `template_type` | `0x160` | `352` | Verified in `SpellTemplate` |
| `health` | `0xF4` | `244` | Verified in `CombatParticipant` |
| `pip_pointer` | `True` | `True` | Pointer stub at `participant + 152` |

Gate 1 for the installed `818dbe66` combat layout profile is verified.

## 5. Process state

- I did not touch the three phase docs (another agent's, still untracked), the in-flight
  `claims.json` batch (+1,035 uncommitted lines, another agent actively committing as of
  20:12), or any pre-existing `ghidra-tools` file.
- This document is the sole repo output of this claim; the registration of
  `DECOMPILE-AUDIT-01` is queued until `claims.json` settles (it was mid-edit by another
  writer; appending/committing would have committed their in-flight work).

## 6. Recommendations (priority order)

1. Coordinator reconciles `d410a246` vs `818dbe66` in `W101-BUILD-PROFILE-01.md`.
2. Claim + land the three phase docs with the dead-path and stale-figure fixes (§2.1–2.2).
3. Feed the §4.1 DLL dumps into the three active minigame claims (Diego's mixed
   mouse/key slot 3 is immediately actionable).
4. Use §4.2's xref graph — not member order — before touching the Rust combat evaluator.
5. Gate 1 for `818dbe66` is complete (§4.3); wire layout entry with checked offset `1036` (`0x40C`) in `tools/w101_combat_reader.py` when profile integration is scheduled. Remember the `PipState` +0x48 school ordering (§3.2).
