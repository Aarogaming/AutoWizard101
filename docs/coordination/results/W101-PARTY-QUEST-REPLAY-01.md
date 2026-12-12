# Recognizing a pending quest Team Up

The saved Harbor video shows the Sea Chicken confirmation with **Questing** and **minimum team size 2** selected at 44 seconds of encoded video. After it closes, a green plus and the word **WAITING** appear beside the social controls in the upper right. The badge is still visible at 74 seconds. This adds visible queue evidence to the [earlier Harbor review](HARBOR-TEACHING-REPAIR.md). KingsIsle describes the separate entrance, confirmation, wait and group transport steps in its [Team Up announcement](https://www.wizard101.com/forum/ravenwood-commons/new-feature-team-up-8ad6a418446d872301446f03aa601d2b).

The recording manifest identifies one canonical state track with 50 observations. Three observations show the entrance's Team Up button. The wait window remains hidden in the later saved tree samples even while the video shows the badge. The encoder retained 4,488 frames from 3,633 submissions, so the video timestamps below identify encoded frames and do not establish frame-exact agreement with the tree.

## Reuse in MaelstromVision

The W101 template is `ProjectMaelstrom/ProjectMaelstrom/Resources/Templates/TeamUp/queue-waiting.png`. It contains the green badge together with its label. The frame search can look anywhere in sector 3, using its usual expanded search on a miss. The source crop is 79 by 73 pixels from encoded frame 2880 of the 1282 by 760 Harbor video (`e65a29d77753bc8e2fce23d7a40d964325b14c42f94381a7601c127d33b6d707`, SHA-256).

To reproduce a single offline search, place the following request in the repository root, set `frame` to a saved PNG, and pass the request and a new report path to Maelstrom's `--find-in-frame` command.

```json
{
  "frame": "saved-frame.png",
  "template": "ProjectMaelstrom/ProjectMaelstrom/Resources/Templates/TeamUp/queue-waiting.png",
  "panes": [3],
  "scales": [0.75, 1.0, 1.25],
  "threshold": 0.90
}
```

Associate a visible badge with a particular quest only after the named confirmation has been observed for the same client and activity. While the badge persists, the quest can stay pending without sending another request. Losing sight of it calls for a new observation. A named dungeon landing and another living player on Luke's side are separate facts. An unrelated quest, a loading screen, or a missing badge cannot establish them.

The same native frame search can cross-check the word using `"text": "WAITING"`, `"contrast": "yellow-text"` and `"panes": [3]`. OCR found it at 46 and 65 seconds and in the 75%-size copy. It returned missing before queueing and with the label digitally covered. The template matcher also returned missing when either the icon or the label was covered. Both methods still rely on the same screen.

## Offline results

* The native saved-frame search found the badge in all 10 held-out Harbor waiting frames. It returned missing for all five Harbor frames before or during confirmation and all seven frames from the separate Night Orb and raid recordings. It located the badge after a simulated move and at 75% and 125% scale. The 25 input requests and native receipts are retained in `.local/offline-team-up-quest-review-20261128`. The calibration frame was excluded from these counts. The checked-in regression uses small HUD crops from 42 and 65 seconds and the same matcher.
* Night Orb is a separate encounter. Its 49 planning observations span two rounds, with 23 observations in round one and 26 in round two. Each roster has the previously screen-bound Luke, one other living wizard on his team, and two opponents. The saved video and this roster do not establish how that group was formed.
* With the existing reviewed Luke binding, the Rust `--combat-coach` replay recommended Wild Blade on Luke for all 24 orderings of the four participants. A separate Fuel targeting probe selected the same opponent each time, and a synthetic area attack targeted the enemy group. The recorded comparison used a restricted hand model. The ordinary `--predict-hand` route rejected all 49 raw party reads as ambiguous. Its parser requires exactly one player and its action selector separately requires a solo roster. Party battle needs a fresh local-wizard binding in that path before any live test.

The per-case results and recording hashes are in `.local/offline-team-up-quest-review-20261128/evidence.json`, and the 24 target permutations are in `roster-replay.json` in that directory. The focused native command used `--filter "FullyQualifiedName~W101TeamUpWaitingReplayTests|FullyQualifiedName~SavedFrameSearchTests"` and passed 13 tests. The shared test checkout needed its existing focused-build exclusion for the Diego and quest-travel test sources, both of which fail to compile against their current neighboring files.

**What this evidence does not prove.** The Harbor clip ends in the queue. No recorded transition connects it to a matching party, a dungeon landing, or a completed fight. An independent positive queue recording at another native UI scale and an end-to-end group recording would extend coverage. This work ran offline.

## Applying the findings to Detolli

The Polaris pack in commit `f582c6f4` lists Sunken Tower under Forlorn Tayg and registers Detolli with an empty cheat list. Treat that list as missing encounter knowledge. A quest guide places a Scorcher fight before the boss, so the scheduler needs to check the journal after each battle before granting the charm objective. [Polaris quest sequence](https://wizard101folio.com/polaris-quest-tree/)

A player guide and a recorded solo run both report that Detolli puts Fuel on a late entrant. The guide also reports a boss reaction to blades and periodic Scorcher summons. These are candidates for offline stress tests. Confirm the trigger, target and effect on a current-build recording before promoting any rule. The earlier Night Orb Wild Blade advice belongs to that hand and opponent. [Detolli encounter guide](https://walkthroughwizard.com/all-posts/mmorpgs/wizard101/wizard101-dungeons-and-cheating-boss-guides/wizard101-the-cheating-bosses-of-polaris/) · [Recorded Detolli run and player notes](https://www.youtube.com/watch?v=f0UTytTSVLY)
