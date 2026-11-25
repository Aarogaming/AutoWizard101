# CORE-PACK-CONTRACTS-02 — executable pack contract + loader spec (G2)

2026-11-23. Owner-directed gap-sweep continuation: **G2 — executable pack contract.**
Today (GAME-AGNOSTIC-GAP-AUDIT-01 G2): "schema 1/2 draft, replay-only; bounded Dodge live
test." This spec defines the contract for packs to become *executable* through the G10
adapter (`W101PackAdapterLoader`/`W101PackActionBinder`/`W101Adapter`), so a pack can bind to
the shared scheduler and dispatch bounded actions without per-game C#.

**Scope.** Spec + ownership; no runtime/code per claim (implementation follows in slices).

## 1. Contract surface (the "executable" parts)

The manifest is schema 2 today (`tools/game_packs.py`); the executable parts it grows:

| Field | Purpose | Bound |
| --- | --- | --- |
| `manifest` | Versioned identity (pack id, title, gameId, schema version, provenance) | exact, no exec |
| `actions[]` | Named bounded actions: id, key (uppercase), duration_ms, (optional) label | id, key `[A-Z0-9_]{1,32}`, duration 1–1000 ms |
| `rules[]` | Label rules: match (label + confidence-free, exact) → propose action id | no actions invented; proposals are data |
| `preconditions` | Explicit game preconditions (geometry, focus, target identity) | fail-closed when unmet |
| `expectedOutcome` | Declared outcome (e.g., receipt/idle/score) with observed-receipt discipline | qualifications must be evidenced, never assumed |
| `recovery` | Retry/abort policy (bounded, offline, cancellation) | one owner, cancellable, auditable |
| `compatibility` | adapter/pack version compat + rollback record | versions, evidence |
| `fixtures` | Offline evidence (expected.json, observation receipts) for replay | hash-bound, checked |
| `provenance` | Origin/authority of the pack (reviewed vs authored-by-bot); "no exec unless qualified" | explicit flag |

## 2. Loader contract (W101PackAdapterLoader)

The loader (`ProjectMaelstrom/ProjectMaelstrom/Utilities/W101PackAdapterLoader.cs`) binds a
validated pack (`tools/game_packs.validate_pack`) to a `W101Adapter` via `W101PackActionBinder`:
- Reads the manifest offline (no dispatch).
- Parses `actions[id,key,duration_ms]` (schema 2).
- Returns a binding (adapter + binder + `PackBoundAction[]`); dispatch requires
  `IGameActionProvider.CanDispatch` (lease + verified identity + recovery gates).
- **Acceptance gates (below) must pass before promotion to the executable path.**

## 3. Acceptance gates (the 4-stage pipeline, G2-shaped)

| Gate | Meaning | Evidence |
| --- | --- | --- |
| **G1 — Static dump audit** | Versioned manifest + schema validated against the pack dump; type/offset citations recorded | `tools/game_packs.validate_pack` run, output recorded |
| **G2 — Synthetic fixture tests** | Fixtures pass across adapter versions (e.g., Dodge older schemas, pet-dance `expected.json`); incompatible versions rejected; migration tested | Offline fixture suite runs green |
| **G3 — Recorded replay** | Recorded receipts replay deterministically through the loader/binder (no live calls); staged updates tested | `evaluate_game_pack.py` + replayer runs |
| **G4 — Live qualification** | Bounded live session through the adapter (§4); outcomes verified independently | Owner-authorized live run; receipts + independent observation (relay rule 7) |

All gates run **offline where possible**; G4 requires an explicit bounded live authorization
(target identity, countdown, takeover, cleanup). Never synthesize evidence.

## 4. Bounded live test shape (the G2/G3 adoption pattern)

Mirror `W101-FEED-CAPTURE-01` + the intellect-actions pattern:
- Attach adapter via `W101Adapter.Attach(window)` (verified identity, single owner).
- Load pack via `W101PackAdapterLoader.Bind(packPath, adapter)`.
- Dispatch the first bound action via `W101PackActionBinder.DispatchAsync` under the lease;
  require `ActionReceipt.Sent == true` only when `CanDispatch`.
