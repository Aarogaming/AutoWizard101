# CORE-RUST-FIRST-DOCS-01 — Rust-canonical direction documentation

| Field | Value |
| --- | --- |
| Parent workstream | `CORE-DELIVERY` |
| Task status | Claimed by local-agent under owner direction |
| Owner | local-agent |
| Mode | Documentation only; no build, code, capture or live interaction |
| Depends on | Three read-only audits at HEAD `18a9dd80`, followed by `f553fb94` |
| Claim record | `docs/coordination/claims.json`, task_id `CORE-RUST-FIRST-DOCS-01` |

## Outcome and existing inputs

Update `docs/coordination/PROPOSED_CHANGES.md` and `docs/coordination/results/CORE-AUTOFILL-01.md`, and add `docs/RUST_FIRST_AUTOFILL_DIRECTION.md`, so the register reflects the Rust-native port and the autofill/knowledge work is specified in Rust terms. Mark the Python autofill tool as a reference oracle, not the canonical path.

Inputs: three read-only audits of `F:/Modlists/AutoWizard101` covering the Rust runtime port, adapter/autofill/knowledge gaps and governance drift; `docs/RUST_MIGRATION_PROGRESS.md`; `crates/maelstrom-core/src/{mimicry.rs,knowledge_index.rs,adapter_manifest.rs,routine_graph.rs}`; `crates/maelstrom-platform/src/{knowledge_db.rs,adapter_sensors.rs,deck_pipe_server.rs,runner_main.rs}`; `tools/skeleton_autofill.py`.

## Proposed file ownership

- `docs/RUST_FIRST_AUTOFILL_DIRECTION.md`
- `docs/coordination/PROPOSED_CHANGES.md`
- `docs/coordination/results/CORE-AUTOFILL-01.md`
- `docs/coordination/tasks/CORE-RUST-FIRST-DOCS-01.md`
- `docs/coordination/results/CORE-RUST-FIRST-DOCS-01.md`
- The claim entry for this task in `docs/coordination/claims.json`

Do not edit `docs/PRODUCT.md`, `docs/INDEX.md`, `docs/ADR_MAELSTROM_INDEPENDENT.md`, `docs/RUST_MIGRATION_PROGRESS.md`, `PROPOSED_CHANGES.md` content owned by other lanes beyond the explicit append/update points, or any code file.

## Scope and non-goals

Scope: wording and status corrections, a Rust-native autofill design grounded in existing types, and an audit-derived gap list. Preserve stable IDs and other lanes' consolidation map.

Non-goals: no claim that the cutover is complete; no Rust code, no dependency approval, no build, no live action, no changes to coordinator-owned stale docs beyond recording them as drift.

## Acceptance and checks

- Register names a current snapshot and states that Rust is canonical while C#/Python are transitional shipped surfaces.
- Python autofill entry is marked reference-only; Rust-native replacement has a new stable ID.
- Board, claim-evidence, response-format and encoding checks pass after commit.
- No build, dependency or live action is reported.

## Status return

Exact changed paths, checks with observed output, evidence limits, integration request, and confirmation that no processes or desktop control remain active.
