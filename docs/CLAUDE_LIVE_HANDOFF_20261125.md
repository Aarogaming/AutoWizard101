> **Historical live handoff — 2026-11-25.** The Rust-core note is now present at HEAD; the
> session-specific live scope below is evidence, not the current authorization. Use the current
> owner-authorized live handoff and [INDEX.md](INDEX.md) before any live step.

# HANDOFF TO CLAUDE — live work (2026-11-25)

Paste this whole file. Owner is currently in-game: **do not start any live step until they
give an explicit go for that specific run.** Single hook/controller owner rule always applies.

## State of the world (verified offline by root)

- Client build `12fe6958c6b4b993856bdadca1a631263666d57c561d373c748360e43c92b960`
  (file dated 2026-11-24). **Owner-accepted, NOT reviewed, Degraded.** All of today's live runs
  used it. The last reviewed build is `818dbe66…`.
- The client has restarted at least once during the session. Re-read PID/handle/start ticks
  before every run; never reuse the values below without re-verifying identity.
- Your detailed handling guide: `docs/coordination/CLAUDE_LIVE_RND_HANDLING_GUIDE.md`.
  Owner's plain-language guide: `docs/MAELSTROM_OPERATIONS_FOR_DUMMIES.md` (now committed).
- Pre-screen status (root, offline, 2026-11-25): `signatures-match` (root=1, scratch=1) from both
  `tools/w101_hook_signature_scan.py` and the prebuilt Rust `maelstrom-runner --preflight`.
- Ledger: 472 hypotheses — 458 `holds`, 10 `broken`, 4 `investigating`. Build is **not**
  promotable. Query: `python tools/hypothesis_ledger_cli.py status .local/hypothesis-ledger-12fe6958.json --build 12fe…`.
- **New offline context for live runs (2026-11-25/26)**: world registry now carries qualified
  `world.*` entries — zones, aliases (`Commons`/`Pet Dance`), Commons→Pavilion connector, candidate
  routes, and the exact-match `world.prompt.dance-game` ("Dance Game") for build `12fe…`, all in
  `.local/live/world-registry.json`. `python tools/world_geocoder.py --registry <that> --text "<quest area>"`
  resolves destination text to canonical zones with confidence (1.0 alias, 0.9 leaf, unresolved
  when ambiguous). Use these as reference inputs — not authority — and re-verify target identity
  live. Prompts gate arrival only through the native `W101NavigationPrompt` exact match.

## Live items in ROI order

### 1. Combat qualification for `12fe6958` (highest ROI; build slot + paired observation)
Runbook: `docs/PHASE3_12FE6958_QUALIFICATION_RUNBOOK.md`. Coordinator owns the build slot.

1. Apply the reviewable draft: `docs/coordination/drafts/combat-layout-12fe6958/w101_combat_reader.patch`
   (50 lines; participant pointer `0x768`, spell `0x458`, grayed `0x4C0`; build gate added).
2. Update `W101CombatRuntime.FieldReaderSha256` (`ProjectMaelstrom/Utilities/W101CombatRuntime.cs:34`,
   current `2c4047bc…`) to the patched file's SHA-256. It also guards pose-context runs via
   `W101CombatEntry.cs`, `W101LiveBattleVisit.cs`, `W101NavigationVisit.cs`, `W101UiTreeOperation.cs`
   — a partial update breaks pose observations that work today.
3. `tools/w101_ui_tree.py:617,1584` still hard-code the 818dbe66 layout id; selecting the draft
   layout needs a separate reviewed change.
4. Rebuild in coordinator slot, rerun draft tests 30/30 + reader suite + black + both PE scans,
   then `python tools/post_patch_gate.py …` (one-command offline evidence; currently `ok:false`).
5. Only then, owner-scoped paired observation: UI tree + frame + visible HUD health from one
   duel, no input, one input owner, verify identity/hash/pins, guard `0`, `HookRestored: true`.
   Disagreements go to the hypothesis ledger, not into facts. Promotion remains a human decision.

### 2. G6 reaction-latency live runs
Driver is offline-ready: `tools/measure_reaction_latency.py --pack <pack_dir> --session <session.json>`
(runs `evaluate_game_pack.evaluate` once before timing; **not** a live measurement). Live runs
still need the four per-cycle functions injected (dispatch has no Python surface — native
`W101ActionProvider`/`DesktopInputActuator` is the live path) plus target identity, countdown,
cancellation, takeover and cleanup. Do not report stub timings as reaction latency.

