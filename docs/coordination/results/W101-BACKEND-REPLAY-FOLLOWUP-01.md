# Backend replay follow-up

November 21, 2026. Source changes and offline verification follow the [decompile audit](W101-DECOMPILE-BACKEND-TEST-AUDIT-02.md). This work opened no live client attachment, sent no game inputs, and changed no installed files.

## Conjuration and refill proof

- The full-round matcher runs even if the preview burst captures zero frames, using the released Play timestamp as its lower bound. A gap in admitted preview frames hands control back after 900 ms, and the previous observer is drained before the shared board reader takes over. Capture-only and single-match modes retain their preview requirement.
- The matcher uses ordered shared board observations for recovery and keeps the same phase, score and freshness checks. It waits for stable face-down geometry before proposing a probe. The archived 0/4 test enters with zero frames and reaches the first qualifying pair after seven observations, including the unstable rows. Synthetic cases exercise stale frames and stable readings at a higher frame rate. These tests verify admission and probe selection. They do not record a dispatched live click or a refill.
- Quick Refill requires an exact baseline, a newer increase from the same observation source and target, a confirmed exit from Rewards, and native Idle. A partial HUD prefix can serve as a lower bound for the result. Removing an occlusion can no longer promote a partial starting count into a refill. Visible zero-to-positive stays available within the same owned visit. Exact backend pairs and a visible full HUD preserve their existing paths.

## Potion Motion and combat

- The drag runtime now looks for upward score **and** a changed, settled grid repeated across two current reads. A late score on a restored board yields no drag credit. The level-three evidence reader may recognize known colors for a final outcome check, but still supplies no level-three move board. The revised outcome gate needs a fresh live holdout.
- The Python cascade replay accepts explicit `[row, column]` component cells with the corresponding refill columns. The board is settled before discovering the next group. Old column-only annotations remain valid when exactly one group is available at each step. A multi-component union with no recorded order is ambiguous. Synthetic coverage verifies the observed-order shape; existing real clips still lack a complete refill sequence to check engine scan order.
- Paired encounter import uses the first video frame's clock anchor and preserves intervals between serial observer windows as missing backend evidence. Both archived encounters imported as standard sessions. Albino Lasher produced three reviewed events across two backend windows with a reviewed terminal result. Rentenius produced five across ten with a duration-cap stop and no reviewed terminal result. Fixture output stays under `.local/w101-paired-encounter-followup-01/`. A nearby sample cannot invent an action, participant identity, combat round, or result inside a gap.

## Underused backend evidence

The useful new source is the installed game archive joined to a synchronized replay. The offline `tools/w101_minigame_evidence.py` reads a narrow set of Root members and bounded image and audio files in the Concentration and Potion Motion packs. It emits journal and member digests, reward brackets, known English score-label keys, and cue file metadata. It writes no extracted game assets and executes no game scripts. A current manifest had 5 Root references, 20 Concentration assets, and 23 Potion Motion assets. The installed table selects tier 5 at Conjuration score 2,027 and changes Potion Motion from tier 2 to tier 3 at 1,050. These are static score-to-table mappings.

The installed `Scripts/API/MinigameInterface.lua` identifies separate pre-game, High Scores and postgame reward paths in lines 49–112 and 124–139. In particular, the pre-game High Scores setup also touches the reward path, so a generic request or score label cannot verify completion. Use the result panel plus a before/after resource observation. The Root localization file has explicit High Scores and score keys. Current card art and separate fade, invalid-selection, completion and game-over sound files provide candidate reference cues. Future recorded game audio can be matched against these assets with the existing packet clocks and corroborated by video. Old captures without sound remain unknown for these cues. The archived scripts, audio, textures and tables do not expose a running game's board or establish a live potion award.

Example from the repository root, using a new output path:

```powershell
python tools/w101_minigame_evidence.py 'C:/ProgramData/KingsIsle Entertainment/Wizard101/Data/GameData' --output .local/minigame-references.json --score concentration 2027 --score PotionMotion 1050
```

## Verification

