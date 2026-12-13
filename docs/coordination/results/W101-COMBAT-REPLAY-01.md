# Mutation Chamber B replay evidence

The three previously recorded clips now have separate game-session manifests and
ordered events. This pass used saved files, with no running-client attachment,
desktop control, new capture, or model. The [original observation report](W101-COMBAT-TURN-01.md)
covers the live setup and the authorized sigil pulse.

| Clip | Replay evidence | Backend comparison |
| --- | --- | --- |
| Sigil | Prompt, recorded X receipt, loading, arrival with Old Cob dialogue, and the new Collect True Essence objective. | The exact prompt matched. The receipt records accepted and released X at 6.816 s. Loading at 19.000 s matched a sample 44 ms away. The nearest tree to visual arrival showed dialogue and a cleared prompt. The screen establishes the goal change. |
| Manual Fireblade turn | Enchantment selection UI, +45% on the card, Fireblade highlighted in target mode, hand closure, and the visible +45% effect. | The hand and candidate names corroborate card presence, including two Fireblade rows at the targeting frame. The nearest tree to target mode was 47 ms away. Selected card and duel phase stayed unknown. |
| Victory | A prior screen with Pit Goliath still in the duel ring, then a readable victory banner and goal-complete text at 17.5 s. | The nearest tree was 462 ms earlier and reported dialogue hidden. The next tree at 18.066 s showed dialogue. The replay preserves victory as a visual observation and the backend winner as unknown. |

The screen cues are manually reviewed labels. They can serve as reference
observations for a recognizer. They do not measure recognition accuracy. Each
sequence has its own video clock. Use it for within-clip ordering only. The one
actual dispatch receipt is a historical marker and cannot request an action.
The Fireblade selection has no automated input receipt.

## Reproduce and replay

The review inputs are in
[`mutation-chamber-b-replay.json`](../../../tools/fixtures/combat_ui/mutation-chamber-b-replay.json).
Run this from the repo root with the saved captures and reviewed stills in place.

```powershell
python tools/build_combat_replay.py tools/fixtures/combat_ui/mutation-chamber-b-replay.json .local .local/combat-replay-new
Get-ChildItem .local/combat-replay-new -Filter session.json -Recurse | ForEach-Object {
    python tools/replay_session.py $_.FullName
}
```

The tool hashes the reviewed stills, video, timing, and trace sources into each
manifest. Each paired backend fact includes a trace line and signed time offset
from the reviewed frame. It selects the nearest complete sample of the requested
kind within 750 ms. Missing values remain unknown. The reviewed stills named
`replay-<ms>.jpg` were extracted from each clip at the corresponding video time.
The +45% effect uses the existing `fireblade-effect.jpg` at 47.4 s.

The recorded run is under `.local/combat-replay-evidence-01`. The standard reader
validated 11 observations and one marker across the three sessions.
`python -m unittest discover -s tools/tests -p 'test_build_combat*.py'` passed
seven tests, including the five new importer checks.

## Guided questing follow-up

The [Quest card evidence](../../W101_QUEST_STEP_20261110.md) covers scoped
dialogue and a before/after objective change. This replay adds a known-sigil
arrival and another visible objective transition. Arbitrary quest-target
resolution and end-to-end routing remain open.

A bounded, read-only pass through the installed Khrysalis zone archives examined
39 `clientSpawnData.xml`, `spawnData.xml`, and `gamedata.bin` members,
880,122 decoded bytes. Four `gamedata.bin` members contain the literal
`KR-IronButterfly instance`, one occurrence each. `Root.wad` also contains
the 743-byte `ObjectData/KR/KR-IronButterfly.xml` binary template. These are
candidate object-instance records. Their coordinates, availability, and mapping
to the current quest journal remain unverified. Locations are omitted to
preserve discovery for the owner.

Use a fresh native Quest Helper cue when available. The imported reader
documents that its quest position stops updating when the arrow is disabled.
For objectives without a native cue, use a visually distinct Maelstrom pointer
fed by the verified next route waypoint, with area-level guidance available for
collectible hunts. Require objective identity, zone and floor agreement, source
provenance, and post-pickup journal confirmation before offering exact waypoints.
Rendering the pointer separately from the game needs neither a client-state
write nor server traffic.
