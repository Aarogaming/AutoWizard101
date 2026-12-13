# PROP-MODEL-HANDOFF-GATES-01 — deterministic gates between model handoffs (proposed)

Status: **proposed**. Not an approval, a change to `AGENTS.md`, a claim for implementation, or authorization for external calls or live action. No dependency add, build, install, capture, input, game action or network action is granted by this document.

Date: 2026-12-03 · author: `local-agent` · workstream: `CORE-DELIVERY` · HEAD snapshot: `60cb5517`.

## 1. Repository audit — controls that already exist

| Existing file / gate | What it already enforces | Gap this proposal addresses |
| --- | --- | --- |
| `AGENTS.md` | Owner defines mission, non-negotiables and authorization scope; agents are contractors with bounded claims; owner-scope gates cover live actuation, install, external account action, mission changes and cross-lane conflicts. | It does not prescribe how model families hand off artifacts or which deterministic gate sits between them. |
| `docs/coordination/EXTERNAL_AGENT_GUIDE.md` | Claim before edit, exact owned paths, shared-checkout boundaries, evidence contract, "What this evidence does not prove", result format. | The contract is prose; no artifact-level check that a completion claim actually carries gate output. |
| `docs/coordination/claims.json`, `tools/check_project_board.py`, `tools/check_claim_evidence.py` | Machine-readable ownership, released-claim evidence markers, path existence and board graph checks. | Claims can still be released from a model's own assertion if the cited evidence is weak; no cross-family verification hook. |
| `tools/local_gate.py`, `tools/check_glassbox.py`, `tools/check_response_format.py`, `tools/check_text_encoding.py` | Deterministic staged snapshot: board, claim, response format, encoding, GlassBox ratchets, FFI ABI parity, crate profiles. | These run per commit, not per model handoff; a draft can pass several model stages before a gate sees it. |
| `crates/xtask/src/main.rs` | Offline parity verification for GlassBox, FFI ABI, packs, workstreams and scorecard. | Not yet required as the spec-to-implementation contract check. |
| `crates/maelstrom-core/src/operation_envelope.rs`, `crates/maelstrom-core/src/virtual_patch.rs` | Typed requests with idempotency/preconditions/postconditions; digest-bound `CandidatePatchSet` and reviewed `ReviewSelection`. | The same Candidate→review→Verified discipline is not applied to model-produced specs and diffs. |
| `crates/maelstrom-core/src/decision_record.rs`, `crates/maelstrom-platform/src/replay_index.rs`, `crates/maelstrom-platform/src/audit_chain.rs` | 5W1H+BDA evidence records, SQLite replay index and hash-chained audit log. | Not linked to model handoff artifacts, so "who produced this claim and under which gate" is hard to reconstruct. |
| `docs/coordination/gemini/README.md`, `docs/coordination/gemini/QUEUE.md`, `docs/coordination/gemini/STATUS.md`, `docs/coordination/gemini/TO_GEMINI.md`, `docs/coordination/gemini/FROM_GEMINI.md` | Single-writer liaison channel; ACK / READY_FOR_REVIEW / BLOCKED messages; handback explicitly not acceptance. | Conversational handoffs still dominate; no strict interface artifact or mandatory deterministic gate between stages. |
| `docs/coordination/LIVE_QUALIFICATION_RECORD.md`, `docs/coordination/LIVE_QUALIFICATION_PLAYBOOK.md`, `docs/coordination/results/RUST-BUILT-UNQUALIFIED-INVENTORY-01.md` | Live verdicts tied to success conditions and receipts; D1–D7 deep-dive gates. | Qualification is not explicitly tied to a fresh, stateless reviewer context. |
| `WORKER_MANUAL.md`, `docs/coordination/PROPOSED_CHANGES.md` | Task claiming, evidence reporting, agent-owned technical decision ledger. | No systematic mapping from model failure modes to the gate that neutralizes each one. |

## 2. Intent

Treat every model as an untrusted junior contributor inside a strict harness. Route by family strength, pass **artifacts** instead of conversation history, and put a deterministic check between every model step:

```text
Gemini context/spec → G0 spec gate → Claude/Codex implementation → G1 build/lint/gate
→ cross-family adversarial review → G2 independent spec-derived tests
→ fresh Codex qualification (only with owner scope) → G3 evidence gate → coordinator integration
```

Models never grade each other's homework. A different family may review a diff, but its verdict is advisory until `tools/local_gate.py`, the compiler, the static analyzers and an independent test suite produce hard ground truth. The coordinator performs integration; no model may promote its own output to `Verified`.

## 3. Failure-mode to control matrix

