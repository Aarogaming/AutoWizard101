# W101-LIVE-ENV-DECODER-SURVEY-01 — decoding the full live environment from the backend (R0)

2026-11-23. Owner-directed: "yes [card-field xref trace] … see if we can't find more with the
clientreader, let's try to decode the entire live environment from the backend as well."
Read-only survey of the existing reader architecture, the full decodable client-state surface
from the decompile, and the expansion path. **Research/audit only — no live read, no source
edit to owned-by-others readers, no qualification.**

**What this evidence does not prove:** static decompile + source survey. No state was read
from a running client; offsets/structs for non-combat domains are not yet recovered. This is
a decoding *map and roadmap*, not a working whole-environment decoder.

## 1. The reader is already a modular decoding host

`tools/w101_ui_tree.py` is not just a UI-tree reader — it is a **pinned, read-only decoder
host** that loads hash-checked modules on explicit opt-in (`combat_reader_module`,
`duel_reader_module`, `pose_reader_module`, `navigation_reader_module`, `identity_reader_module`,
`common_module`). Existing decoder tools:

| Module / tool | Decodes today | Evidence |
| --- | --- | --- |
| `w101_combat_reader.py` | cards (templateId, spellId, templateName, runtimeType, spellType, schoolId, accuracy, enchantmentId, treasure, grayed/checked/castable candidates, effects), participants (ownerId, runtimeType, health…), pips (generic/power/shadow), effects (type/param/disposition/school/target/rounds/cloaked) | `:267–351,383–452` |
| `w101_duel_reader.py` | duel/arena state (`ClientDuel`/`ClientDuel` variant) | `_DIAGNOSTIC_TYPES` `Duel→ClientDuel` |
| `w101_pose_reader.py` | **position x/y/z, yawRadians**, movementAuthorized, liveQualified, layoutId, status | output keys |
| `w101_identity.py` | process/image identity | identity module |
| `w101_zone_reader.py` / `w101_zone_route.py` / `w101_nav_graph.py` | zone topology / route solving | zone tools |
| `w101_ui_catalog.py` / `w101_ui_common.py` | UI catalog; shared `OpenProcess(0x1000)` read primitive | common |
| `wizwalker_adapter.py` | loading state + combat hand/member (root-window read hook) | adapter |

**Key insight:** the decode *logic* for rich combat state already exists; it is locked for the
current build only because `818dbe66` has no reviewed `_Layout`
(`W101-COMBAT-LAYOUT-GATE1-818DBE66-01`). "Find more with the clientreader" = (a) unlock the
current-build combat offsets, and (b) add decoder modules for the domains below — the host
architecture already supports this. **Position reading is R0 and authorized** (the red line is
coordinate *injection*, not reading pose).

## 2. The full decodable state surface (decompile class map)

The client exposes far more than combat. Recovered/named classes by domain (counts = methods
in the partial dumps; `all-matched` + `missed-classes`):

