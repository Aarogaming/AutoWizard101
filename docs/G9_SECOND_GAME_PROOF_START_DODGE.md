# G9 — Second-game proof start (Dodge target; through the G10 adapter contract). Rolling.

2026-11-23. DoD (from rolling list): "a pack+adapter validated end-to-end on a second game;
retire the parallel Dodge controller (DodgeLiveRun/Pack/InputPulse) into the shared contract."

## Live surface today (Dodge)
- Godot "Dodge the Creeps" (SHA-256 pinned), local test game (`EXISTING_TEST_GAMES.md`).
- Bounded Windows test exists: arrow/WASD, ≤200 ms hold, ≤8 s, ≤10 presses, focus/identity gates.
- Private WSL lab (`DodgeExperimentRunner`, `DodgeLearnedPolicy`, …) — private until qualified.

## Plan (start)
1. Attach the W101 adapter to Dodge: `W101Adapter.Attach(window)` → verify identity + `W101IdentityService`.
2. Validate **one bounded pack action** through the contract (W101PackAdapterOperation.RunOnceAsync): passes when:
   `dispatched=True` + receipt shape matches (key/duration) + no suspension of lease.
3. Then the full G9 DoD: survive a game or use a seed, observe survivability, retire DodgeLive*.

## Audit note (pass 162, 2026-11-25, verified against code; nothing run live)

**The plan above is a draft, and steps 1 and 2 cannot work as written.**

- **Step 1 fails by design.** `W101Adapter.Attach(window)` calls `Identity.Resolve`, which ends in `WizwalkerTarget.FromWindow`, and that throws
  `Select a current Wizard101 window.` unless the process name is `WizardGraphicalClient`. Dodge windows are recognised by `GameWorkspaceCatalog.IsDodgeWindow`
  (title "Dodge the Creeps" and process `Godot*` or `dodge_the_creeps`), so a Dodge window can never be attached to the W101 adapter. `W101IdentityService`
  is W101-specific (see `results/G4_GENERIC_IDENTITY_GEOMETRY_SERVICE.md`), so it is not a generic identity check for a second game either.
- **Step 2's pass condition is unreachable.** `W101PackAdapterOperation.RunOnceAsync` exists, but `Submit` builds the request with `WritesGame: false`
  and `Target: "Wizard101"`; its own comment says no input lease is acquired, "so dispatch stays rejected (Sent=false)". The result string is
  `adapter-read:... dispatched=<Sent>`, so `dispatched=True` is not expected from this operation. Its perception read is the W101 UI-tree provider,
  which also cannot read Dodge.
- **What step 1-2 actually need:** a Dodge implementation of `IGameIdentityProvider`, `IGamePerceptionProvider` and `IGameActionProvider`, and a write-capable
  operation that takes the lease under an owner-authorized live scope. None exists; the existing `DodgeLive*` code is a separate controller, which is exactly
  what G9 says must be retired. So this is "second-game proof not started", not a start of one.
- **Step 3 / DoD:** nothing retires `DodgeLiveRun` / `DodgeLivePack` / `DodgeInputPulse`; they remain in use.
- Verified true: the Dodge facts in "Live surface today" match the code. Pulses are limited to 1-200 ms (`DodgeInputPulse`), `DodgeLiveRun` defaults to 8 s and
  10 actions and rejects larger values, the pinned game archive SHA-256 is in `EXISTING_TEST_GAMES.md`, and `tools/measure_reaction_latency.py` exists. The
  "Private WSL lab" class names (`DodgeExperimentRunner`, `DodgeLearnedPolicy`) exist. Focus/identity gates and the "survive a game" goal were not checked.

## Roll items
- `tools/measure_reaction_latency.py --target Dodge` (needs owner scope).
- `tools/eval_reader_precision_recall.py` — add a Dodge pose-reader baseline run.

## Claim(s)
- Register on first concrete slice.

## Offline second-game data slice — Dueling Diego (2026-11-25, no live)

`tools/diego_game_pack.py` builds a schema-2 data-only pack from the **owner's saved guided-burst
replay** (`.local/diego-observer/reduced-cues-20261122/four-poses/replay.json`), not tutorial
stills. Training labels (Diego, Barrel) become states; actions use the documented native
player keys A/S/D (attack heights, 143 ms) and W (forward jump, 100 ms) from
`W101DuelingDiegoPlay.cs` / `DodgeInputPulse.cs`. Held-out `diegoOK`/`barrelOK` observations
produce resolved `action` proposals through `game_packs.propose_for_observation`.
4/4 tests; pack written to `.local/diego-observer/diego-game-pack/pack.json`.
Facts ingested into the backend registry as **candidate** entries
(`context(..., require_observed=False)` to read them) — qualification is not live proof.

This is a data/contract slice only. It does not dispatch input, attach a client or qualify a
game outcome; the live G9 DoD (Dodge adapter + write-capable operation) remains unstarted.

## Offline adapter seams — Dodge (2026-11-25, backend only)

`ProjectMaelstrom/Utilities/DodgeAdapter.cs` implements `IGameIdentityProvider`,
`IGamePerceptionProvider`, `IGameActionProvider` and `IGameAdapter` for Dodge with injected
trusted bindings (`DodgeAdapterRuntime`): Dodge window recognition reuses
`GameWorkspaceCatalog.IsDodgeWindow`; SHA-256 digest is supplied by the host; perception reads
candidate facts from a supplied replay/snapshot reader; keys are bounded to <=200 ms pulses.
It never auto-discovers, installs a hook, or acquires an input lease itself.

`DodgeAdapterTests`: 5/5 (reject W101/explorer windows, resolve Dodge, fail closed on bad
digest, reject stale perception, no dispatch without lease, binder sees the rejection, four
seams composed). Whitespace + analyzer format checks clean.

Still live-only: a write-capable operation with an admitted `GameInputLease`, client attach,
and the owner-scoped survivability outcome. The seams are now ready for that step; nothing
here claims a gameplay outcome or dispatches input.
