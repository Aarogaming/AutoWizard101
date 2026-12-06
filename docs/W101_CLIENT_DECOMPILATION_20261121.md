# Wizard101 client decompilation — what it produced and how to use it

2026-11-21. Owner-directed exploratory session using Ghidra 12.2 against the installed,
reviewed client binary. Entirely offline and read-only against the file on disk; no
game process was attached, no input was sent, and no installed file was modified.
Nothing here is wired into Maelstrom yet — this is a reference artifact, not a shipped
capability.

## What this is, in one paragraph

A full Ghidra decompilation of `WizardGraphicalClient.exe` (SHA-256 `818dbe66037bcb69
13a87ab4c2b5f77b0c4fad8d2d10bed921c9fe36ef7d1114`, the same build already registered
in `tools/w101_ui_tree.py` and `W101UiTreeOperation.SupportsClientImage`), followed by
two recovery passes that turned a large share of the binary's ~182,000 anonymous
functions into real, named `Class::Method` entries by combining Ghidra's own RTTI
class-recovery script with a batch rename driven by the game's own embedded
profiler/debug strings. The result is a browsable, searchable map of real engine and
gameplay class names, with full decompiled pseudocode available for any of them.

## Where the artifacts live

Everything below lives **outside this git repository**, on the machine that ran the
analysis, under `C:\Users\aarog\ghidra-tools\`:

| Path | What it is |
| --- | --- |
| `projects\w101-client\` | The Ghidra project/database. Open with Ghidra's GUI (`ghidraRun`) for interactive browsing, cross-references, graphing, and live decompilation of anything not already exported. |
| `projects\combat-quest-decompiled.c` | Full decompiled pseudocode for the 10 combat/quest classes below (165 methods; was regenerated after struct application, 47,863 lines as of that regeneration, not the ~55k originally reported here). |
| `projects\all-matched-decompiled.c` | Earlier, broader profiler-string keyword sweep (6.97 MB, 187 classes; superseded by the list below for combat/quest). Corrects this doc's original citation of a `matched-classes-decompiled.c` file, which was never the real filename. |
| `scripts\*.java` | The actual Ghidra scripts used (see Methodology). Re-runnable against the same project to extend coverage. |
| `*.log` under `projects\` | Full run logs for every step, including the two failed early attempts (see Limits). |

None of this is committed to the repo and none of it should be — it's large, machine-local,
and not source code Maelstrom ships. This document is the portable summary.

## Methodology (so it can be reproduced or extended)

1. **Static triage** (no Ghidra): PE header read, section entropy, RTTI type-descriptor
   strings pulled directly from `.rdata` bytes. Confirmed the file is unpacked, matches
   the reviewed build hash, and already contains ~3,000 raw C++ type names.
2. **Ghidra full auto-analysis**, headless, 24 GB heap (the default 2 GB and even 16 GB
   both ran out of memory in the Address Table Analyzer on a binary this size; 24 GB
   completed cleanly in ~87 minutes once a 48-hour timeout cap removed the earlier
   2-hour cutoff that had truncated the first successful-looking run).
3. **`RecoverClassesFromRTTIScript.java`** — Ghidra's own first-party bundled script,
   run unmodified. It identified 246 `RTTIClassHierarchyDescriptor`s and fully
   structured 24 of them. All 24 turned out to be embedded third-party middleware
   (CryptoPP, the `gameswf` Flash/SWF player, TinyXML, the ODE physics engine and its
   OPCODE collision library) — none of KingsIsle's own gameplay classes recovered
   cleanly through this path, likely because their inheritance/vtable layout doesn't
   match the heuristics this prototype script expects.
4. **Profiler-string rename** (`RenameFromProfilerStrings.java`, written this session) —
   the actual breakthrough. The client embeds **10,766 strings shaped exactly like
   `Class::Method`**, almost certainly profiler/trace-zone tags pushed at function
   entry. For each one, if exactly one function in the whole binary references it, and
   that function still has Ghidra's default `FUN_<address>` name, the function is
   renamed to the real qualified name and parented under a real namespace. Only
   unambiguous, unique matches were applied — nothing already named was touched, and
   matches claimed by more than one string were skipped rather than guessed.
   - 10,766 strings checked → 2,938 had no referencing function, 66 were shared by
     multiple functions (skipped), 274 functions had conflicting candidate names
     (skipped) → **2,241 functions renamed, 0 failures**.
5. **Reporting/decompiling** — straight Ghidra decompiler output for a curated list of
   classes, via `QualifiedFunctionReport.java` / `DecompileCombatAndQuest.java`.

Every script is a small, standard Ghidra `GhidraScript` using only Ghidra's own
documented API (`SymbolTable`, `FunctionManager`, `DecompInterface`). None of it derives
new memory-read offsets, byte-pattern hook signatures, or anything intended for a live
process — it only reorganizes and names what Ghidra's own static analysis already found
in the file on disk.

## Headline numbers

| Metric | Value |
| --- | --- |
| Total functions in the binary | 182,234 |
| Total symbols | 732,500 |
| RTTI type descriptors (raw C++ type names) | 3,363 |
| Classes with a real `Class::Method` name after both passes | **1,120** |
| ...of which genuinely game-relevant (see keyword list below) | **190** |
| Functions renamed from profiler strings | 2,241 |
| Methods fully decompiled to pseudocode this session | 165 (10 combat/quest classes) |

## What we learned about the combat engine specifically

(This directly extends the earlier "how far are we from a proper battling system"
answer with real internals, not guesses.)

| Class | Methods found | What it actually does |
| --- | --- | --- |
| `CombatParticipant` | 35 | Pips (`AddPip`, `AddPowerPip`, `AddSchoolPip`, `CheckShadowPip`), health (`ModifyHealth`, `UpdateCurMaxHP`), auras/shadow effects, polymorph, backlash, confusion, mind control. |
| `CombatSpellEffects` | 23 | The actual effect-processing switchboard: `ProcessDamage`, `ProcessDamagePerPipPower`, `ProcessHeal`, `ProcessStealHealth`, `ProcessStun`, `ProcessConfusion`, `ProcessDispel`, `ProcessShadowSpellEffect`, `ProcessShadowPactSpellEffect`, `ProcessInterceptDamage`/`ProcessInterceptSteal`, `ProcessMinionRankDamage`. |
| `CombatResolver` | 15 | The resolution pipeline: `ResolveCombatRound`, `CastEnchantment`, `CastSpellFusion`, `ProcessCriticalHitEffect`, `ProcessEquipmentSpellCharms`, `ProcessWards`/`ProcessMultiroundWards`, `CheckDelayCasts`, `ProcessDeathPostAllEffects`, `QueueSummon`. The *order* these appear in the class was originally hedged here as "a real clue" to resolution order — **superseded, see the Recommendations section below**: a later read-only xref trace found this is not reliable evidence of execution order. |
| `Duel` | 14 | `GetTargetsSpellCanBeCastOn`, `GetTargetPartsSpellCanBeCastOn`, `GetConfusedTargets`, `UpdateShadowPips`/`UpdateOnePip`, `AddNewParticipant`, `GetDataFromSigilTemplate`. |
| `ClientDuelManager` | 23 | The client's network message handlers for duel state: `MSG_CombatHand`, `MSG_CombatPips`, `MSG_CombatActions`, `MSG_CombatMoveSelection`, `MSG_CombatAdd`/`MSG_CombatRemove`, `MSG_DuelSimResult`, `MSG_CombatMatchResult`. These are the literal server→client protocol message names for duel sync. |
| `CombatPlanningPhaseWindow` | 20 | The real turn-UI controller: `SendCombatMove`, `ShowSpellSelection`, `HandleSetPlanningPhaseTimer`, `HandleUpdateParticipants`, `HandleShowCombatUI`/`HandleShowNotMyTurnCombatUI`. |
| `QuestHelperThread` | 18 | `FindPath`, `FindPathToClosestGoal`, `OnAddGoal`/`OnRemoveGoal`, `OnUpdateZoneInfo`, `OnFindNextQuest`, `OnChooseClosestQuest` — the actual quest-pathfinding helper. |
| `WizardQuestClientManager` | 4 | `SetActiveQuest`, `SetActiveGoal`, `OnSendQuest`, `OnSendGoal`. |
| `SpellContainerInterface` | 5 | `AddSpell`, `RemoveSpell(s)`, `ClearSpells`, `TransferSpell`. |
| `WizardCSRParticipant` | 8 | Customer-service/mail/gift handling — not gameplay-relevant, included for completeness. |

**A genuinely useful side-discovery:** decompiling these revealed the original KingsIsle
source-tree layout, embedded in assert/log strings:

```
Wizard101\Common\CombatResolver\CombatParticipant.cpp
Wizard101\Common\CombatResolver\CombatResolver.cpp
Wizard101\Common\CombatResolver\CombatSpellEffects.cpp
Wizard101\Common\CombatResolver\Duel.cpp
Wizard101\Common\Spellcraft\SpellContainerInterface.cpp
Wizard101\Client\ClientDuel\ClientDuelManager.cpp
Wizard101\Client\WizardGraphicalClient\GUI\CombatPlanningPhaseWindow.cpp
Wizard101\Client\WizardGraphicalClient\Quest\QuestHelperThread.cpp
Wizard101\Client\WizardGraphicalClient\Quest\WizardQuestClientManager.cpp
```

The combat *resolution* logic (`CombatParticipant`, `CombatResolver`,
`CombatSpellEffects`, `Duel`) lives under `Common\`, not `Client\` — meaning this is
shared client/server code, not a dumb renderer. The client binary genuinely contains
real combat math, not just a prediction stub. `ClientDuelManager::MSG_DuelSimResult`
in particular confirms there's a client-side duel *simulation* distinct from the
server's authoritative result, consistent with `DuelSimInfo` noted in the earlier
static RTTI scan.

**One honest caveat:** no struct/field layout recovery was done this session, so
pseudocode shows raw offsets (`*(longlong*)(param_1+0x98)`) rather than named fields.
A short example from `CombatParticipant::AddPip` —

```c
void CombatParticipant::AddPip(longlong param_1) {
  if (FUN_142089630() == '\0') {
    *(char *)(*(longlong*)(param_1+0x98)+0x50) += 1;
    return;
  }
  if (FUN_14141be30() < 0x65) {
    FUN_14141afa0(..., "CombatParticipant::AddPip", <path>.cpp,
      "CombatParticipant::AddPip() player already at max pips. Cannot add a pip.");
    return;
  }
  FUN_14141c3a0();
}
```

confirms the branch structure and the exact log message, but the `0x65`/log-level
numbers need the helper functions (`FUN_14141be30`, `FUN_14141afa0`) decompiled too
before treating them as confirmed constants. Don't take the literal numbers in any
pseudocode snippet as verified game-design values without that follow-up.

## The other 180 game-relevant classes found (by area)

Full list is in `all-matched-decompiled.c` / re-derivable with
`QualifiedFunctionReport.java`. Grouped here by the workstreams this repo already has:

- **Navigation/Zone:** `ZoneNavigationGraph`, `BaseZone`, `ClientZone`, `WorldHubZoneMapper`, `WizardClientZoneTokenBehavior`, `SpawnManager`, `SpawnObject`/`SpawnObjectInfo`/`SpawnItem`.
- **Quest:** `QuestTemplate`, `QuestListPage`, `QuestInfoWindow`, `QuestEffectDisplayInfo`, `ReqHasQuest`, `HiddenQuestsBehavior`, `ClientQuestFinder`, `WizardAutobotQuestManager`.
- **Teleport:** `TeleportTransitionManager`, `TeleportToNodeClient`, `TeleportProximityBehavior`, `HousingTeleporterBehavior`.
- **Inventory:** `ClientInventoryBehavior`, `ClientWizInventoryBehavior`, `InventoryPageWindow`, `PetSnacksInventoryWindow`.
- **Spells/cards:** `Spell`, `SpellTemplate`, `Spellcraft`, `SpellTextParser`, `SpellImageManager`, `TieredSpellManager`, `TreasureDeckPage`, `DeckBehavior`/`DeckConfigurationWindow`, `CountedSpellItem`, `VariableSpellEffect`, `ConditionalSpellEffectRequirement`.
- **Pet/Dance/minigames (matches the already-audited `DOODLE-DOUG-MAZE-01.md` etc.):** `PetGameBase`, `PetGameRace`/`PetGameDance`/`PetGameCannon`/`PetGameMorph`/`PetGameMaze`/`PetGameDrop`/`PetGameTracks`, `PetDerbyClientLogic`/`PetDerbyClientRacer`/`PetDerbyMovementBehavior`/`PetDerbyObstacleManager`, `DdMob`, `DdWinAnimMoveMob`/`DdWinAnimMoveDiggingMob` (DoodleDoug), `AdvancedPetsManager`, `MinigameManager`/`MinigameConfig`/`MinigameTimer`/`MinigameRewardsWindow`.
- **Automation (KingsIsle's own, not ours):** `AutobotManager`, `WizardAutobotManager`, `AutobotMobAvoidance` — KI apparently ships its own internal bot-testing hooks in the client. Worth a careful look if anyone wants to dig further; not explored this session.
- **Combat/PvP extras:** `DiegoCombatObserver` (!), `CombatAction`, `CombatantDataControl`, `NonCombatMayCastSpellInfo`, `ProvideCombatTriggerInfo`. `DiegoCombatObserver` existing as a real client-side class is directly relevant to the `W101-DUELING-DIEGO` workstream.
- **Logging/telemetry:** `WizardFlexLogs::{ZoneServer, Tournaments, ClassProjects, FriendActivity, PvP, Pet, Fishing, Cantrips, DailyQuest, ...}` — a large internal telemetry-event namespace, over 20 sub-areas. Not gameplay logic, but tells you what KI itself instruments.

## What this does *not* give you yet

- **No struct/field layout.** Offsets are real but unlabeled. Getting `this->pips`
  instead of `*(char*)(this+0x98+0x50)` needs a further, more careful pass (see Next
  steps).
- **No verified constants.** Any literal number in the pseudocode (pip caps, damage
  multipliers, timer values) needs cross-checking against the helper functions it
  calls before being treated as a confirmed game-design fact.
- **Nothing wired to anything live.** This is a static database on one machine. It
  does not touch `tools/`, `ProjectMaelstrom/`, or `crates/`. No memory-read offset,
  hook pattern, or live-process signature was derived from it, and none should be
  without the same explicit, scoped review the existing client-side work already goes
  through (see `docs/W101_CLIENT_SIDE_EXCEPTION_20261110.md`).
- **Build-pinned.** All of this is specific to the `818dbe66…` build. Any patch
  invalidates every address and likely reshuffles function layout.

## Possible next steps (not started)

1. **Struct recovery** for the combat classes specifically — would turn the raw-offset
   pseudocode above into readable field accesses. Ghidra's decompiler-assisted
   structure editor can do this interactively; a scripted pass is possible but slower
   and riskier to get right automatically.
2. **Decompile the shared helpers** (the logging/assert utility at `FUN_14141afa0` and
   friends) once, since dozens of functions call through them — would make every other
   function's pseudocode easier to read in one pass.
3. **Extend the profiler-string rename to other zones of the binary** — this session
   only targeted combat + quest for decompilation; the keyword list above already
   surfaced ~180 other classes across navigation, inventory, teleport, pets and minigames
   that could get the same treatment.
4. **Use this as a reference oracle, not a source to copy.** The project's own accepted
   pattern (see `docs/coordination/tasks/LEGACY-TEACHER-ADOPTION-01.md`'s "wrap first,
   reverse-engineer a model from the wrapper" directive) is to let a known-working
   reference inform a new, clean implementation under test — not to lift decompiled
   code into the repo. **Correction (see `DECOMPILE-AUDIT-01.md` §4.2):** the member
   declaration order hedged above (`CombatResolver`'s entry) as "a real clue" is not
   execution order. A later
   read-only xref trace (`DumpResolveRoundXrefs.java`) found `ResolveCombatRound` does
   not name-call the `Process*` pipeline directly; `ProcessWards` is called from
   `CombatSpellEffects::ProcessDamageOrHealOverTime` and `CombatResolver::PerformEffect`,
   and `PerformEffect` is called from `EffectTargetPairList::ProcessTargets` (5 sites).
   Do not feed `combat_turn_evaluator.rs` or `ModernCombatCalculator.cs` from
   `CombatResolver`'s member address order; shadow pips tracked distinctly from power
   pips is still a real, separately-confirmed fact. A resolution-order fact obtained
   this way (from the call graph, not declaration order) could still correct
   `combat_turn_evaluator.rs` or `ModernCombatCalculator.cs` if those currently guess
   at it from community sources — as new, owned Rust/C# code informed by what we
   learned, not a derivative of KingsIsle's binary — and is a reasonable scope for a
   future task.
5. **What this explicitly should not become:** a patched/modified game client, an
   offline server emulator, or anything that runs a modified copy of Wizard101 itself.
   That's a different category of request (derivative distribution of a commercial
   game) than improving Maelstrom's own planning model, and this session didn't do it
   and shouldn't.
