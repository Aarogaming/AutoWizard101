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

## Audit note (pass 166, 2026-11-25, checked against code; nothing run live)

**This is a design sketch, not a harness; nothing in it has been measured.**

- **No live run exists, on either target, and the driver measures no latency.** Since `d725f731`,
  `tools/measure_reaction_latency.py --pack <pack_dir> --session <session.json>` reads a real pack and
  session (`mode=offline`), but it runs `evaluate_game_pack.evaluate` once before any timed cycle; the
  four timed stages then only build dicts from that precomputed report (dispatch returns `sent: False`).
  So its stage timings are dict-building times, not perception or reaction latency. (Pass 172: this
  bullet was rewritten in `d725f731` to call the driver "a real OFFLINE pipeline, not a stub"; corrected
  against `default_execution`.) Without `--pack`/`--session` it runs empty smoke stages
  (`mode=offline_smoke`). A live run needs real per-cycle functions injected and the owner's bounded scope.
- **The chain is mis-numbered and only partly matched by the driver.** The heading says "the 1..4 chain" but five stages are listed. The driver records one start time plus
  four stage deltas (`perception_ms`, `decision_ms`, `dispatch_ms`, `observed_ms`), `response_gap_ms` (observed − perception, which is the doc's t5−t2) and `total_ms`
  (t5−t1). It has no separate stage-1 "capture delay" (request → frame delivered); capture time is folded into the perception stage.
- **Percentiles on 5-10 runs are not meaningful.** With n between 5 and 10 the driver's index rule makes p95 and p99 the same value, the second-largest sample (checked by running `p_stats` on 1..5 and 1..10: 4.0/4.0 and 9.0/9.0, with worst 5.0 and 10.0).
  Report n and the raw values; do not quote p99 until there are far more runs than the doc plans.
- **Undefined terms.** "DODETERM" (title) and "DOOM-score" (stage 5) appear nowhere else in the repo's docs, so their meaning is not recorded.
- **Observed response is unspecified for Dodge.** The native Dodge live run (`DodgeLiveRun`) states that inferred movement "does not prove survival, game success, or
  causation", so "survival score as observed response" is not something that run provides. Whether another Dodge reader supplies a score was not checked.
- **Authority.** Any live measurement needs the coordinator's scope and the owner's current authorization; the W101 client-side exception does not mention Dodge
  (see `ROLLING_LIVE_CODEX_HANDOFF.md`). The harness must not claim a reaction-time result without a verified independent observation.
- Verified true: Windows Graphics Capture is used for window capture (`WindowObserver.cs`: `GraphicsCaptureSession`); a Reflex reaction-time game is listed in
  `docs/EXISTING_TEST_GAMES.md`; the claim `CORE-REACTION-LATENCY-HARNESS-01` is registered.

## Claim(s)
- `CORE-REACTION-LATENCY-HARNESS-01` (extend later).
