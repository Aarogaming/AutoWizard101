# Backend Context Registry — architecture (proposed 2026-11-25)

Goal: one qualified, versioned registry that holds **all** backend context (wizard profile,
observed variables, counters, timers, environments, pinned builds). A single reviewed
**memory→registry adapter** populates it; every consumer reads from the registry. After a
game patch, update the adapter once — consumers do not change.

## Existing pieces we reuse

| Piece | Role | Reuse? |
|---|---|---|
| `tools/game_knowledge_db.py` (sqlite) | immutable game knowledge (spells, areas, routes) | keep separate; registry = live/mutable context |
| `W101FactsStore` / `w101_bg_facts.py` | qualified facts (Observed/Candidate/Unknown, TTL) | qualification vocabulary + freshness rules |
| `JobDeckWire` / `JobDeckHost` | named-pipe IPC, CurrentUserOnly | transport option for broadcasting |
| `w101_identity.py` | reviewed memory-only identity extraction | adapter input (fails closed on unreviewed builds) |
| `wizard_onboarding.py` | profile auto-populate from reviewed identity + backend stats | adapter input |

## Registry entry contract

Every entry: `{value, qualification, source, observedUtcTicks, buildSha256}`.
- qualification ∈ `observed | candidate | unknown`; unknown never enters the registry.
- `buildSha256` pins the exact client image; entries from a different build are quarantined.
- `version` increments on every accepted ingest; a change event names the key and old/new qualification.

## Adapter flow (one reviewed path)

```
reviewed memory reads (w101_identity / combat reader / stats)
   -> normalize to entries (qualified, build-pinned)
   -> registry.ingest()  -> version++ -> broadcast(events)
   -> consumers (C# via pipe, Python via file watch) read registry.get(key)
```

## Broadcast options (decision)

- **A — atomic file + version/watch (chosen first)**: registry is a JSON file; consumers watch
  file/version. Cross-language (C#/Python/Rust), zero new dependencies, no open port.
- **B — named pipe (`JobDeckWire` pattern)**: publish change events over the existing
  CurrentUserOnly pipe. Best native C# integration; add after A proves the contract.
- **C — loopback JSON-RPC**: cross-language but a new server surface; avoid for now.

A and B are complementary: A is the source of truth, B is a notification channel.

## Rollout

1. `tools/backend_registry.py` + tests (this pass): registry core, qualified ingest, events.
2. Point `wizard_onboarding.py` auto-populate at the registry.
3. Adapter populates from reviewed memory reads when the build is qualified.
4. Consumers migrate to registry accessors one at a time.

Claims: `BACKEND-REGISTRY-01` (root).

## Implemented slice (2026-11-25)

- `tools/backend_registry.py`: `Registry` with qualified, build-pinned entries, version++,
  change events, atomic save/load. `tools/tests/test_backend_registry.py`: 5/5.
- `tools/wizard_onboarding.py --registry <path>`: auto-populated profile is ingested into
  `wizard.profile` with qualification `observed`; `tools/tests/test_wizard_onboarding.py`: 5/5.
- CLI smoke: auto-populate -> registry file -> `Registry.get('wizard.profile')` verified.
- Not implemented yet: pipe broadcast transport, consumer migration, other entry kinds
  (counters/timers/environments). Those need owner direction per the rollout above.

## Broadcast transport implemented (2026-11-25)

No new pipe/server was added — the repo already exchanges JSON through files (`--deck-api`),
so the registry file itself is the notification channel:

- `Registry` now persists `lastEvents` with the incremented `version` (atomic replace).
- `tools/backend_registry_watch.py changes(path, timeout, interval)` watches the file and
  yields one notice per version increase (version, gameId, buildSha256, events). The first
  observation establishes a baseline without broadcasting. CLI supports `--events-out` JSONL.
- `tools/tests/test_backend_registry_watch.py`: 3/3 (change notice, no duplicate,
  no event for a missing file).

Consumers in any language watch the same file the adapter writes — no duplicated IPC surface.

## Adapter + consumer accessor (2026-11-25, servers-down backend pass)

- `tools/backend_adapter.py`: collects every locally available kind — `environment.*`
  (python, git branch, game-pack library) plus caller-supplied `variables/counters/timers/
  profiles` — into qualified entries and ingests them through one adapter
  (`tools/tests/test_backend_adapter.py`: 3/3).
- `tools/backend_context.py`: `context(key, default, path, require_observed)` — thin consumer
  read over `Registry` (no duplicate store), candidate values gated by default
  (`tools/tests/test_backend_context.py`: 2/2).
- CLI smoke: adapter -> registry file -> `context('environment.branch')` =
  `refs/heads/maelstrom/rust-architecture-v1`, `context('environment.python')` = `3.12.10`.

After a patch, update the adapter; consumers keep reading via `context()`.

## Saved-report ingestion + build reference (2026-11-25)

- `backend_adapter.collect_reports(paths)` ingests saved operation reports (wrapper ->
  receipt artifacts) into qualified entries: `environment.client_build/client_pid/
  client_start_ticks`, `observation.input_count/live_qualified/cleanup_confirmed/state`.
  Facts from a `liveQualified: false` report stay candidate; report metadata is observed.
- `tools/backend_brief.py --registry <path>` prints a concise, qualification-gated context
  brief. **Use this as the reference before building** — no hardcoded build/pid/branch.
  `tools/tests/test_backend_brief.py`: 1/1.
- Verified against Claude's real `module-observe.json`: client_build `12fe6958...`,
  input_count 0, liveQualified false, cleanupConfirmed true, state Completed.