- After the action, independently observe (perception read) the expected outcome receipt;
  stop on discrepancy (report, don't fabricate).
- Release/reset state; cleanup verified.

## 5. Process (per-claim rules)

- Register (`CORE-PACK-CONTRACTS-02`, extending the ROADMAP item), write spec → commit.
- Slices: (1) pack→adapter loader + fixtures (done: `2abcfe21`), (2) executable dispatch path
  (binder/adapter op), (3) acceptance-gate tooling.
- Do not promote anything to executable without the 4-stage gates; "An approved method is not
  a proof of a working integration."

## Evidence
- `docs/coordination/results/GAME-AGNOSTIC-GAP-AUDIT-01.md` (G2/G3 open item).
- `docs/coordination/results/CORE-PACK-CONTRACTS-02` = this file.
- Existing: `tools/game_packs.py` (schema 1+2, `load_pack`), `tools/game_pack_workshop.py`,
  `tools/evaluate_game_pack.py`, `tools/fixtures/game_packs/`, `ProjectMaelstrom/Utilities/
  W101PackAdapterLoader.cs`, `W101PackActionBinder.cs`, `W101AdapterOperation.cs`.

## Audit note (pass 154, 2026-11-24, verified against code)

Checked offline; nothing here was run live. Three statements above overreach:

1. **The bounds in §1 are enforced only by the Python validator.** The key pattern `[A-Z0-9_]{1,32}` and the 1–1000 ms duration are
   real, but they live in `tools/game_packs.py` `validate_pack` (lines 211–218). `W101PackAdapterLoader.Bind` never calls it. It re-parses the
   JSON itself, silently skips any action missing `id`/`key`/`duration_ms`, and does no key or duration check; `GetInt32()` throws on a non-integer.
   §2 ("binds a validated pack") is therefore a precondition on the caller, not something the loader enforces, so "fail-closed" does not hold
   at the C# boundary.
2. **"Slice 1 done: `2abcfe21`" cites the wrong commit.** `2abcfe21` is a 3-line tweak (2 insertions, 1 deletion) to the loader. The loader was
   added in `b52c77a2` and the binder in `0232663d`.
3. **The loader has no test.** No test references `W101PackAdapterLoader`; `a7f4e6ea` removed the one loader test as "covered by admission/binder
   tests", but those exercise the binder and adapter, not `Bind(packPath, …)` or its malformed-pack behaviour. Gates G1–G3 in §3 are not evidenced
   for the loader.

## Audit note (pass 155, 2026-11-24, verified against code)

1. **Items 1 and 3 above are partly resolved.** Commit `3bd69de7` added `W101PackAdapterLoader.ParseActions`, which now checks the action table itself
   (schema 2, exactly `id/title/key/duration_ms`, id and key patterns, 1-1000 ms, size and count limits) and throws instead of skipping, with
   `W101PackAdapterLoaderTests`. Only the action table is covered; other manifest fields are still the Python validator's job.
2. **G3 as written ("replay ... through the loader/binder") is not what the existing tools do.** `tools/evaluate_game_pack.py` and
   `tools/replay_session.py` are pure Python: they use `game_packs.validate_pack` / `propose_for_observation` and never call `W101PackAdapterLoader`
   or `W101PackActionBinder`. `evaluate_game_pack.py` is read-only (report says `dispatches: 0`, `qualification: draft_replay_evidence_only`) and
   deterministic on its face (no clock or randomness), but it replays the Python rule engine, not the C# binding path.
3. **No gate evidence exists for the C# path.** No test or tool replays recorded receipts through the loader/binder, and nothing in the repo
   mentions or tests "staged updates" for packs. The Python side has one evaluator test (`tools/tests/test_pack_evaluation.py`, 1 test, passes) and
   `test_action_registry.py` (3 tests, pass).
4. **Net:** G3 is met, at most, for the Python proposal engine. It is open for the loader/binder, and "staged updates tested" is unsupported.

Not checked: whether the evaluator is byte-for-byte deterministic across runs (not run twice and diffed here).
