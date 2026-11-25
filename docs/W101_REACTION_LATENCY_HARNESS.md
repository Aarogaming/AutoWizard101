# G6 — Reaction-latency harness (DODETERM)

2026-11-23. Rolling task (DO: measure capture→perception→decision→input→observed-response
on a controlled target; p50/p95/p99 + worst-gap; staged/Dodge-Reflex targets). Design
skeleton; first runs on targets (offline where possible).

## Measurement definition (the 1..4 chain, each timed)
1. **Capture delay** — request → new frame delivered (Windows Graphics Capture).
2. **Perception latency** — frame → read (UI-tree / combat reader), budget-bounded.
3. **Decision latency** — read → proposal (bounded; model/detector if enabled).
4. **Dispatch** — proposal → input send (lease-held, natural pacing).
5. **Observed response** — input → game response observed (independent check: UI re-read,
   DOOM-score, or receipt) with freshness windows.

## Metrics
- Per-event: t1..t5; response-gap (t5−t2) and total (t5−t1) via **p50/p95/p99 + worst**.
- Qualify: response-gap p99 < threshold (game-dependent; set from controlled runs).

## Controlled targets (first runs)
- **Dodge the Creeps** (Godot, SHA-256 pinned) — survival score as observed response.
- **Reflex** (HTML) — local; simpler bounds.

## Offline steps now
- Skeleton driver: cycle → perception → decision → dispatch → observed-response record;
  run on the two controlled targets above. Do the first 5–10 control runs before setting thresholds.

## Open
- Thresholds per target; do the first 5–10 control runs before thresholding.

## Rolling — next
- G5 (perception calibration), G9 (second-game proof), G4 (identity service).

## Claim(s)
- `CORE-REACTION-LATENCY-HARNESS-01` (extend later).