| Family | Failure mode | Deterministic control |
| --- | --- | --- |
| Gemini | Execution drift, truncated loops, "complete" claims without execution | Context stage emits a spec artifact only: exact file paths, symbols, data flow and file-by-file plan. Completion prose is disallowed. A spec gate rejects any step without a callable symbol or path and any claim without a command/exit-code slot. |
| Gemini | Instruction decay deep in long context; over-trusting retrieved sources | Long inputs are consumed once into the artifact; downstream stages receive the artifact, not the raw conversation. Retrieved claims are tagged source + date + `UNKNOWN` unless a local file or command can verify them. |
| Gemini | Sycophancy / grounding drift ("yes-anding", confident absolutes) | Spec templates forbid absolutes and summaries; every assertion needs a path or `UNKNOWN`. Cross-family reviewer checks spec assertions against the checkout before implementation starts. |
| Claude | Scope creep and defensive rewrites | Claim declares exact owned paths and read-only paths; diff-size and pathspec commits limit blast radius. Refactor tasks carry an explicit "no new control-flow gates, no adjacent refactors" constraint; `xtask check` and GlassBox ratchets reject convention drift mechanically. |
| Claude | Local-diff tunnel vision; tests mirroring its own bug | Sibling-pattern search is a required spec field. Tests are authored from the specification before implementation by a different family or a deterministic fixture generator; the implementer must satisfy them, not define them. |
| Claude | Strict refusals on legitimate low-level work | Frame offline tasks as deterministic CLI pipelines, state machines and headless CI jobs. Explicitly forbid interactive prompts and confirmation dialogs in offline tooling. **This does not remove real owner-scope gates**: live actuation, install, external account action and irreversible work still require the owner authorization defined in `AGENTS.md`. |
| Codex | Confident overreach into unrelated code | Explicit owned paths, read-only path list and commit-by-pathspec. Any change outside the claim fails the gate; the worker must stop and report rather than repair adjacent code. |
| Codex | Verbosity and deprecated APIs | Reply format follows `WORKER_MANUAL.md` evidence blocks. Compiler, Clippy, `cargo-deny`, `xtask` and `tools/check_glassbox.py` are the authority on API currency; documentation claims are not. |
| Codex | Context anchoring after a requirement pivot | Treat qualification sessions as stateless: on requirement change, end the session and start a fresh instance with only the final spec, target diff and test harness. Never iterate a qualification against yesterday's requirements. |

## 4. Handoff artifacts and gates

1. **M0 — Context & spec (Gemini).** Output: a versioned spec artifact containing goals, exact paths/symbols, data flow, preconditions/postconditions, negative cases and an `UNKNOWN` list. No implementation code.
2. **G0 — Spec gate (deterministic).** Verify every cited path exists, every symbol is resolvable, every negative case is testable, and no completion claim lacks a planned command. Reject on `UNKNOWN` used as an answer rather than a gap.
3. **M1 — Implementation (Claude or Codex).** Minimal diff inside claimed paths. For headless automation/ML plumbing prefer Codex; restrict Claude to typing/refactor passes with "no new control-flow gates" when its refusal bias would add interactive approvals.
4. **G1 — Build/lint gate (deterministic).** `tools/local_gate.py --staged --auto --affected`, `tools/check_glassbox.py --strict`, compiler/Clippy/analyzers, format verify, crate-profile and dependency-direction checks. No model reviews syntax or type errors.
5. **M2 — Adversarial review (different family).** Given the original spec and the diff, find edge cases, security/convention violations and unmet preconditions. Advisory only; cannot edit the diff.
6. **G2 — Independent test gate (deterministic).** Spec-derived tests from step 1 run against the diff, including the negative cases and at least one test the implementer did not author. Failure returns to M1 with the failing command, not a model opinion.
7. **M3 — Qualification (fresh Codex instance).** Only after G1/G2 pass. Receives only the final spec, compiled diff and harness. For live work it additionally needs an explicit owner scope; it never invents one.
8. **G3 — Evidence gate (deterministic).** `tools/check_claim_evidence.py --strict`, response-format/encoding checks, `local_gate.py --audit`, receipt presence and cleanup verification. Coordinator integrates last.

## 5. Routing, failover and shared blind spots

- Route classification, extraction and mechanical edits to the cheapest adequate model; reserve flagship reasoning for multi-step architecture and hard debugging. Latency and budget are not correctness evidence.
- Unified gateway failover (automatic retry with another provider on timeout/rate-limit) is a **design option only** here. Any implementation needs an owner-scoped decision on external calls, credentials and the dependency rubric; this proposal adds no gateway, provider SDK or network call.
- Cross-model agreement is not truth. Retrospective reviews show mixed-model PR review still misses architectural and root-cause bugs. The loop converges only because compilers, AST/static checks, independent tests and receipt verification sit in the middle. A model-to-model verdict never replaces a gate.

## 6. Evidence and measurement

Every handoff artifact carries: task/claim ID, source hashes, exact paths, command lines and exit codes, and a `UNKNOWN` section. Define and track three counts before and after adoption: (a) completion claims with no gate output, (b) changes outside owned paths, (c) defects found first by a deterministic gate rather than by a model. Record them in result docs under the existing evidence contract, not in conversational summaries. `docs/coordination/claims.json` and the hash-chained audit record keep provenance of who produced and who integrated each artifact.

## 7. Duplication

Extends `PROP-GOV-01` (gate stamps, CI audit, cold-handoff discipline), `PROP-GLASSBOX-01` (mechanical ratchets), `PROP-INVARIANT-01` (property/fuzz suites), `PROP-AUTOFILL-RUST-01` (Candidate → review → Verified), `PROP-FNREQ-01` (typed envelopes), `PROP-REPLAY-IDX-01` / `PROP-GATE-SFW-01` (evidence and egress control), and reuses `docs/coordination/EXTERNAL_AGENT_GUIDE.md` and the Gemini channel as the existing coordination substrate. No new `PROP-*` for the same work; no change to the authority model.

## 8. Boundaries and owner-scope gates

This is a process proposal, not an authorization change. The "no interactive prompts / headless-only" rule applies to **offline tooling and CI**; it must never be read as permission to bypass owner-scope gates for live actuation, installation, external account actions, mission changes or cross-lane conflicts. Deliberate `Candidate → Verified` promotion stays evidence-gated, not conversational. No dependency add, external call, provider key, build slot, live session, capture, input or game action is in scope. The owner decides whether to adopt these process changes; the coordinator updates claims and the board.

## What this evidence does not prove

This proposal is grounded in the repository's existing gates and the supplied cross-model observations. It does not prove that any model will follow the new artifact format, that cross-family review will catch architectural bugs, that failover improves reliability, or that the three measurement counts will improve. No build, test, external call or live action was run to prepare it.
