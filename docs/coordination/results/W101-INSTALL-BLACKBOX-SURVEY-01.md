# Installation blackbox survey

RESEARCH ONLY. Read-only directory-header scan of every installed `.wad`
archive under `Data/GameData`. No game client was opened, no input was sent,
no installed file was modified, and no member payload was mass-extracted to
disk -- only each archive's KIWAD directory table (names, sizes, offsets) was
read, plus a small number of individual members opened to identify their
real format. The full machine-readable inventory is at
[`../../../.local/wad-full-inventory-pass85.json`](../../../.local/wad-full-inventory-pass85.json)
(git-ignored, local only).

## Scale

2,600 `.wad` files under `Data/GameData`, 17.17 GB on disk, 2,594 parsed
successfully (6 are legitimately empty: `Housing_CrystalMine-WorldData.wad`,
`Housing_KrampusMagicArena-WorldData.wad`, `Housing_MonsterMagicArena-WorldData.wad`,
`Housing_NinjaDojo-WorldData.wad`, `Housing_SP_TomeFallArena-WorldData.wad`,
`Housing_SP_TomeSummerArena-WorldData.wad` -- each has a valid `KIWAD` header
with `count=0`, not a different or broken format). The 2,594 parsed archives
hold **533,662 members** totalling roughly 27 GB decoded.

Only `Root.wad` (180,711 members, 0.3 GB) had been inventoried before this
pass (`W101-CARD-CATALOG-SOURCES-01.md`, `W101-DECOMPILE-BACKEND-TEST-AUDIT-02.md`).
The other 2,599 archives -- almost all of it -- had never been listed at all.

## What's actually in there, by extension

