# Decompilation phase 2 — the five remaining gaps, closed

2026-11-21. Follow-up to `docs/W101_CLIENT_DECOMPILATION_20261121.md`, addressing the
five specific gaps that were flagged open. Same boundaries as before: entirely offline
and read-only against files already on disk, nothing wired into the repo, nothing live.

## 1. The 6 untouched minigame DLLs + the launcher — done, with an honest limit

All analyzed (full Ghidra pass + RTTI recovery + profiler-string rename attempt) and
decompiled:

| File | Real class found | Methods |
| --- | --- | --- |
| `MG_CatchAKey.dll` | `KeyCatcher` | 8 |
| `MG_LavaLock.dll` | `LavaLock` | 8 |
| `MG_LemuriaGame.dll` | `KeyCatcher` (same class name as CatchAKey) | 8 |
| `MG_PicturePuzzle.dll` | `PicturePuzzle` | 8 |
| `MG_Shockalock.dll` | `Shockalock` | 8 |
| `MG_concentration.dll` | `Concentration` | 7 |
| `Wizard101.exe` (the launcher, 32-bit) | `PatchClientLauncher` | 3 |

**Honest limit:** none of these 7 files contain the `Class::Method`-shaped profiler
strings the main client has (`STRINGS_CHECKED 0` on every one), so the rename technique
that named 2,241 functions in the main client didn't apply here. Methods only got
generic `vfunction1`…`vfunction9` labels from the vtable slot order.

**What's still readable despite that:** CatchAKey, LavaLock and Shockalock share an
*identical* virtual-function signature set — real evidence of one shared minigame
plugin interface across titles, not independent implementations. `KeyCatcher::vfunction3`
is behaviorally decodable without a name: it checks `param_1 == 0x201` (the literal
value of `WM_LBUTTONDOWN`) and hit-tests the click against a stored rectangle — it's the
raw window-message handler, body and all, for whatever "catch" mechanic the game uses.

## 2. The launcher, specifically — opened

`Wizard101.exe` is small (245 KB) and 32-bit, notably different from every other binary
here (all x64). Its one real class, `PatchClientLauncher`, has only 3 methods including
its constructor — the launcher itself is thin; it's presumably a wrapper that mostly
calls into `PatchClient\` machinery and then starts `WizardGraphicalClient.exe`.

## 3. The full ~190-class decompile — done

All 187 keyword-matched classes (after dropping 3 `Concurrency::details::*` false
positives) decompiled: **651 methods total**, written to
`C:\Users\aarog\ghidra-tools\projects\all-matched-decompiled.c` (~7 MB). This covers
navigation (`ZoneNavigationGraph`, `BaseZone`, `ClientZone`), inventory
(`ClientInventoryBehavior`, `ClientWizInventoryBehavior`), teleport
(`TeleportTransitionManager`, `HousingTeleporterBehavior`), every pet-minigame class
(`PetGameBase` and its dozen subclasses), and the `WizardFlexLogs::*` telemetry
namespace — not just the 10 combat/quest classes from phase 1.

## 4. The shared helper functions — done, and this resolved a real open question

Decompiled the 16 most-called shared helpers (by frequency across the combat
pseudocode) plus 3 more traced one level deeper. This fully resolved the one thing
phase 1 flagged as unexplained:

**`CombatParticipant::AddPip`'s gate condition, fully traced:**
```
FUN_142089630(this):              // the actual "already at cap" check
    total = sum(SchoolPip[i] for i in 0..6)   // via the real class SchoolPipAccessor
          + this->power_pips
    return 7 <= (this->regular_pips + total)  // FUN_141b235b0 literally returns 7
```
**The real max-pips cap is 7** — confirmed in the decompiled code, matching real
Wizard101 mechanics. The `0x65`/101 value phase 1 flagged as unexplained turned out to
be unrelated to pips entirely: it's a log-verbosity threshold gating whether a warning
gets printed, not a game constant. `FUN_14141b000` (the function underneath it) turned
out to be KingsIsle's own internal log-record writer — the same kind of thing that
produces the lines seen in `Bin\Autobot.log`.

## 5. Struct/field recovery — done for 3 of 5 attempted classes

Used Ghidra's own built-in structure-recovery engine
(`ghidra.app.decompiler.util.FillOutStructureHelper`, the exact code behind the GUI
decompiler's "Auto Create Structure" action — not a new technique) across every method
of five combat classes, merged the per-method results, and committed the recovered
structure onto each method's first parameter via `HighFunctionDBUtil`, Ghidra's own
API for exactly this.

| Class | Fields recovered | Struct size | Methods contributing |
| --- | --- | --- | --- |
| `CombatParticipant` | 50 | 897 bytes | 35/35 |
| `Duel` | 39 | 744 bytes | 14/14 |
| `CombatResolver` | 16 | 208 bytes | 12/15 |
| `CombatSpellEffects` | 3 | 16 bytes | 9/23 (most methods' first argument isn't `this`) |
| `ClientDuelManager` | 1 | 12 bytes | 20/23 (same reason — mostly packet-handlers, not state-holders) |

The three that worked well are now applied — re-decompiling `CombatParticipant::AddPip`
afterward shows the actual improvement:
```c
// Before:
*pcVar1 = *(char *)(*(longlong *)(param_1 + 0x98) + 0x50);

// After, with the real recovered structure applied to the parameter type:
pcVar1 = (char *)(param_1->field_98 + 0x50);
```
Offsets are now named, stable fields (`field_98`, etc.) rather than raw casts. They're
not semantically named yet (`field_98` isn't `pip_data`) — that needs one more level of
the same treatment applied to whatever `field_98` points to — but every offset access
through these three classes' methods is a real field now, not an opaque cast.

## What's still open after this pass

- `CombatSpellEffects` and `ClientDuelManager` didn't recover well — most of their
  methods take something other than their own instance as the interesting first
  argument (a participant, a packet buffer), so this technique's "merge across every
  method's first parameter" approach doesn't fit them. They'd need the *second*
  parameter's structure recovered instead, which this pass didn't attempt.
- The minigame DLLs' `vfunction1`–`vfunction9` slots are still unnamed — decodable by
  reading each body (as shown for `vfunction3`), but that wasn't done for all slots
  across all 6 files.
- `field_98` on `CombatParticipant` points to *another* structure one level down (that's
  where the actual pip bytes live, at `+0x50`/`+0x51`); this pass recovered the outer
  shell, not that inner one.
- Nothing here is wired into the repo or anything live. Same as phase 1.
