# Navigation Checkpoints Archive (Checkpoints 124–140, 2026-11)

> **Historical archive:** Moved out of `docs/ROADMAP.md` so the roadmap stays focused on current milestones and active acceptance gates.

### Navigation checkpoint 124
Master topology decoded: 3517 zones, 10742 directed links; Commons/Pavilion reciprocal. Offline name planner and dynamic connector prototypes exist. Native atlas adds exact-pose dynamic selection with conservative flat-floor and expanded-box checks. Raw BCD conversion, live settling/context validation, and full Commons-to-Dance execution remain unqualified. Gemini125 owns report-only adversarial review; no parallel build/live permission.

### Checkpoint 126 — offline
Wizard reported in Olde Town native Idle; no live check performed. Exported Commons/Pavilion BCD world-space mesh triangles with member hashes and all unsupported primitives retained. Coverage remains incomplete, roles unclassified: not qualified floor/obstacle evidence. Added native two-observation host-clock settling gate and `NavigationAtlas.PlanFromObservations` entry point. Full BCD primitive/ramp clearance and production stream binding remain pending. Do not use flat-floor checks to certify Olde Town ramps.

### Checkpoint 127 — ramps, offline
See [ramp evidence](../coordination/results/W101-RAMP-127.md). Native continuous triangular support and explicit footprint radius added. Olde Town saved geometry classified; Grizzleheim queued as secondary. Primitive roles/coverage, shared triangle seams and production live-reader binding remain unqualified.

### Checkpoint 128 — offline
Exact convex coplanar triangle seams supported; conservative bounds cover all observed nonmesh proxies in Commons/Pavilion/Olde Town. 29 native + 10 Python tests pass. Collision roles, general support union and production live-reader wiring remain pending; no live route qualification. See `W101-SEAMS-128` result. Gemini125 returned via `LIA-0077` for current-source review.

### Checkpoint 129 — connected floor sheets
Native exact-edge connected support now preserves piecewise ramp heights in dynamic connector paths. 35 focused native tests pass. See `W101-FLOOR-SHEET-129`. Role evidence, actual Olde Town qualification and trusted live-reader attachment remain pending; no live control. Gemini review continues via `LIA-0078`.

### Checkpoint 130 — Olde Town observation
24 offline reader tests passed; live bounded observer `39644d9fc48f4dd59fd18911ce98b3b9` produced 24 pose samples and `nativeIdle=true` with clean disconnect, no input/focus changes. Street proxy 279 aligns within `0.000092` Z units at reported pose. Candidate context remains unqualified; autonomous follower attachment not complete. See `W101-OLDETOWN-130`.

### Checkpoint 131 — producer identity
Moving samples now include per-invocation stream UUID, sequence and request target/run binding. Native bound decoder added; consumer lifecycle wiring, authoritative zone/wizard and loading epoch still pending. See `W101-STREAM-BIND-131`. No new live activity. Gemini review via `LIA-0080`.

### Checkpoint 132 — stateful consumer
20 focused native tests pass for pinned identity/order, expiry and terminal invalidation. Actual UI observer writes JSONL and returns a final result; owner-scoped real-time trace transport still needs wiring. Wizard/zone/epoch qualification remains pending. See `W101-STREAM-CONSUMER-132`. Gemini `LIA-0081`; no live actions.

### Navigation checkpoint 133
Bounded incremental trace transport added; production pose-consumer handshake remains a prerequisite for Olde Town wizard/zone/loading qualification. See [trace transport evidence](../coordination/results/W101-TRACE-TRANSPORT-133.md).

### Checkpoint 135 — owner association and bounded movement
Local registry ownership matched the pose parent at both observation endpoints. One Olde Town teaching pulse produced 37.20 units of measured movement and verified native Idle. Continuous wizard/loading epoch binding, live portal transition and autonomous route qualification remain pending. See [evidence](../coordination/results/W101-POSE-OWNER-135.md).

### Checkpoint 136 — continuous sample checks and Commons arrival
Per-sample wizard ownership fencing passed 24 live samples. Countdown-controlled Commons teleport observed loading/clear, same wizard and nativeIdle restoration. New spawn nearest vertex 113; connector and persistent route/epoch integration remain pending. See [evidence](../coordination/results/W101-CONTINUOUS-OWNER-136.md).

### Checkpoint 137 — connector clearance
New Commons 113 connector has offline connected-floor support under explicit experimental margins. Tighter conservative box bounds leave two unresolved obstacle overlaps. Qualify oriented shape/headroom before segment walk; see [evidence](../coordination/results/W101-CONNECTOR-CLEARANCE-137.md).

### Checkpoint 138 — shape/headroom sensitivity
Pure oriented body-envelope checks implemented. Proxy 88 full-vs-half dimensions changes rejection; proxy 122 tested headroom clears 100 but overlaps 150 units. Resolve source conventions/body profile before route qualification. See [report](../coordination/results/W101-NARROW-CLEARANCE-138.md).

### Checkpoint 139 — cylinder interpretation corrected
Independent parser resolves cylinder field-order discrepancy; corrected conservative bounds clear proxy 122. Earlier 138 headroom inference withdrawn. Box 88 conventions and empirical wizard body calibration remain pending. See [report](../coordination/results/W101-SHAPE-ORDER-139.md).

### Checkpoint 140 — body field observation
ActorBody height 213.1475 / scale 1.0 measured under owned observer; nativeIdle verified. This is not collision-height calibration. Box convention and empirical clearance still pending. See [report](../coordination/results/W101-BODY-PROFILE-140.md).
