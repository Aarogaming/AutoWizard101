# Entity meta-tagging: "face recognition" style tracking for game screens (design, 2026-11-26)

Owner request: tag everything on screen the way face recognition tags people — background, available buttons,
enemies, friendlies, pickups — and keep those tags attached as things move, so routines and players read one
shared picture instead of each re-guessing pixels. Status: **design**; the backend screen layer below is built.

**Canonical detection/tracking plan: [`docs/RECOGNITION_STACK_FOR_FPS.md`](../RECOGNITION_STACK_FOR_FPS.md)**
(another agent, 2026-11-26): versioned target registry (`tools/vision_target_registry.py`), ORB/SIFT + RANSAC
detector (`tools/feature_match_orb.py`) and temporal tracker (`tools/temporal_tracker.py`) are built offline with
tests. Do not build a second detector, tracker or gallery; this document only adds what that plan does not cover:
the **client UI-tree backend layer** (layer 1), the game-neutral **role taxonomy**, and **publication** of qualified
tags into the facts layer. Layers 2–4 below map onto that stack.

## The face-recognition analogy

| Face recognition | Maelstrom equivalent |
| --- | --- |
| Detect faces in a frame | Detect candidate regions (template / colour blob / OCR word / UI-tree window) |
| Embed each face (a signature vector) | Appearance signature per region: colour histogram + small template + size/aspect |
| Match against a gallery of known people | Match against a per-game gallery: `rider`, `enemy-bird`, `miner`, `gem`, `PLAY!`, `close-X` … |
| Track the same face across frames, re-identify after occlusion | Persistent track IDs by position + velocity + signature; re-identify when a sprite reappears |
| Confidence + "unknown person" | Every tag carries confidence and source; below threshold it is `unknown`, never forced |

## Tag record (one per tracked entity per frame)

`EntityTag { TrackId, Role, Label, Bounds, Velocity, Confidence, Sources[], FirstSeen, LastSeen, GameId, BuildHash }`

- **Role** (game-neutral): `background`, `button`, `text`, `player`, `enemy`, `friendly`, `pickup`, `hazard`, `panel`.
- **Label** (per game pack): `skull-riders.enemy-bird`, `doodle-doug.miner`, `fairgrounds.play`, …
- **Sources** with provenance (mirrors Rust `ontology::ProvenanceTag`): `ui-tree` (backend, strongest for buttons/panels),
  `template`, `colour`, `ocr`, `motion`. Two independent sources agreeing raise confidence; disagreement holds input.

## Layers (each exists in part today)

1. **Backend screen + buttons — built.** `W101FairgroundsUiScenes` maps the client UI tree to the routine screens and
   lists the buttons the client reports (e.g. `mg_int_play`, `mg_int_exit`, `rewards_exit`, `game0`–`game8`). Verified on
   all 7 screens of a live Potion Motion cycle. This is the "which screen / which buttons exist" truth.
2. **Pixel detectors — exist, per game.** Shared panel templates (`W101FairgroundsPanel`), Diego sprite `Detection`s,
   Skull Riders/Doodle Doug colour readers, `TemplateMatcher`, OCR (`PetDanceMenuOcr`). These become *detectors* that
   emit candidate regions with a role/label guess instead of each player keeping private blobs.
3. **Tracker — exists, Dodge only.** `DodgeMotionTracker` (conservative nearest-neighbour association, refuses velocity
   when associations disagree) and `MotionSuggestions` generalise into one `EntityTracker` keyed by role+label, with
   signature matching for re-identification. `W101FindTracking` shows the confirmation pattern (successive fresh frames).
4. **Gallery — new, data per game pack.** Small labelled exemplars (crops + histograms) cut from our own lossless captures,
   pinned by SHA-256 like the Diego pack; `unknown` when no exemplar matches above threshold.
5. **Publication — exists.** Tags flow through `IGamePerceptionProvider` as candidates into the facts layer
   (`W101FactsStore` / `W101BackgroundFacts`), so routines, players and the doctrine read one background-awareness picture.

## Rules (from the Operating Doctrine)

- A tag is a candidate until two sources agree or the backend confirms it; buttons are clickable only when the UI tree
  lists them **and** the pixel template locates them on the current frame.
- No input to any region whose role is `panel`/`background`, and no gameplay input unless the game's board is positively
  present (backend `Board` screen + the game's board signature).
- Tracks expire quickly; a reappearing sprite is re-identified by signature, not assumed.

## Next steps

1. Use `W101FairgroundsUiScenes` inside the routine host as the primary screen source at transitions (pixels cross-check).
2. Extract `EntityTracker` from `DodgeMotionTracker` with tests on recorded Skull Riders / Doodle Doug frames.
3. Turn the Skull Riders and Doodle Doug colour readers into detectors emitting `EntityTag`s; players consume tags.
4. Add a Doodle Doug and Skull Riders gallery from saved lossless captures; measure precision/recall offline
   (`tools/eval_reader_precision_recall.py`) before any live use.