### 3. G9 second-game proof (Dodge)
Root added offline adapter seams: `ProjectMaelstrom/Utilities/DodgeAdapter.cs` implements
identity/perception/action/adapter with injected bindings (5/5 tests, no client contact).
Still needed: a write-capable operation taking an admitted `GameInputLease` under owner scope,
client attach, bounded pulses (≤200 ms), survivability outcome from independent observation,
and retirement of the parallel `DodgeLiveRun`/`DodgeLivePack`/`DodgeInputPulse` controller.
Diego data slice (from owner's saved replay): `tools/diego_game_pack.py` — candidate-only, no live proof.

### 4. Memory-only wizard ID — blocked, do not force
`tools/w101_identity.py` refuses build `12fe6958…` (`owner-profile-unreviewed`). No offline
artifact supplies the registry RVAs/instruction bytes (gap audit: `docs/WIZARD_LIVE_IDENTITY_ATTEMPT.md`).
Get a reviewed profile + owner approval first; never enable hooks/capture to work around it.

### 5. G5 calibration params + negative datasets
Downstream of G6 live measurements. `tools/perception_calibrator.py` has no `calib.json` yet.

## Shared backend (use it, don't duplicate it)

- Registry brief: `python tools/backend_brief.py --registry .local/live/backend-registry-from-claude.json`
  (current: build `12fe…`, `inputCount=0`, `liveQualified=false`, `cleanupConfirmed=true`).
- One offline evidence command: `python tools/post_patch_gate.py --exe <client.exe> --build 12fe…`
  (add `--ledger`, `--environment-snapshot`, `--registry`, optional `--smoke-tools`).
- Candidate entries gated at read time: `context(key, path=..., require_observed=False)`.
- Bridge/report outputs from live runs should be fed through `tools/backend_adapter.py`, not
  written into the registry by hand.

## Newly connected offline seams (2026-11-26, root)

These are **offline/candidate** tools. None authorizes live input, hooks or movement; owner scope
still governs every live run. Details and evidence: `docs/FULL_PROJECT_AUDIT_20261126.md`.

- `WorldInfluenceService.Build` turns qualified saved candidates (moving hazards + attraction
  targets) into `DirectionInfluence`s consumed by the existing `NavigationReplayService.StepInfluences`
  / `W101PathSession.ReadInfluences` seams. Replay emits evidence, never input.
- `python tools/recognition_pipeline.py --frames <saved-frames> --registry <target-registry.json>
  --exemplars <dir> --build <client-build-sha256> --output <candidates.json>` joins ORB+RANSAC with
  temporal tracks and emits the exact candidate shape `DetectionQualificationService` reads.
  Dependencies are disjoint per channel; the native challenger qualifies — this tool never does.
  Serialization is shared with `tools/detection_contract.py`, which also normalizes Diego,
  conjuration and C# exemplar predictions into the same candidate shape.
- `OperationScheduler.Submit` auto-attaches a root `TraceContext` when the caller supplies none;
  caller traces are preserved. Receipts now always carry `traceId`/`spanId` for run evidence.
- `tools/waypoint_contract.py` exchanges routes between C# `PathPoint`, Rust `Vec2D` and Python
  zone-plan legs. Routes carry build digest and evidence grade; they are candidate geometry, not
  clearance, reachability or input authority. Python `tools/path_navigator.py` is explicitly
  **research-only** — do not treat it as a live steering driver.
- `python tools/check_desktop_package.py` is a read-only report on the missing backend tools in
  `scripts/build_desktop.ps1`. The packaging owner (not root) edits that script.

## MaelstromNavigation Rust core (2026-11-27, integration branch)

`maelstrom/nav-integration-check` holds a flat `MaelstromNavigation` Rust crate. It is the canonical
home for waypoint/route geometry, direction influences, world candidates, pure pursuit, arrival,
zone/connector planning, qualification, location join and exact arrival prompts. C# and Python
navigation sources live under `MaelstromNavigation/bridge/` as compatibility callers; a C ABI
(`mn_route_validate`, `mn_direction_heading`) lets both bridges prefer Rust when the DLL is
available and fall back safely otherwise. All candidate facts remain caller-supplied; no live
input or qualification is granted by this code.

## Evidence per run (relay rule 7)
Command, exit code, log/report path, SHA-256 of artifacts. Receipt words that matter:
`Completed`, `cleanupConfirmed: true`, `HookRestored: true`, `inputCount: 0` for look/watch,
`liveQualified: false` for candidates. Never infer success from an operation no longer active.

## Hard stops (handling guide §6)
More than one candidate window; PID/start-tick/hash/pin change; recovery warning or non-zero
input guard; loading or disconnect; unexpected foreground change; refused frame; unverified
cleanup; anything needing coordinate/speed/movement-state mutation or server-bound data.
No snacks, client restart, volume, Crown Shop, or unattended background jobs. Owner takeover
(stop / mouse movement / Escape) always wins.

## Root's offline work (committed, no live)
Adapter seams + scheduler binding, backend registry/adapter/watch/brief/gate/ledger CLI, PE
preflight + host telemetry + vision fusion, engine parity pins (units/critical/DoT), wizard
profile + auto-populate, Diego pack from owner replay, Dodge adapter seams, qualification
runbook, identity-profile gap audit. Full audit remediations 1-4 and 6-prep (world influences,
recognition join, trace auto-attach, waypoint contract, package audit) are committed there too.
Claims: see `docs/coordination/claims.json`.
Root will not do live work while the owner is in-game; flag anything blocked back here.

## Audit note (pass 175, 2026-11-25, checked against the live run log)

Two facts this handoff omits, from `docs/coordination/CLAUDE_LIVE_RND_HANDLING_GUIDE.md` section 7:
- **Pose context is a movement-code hook, supervised only.** `--include-pose-context` installs wizwalker's `PlayerHook` in movement code. W/S movement
  broke during a pose-cycling recording on 12fe6958 (cause not proven; a 7-cycle walk test afterwards was clean). Pose reads now need a per-run owner go,
  never during dialogue or cutscenes, never unattended. Add this to the hard stops.
- **The input path is no longer untested on 12fe6958.** `idle-cycle` idle mode (0 inputs) and round-trip (2 inputs), the catalog primitive `w101.escape`
  and an X/Escape/Idle sequence all completed with independent verification (commit `3f8075bd` adds the primitive catalog and executor).
