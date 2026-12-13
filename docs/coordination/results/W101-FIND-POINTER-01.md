# Find quest pointer

Maelstrom can match visible English Find quest text and show an archive-derived
area hint or map pin. The source implementation is available in **Wizard101 →
Observe → Find quest pointer**. Use **Read visible quest** to process the latest
Observe frame on demand, or enter the quest text manually. The same exact
matching rules apply to both inputs. A unique area in the text selects its
entry. A quest title or multiple area lines leaves the area for the player to
choose. This path does not infer completion from the journal or control the game.

**Show over Wizard101** opts in to a click-through, nonactivating window for the
selected game. **Reveal archive pin** adds a local schematic to the area hint.
The lines summarize nearby stored navigation edges. The pin is the candidate
archive placement and does not show the player's position, bearing, or a
walkable route. Offline verification renders the cue into a bitmap. Desktop
placement and recognition on the user's current journal remain untested.

Four Python checks and seven native checks passed. The native test used the
Windows OCR engine on a generated objective image and resolved the quest title.
The native warnings-as-errors build, scoped formatting and analyzer checks
passed. Local receipt `.local/iron-butterfly-work/find-pointer-final.trx`.
Re-importing the local archives reproduced the bundled catalog byte for byte.

## Iron Butterflies evidence

- `Root.wad` verifies the English title **Iron Butterflies** at
  `Locale/en-US/QuestTitle.lang` key `00001379` and the singular item name at
  `Locale/en-US/WizQst12ECF7.lang` key `00000000`. The latter also contains Zeke's
  search request. The shorthand reported by the player is a matching alias.
- Five `gamedata.bin` members contain a properly framed `KR-IronButterfly
  instance` record with the same template ID. Reading the finite XYZ transform
  from the sized placement property gives five distinct candidates. Each has a
  same-zone `zone.nav` vertex within 300 units in 3D. This checks plausibility
  against another member and does not establish ground clearance, collection,
  or which placements the current wizard can use.
- The archive sweep included both outdoor and interior Khrysalis WADs. The master
  zone map supplies the exact zone IDs and relates the interior to its adjacent
  journal area. Localized area names and assets support the area aliases in
  the recipe. Current journal rows, completion status, and pickup rules need
  direct evidence before any progress automation. The report omits hiding spots.

## Add a different Find quest

Create a recipe patterned on
[`w101-find-iron-butterflies.json`](../../../tools/fixtures/w101-find-iron-butterflies.json)
with the verified quest title and item localization keys, exact instance name and
template ID, and the explicit journal-area-to-zone mappings. The importer reads
only named members in the relevant local archives. It checks placement framing,
template identity, vertex proximity, and source hashes. It rejects ambiguous
placements in an area. Additional record layouts can be supported with their own
offline fixtures when needed.

```powershell
python tools/w101_find_placements.py '<Wizard101 Data/GameData>' '<quest-recipe.json>' '<new-catalog.json>'
python -m unittest discover -s tools/tests -p test_w101_find_placements.py
```

Choose **Load catalog** in the pointer to use a generated catalog in that window.
Adding another quest through this data contract needs no game control or
application rebuild. The bundled catalog includes archive hashes, object offsets,
and navigation references for reproducibility.