| Domain | State classes (substrate for a decoder) | Recovered struct? |
| --- | --- | --- |
| **Combat / duel** | CombatParticipant (35), CombatResolver (15), CombatSpellEffects (23), CombatPlanningPhaseWindow (20), CombatantDataControl (2), ClientDuelManager (23), Duel (14), ClientDuel, CombatAction, DiegoCombatObserver | **Yes** (CombatParticipant 50f, Duel 39f, CombatResolver 16f, CombatSpellEffects 3f, ClientDuelManager 1f) |
| **Player / character** | CharacterBody, GamebryoBody, ClientMountOwnerBehavior, WizardCharacterSelect, DebugWizardWindow | No |
| **Pets** | AdvancedPetsManager, BattlePetsWindow, ClientPetItemBehavior, ClientPetNameBehavior, ClientPetSnackBehavior, ClientPetBoostPlayerStatEffect, PetDerbyClientLogic (15), PetObstacleCourseClientLogic (12), PetGameSiege (7), PetGameDerby (4), Hatchmaking*Window | No |
| **Inventory / items / economy** | ClientInventoryBehavior, ClientWizInventoryBehavior (5f recovered), CountedSpellItem, AuctionHouseWindow | Partial (ClientWizInventoryBehavior) |
| **Spells / deck** | ClientSpellbookBehavior, ClientTieredSpellManager, DeckBehavior, DeckConfigurationWindow, BaseSpellsPage, AdvancedSpellInspect, CSRSpellPage | No |
| **Quests** | QuestHelperThread (18), QuestHelperHud (4), WizardQuestClientManager (4), ClientQuestFinder, CSRQuestPage, HiddenQuestsBehavior, DailyQuestRewardWindow | No |
| **World / zone / navigation** | ClientZone, BaseZone, ZoneNavigationGraph, HousingTeleporterBehavior, AutobotMobAvoidance, DdMob | No |
| **Gardening** | GardeningWindow, GardenLevelControl, GardeningXPManager, GardeningShedBehavior, GardeningCompression, CombatGardeningXPEffectInfo | No |
| **Fishing** | FishingSpellCasting (4) | No |
| **Minigames** | MiniGameHostWindow (7), DdMob/DdWinAnimMove*Mob (DoodleDoug); all 10 `MG_*.dll` decompiled (MiniGameTest, HotShot, KeyCatcher, LavaLock, PicturePuzzle, Shockalock, Concentration) | DLL-level only |
| **Client / GUI / loading** | GameClient (65), GamebryoClient, WizardGUIManager (39), WizardGraphicalClient (43), WizardClientModules (14), WizardCustomSceneManager (7), EmbeddedBrowserInterface | Partial (GameClient 11f) |
| **NPC / cinematic / animation** | AccompanyNPCBehaviorTemplate, ClientCinematicActor, AnimationBehavior, ClientSpawnActorCinematicAction, ClientRecreateNPCActorCinematicAction | No |
| **Name / ID codec** | WizardNameCodec (7) | No |
| **Client telemetry** | WizardFlexLogs::* (ZoneServer 33, Tournaments 14, Combat 6, Guild 5, Raids 5, ClassProjects 12, FriendActivity 9, CastleTours 5, Hatchmaking 4) | No |

**Struct recovery has only been done for combat/duel** (5 structs via Ghidra
`FillOutStructureHelper`). Every other domain is named but **not yet struct-recovered** — that
is the main work to "decode the entire live environment."

## 3. Expansion path (R0, behind the existing host)

The proven technique already exists (`RecoverCombatStructs.java` / `RecoverAndApplyMore.java`:
`FillOutStructureHelper` + `HighFunctionDBUtil`, recover the right parameter, merge fields).
Apply it per domain, then add a decoder module behind `w101_ui_tree.py`:

1. **Unlock current-build combat** (immediate): complete the 6 card-field offsets (§4) →
   reviewed `818dbe66` `_Layout` → the existing rich combat decoder works on the live build.
2. **Per-domain struct recovery** (Ghidra, read-only): player/CharacterBody, quest/QuestHelperThread,
   inventory/ClientWizInventoryBehavior, pets/AdvancedPetsManager, spells/ClientTieredSpellManager,
   zone/ClientZone, gardening/GardeningXPManager, client/GameClient. Recover fields + offsets,
   record exact citations.
3. **Decoder modules**: add `w101_<domain>_reader.py` modules (hash-checked, read-budget,
   type-stub validated, fail-closed `_Rejected`) loaded by the host on opt-in — same discipline
   as the combat reader. Publish **candidate facts** via `W101BackgroundReader`/`W101FactsStore`.
4. **Qualification per module**: Gate-1 static evidence → Gate-2 synthetic fixtures → Gate-3
   recorded replay → Gate-4 candidate-fact integration. Live reads only in a bounded,
   owner-authorized session through the meter (R0).
5. **Knowledge mapping**: decoded entities/IDs → `WizardNameCodec` + the game-knowledge DB
   (`GAME_KNOWLEDGE_DATABASE.md`), with provenance and client-local vs server-authoritative tags.

