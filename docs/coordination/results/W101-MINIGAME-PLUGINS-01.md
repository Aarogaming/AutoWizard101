# Installed Wizard101 minigame plugins

Three parallel static reviews checked the installed `Bin` directory and
Maelstrom's replay coverage on November 21, 2026. All ten `MG_*.dll` files
are AMD64 PE32+ binaries with one named export, `GetMiniGameClient`.
Their CodeView entries reference PDB filenames. No matching PDBs were
present in `Bin`. The table counts x64 exception-directory unwind records.
A decompiler can discover a different number of functions.

| Installed DLL | Bytes | Unwind records | Applicable work |
| --- | ---: | ---: | --- |
| `MG_PotionMotion.dll` | 42,496 | 99 | Potion Motion, combo and level mechanics |
| `MG_Dueling_Diego.dll` | 99,840 | 147 | Diego, attacks, enemy transitions and collisions |
| `MG_HotShots.dll` | 59,904 | 99 | Hot Shots, release timing, shot travel and hit scoring |
| `MG_ChooChooZoo.dll` | 52,736 | 101 | Choo-Choo Zoo, occupancy, pickup and castle transitions |
| `MG_concentration.dll` | 41,472 | 106 | Conjuration Concentration, preview and match behavior |
| `MG_CatchAKey.dll` | 56,832 | 88 | Catch-A-Key chest puzzle |
| `MG_LavaLock.dll` | 51,200 | 86 | Lava Lock, identified by the local badge description in Athanor |
| `MG_LemuriaGame.dll` | 58,368 | 96 | Catch-A-Key-derived candidate, shared title and music with separate assets |
| `MG_PicturePuzzle.dll` | 37,888 | 110 | Picture Puzzle, exact encounter unverified |
| `MG_Shockalock.dll` | 51,200 | 92 | Shock-A-Lock chest puzzle |

The installed directory had no standalone `MG_*.dll` named for Doodle
Doug, Skull Riders or Sorcery Stones. The main-client analysis provides
separate class leads for those games. The `Autobot` initialization log
shows startup of the managers. The log lines do not establish that the
managers currently execute any play or QA routines.

## Potion Motion starting evidence

The input DLL SHA-256 is
`5e51adf68a1bebc5091f94da270c33d8d1c5b7838c883efbd07f5081ef479917`.
The static ASCII and UTF-16 scan found no printable `Class::Method`
profiler labels for the earlier naming technique. Audio strings distinguish
small and larger combos, dropping tiles, and level advancement. Cross-references
from those strings can lead to rule code. The labels alone cannot establish
scoring, cascade order, or level thresholds.

The existing [Potion Motion evidence](POTION-PLANNER-01.md) retains the two
qualified visits and eleven scoring drags. Future rule tests should compare
candidate effects with those receipts and keep unknowns explicit.

## Potion Motion binary pass and replay cross-check

Ghidra 12.2 analyzed the pinned DLL using one worker and an isolated temporary
project. The corrected pass exited 0 in 19.84 seconds. It decompiled all 129
local functions it found and recorded seven direct cue cross-references.
There were 171 function entries including externals. The before and after
hashes match. The earlier startup failed because Ghidra rejected the `.local`
project path. The retry used an ignored temporary project location and kept
the reports under `.local`.

The static resolver checks four-neighbor groups on a seven-column,
six-row board. Three matching bottles are enough, including bent groups.
Row and column moves rotate cyclically. A release with no match restores
the old board. Matching components clear, gravity drops the bottles, and
refills can trigger more matches.

| Component size | Internal score increment |
| --- | ---: |
| 3 | 30 |
| 4 | 60 |
| 5 | 100 |
| 6 or more | 25 × size |

The normal resolver makes one level increment when a processed component
changes the integer score bucket of 750 points. The cascade can encounter
that check again for other components. The observed fresh starts initialize
five bottle types. Level advancement can widen the pool to ten and add ten
seconds to the normal 45-second remaining-time cap. Other mode and time
paths still need review.

In the two qualified visits, the same opening slide cleared one group of
four. Its immediate HUD reads were 46 and 6. Both next pre-drag reads were
60, matching the internal score. The DLL advances its displayed number
toward the internal score over multiple updates. The immediate score change
can confirm an outcome while the settled number is needed for scoring parity.

The reproducible pass receipt, function index, and sanitized mechanics
note are under
`.local/potion-plugin-analysis-20261121/run-20261121-124901-b13f2c5e/`.
The raw tool output stays local. No existing planner, time limit, or reward
decision was changed from these findings. Later-level play and refill behavior
still require independent evidence.

## Follow-up order

1. Use the Potion Motion branch observations to build original replay
   fixtures for cascades, settled score and level changes. Compare them
   with archived footage before considering any live change.
2. Use the standalone Choo-Choo Zoo, Hot Shots, and Diego binaries to resolve
   the assumptions already isolated in their replay tests. Measure live cue,
   action, and outcome timing independently on current layouts.
3. Compare Conjuration's preview and match transitions with archived replays.
   The Quick Refill live gate remains separate.

The plugin review has no runtime or input authority. Installed files and
the private live session log were left alone.
