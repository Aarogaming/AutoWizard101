# W101-UNLOCK-INVENTORY-01 — capabilities we were sitting on, now unlockable at R0–R3

2026-11-23. Owner-directed: "let's make the most of our new R3+ capabilities (R0–R3) — what
can we unlock that we were sitting on?" Opportunity audit: latent capability that was gated
by the fabricated method restrictions (UI-only default, "no hooks/writes/injection") and is
now authorized under `OWNER_CLIENT_AUTHORIZATION_20261123.md`, classified by the risk meter
in `W101-CLIENT-RISK-REGISTER-01.md`.

**What this evidence does not prove:** static source + decompile audit. Nothing here was
executed live or qualified. "Unlockable" means authorized + substrate exists, **not** ready
to run — each still needs the meter admission, the client-local/server-authoritative
classification, and the qualification gates. Several entries are debug-gated or have broken
byte patterns and are flagged as such.

## 1. What "sitting on" means here

Three gates were holding real capability back, none of them owner red lines:
1. **Adapter discipline** — `wizwalker_adapter.py` deliberately activates *only* the
   root-window read hook; the full wizwalker hook bundle (player/quest/stat/client/render/
   movement/drops/duel) is present in the dependency but **not activated** (`:240–249`).
2. **Missing reviewed layout** — `w101_combat_reader.py:_LAYOUTS` has only `archived-wizwalker`
   and `deimos-development-df2283f`; the **current build `818dbe66` has no combat layout**, so
   direct combat-field reading is locked even though the decompile already supplies Gate-1
   offset evidence (`DECOMPILE-AUDIT-01`).
3. **No event/command call path** — the client's `EventDispatcher::SendEvent` bus (229 call
   sites) and command handlers are mapped in the decompile but never wired as callable actions.

The owner red lines (teleport/speed/fly + ban avoidance) lock **none** of the read/event
capability below — only server-authoritative mutation (R4).

## 2. Unlock inventory

### R0 — read unlocks (safest, highest value; server sees nothing)

| # | Capability | Substrate / evidence | Was locked because | Value |
| --- | --- | --- | --- | --- |
| U1 | **Direct combat telemetry on the current build** (pips, health/max, spell identity, grayed/checked, effects) | `CombatParticipant` 50-field struct (health=252, max=256, owner=112, pipState=152), `PipState` (schoolPips[7]@+0x48), `CombatantDataControl` participant_ptr=1888; `w101_combat_reader.py` | no reviewed `818dbe66` layout in `_LAYOUTS` | replaces fragile OCR/UI-tree combat perception with exact memory facts |
| U2 | **wizwalker read-only hook bundle** (player/quest/stat/drops/render state) | `wizwalker_adapter.py:240–249` (bundle named, disabled); root-window hook already proven | adapter activates root-window only | structured state without OCR; read-only hooks ≈ R0 risk (R2 mechanism) |
| U3 | **Quest state reads** | `QuestHelperThread` (18 methods), `QuestHelperHud` (4), `WizardQuestClientManager` (4) | UI-only perception | quest progress/objectives from memory, not screen scraping |
| U4 | **Minigame state reads** | all 10 `MG_*.dll` decompiled (`MiniGameTest`, `HotShot`, `KeyCatcher`, `LavaLock`, `PicturePuzzle`, `Shockalock`, `Concentration`) | vision-guessing solvers | exact mechanics/state for deterministic solvers |
| U5 | **Client/GUI/loading/idle state reads** | `GameClient` (65), `WizardGUIManager` (39), `WizardGraphicalClient` (43), `WizardClientModules` (14); `SettingsWindow::OnIdleButtonClick` | idle detected by "YOU ARE IDLE" dHash | reliable loading/focus/menu/idle state vs perceptual hash |
| U6 | **Pet-game state reads** | `PetDerbyClientLogic` (15), `PetObstacleCourseClientLogic` (12), `PetGameSiege` (7), `PetGameDerby` (4), `PetDerbyMovementBehavior` (4) | vision-only pet routines | pet minigame telemetry |
| U7 | **Client's own telemetry surface** | `WizardFlexLogs::*` (ZoneServer 33, Tournaments 14, Combat 6, Guild 5, Raids 5, ClassProjects 12, FriendActivity 9, CastleTours 5, Hatchmaking 4) | unused | rich structured observation the client already computes |
| U8 | **Name/ID decoding** | `WizardNameCodec` (7 methods) | opaque IDs | decode entity/name IDs for knowledge mapping |

### R2 — hook / event-dispatch unlocks (the callable action registry)