- The warnings-as-errors native build and scoped format and analyzers passed. The final full suite passed all 3,986 tests with archived Conjuration, Idle, refill and paired combat cases enabled. Results are in `.local/w101-backend-followup-final.trx`.
- Python passed 8 cascade and score replay tests, 2 archive tier tests, 12 card catalog tests and 12 combat import tests. Scoped Black, compileall, text encoding and the strict-path project-board check passed. Both saved combat encounters imported successfully, and the current installed archive report is `.local/w101-minigame-archive-evidence-193943.json`.
- The separate strict claim-evidence check reports six uncommitted path references in the shared Rust work for `CORE-SELF-AUDIT-REPAIRS-01`, `W101-ONBOARDING-CORPUS-01` and `W101-STEERING-01`. Those claims and paths were left as found. The new offline evidence carries no fresh live qualification.

## First live retry on the revised matcher

At about 7:50 p.m. Eastern, a new passive frame and the UI tree showed the
Bastion sigil and native Idle. The HUD showed four empty bottles. Wizard101
then came to the foreground, and one countdown-controlled Quick Refill
ran without requesting window activation. The initial source delivered one
preview frame and yielded after 948 ms. The shared reader supported seven
released card flips and two verified matches. Level one reached score 160
and still contained unmatched cards. The final probe left one revealed card
while other active cards remained face down. The matcher reported
`remaining-artwork-unresolved`. Keep this sequence as a replay candidate for
partial-selection recovery. The receipt alone gives no precise rejection
stage after the final flip.

The visit recognized and dismissed High Scores. It recorded failure to
reach level three and no Rewards continuation. Native Idle was verified
twice, first after two cleanup inputs and then without further input. The
final saved HUD still shows four positively recognizable empty bottles.
The CLI exited 2. See the `.local/w101-upkeep-20261121-194522/visit.json`
wrapper and `conjuration-match.json`, `conjuration-quick-refill.json`, and
both `idle-cycle.json` receipts under the linked operation directory.

## Level-three run and partial potion

The live run at `.local/conjuration-owned-selection-20261121-201208/visit.json`
cleared levels one and two in 25 released flips. Three probe recoveries
confirmed that the last owned card could remain face up after an earlier
selection reset. Maelstrom used the last confirmed preview frame while it
was fresh. The run reached level three at 927 points. Rewards Continue
landed on High Scores, which Maelstrom closed before verifying Idle twice.
The prior visit gate counted a direct return to the sigil or selector only,
so it did not issue its usual postgame resource reading. The retained final
HUD and the player's independent observation show a tilted purple bottle
and three empty bottles. This is partial charge with zero usable bottles.

The source now recognizes the visible partial charge separately. Refill can
continue through level three when the closing score seen on level entry is
below the score from the earlier verified 2,027-point bottle gain. Reaching
level four is the bounded close regardless of score. A fresh High Scores
panel with a recognized close control can complete the Rewards transition
under the same owner, with the required sigil and Idle checks still pending.

The live run used an isolated application build and the byte-verified
observer and matcher from the earlier supported workspace. The shared
observer helper was under revision. Its mismatch stopped the earlier
admission before input. The isolated build retains the original admission
checks and shared input lease.

## Level-two preview and input timing

A second live attempt from the partial bottle cleared level one and
reached level two. The level-two control frames show rows flashing for
about 20 seconds before all twelve card backs were stable. The source
previously left recovery after sixteen reads, which had taken under two
seconds in that run. It then waited for a round boundary and missed the
first playable board. This visit ended with zero usable bottles and verified
Idle. Its wrapper and board samples are under
`.local/conjuration-owned-selection-20261121-201801/`.

The new recovery observes that phase for up to 26 seconds. It preserves the
timestamp of the last agreeing board, including for a preplanned first
match. The click guard still requires evidence at most 300 ms old. The
operator can take up to three minutes to bring the game forward before the
countdown. Those two time allowances govern separate parts of the run.

The board decoder keeps per-slot back references and reuses unchanged
crops. It records changed slots after comparing appearance across frames.
The retained flash replay verifies that an animated card slot appears in
the change list, a fixed corner does not, and a repeated frame contributes
no changes. The longer level-two replay verifies the playable twelve-card
window after the old sixteen-read limit. The scoped suite passed 118 tests
in `.local/w101-conjuration-long-preview.trx`. The full suite passed 4,017
tests in `.local/w101-conjuration-long-preview-full.trx`.

