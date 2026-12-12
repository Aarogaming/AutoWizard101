# Fairgrounds panel vision: audit and inline plan (2026-11-25)

Owner observation: every Fairgrounds minigame puts Help, Play and the close X in the same place. This audit lists the
image recognition we already have, then proposes one shared panel reader that runs inline by default.

## What exists

| Tool | Where | What it does | Speed / status |
| --- | --- | --- | --- |
| `TemplateMatcher` (Emgu CV, normalized cross-correlation) | `Modules/ImageRecognition/TemplateMatcher.cs` | `FindBestMatch` (file paths) and `FindDistinctMatches` (Mat + region, ranked peaks) | Fast on a small region. Emgu is already a dependency. Used live by Diego sprites, combat cues and `--find-in-frame`. |
| `TemplateLibrary` | same folder | Indexes PNGs under `Resources/Templates` by file name | That folder does not exist yet, so the library is empty. |
| `SavedFrameSearch` (`--find-in-frame`) | `Utilities/SavedFrameSearch.cs` | Offline text + template search in a saved frame, normalized regions | Offline evidence tool; good for building and checking templates. |
| `W101FairgroundsClose.FindInRegion` | `Utilities/W101FairgroundsClose.cs` | Shape finder for the red close disc with an X (no OCR) | Fast; already used by every instructions reader. |
| `W101ConjurationInstructions.HasPlayAppearance` | `Utilities/W101ConjurationInstructions.cs` | Checks the gold rails around a Play label | Needs an OCR'd Play box first. |
| `W101FairgroundsSelector` | `Utilities/W101FairgroundsSelector.cs` | Selector panel: footer + tile labels by OCR | ~300 ms+ on a busy screen (the trial 2 stale-frame failure). |
| Per-game panel readers | `W101ConjurationInstructions`, `W101PotionMotionPanels`, `W101DuelingDiegoPanels`, `W101MenuRecognition.RecognizeFairgroundsInstructions`, `SorceryStonesVision` | Each finds title, Play and Close its own way, mostly by OCR | Duplicated logic; OCR fails on some pages (Skull Riders High Scores reads as junk). |
| Legacy `ImageFinder` + `Resources/<resolution>/...` PNGs | Bazaar, Halfang and combat bots | Whole-screen template search at fixed resolutions (1024x768, 1280x720, 2256x1504) | Legacy; not on the module/scheduler path. |
| Python vision tools | `tools/*_vision.py`, `*_reader.py`, `eval_reader_precision_recall.py` | Offline readers and a precision/recall harness | Offline only; the harness is reusable for panel templates. |
| Airtest | `tools/review_airtest_matching.py` | Source review probe only | Airtest is not installed; not needed. |

## Shared layout (measured on 2544x1372 captures)

Footer row about 76% down the window. Help near 39% of the width, Play near 50%, close X near 68%. This holds for the
Skull Riders instructions and High Scores pages and the other instructions pages captured so far; only the title and
body change.

## Proposal: one inline panel reader

1. **Templates**: cut Help, Play and close-X crops from our own lossless captures into
   `games/w101/templates/fairgrounds/` (pinned by SHA-256 like the Diego pack). No downloads.
2. **Reader**: `W101FairgroundsPanel.Read(bitmap)` runs `TemplateMatcher.FindDistinctMatches` only inside three small
   fixed regions (scaled from 2544x1372), plus the existing close-disc shape check as a second, independent test.
   Result: which buttons are present and their bounds. No OCR.
3. **Inline by default**: the fairgrounds capture runs this reader first on every frame. OCR runs only when the panel
   is present but the caller needs the game's title (which game is open), or when the reader finds nothing.
4. **Safety unchanged**: a button is clickable only when two fresh frames agree, or the fast pixel re-check
   (`ControlPixelsUnchanged`) confirms it within the 300 ms freshness limit.
5. **Checks**: replay every saved panel capture (8 games, instructions, High Scores, rewards) through the reader with
   `eval_reader_precision_recall.py`-style counts, and keep negative frames (sigil, selector, gameplay) that must read
   as no panel.

This removes most per-game panel code, makes the panel check fast enough on a busy screen, and lets Choo-Choo Zoo, Doodle
Doug and Hot Shots open, start and close without game-specific recognition.

## Framework vs card practices (audit, 2026-11-25)

A read-only review of every Fairgrounds card found operational practices written into individual cards instead of the shared framework. That is why each new card re-broke behaviour the older cards had already solved (alt-tab resume, stale frames, outro, rewards).

| Practice | Copies in cards | Framework home | Status |
| --- | --- | --- | --- |
| Input ownership + NORMAL-mode pause/resume, resume epoch | Diego play, Skull Riders, Potion Motion, Conjuration match | `FairgroundsInputGate` (`W101FairgroundsPlayers.cs`) | Built; Skull Riders migrated. Diego, Potion Motion, Conjuration next |
| Screen cycle (start anywhere, rounds, outro, close to Idle) | Ad-hoc branches in the visit, per-game expect*Rewards flags | `Resources/Fairgrounds/cycle.json` + `W101FairgroundsCycle` | Built; round repeat uses it. Visit start/outro branches to move onto it |
| Shared PLAY!/close buttons, rewards panel | Per-game OCR readers; rewards named after Conjuration | `W101FairgroundsPanel` + shared rewards mapping | Built for the generic wrapper path |
| Frame freshness / monotonic stamps / missing-frame watchdog | 5 cards, thresholds 120-160 ms | `FrameGate` next to `RetryFreshFrameAsync` | To do |
| Natural-end probe (2-frame confirmed end screen) | Diego, Potion Motion, Conjuration, Skull Riders | `NaturalEndProbe` via the shared panel reader | To do |
| Play report + evidence recorder (snapshot interval/cap) | Every card writes its own | `FairgroundsPlayReport` + `EvidenceRecorder` | To do |
| Deadline and calibrated-layout gates | Per card | `FairgroundsPlayContext` | To do |
| Player registry | Only Skull Riders registered; others hard-wired in the runtime | `IFairgroundsGamePlayer` | To do, one card at a time with its tests |

**Conformance rule:** a new game ships only a player. Before any live run it must pass `W101FairgroundsCycleTests` (start from every screen, alt-tab mid-cycle, rewards outro, end page, repeat rounds) plus replays of real saved screens. Older cards migrate one at a time, each with its own suite plus one supervised live run.
