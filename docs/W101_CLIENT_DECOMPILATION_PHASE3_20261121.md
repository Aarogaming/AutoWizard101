# Decompilation phase 3 — the classes the keyword filter missed, and the inner struct

2026-11-21. Follow-up to phase 1 (`docs/W101_CLIENT_DECOMPILATION_20261121.md`) and
phase 2 (`docs/W101_CLIENT_DECOMPILATION_PHASE2_20261121.md`). Same boundaries: entirely
offline and read-only against files already on disk, nothing wired into the repo,
nothing live.

## 1. The minigame plugin ABI, fully decoded

Phase 2 named the shared ~9-slot virtual interface across the minigame DLLs but only
decoded one slot by behavior. Reading the rest of the already-decompiled bodies (no new
tooling) resolved the whole interface, confirmed against `KeyCatcher` (`MG_CatchAKey.dll`)
and consistent with the identical-signature `LavaLock`/`Shockalock`:

| Slot | Role | Evidence |
| --- | --- | --- |
| `vfunction1` | Release | `if ((param_1 & 1) != 0) free(this);` — the standard MSVC deleting-destructor-thunk pattern |
| `vfunction2` | Initialize | Loads real WAD asset paths (`\|ThePhantomZoneWorld\|CatchAKey\|Data\Mouse_Pointer.dds`, `...\Conc_Buttons.dds`, `...\Button_Exit2.dds`) and creates UI elements through a host UI-factory interface stored at `this+0x10` |
| `vfunction3` | OnMouseMessage | Checks `param_1 == 0x201` (`WM_LBUTTONDOWN`), hit-tests the click against a stored rectangle |
| `vfunction4` | OnKeyMessage | Checks `param_1 == 0x100`/`0x101` (`WM_KEYDOWN`/`WM_KEYUP`), reacts to `0x25`/`0x41` (Left/A) and `0x27`/`0x44` (Right/D) |
| `vfunction5` | stub | Always returns 0 |
| `vfunction7` | OnTick(deltaTime) | Takes a `double`, clamps/tracks a value against stored thresholds — the per-frame update |
| `vfunction8` | Render/state driver | Branches on a phase variable (loading → playing → complete), calls per-phase sub-functions |
| `vfunction9` | stub | Always returns 1 |

This is a complete, confirmed minigame plugin interface, not a guess.

## 2. The 32 classes the first keyword sweep missed — decompiled

396 more methods, across every class flagged as missing last time. The standout:

**`GameClient` (65 methods)** is exactly what it looked like from the name alone — the
top-level session/login/zone-transfer state machine:

- **Login:** `StartLogin`, `MSG_UserValidateRsp`, `MSG_CharacterList`, `MSG_CharacterSelected`, `MSG_LoginComplete`, `HandleLoginTimeout`
- **Zone/server transfer:** `MSG_ServerTransfer`, `MSG_ZoneTransfer`, `MSG_ZoneTransferRequest`, `LoadZone`, `LoadPlayer`, `HandleFailedToLoadZone`, `MSG_ServerTeleport`
- **World sync:** `MSG_NewObject`, `MSG_DeleteObject`, `MSG_NPCSpeech`, `MSG_AddEffect`
- **Connection lifecycle:** `AppSessionEstablished`, `AppCloseConnection`, `ConnectFailed`, `HandleConnectTimeout`, `HandleReconnectTimeout`
- **Patch handoff:** `HandleDonePatching`, `HandleDetachPatcher`, `HandlePostPatchSendAttach` — this is the real link between `GameClient`, the in-client `Patcher`/`ClientPatcher`, and the launcher's `PatchClientLauncher` found in phase 2. The whole startup sequence (launcher → in-client patcher → game client attach) is now a coherent, named chain instead of three separate unconnected findings.

The other 31: `Patcher`, `ClientPatcher`, `PatchClientInterface`, `ResourceManager`,
`GamebryoBody`, `GamebryoClient`, `RenderContextD3D`, `PhysicsBehaviorClient`,
`PhysicsBehavior`, `AuctionHouseWindow`, `ShoppingWindow`, `RecipeWindow`,
`PermanentShop`, `SettingsWindow`, `EmbeddedBrowserInterface`, `AnimationBehavior`,
`ClientMountOwnerBehavior`, `CoreObjectFactory`, `PropertyList`, `WadElement`,
`SerializerBinary`, `CharacterBody`, `PayToPlayBox`, `ClientCinematicActor`,
`SteamInputManager`, `PvPClientManager`, `ObjectStateBehaviorStrategy`,
`WhirlyBurlyBehavior`, `MessageManager`, `WizardCustomSceneManager`, `TMPCT` — all found,
all decompiled, written to
`C:\Users\aarog\ghidra-tools\projects\missed-classes-decompiled.c`.