| # | Capability | Substrate / evidence | Caveat | Value |
| --- | --- | --- | --- | --- |
| U9 | **`EventDispatcher::SendEvent` action bus** | 277 refs / 229 call sites; `OnIdleButtonClick`, `OnExitButtonClick`, `OnNextButtonClick`, `OnCreateButtonClick` dispatch through it | needs event-ID→handler xref pass + reviewed hook | drive idle/menus/deck/UI through the game's own logic — the "big win" |
| U10 | **Reliable idle entry** | `SettingsWindow::OnIdleButtonClick` → "starting idle heartbeat" → `SendEvent` | event-driven, not a flag; do not poke memory | enter idle deterministically vs UI-click hunting |
| U11 | **Command handlers** | `CommandGotoDeck`, `CommandIsBackpackFull`, `CommandFindClientObjectInWorldByTemplateID` | **`CommandTestSpell`/`CommandTestZone` are debug/test-gated — calling debug commands may be server-suspicious; verify gating before any call** | callable queries/actions (deck, backpack, object lookup) |
| U12 | **wizwalker cast/duel hooks** | cast hook in bundle; `DuelHook` byte pattern **broken** for current build | cast = normal game action (low risk) but classify; duel hook needs pattern repair | structured combat action/observation |

### R3 — client-local write unlocks (narrow; each needs client-local proof)

| # | Capability | Substrate | Caveat |
| --- | --- | --- | --- |
| U13 | **Client-local UI/settings flags** (camera, graphics, UI toggles the server does not validate) | client settings/GUI state | **only** targets proven client-local; anything synced = R4 |

**Honest limit:** R3's safe *and* useful set is small. Most "interesting" writes (position,
velocity, movement, animation state the server validates) are **R4**. The real value unlocked
by the new authorization is **R0 reads + R2 event dispatch**, not memory writes. Do not chase
R3 writes for their own sake; each requires a recorded client-local classification + post-
condition verification + desync check before admission.

## 3. Stays locked (R4 — owner red lines, no ceiling enables)

- **Teleport** — `TeleportTransitionManager`/`ZoneNavigationGraph` are readable (R0) for
  topology, but **coordinate injection is prohibited**.
- **Speed / fly** — velocity/movement/physics writes are server-authoritative.
- **Crafted/replayed packets, traffic rewriting, auth/session manipulation.**
- The `movement` hook's **read** side is R0-safe; its **write** side is R4.

## 4. Prerequisite chain to unlock safely (in order)

1. **Implement the meter** (`W101-CLIENT-RISK-REGISTER-01` §3) — admission authority so
   R0–R3 are gated by config + safeguards, not hand discipline.
2. **Event-ID/handler xref pass** on `w101-client.rep` → callable action catalog, each entry
   tagged **client-local vs server-authoritative** (prerequisite for U9–U12, and R3).
3. **Complete the `818dbe66` combat layout** through the four qualification gates
   (`W101-BUILD-PROFILE-01`) using the decompile Gate-1 evidence → unlocks U1.
4. **Review + re-enable the wizwalker read-only hook bundle** behind the meter (U2), repairing
   the DuelHook pattern only if needed (U12).
5. Wire U3–U8 read producers behind the same identity/TTL/candidate-facts discipline
   (`W101BackgroundReader` pattern) — no second controller.

## 5. Top recommendations (value × safety)

1. **U1 — current-build combat telemetry.** Highest value, pure R0 read, substrate already
   evidenced; just needs the reviewed layout. Turns combat perception from fragile to exact.
2. **U2 — wizwalker read-only hook bundle.** Already in the dependency, proven root-window
   pattern; broad structured state for quest/stat/drops. R2 mechanism, R0 risk.
3. **U9/U10 — EventDispatcher action bus + reliable idle.** The callable-registry "big win";
   needs the xref pass first. Idle is the safest first event to wire (client-local heartbeat).
4. **U4 — minigame state reads.** All DLLs decompiled; deterministic solvers replace vision.

## 6. Evidence index

- Disabled bundle: `tools/wizwalker_adapter.py:187,201–202,240–249,264,279`.
- Layout gap: `tools/w101_combat_reader.py:52–62,507,539–541` (`818dbe66` not in `_LAYOUTS`);
  `tools/w101_ui_tree.py:113–121` (`818dbe66`→`r13-current`).
- Decompile classes/method counts: `all-matched-decompiled.c` / `missed-classes-decompiled.c`
  `// class` headers (counts quoted above); struct offsets from `DECOMPILE-AUDIT-01.md` §3.
- Event bus / commands / idle: `W101-CLIENT-ACTION-SURFACE-AUDIT-01.md` §2–3.
- Authorization + tiers: `OWNER_CLIENT_AUTHORIZATION_20261123.md`,
  `W101-CLIENT-RISK-REGISTER-01.md`.
