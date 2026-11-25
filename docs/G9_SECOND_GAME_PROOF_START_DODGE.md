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

## Roll items
- `tools/measure_reaction_latency.py --target Dodge` (needs owner scope).
- `tools/eval_reader_precision_recall.py` — add a Dodge pose-reader baseline run.

## Claim(s)
- Register on first concrete slice.
