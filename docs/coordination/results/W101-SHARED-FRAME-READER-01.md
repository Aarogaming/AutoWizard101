# Wizard101 shared frame reader

A read-only six-second passive sample captured five fresh frames from the
same responsive Wizard101 window that the module observer had previously
timed out on. The maximum delivered frame age was 51.8 ms. The sample did
not use a client observer or send input. Receipt:
`.local/w101-passive-capture-isolation-b87f9e90/recordings/20261121-190854-9457e578/passive-sample.json`.

The module reader now subscribes to the same selected-window REAL source as
the passive sampler. It subscribes while awaiting a frame and ends that
subscription before recognition. Post-action reads keep their original
source-time threshold. A frame must still match the current target and
geometry and pass the 300 ms freshness check. It carries the original
Windows capture timestamp into evidence and action validation.

The native bitmap OCR path now preserves the captured frame as unknown on
its own OCR deadline. It waits for the reader to release the borrowed image.
Caller cancellation still propagates. The timeout supplies no controls or
visual facts.

The warnings-as-errors build and scoped formatting and analyzer checks
passed. The focused suite passed 135 tests and the full suite passed 3,883,
with saved battle replay enabled. Receipts:
`.local/w101-shared-frame-reader-focused.trx` and
`.local/w101-shared-frame-reader-full.trx`.

The first live module observation completed in one attempt. Vision and the
UI tree agreed on native Idle at the Bastion sigil. The frame was 200.8 ms
old at evaluation and the reader restored its hook. Zero inputs were sent.
Receipt: `.local/w101-shared-frame-live-951d2218/observe.json`.

One separate countdown-controlled round trip sent and released the wake
key. The UI tree then consistently showed the Settings page. Six follow-up
captures had current timestamps and frame ages of 139–147 ms, but their
pixels were identical to the pre-wake capture and still displayed the
Idle banner. The scheduler sent no further input and exited 2 on the
transition deadline. The return to Idle was not verified. Receipt:
`.local/w101-shared-frame-idle-ef7b4c06/idle.json`.

An independent Windows request to render only the same HWND reported API
success but returned a blank image. It supplied no corroborating visual
evidence and remained a diagnostic. Receipt:
`.local/w101-window-render-f5eff960/result.json`.

A final read-only Maelstrom observation received a different frame, but the
client area rendered blank. The UI tree still reported Settings and no native
Idle, and cleanup was confirmed with zero inputs. The client attachment
remained available. Recovery needs a valid visual frame of the current UI.
Receipt: `.local/w101-observe-after-wake-be661cf8/observe.json`.

Claude's pass 74 and the coordinator's liaison independently checked the
two test receipts and the live observation sequence against this report.
The final saved `module-frame-00.bmp` matches the observation's digest.
The client interior is uniformly white. This corroborates the blank
capture. The cause of the rendering failure and a usable recovery remain
open.