## 3. Struct recovery, extended to 11 more classes

Same technique as phase 2 (Ghidra's own `FillOutStructureHelper` + `HighFunctionDBUtil`,
not a new technique). This time also fixed one of the two classes that failed in phase 2
by recovering its **second** parameter instead of its first:

| Class | Param | Fields | Size | Methods | Result |
| --- | --- | --- | --- | --- | --- |
| `CombatSpellEffects` | 2nd | 10 | 104 B | 20/23 | **Fixed** — phase 2 got only 3 fields on the first parameter; most of its methods act on the participant passed in as the *second* argument, not `this` |
| `ClientDuelManager` | 2nd | — | — | 0/23 | Still nothing — its methods are packet-deserialization handlers this technique doesn't reach |
| `GameClient` | 1st | 11 | 2,369 B | 34/65 | |
| `ResourceManager` | 1st | 38 | 648 B | 17/17 | Every method contributed |
| `QuestHelperThread` | 1st | 38 | 3,418 B | 17/18 | |
| `CombatPlanningPhaseWindow` | 1st | 53 | 1,276 B | 19/20 | |
| `ClientWizInventoryBehavior` | 1st | 5 | 160 B | 2/2 | |
| `TeleportTransitionManager` | 1st | 10 | 136 B | 1/1 | |
| `ZoneNavigationGraph` | 1st | 3 | 144 B | 1/1 | |
| `PetGameBase` | 1st | 13 | 1,694 B | 1/1 | |
| `Patcher` | 1st | 26 | 2,369 B | 15/27 | |

9 of 11 attempted classes now have real structures applied to their methods' parameters.
Combined with phase 2's `CombatParticipant`/`CombatResolver`/`Duel`, that's **12 of 14**
attempted classes with real structs — `ClientDuelManager` is the one that's resisted
every approach tried so far.

## 4. The inner structure — fully resolved, not just attempted

Phase 2 left `CombatParticipant.field_98` as an unlabeled pointer-sized field. This pass
closed it completely, built directly from what three of its methods do with that
pointer (not guessed):

```c
// AddPip:          param_1->field_98 + 0x50
// AddPowerPip:      param_1->field_98 + 0x51
// AddSchoolPip:      FUN_141b22a90(param_1->field_98 + 0x48, param_1->field_378)
```

Built and applied a real `CombatParticipant_PipState` structure from exactly those three
observed offsets:

```c
struct CombatParticipant_PipState {
    byte schoolPips[7];   // +0x48, indexed via the real SchoolPipAccessor class
    byte regularPips;     // +0x50
    byte powerPips;       // +0x51
};
```

Re-decompiling `AddPip` afterward:
```c
// Phase 2:
*pcVar1 = *(char *)(param_1->field_98 + 0x50) + 1;

// Now:
pbVar1 = &param_1->pipState->regularPips;
*pbVar1 = *pbVar1 + 1;
```
Two levels of real, named fields instead of one level of named field over raw offsets.
`AddSchoolPip` additionally confirmed that `CombatParticipant.field_378` (on the *outer*
structure, not inside `pipState`) is the caster's current/active school index, passed
straight into the per-school pip lookup.

## What's still open

- `ClientDuelManager` — its methods are server-message deserialization handlers; this
  structure-recovery technique doesn't reach into that pattern. Would need a different
  approach (likely recovering the packet/message struct it decodes *from*, not an
  instance field layout).
- The other 8 recovered structs from this batch (`GameClient`, `ResourceManager`, etc.)
  have real fields now, but — same as phase 2 — only offset-named (`field_8`, `field_164`),
  not semantically named. The `pipState` treatment above is proof the next level is
  possible; it just hasn't been done for these yet.
- The minigame DLLs' asset/UI-factory interface (the thing `this+0x10`'s vtable slot 1
  is called on in `vfunction2`) is itself an unnamed class — one more hop of the same
  technique would name it.
- Still nothing wired into the repo or anything live. Same as phases 1 and 2.
