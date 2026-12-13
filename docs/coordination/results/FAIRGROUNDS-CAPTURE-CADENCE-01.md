# Saved capture cadence review

Use the native executable's offline command with a completed numbered-still
`recording.json` or a saved window-video `timing.json`.

```powershell
ProjectMaelstrom.exe --review-capture-cadence .\recording.json .\cadence.json 8 9
```

The optional indices select two original source records, starting from
zero. The interval is the elapsed capture time between those records.
It does not attribute an image change to an input or estimate reaction
latency. Omit both indices to review the whole recording. Choose a new
output filename.

The report binds the source JSON by SHA-256. It counts repeated capture
timestamps separately and computes capture cadence over distinct timestamps.
For stills, adjacent identical image digests are also counted. Encoded
playback cadence, submitted frames and terminal-frame or alignment flags
appear separately when supplied by the source. The reader rejects invalid
indices, incomplete data, duplicate keys, decreasing timestamps and
declared frame counts that conflict with their timestamp lists.

| Saved capture | Source timestamps | Source fps | Encoded frames | Playback fps | Longest source gap |
| --- | ---: | ---: | ---: | ---: | ---: |
| Dueling Diego stills | 116 | 0.9081 | — | — | 1,290.325 ms |
| Wizard101 rate-converted demonstration | 7,056 | 54.2224 | 7,808 | 60.0000 | 316.661 ms |
| Wizard101 one-to-one combat capture | 3,492 | 58.1438 | 3,492 | 58.1438 | 411.110 ms |

The native CLI generated all three reports under
`.local/fairgrounds-cadence-20261121`. The selected Diego interval covers
records 8 and 9, which are 1,022.803 ms apart. Requesting index 116 stopped
with an error and created no report. The two higher-rate recordings are
separate capture examples. They supply no Diego control qualification.
Accurate input-to-outcome timing still needs synchronized inputs and labeled
outcome observations.

All 13 focused and 3,630 full native tests passed. Scoped formatting and
analyzers passed. No capture, desktop control or game input occurred.

## Shared operation timing and Fairgrounds capture

Scheduled operations now publish `operation-timing.json` alongside their
receipts when a measured stage is available. The shared window pixel reader,
module recognizer, and native menu, navigation, module and Dodge input paths
can contribute. Each stage reports its observation count and whole-run
maximum, plus median, p95 and p99 for the most recent 2,048 samples. Each
operation owns its samples, and unavailable stages are absent. A diagnostic
write failure does not change the operation outcome or input cleanup.

Only a game-specific verifier records a verified outcome. Conjuration and
Potion Motion currently contribute this timing when a fresh observed match
or score increase passes their checks. The Conjuration report also retains
click requests, host receipt times and the first fresh same-level board
reads. A host receipt is an observed software boundary. It cannot establish
the game's internal polling time or substitute for a visible outcome.

The Fairgrounds burst waits for frame arrival and rejects out-of-window
timestamps before reading pixels. Conjuration requests up to 30 samples per
second for recognition. The Diego measurement path requests up to 60 pixel
reads per second. PNG evidence retains its independent 12 samples per second
ceiling and bounded queue, so the playable path avoids waiting for image
encoding. `*-burst.json` records which stages ran, capture and completion
timestamps, and the diagnostic writer's saved and skipped counts. The
existing `--review-capture-cadence` command reads these reports as well as
the archived still and video formats. Burst timestamps describe admitted
pixel reads. Only the saved subset has a corresponding PNG.

Conjuration and Potion Motion keep one selected-window reader during a
response phase and reject repeated frames, stale frames and frames from at
or before the action boundary. Conjuration releases that reader before focus
recovery and the next preview burst. Its card reader confirms continuous
agreement over elapsed time, including across multiple short frame gaps. It
waits for a visible change after a click before making another decision.

The shared pixel reader can lend the pooled pixel buffer directly to a bitmap
in these paths. This removes an additional CPU-side copy while the frame is
owned. Full-window GPU readback remains, and the PNG save rate is separate
from both capture and recognition. Delivered live FPS and reaction latency
still require a current capture benchmark.

All 209 focused and 3,757 full native tests passed with the saved Conjuration,
Diego, Potion Motion and Sorcery Stones evidence enabled. Scoped whitespace,
analyzers and the warnings-as-errors build passed. Receipts are
`.local/capture-response-shared-focused.trx` and
`.local/capture-response-shared-full.trx`.

The built CLI reviewed one synthetic stage timeline and the prior Diego
recording. The synthetic case reported a 50 ms maximum capture gap and
19 ms maximum capture-to-recognition interval. The 116 archived Diego
frames still reported 0.9081 source fps and a 1,022.803 ms interval for
indices 8 and 9. The archive supplied no per-stage recognition timings.
Both reports are under `.local/capture-response-cli-c7da7497b15c4259aa0b2d2f94da4c0e`.
No live capture or gameplay was run for this verification.