The isolated build verified the reviewed observer digest after compilation.
Its live launch waited three minutes for Wizard101 to come to the foreground
and exited before input. The receipt is
`.local/conjuration-owned-selection-20261121-202240/focus-hold.json`.
The longer preview and closing policy still need their combined live check.

## Live Quick Refill interrupted during loading

The November 21 visit `1e66e111f9e644ee927356d1b3ec1c3c` ended at 10:34:21 p.m. Eastern with `Interrupted` and “Minigame instructions were not verified after selection.” The owner reported that the client timed out. The visit verified the selector, and its only two input receipts, `game.interact` and `fairgrounds.select-conjuration`, both confirmed release. No Play input was sent. Quick Refill recorded an exact baseline of 0/4 usable potions, no after reading, and no Rewards continuation. Native Idle was visible before opening the selector. Its restoration was unverified at the end, and the visit did not verify any potion gain.

Four short backend reads each reported eight samples of `loading: true`, zero usable UI trees, and confirmed observer cleanup and hook restoration. The last raw reading was at 10:32:38 p.m. Eastern. Later capture still classified the game as Loading. These are bounded loading observations. The timeout cause was undetermined. Both countdown placements recorded window handle `232984530` and client origin `(9, 38)`, the raw reads retained PID `45764` with that handle, and the saved loading frames reported `2544 × 1372`. The placement receipts did not confirm on-screen visibility.

See `.local/conjuration-live-refill-20261121-223131/visit.json` and the same directory’s `data/operations/1e66e111f9e644ee927356d1b3ec1c3c/` folder for `fairgrounds-visit.json`, `conjuration-quick-refill.json`, `loading-checks/read-00` through `read-03`, and both `countdown-placement.json` receipts.

## Fresh-client retry reached level four

The November 21 retry `1b39e6f418284a5b8c38e9c601027c00` on PID `52208` passed the selector and instructions. The matcher completed levels one through three at scores of 230, 1,476 and 3,237 and recorded entry to level four at 3,239. All 40 card inputs and the five visit inputs, including Play and two closing clicks, were accepted and released.

The wrapper ended at 10:39:41 p.m. Eastern with `Failed` because Rewards continuation was unverified. The saved observations show the Scores scene after the first close and an outside candidate after the second close, with loading checks in between. The formal refill report recorded 0/4 usable potions at the start and no after reading. The same HUD region in the saved starting image and the final Idle frame shows a tilted purple partial-charge bottle and three tilted empty bottles. No upright usable bottle is visible in either image. This offline comparison does not substitute for the missing post-reward measurement.

The Idle finalizer opened the game menu and clicked native Idle, with both inputs accepted and released. A later screen and UI-tree recheck confirmed native Idle with zero further inputs.

See `.local/w101-fresh-client-20261121-223645/quick-refill/visit.json` and its `data/operations/1b39e6f418284a5b8c38e9c601027c00/` folder for `fairgrounds-visit.json`, `conjuration-match.json`, `conjuration-quick-refill.json`, `quick-refill-hud-00-0.png`, `after-idle.bmp`, and the two Idle finalizer receipts.

## Explicit level-five trial verified Rewards and Idle

The November 21 visit `b76efee9f38f4330847baa81e569c841` on PID `52208` completed at 10:50:32 p.m. Eastern with CLI exit 0. The matcher cleared levels one through four, released all 54 accepted card flips, and recorded entry to level five at 5,541 points. The first close revealed Rewards. The accepted, released Continue led to the Scores scene. Maelstrom closed Scores, returned the wizard to native Idle, and independently verified Idle with zero further inputs.

The visit recorded an exact 0/4 usable potions before entry. The post-Rewards HUD reading shows at least one usable bottle. That reading has `Usable: 1`, `Exact: false` and `Capacity: null`, so the exact final stock is unknown. This is one source-build run in explicit target-level mode. The normal Quick Refill workflow has its own completion requirement and still needs live qualification.

All 184 focused native tests passed for this source checkpoint. See
`.local/conjuration-stop-level-5.trx` and
`.local/conjuration-target-five-20261121-224752/visit.json`. The latter's
`data/operations/b76efee9f38f4330847baa81e569c841/` folder contains the
match, Rewards, potion and independent Idle receipts.