## 4. Card-field xref trace — precise next step (the 6 unknowns)

The card fields (`spell_pointer`, `grayed`, `checked` on the control; `spell_id`, `treasure`,
`template_type` on the spell) are **inline byte reads, not named accessors** — name search
finds no `Grayed`/`Checked` accessor on `CombatantDataControl`. They are read in the combat-UI
binding code. Bounded read-only Ghidra probe:

1. Decompile `CombatPlanningPhaseWindow::ShowSpellSelection`, `EnablePlayers`,
   `HandleUpdateParticipants`, `AddParticipant` (`combat-quest-decompiled.c`) — these bind
   cards to controls.
2. Trace where they load a pointer from a `CombatantDataControl*` and treat it as
   `GraphicalSpell`/`SpellCheckBox`; record the control byte offset (= `spell_pointer`).
3. Find the adjacent bool byte reads (= `grayed`, `checked`); cross-check with
   `CombatParticipant::CanCastSpell` (castability ↔ grayed).
4. From the spell object, trace `SpellTemplate` ID load (`spell_id`), the treasure flag
   (`treasure`), and `TieredSpellTemplate` discrimination (`template_type`).
5. Record each offset with function @ address + line citation; feed
   `W101-COMBAT-LAYOUT-GATE1-818DBE66-01` / the reader-owner claim.

## 5. Bounds and red lines

- **All R0** (read + capture). The server sees nothing; this is the safest, highest-value unlock.
- **Reading position/pose is authorized**; **coordinate injection (teleport), speed/fly writes
  remain R4 prohibited** (`OWNER_CLIENT_AUTHORIZATION_20261123`). A whole-environment *decoder*
  reads state; it must never grow a write path into server-authoritative state.
- **No live read here.** Live decoding requires a bounded, owner-authorized session (target
  identity, countdown, takeover, cleanup) through the risk meter; this survey is offline.
- **Ownership:** combat/duel reader files are owned by active claims
  (`W101-COMBAT-PARTICIPANT-DIAGNOSTICS-01`, `W101-COMBAT-TEAM-UP-RECOGNITION-01`); new domain
  decoders should be **new files** (no overlap) or coordinated with those owners.

## 6. Recommended order

1. Card-field xref trace (§4) → unlock current-build combat (highest value, logic already exists).
2. Quest + player/CharacterBody struct recovery + decoders (broadest gameplay value).
3. Inventory + spells/deck decoders.
4. Pets + gardening + fishing + minigame state decoders.
5. Client/GUI/loading + FlexLogs telemetry decoders (rich observation surface).

## 7. Evidence index

- Reader host/modules: `tools/w101_ui_tree.py:166–248` (module loaders); decoder tools
  `w101_{combat,duel,pose,identity,zone,nav_graph,ui_catalog,ui_common}*.py`.
- Combat decode fields: `tools/w101_combat_reader.py:267–351,383–452`; pose keys
  `w101_pose_reader.py` (x/y/z/yawRadians/movementAuthorized/liveQualified).
- Recovered structs: `recover-structs*.log`/`apply-structs.log` (CombatParticipant 50f, Duel 39f,
  CombatResolver 16f, CombatSpellEffects 3f, ClientDuelManager 1f; ClientWizInventoryBehavior,
  GameClient partial via `recover-more.log`).
- State class map: `all-matched-decompiled.c` / `missed-classes-decompiled.c` `// class` headers.
- Card-field binding code: `CombatPlanningPhaseWindow::{ShowSpellSelection,EnablePlayers,
  HandleUpdateParticipants,AddParticipant}`, `CombatParticipant::CanCastSpell`.
- Bounds: `OWNER_CLIENT_AUTHORIZATION_20261123.md`, `W101-CLIENT-RISK-REGISTER-01.md`,
  `W101-COMBAT-LAYOUT-GATE1-818DBE66-01.md`.
