# Recognition for enemies, buttons and FPS worlds — design (2026-11-26)

"Facial recognition" is a useful analogy: a recognition system that stays correct across
**scale, rotation, viewpoint, lighting and partial occlusion**, then associates detections over
time to track an individual. Template matching alone is the "compare a pixel stamp" baseline,
not that system.

## What Maelstrom already has

| Capability | Where | Character |
|---|---|---|
| Full-frame exemplar matcher (order-independent, versioned, similarity + margin) | `VisualStateRecognizer` (C#), `conjuration_vision.py` (32×32 descriptors) | robust to ordering, not to scale/rotation |
| Example-based detection + tracks (Diego labels, thresholds, held-out tests) | `diego_vision.py` | fixed layout/profile, qualified per build |
| Template matching for cards/buttons | `vision_combat_adapter.py`, `PetDance*Vision`, `ModuleRecognition` | fixed geometry, fast, brittle under zoom |
| Pixel-first color/chroma classification (castable/occupied/enchanted) | `combat_hand_vision.rs` | game-specific, no identity tracking |
| OCR for text-bearing controls | `PetDanceMenuOcr`, `CaptureOcrFeed` | text buttons, not sprites/entities |
| Adversarial corroboration discipline | `W101RecognitionChallenger` | shared-dependency readings are not independent |
| Observation-only landmark study | `route_landmarks.py` | candidate landmarks, no recognition |

Missing: **invariant descriptors**, **multi-scale/rotation matching**, **geometric verification
(RANSAC/homography)**, **temporal association/tracking**, **confidence calibration**, and a
**shared target registry** so a game supplies symbols once instead of re-hardcoding them in each
reader.

## Available runtime (no new production deps)
- `dance` / `legacy` isolated envs: OpenCV (`cv2`) → ORB/SIFT, feature matching, homography,
  multi-scale templates, optical flow.
- `model-research` env: torch → offline embedding/classifier research only (never a runtime dep).
- Native host: pure C# pixel/geometry code; no OpenCV dependency added.

## Target architecture

```
game pack / registry (versioned, hashed exemplars + descriptors + calibration)
  → detector (ORB/SIFT + RANSAC for sprites; multi-scale template for HUD buttons; OCR for text)
  → DetectionCandidate {label, box, score, confidence, source, qualification, frameId, build}
  → temporal tracker (Hungarian association + Kalman/constant-velocity; track id, age, lost count)
  → challenger (independent checks before a candidate becomes a qualified fact)
  → routine consumes qualified detections, never raw scores
```

For FPS/survival games (Minecraft-class): entity recognition (hostile/passive), block/item
recognition, crosshair/target affordance, and minimap landmarks all use the same contract. The
"gravity toward a reagent" impulse from `DirectionFieldService` consumes *qualified* detections
from this pipeline.

## Order (ROI)
0. **Target registry + detection contract** (offline, this pass): versioned, per-game, no cv2 dep.
1. **ORB/SIFT detector** in the dance env with synthetic + saved fixtures; homography verification.
2. **Temporal tracker** + replay tests (stable IDs across frames, lost/detected transitions).
3. **Learned embedding research** in model-research env (offline only) if descriptor matching is insufficient.
4. **Native adoption** for button finding / enemy tracking with challenger, then live qualification.

Boundaries: candidate detections never grant action authority; no network, no unattended
background vision jobs; all recognition stays tied to target/build/epoch and cleanup evidence.

## Phase 0 status — DONE (2026-11-26)

`tools/vision_target_registry.py` provides the shared, versioned detection contract: per-game
targets (enemy/button/item/block/landmark/state) with SHA-256 exemplars, descriptor id, score
threshold, scale/rotation bounds, aliases and qualification. Duplicates, foreign games and
invalid definitions fail closed; exports contain hashes/parameters only. 4/4 tests, stdlib only.
No images, OpenCV or live client involved.

## Phase 1 status — DONE (2026-11-26)

`tools/feature_match_orb.py` matches registry exemplars with ORB + Lowe ratio test + RANSAC
homography in the existing dance env (cv2, no new deps). Exemplar SHA-256 hashes are verified
before matching; outputs are `candidate` detections with box/score/confidence/source/frame/build,
score clamped to [0,1]. 4/4 tests (rotated+scaled match, blank frame, hash tamper, registry
roundtrip); CLI smoke recognized the synthetic target. No live vision or input.

## Phase 2 status — DONE (2026-11-26)

`tools/temporal_tracker.py` associates candidate detections into stable tracks: constant-velocity
prediction, greedy cost (distance + IoU), same-label gating, alpha-beta smoothing, `lost`
counting, removal after `maximum_lost`, and `Detection.from_record()` to consume ORB/SIFT
candidates directly. Tracks remain candidates; no input or gameplay identity is inferred.
6/6 tests (stable ID across motion, lost/reappeared same ID, removal, label gating, invalid
inputs, ORB record bridge). No live vision.

## Phase 3 status — DONE (2026-11-26, research verdict: keep ORB)

`tools/embedding_research.py` (runs only in `model-research` env, isolated torch/torchvision/cv2)
trained a tiny contrastive CNN on synthetic rotations/scales of the 9 saved Diego tutorial frames
and compared it with ORB on 40 held-out pairs, using the **original full-resolution** frames for
ORB. Result (`.local/live/embedding-research.json`, seed 20261126, 4 epochs):
embedding separation 0.0673 / threshold accuracy 0.50 (chance); ORB separation 0.9883 / accuracy 1.00.

Verdict: **do not adopt a learned embedding** for this workload yet — there is too little training
data, and the invariant descriptor already separates positives from negatives cleanly. No new
production dependency, no model promotion, no live vision. Revisit only with a larger reviewed
capture set where ORB demonstrably fails (e.g. heavy occlusion or viewpoint change).

## Native adoption seam — DONE (2026-11-26)

`DetectionQualificationService` reads saved ORB/tracker JSON into `DetectionCandidate` records
(host supplies the fact ID and build) and runs the real `W101RecognitionChallenger`: two channels
with disjoint dependencies corroborate; a single channel stays Unverified; stale or foreign-build
records fail closed; shared dependencies cannot falsely corroborate. 3/3 tests; 144 detection/
recognition/challenger/world tests green. No client, capture, lease or input.
