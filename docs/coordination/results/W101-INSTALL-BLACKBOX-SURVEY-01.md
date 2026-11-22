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

## Verification

Directory-header parse used the existing, already-tested `directory()`
function from `tools/w101_card_catalog.py` (unmodified, called with an
open `select=lambda name: True` instead of its normal Spells/PetSnacks
filter) against every `.wad` under the installed `Data/GameData`. No
archive content beyond the sampled members listed above was decompressed
or written to disk. No code was changed; no commit was made for this
survey.
