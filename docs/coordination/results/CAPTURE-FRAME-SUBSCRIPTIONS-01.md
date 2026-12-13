# One capture, two views

The encounter recorder retains one selected-window capture. The recorder
targets 60 fps. Services can subscribe to REAL, REDUCED, or both. Each can
request its next frame on demand or sample at a chosen rate from 0.1 to 60 Hz.
The rates sample frames the source actually delivers.

REAL preserves the original dimensions. REDUCED preserves the aspect ratio
inside a 1280 × 720 bound by default. Both views carry one capture-session ID,
target identity, source sequence, timestamp, and original dimensions. Coordinates
in a reduced image belong to that view. To verify a reduced observation on
REAL, check that the source identity matches, then map the coordinates into
the native view and run the existing freshness and action checks.

The GPU recorder keeps its existing encoder path. The optional publisher
retains a source lease only when at least one subscriber is due. One worker
copies the frame, makes at most one reduced image, and shares both with
borrowers. Readback scratch space is reused. Each subscriber keeps a single
waiting result and can borrow one frame at a time. The capture worker can
skip work when its optional queue is full. A slow service can also skip
older results in its own mailbox. The recorder does not wait for recognition.
Reduction currently runs after readback, so it can save downstream analysis
work. GPU-side resizing and current-client performance still need measurement.

## Share one OCR reading

Use the optional arguments below for a current-session OCR feed. Existing
invocations continue recording without starting OCR. A recording accepts up
to 1,800 seconds. OCR rates are bounded separately to 1–10 Hz.

```text
Maelstrom.exe --record-w101-encounter WORKSPACE HWND PID START_TICKS 1800 NEW_OUTPUT_DIRECTORY --ocr-hz 2 --ocr-view REAL
```

The local run directory exposes `capture-ocr.json`. Any local service with
access to the directory can reuse the same observation at its own read rate.
Open the file with delete sharing so the writer can replace it atomically.
The snapshot provides source identity, view dimensions, words with image-local
bounds, and `validUntilCaptureMs` on the capture clock. Selecting REDUCED asks
OCR to try the smaller view first. An empty read retries the matching REAL
view within the same borrow. The snapshot reports the requested and actual
views so readers know which coordinates they received. Consumers should accept
the `observed` status only while the source and freshness agree. The feed
clears the words on shutdown. The final encounter receipt reports optional
readback gaps, OCR samples, skipped samples, and errors independently of video.
Pixel subscriptions are in-process. The OCR snapshot is the cross-process
read surface for this iteration.

The observation stream supplies evidence to separate routines. Reagent
finding, quest acceptance, and a restriction against interacting with other
players can use the same observation IDs. The existing checker and scheduler
remain responsible for verifying the target role, current state, user policy,
and any dispatched action.

## Saved battle replay

The native replay consumed the 6,609-frame Albino Lasher timeline and the
32,704-frame Rentenius timeline. The following counts show rate admission on
those source clocks before optional queue loss.

| Source | 2 Hz | 12 Hz | 30 Hz | 60 Hz |
| --- | ---: | ---: | ---: | ---: |
| Albino Lasher | 236 | 1,411 | 3,512 | 6,607 |
| Rentenius | 1,201 | 7,201 | 17,866 | 32,680 |

Six decoded source images from the two clips passed the real publisher. The
tests pinned each image hash and matched its PTS to the verified source
sequence. Independent REAL, REDUCED, and paired subscribers agreed on the
complete source stamp. REAL arrived at 2544 × 1372 and REDUCED at 1280 × 690.
Additional tests exercised on-demand sampling, dropping older frames, isolated
readback failure, and stop clearing the shared OCR snapshot. The replay inputs
and hashes are in `.local/capture-subscription-battle-replay-20261121/frames.json`.

The first test run timed out while a reader kept the snapshot open between
checks. The final test closes the reader promptly, and the feed
retries transient sharing violations for a bounded interval. The focused
suite passed all 23 tests and the full suite passed all 3,862. Scoped formatting
and analyzers passed. Windows OCR produced 32 words on REAL from the
saved Albino Lasher frame. REDUCED initially returned no words. The fallback
published those same 32 words from the same source sequence. The focused
and full receipts are `.local/capture-frame-ocr-fallback-focused.trx` and
`.local/capture-frame-ocr-fallback-full.trx`.