| Members | Decoded bytes | Extension | What it is |
| ---: | --- : | --- | --- |
| 187,872 | 415 MB | `.xml` | **Not XML.** Confirmed `BINd` property-list objects, same container format and field-hash scheme already decoded for `Spells/`/`PetSnacks/` in `tools/w101_card_catalog.py`. Sampled outside Root.wad -- `WizardCity-WorldData.wad:ObjectData/*.xml`, `Krokotopia-WorldData.wad:ObjectData/*.xml`, `_Shared-WorldData.wad:Combat/*.xml` -- all opened to `BINd` magic. This is the real "game logic" layer: spawn/object placement, combat AI data, per-zone config. Only the ~18,621 `Spells/` + 478 `PetSnacks/` members (both inside `Root.wad`) have been joined to meaning so far -- under 10% of this tier. |
| 98,603 | 16,889 MB | `.nif` | Gamebryo/NetImmerse scene-graph meshes -- a well-documented third-party format (public tools: NifSkope, niflib, pynifly), not a KingsIsle-proprietary unknown. Not yet catalogued by any Maelstrom tool. |
| 95,525 | 3,664 MB | `.dds` | DirectDraw Surface textures, standard format. Already read ad hoc for a few archives (`W101-BACKEND-REPLAY-FOLLOWUP-01.md`'s Concentration/Potion Motion assets); not catalogued install-wide. |
| 46,150 | 4,455 MB | `.mp3` | Standard audio. |
| 34,553 | 200 MB | `.lang` | Localized text tables, the exact format `w101_card_catalog.py` already joins against (`Spell.lang`, `Spells.lang`, etc.). Root.wad's 4 tables are a small fraction of the total `.lang` members across all archives. |
| 31,168 | 1,291 MB | `.kf` | Gamebryo keyframe animation data, same format family as `.nif`. |
| 10,064 | 1,700 MB | `.wav` | Standard audio. |
| 8,659 | 1,436 MB | `.ogg` | Standard audio. |
| 6,958 | 7 MB | `.kfm` | Gamebryo keyframe-manager (animation sequence lists), same family as `.nif`/`.kf`. |
| 4,852 | 36 MB | `.bin` | Unidentified in this pass -- not sampled yet. |
| 2,445 | 13 MB | `.dat` | Unidentified in this pass; the one Root.wad sample found was too large for this script's decode budget, not inspected. |
| 2,421 | 103 MB | `.bcd` | **Partially decoded already.** `tools/w101_bcd_evidence.py` reads these as world-space collision proxies (box/capsule primitives under an `R*(scale*v)+T` convention) but explicitly documents that primitive-to-collision-role mapping is still incomplete and "never marks coverage complete." |
| 2,002 | 11 MB | `.nav` | Navigation-mesh pathfinding data -- not sampled yet, not in any `WizardCity-WorldData.wad` top-level scan (lives elsewhere, not yet located). Highest-leverage target for movement automation if crackable. |
| 976 | 117 MB | `.gui` | **Already plain XML**, not `BINd` -- sampled `_Shared-WorldData.wad:GUI/*.gui`, all open with a literal `<Objects>` tag. No reverse-engineering needed, just parsing. Could plausibly inform or cross-check Maelstrom's own UI-tree offset work. |
| 572 | 0.6 MB | `.ttip` | Tooltip text, not sampled. |
| 270 / 239 / 46 | 26 / 66 / 124 MB | `.tga` / `.png` / `.jpg` | Standard image formats. |
| 158 | 1.9 MB | `.lua` | Plain-text scripts. A handful (`Scripts/API/MinigameInterface.lua`, `MinigameTemplate.lua`) already read in `W101-BACKEND-REPLAY-FOLLOWUP-01.md`; the other ~150 are uninventoried. |
| long tail | -- | `.txt .vdf .psd .swf .dll .db .bmp .flt .cur .fly .pak .ttf .asi .mov .avi .map .set .jpeg .gif .ico` | Small counts (1-23 members each), not sampled. |

## Top-level folders (member count, across all archives combined)

`Textures` 145,440 -- `ObjectData` 122,694 -- `Sound` 61,736 -- *(root, no
subfolder)* 37,079 -- `Locale` 34,556 -- `Character` 33,630 -- `GUI` 20,633 --
`Spells` 18,621 -- `StateObjects` 8,982 -- `Combat` 7,797 -- `Cinematics`
4,101 -- `StaticObjects` 2,438 -- `Badges` 2,308 -- then a long tail of
per-world two/three-letter folders (`SP`, `WC`, `KT`, `MB`, `AZ`, `GH`, `DS`,
`ZF`, `DM`, `PL`, `EM`, `WL`, `MR`, `KM`, `NV`, ...) holding that world's own
copy of the same category structure. `ObjectData` and `Combat` are the two
folders most directly relevant to gameplay logic that remain almost
entirely unexamined outside Root.wad.

## What "decoded" should mean here

Two genuinely different kinds of "blackbox" are mixed together in this
install, and they don't deserve the same kind of effort:

1. **Structured gameplay data** (`.xml`/`BINd`, `.lang`, `.gui`, `.lua`,
   and probably `.bin`/`.dat`/`.nav`/`.ttip`): finite field vocabularies,
   directly describe game rules/state/placement, and are exactly the kind
   of thing the existing `w101_card_catalog.py` methodology (field-hash
   value-distribution matching against public game knowledge) already
   proved out for spells and snacks. This is where "decoded and connected
   to something tangible in the running client" is a meaningful, checkable
   claim -- the same way `accuracy` and the spell effect list were checked
   against known accuracy rates and known spell values.
2. **Media** (`.nif`/`.kf`/`.kfm` meshes and animation, `.dds`/`.tga`/`.png`/
   `.jpg` textures, `.mp3`/`.wav`/`.ogg` audio): these use well-documented,
   already-solved third-party formats. There is no reverse-engineering left
   to do on the *container* format. "Connecting to something tangible in
   the running client" for a texture or a mesh is a fundamentally different,
   open-ended task (visual/audio fingerprinting against live capture), not
   a decode problem, and 27 GB of it is not a bounded unit of work.

## Suggested phasing (not yet started beyond this survey)

1. `ObjectData/` and `Combat/` BINd field mapping, starting with `_Shared-WorldData.wad`
   (shared across every world) before any per-world folder -- same
   methodology as the card catalog, highest gameplay-logic value.
2. `.gui` parsing (already plain XML, no decode needed) cross-referenced
   against `tools/w101_ui_tree.py`'s own offset work, in case layout
   metadata corroborates or contradicts current UI-tree assumptions.
3. `.nav` pathfinding data, if a sample can be located and its header
   identified -- directly useful for movement/steering work.
4. `.bin`/`.dat`/`.ttip` small tiers -- sample and classify.
5. `.bcd` -- extend `tools/w101_bcd_evidence.py`'s existing partial decode
   rather than starting over.
6. Media cataloguing (hash + metadata only, not content decode) only where
   a concrete correlation need exists (as already done narrowly for two
   minigames' sound cues), not as a blanket pass over 240,000+ media members.

## Targeted follow-up: the two candidates checked first, both negative

Owner direction after this survey was "targeted: only what blocks a current
automation goal," not a blanket per-folder decode. The two most plausible
candidates from the phasing list above were checked immediately; neither
turned out to be a quick win, and both are reported honestly rather than
forced into a false "connected" claim:

- **`.gui` cross-check against `tools/w101_ui_tree.py`.** Confirmed plain
  XML (not `BINd`): `<Objects><Class Name="class Window">...`. Searched all
  934 `.gui` members in `_Shared-WorldData.wad` for the combat control
  names Maelstrom's own decompile work already found (`DefeatedFleeButton`,
  `DefeatedPassButton`, `PlanningPhaseSubWindow`, `CompassWindow`,
  `CombatantControl`, `ElementWindow`, `DoneWindow`) -- none matched except
  one unrelated `PotionButton` in `PotionShop.gui` (the Pet Pavilion potion
  shop, not the combat potion row). Dumped the three most combat-sounding
  files found by name (`GUI-BM-MainBattle.gui`, `GUI-BM-SideBattle.gui`,
  `GUI-BM-SpiralBattle.gui`, ~5.9 KB each): all three are just a decorative
  background `ControlSprite`/`WindowStyle` (a texture, a font, a border
  color) for the battle window frame, not a control layout -- no named
  child controls at all. **Conclusion: the installed `.gui` corpus defines
  decorative chrome only. The actual combat HUD's interactive controls are
  built programmatically in the client's compiled code** (consistent with
  Maelstrom's own decompile-derived offsets), not from an external layout
  asset. This line of investigation does not help validate or extend the
  UI-tree offset work and was dropped rather than pursued further.
- **`.nav` pathfinding format.** Located (1 member per zone instance WAD,
  2,002 zone archives total, e.g. `zone.nav` inside
  `WizardCity-WC_Streets-WC_Triton.wad`, not inside the per-world
  `*-WorldData.wad` base archives). Not `BINd`, no recognizable text or
  magic header. The sampled file opens with two little-endian `uint16`
  values (1147, 1148 in the sample) followed by what looks like a
  fixed-stride binary record run, but a confident field layout (is it a
  vertex list, a triangle/portal graph, or something else; what the stride
  actually is) was not established in the time available -- cracking it
  properly needs dedicated effort (candidate coordinates plotted against
  known zone geometry, cross-checked against multiple zone sizes), not a
  five-minute byte stare. **Left open, not decoded.** Worth a dedicated
  future pass only if a concrete movement/pathfinding need makes it worth
  the investment -- flagging it here rather than claiming a false win.

## Verification

Directory-header parse used the existing, already-tested `directory()`
function from `tools/w101_card_catalog.py` (unmodified, called with an
open `select=lambda name: True` instead of its normal Spells/PetSnacks
filter) against every `.wad` under the installed `Data/GameData`. No
archive content beyond the sampled members listed above was decompressed
or written to disk. No code was changed; no commit was made for this
survey.

## Audit note (2026-11-23)
Scope: the "roughly 27 GB decoded" total only. Every other number in this
document -- 2,600 archives, 17.17 GB on disk, 2,594 parsed (6 legitimately
empty), 533,662 total members, Root.wad's 180,711 members, and every
per-extension count and decoded-byte figure in the table -- was
independently re-derived read-only from the real install (same KIWAD
header parse, no archive content decompressed) and matches exactly.
- The document's own per-extension table sums to about **31.0 GB**
  decoded (415 MB + 16,889 MB + 3,664 MB + 4,455 MB + 200 MB + 1,291 MB +
  1,700 MB + 1,436 MB + 7 MB + 36 MB + 13 MB + 103 MB + 11 MB + 117 MB +
  0.6 MB + 1.9 MB, plus the smaller `.tga`/`.png`/`.jpg`/long-tail rows),
  not "roughly 27 GB" -- the headline total undercounts its own itemized
  table by about 4 GB (~13%). Every individual row is independently exact,
  so this reads as a rough mental estimate that was never reconciled
  against the finished table, not a fabricated figure.
