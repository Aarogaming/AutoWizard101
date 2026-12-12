# Aaroneous Automation Suite — Codex Working Agreement (AGENTS.md)

## Mission
Maelstrom is a lightweight desktop game-player and experiment workbench: users select a game workspace, record and teach reusable game packs, and run bounded routines whose outcomes are verified from observations. A game pack supplies game-specific knowledge; shared capture, action ownership, transitions and replay remain reusable across games.

## Authority model

The owner is the architect and employer. Agents are specialist contractors.

The owner defines mission, non-negotiable boundaries, resource limits, authorization scope, and acceptance criteria. Agents own all reversible technical decisions inside that scope: decomposition, crate selection, schema design, module layout, test strategy, and implementation order.

Agents must decide, record rationale, verify, and proceed. Do not ask the owner to choose between routine technical alternatives unless the choice changes the mission, crosses a hard boundary, exceeds a budget, or requires new external authorization.

## Escalation rule

Escalate to the owner only when:
- the requested work is outside the task brief or changes the mission;
- a hard runtime or security boundary would be crossed;
- live actuation, installation, external account action, or irreversible work is not already in scope;
- two claimed lanes conflict and the agents/coordinator cannot resolve the boundary;
- the acceptance criteria cannot be met without changing the mission or owner-owned constraints.

Do not escalate for ordinary engineering, schema, refactor, or routine dependency choices.

## Golden rules
- Make the smallest safe change that solves the task.
- Prefer adding/adjusting tests over “just changing code”.
- Never commit secrets. Don’t print secrets in logs.
- If the mission, scope, or a hard boundary is genuinely ambiguous, propose 2–3 options and ask the owner which to choose; for routine technical alternatives inside scope, decide and proceed.

## Agent replies & Maelstrom 5W1H+BDA telemetry
- **Coding agents**: Reply concisely in normal prose/markdown with exact file paths, commands, and observed results. Do **not** wrap chat replies in a `Who / What / When / Where / Why / How / Before / During / After` template.
- **Maelstrom runtime**: `5W1H + BDA` (**Who, What, When, Where, Why, How** + **Before, During, After**) is a Maelstrom runtime/session-telemetry concept—Maelstrom itself should be able to answer these questions about its own automated actions, preconditions, safeguards, and verified outcomes as it works.
- **Opt-in `docs/` reports**: Formal documents under `docs/` that explicitly opt in with `<!-- response-format: 5w1h-bda -->` on line 1 use one `## R<n>` section per response and are checked by `cargo xtask verify-response --strict` (see `docs/coordination/EXTERNAL_AGENT_GUIDE.md`).

## Repo workflow
- Branch naming: maelstrom/<short-task-name>
- Commit style: conventional commits (feat:, fix:, refactor:, test:, docs:)
- Before finalizing: run format + lint + tests.
- Every commit passes the local gate. The pre-commit hook (`.githooks/pre-commit`, on via `git config core.hooksPath .githooks`) builds the Rust gate from the committed `HEAD` (`.githooks/build-gate`) and runs it as `cargo xtask gate --staged --auto --affected` would: exactly what is being committed, in a throwaway checkout, building every area it touches and running the tests that change can affect (`MAELSTROM_GATE_FULL=1` runs every test). Before handing back substantial work, run `cargo xtask gate --head --full`. Do not bypass it (`--no-verify`, `MAELSTROM_GATE_SKIP=1`) without the owner's explicit direction; a passing commit is stamped `Local-Gate:` by the commit-msg hook and `cargo xtask gate --audit` lists any commit without the stamp. New checkout: `cargo xtask gate --install-hooks`. In this shared checkout commit only your own files by name (`git commit -m "..." -- <files>`), never a bare commit after `git add`.

## Start here
- New here? Read `WORKER_MANUAL.md` first (about 3 minutes); it is enough to claim a task, stay in scope and hand it back with evidence.
- Read `docs/PROJECT_ORGANIZATION.md`, `docs/PRODUCT.md`, `docs/ROADMAP.md` and the relevant workstream in `docs/coordination/workstreams.json` only when the task touches product direction, sequencing or a workstream's status.
- `docs/INDEX.md` is the documentation map. Dated reports are historical evidence, not the current project status.
- Before edits, claim a bounded task and declare owned paths using `docs/coordination/EXTERNAL_AGENT_GUIDE.md`. All agents share this checkout. Existing modified/untracked files belong to ongoing work: never reset, clean, discard, mass-format or commit them without explicit direction.
- Keep research, implementation, offline verification, installation and live qualification separate. A successful proposal/dispatch is not proof of a game outcome.
- Do not start a second controller, capture job, model, installer or build concurrently. The coordinator owns integration and the build slot. Offline pure tests for disjoint Python tasks may run in parallel.
- Report the workstream status and evidence when completing a task. The coordinator updates the central board and `docs/coordination/claims.json` unless that file is explicitly assigned to another agent. Do not mark a whole game complete because one component passes.

## How to run the project
Run from this repository root in PowerShell. Routine dependency additions inside a claimed task follow the 4-Vector Dependency Admission Rubric below.

- Rust build: `cargo build --workspace --locked`
- Rust tests: `cargo test --workspace --locked` (use `-p <crate>` during implementation; the coordinator runs the complete suite).
- Rust formatting: `rustfmt --edition 2021 --check <owned changed Rust paths>`.
- Rust lint: `cargo clippy -p <crate> --all-targets --locked`.
- The C# application was removed on 2026-12-05 (`docs/CSHARP_RETIREMENT_20261205.md`). Write new code and tools in Rust, not C# or Python.
- Python tests: `python -m unittest discover -s tools/tests -p test_<component>.py` (stdlib tests; optional vision tools use existing isolated environments).
- Python formatting: `python -m black --check <owned changed Python paths>`; syntax: `python -m compileall -q <owned changed Python paths>`. Run any component-specific lint/checker too; do not claim a linter ran if it was unavailable.
- Project-board check: `cargo xtask verify-board`.
- Response-format check: `cargo xtask verify-response --strict`.
- Offline routine replay: `cargo run -p maelstrom-fallback --bin maelstrom-replay -- --replay-routine <routine.json> <session.json> <new-report.json>`; no desktop input is available in this mode. See `docs/ROUTINE_GRAPHS.md`.
- Packaging/installation: follow `PACKAGING.md` only when assigned. An offline task does not authorize live gameplay or installation.

## Runtime boundaries
- Keep resource use bounded, default to local rules and offline replay, and preserve one shared input owner, cancellation and user takeover.
- Default game interaction is UI-only; the owner's 2026-11-10 W101 exception authorizes reviewed client-side reads, hooks and input dispatch under the single scheduler/input owner. Bounded, verified automation — including background visits and held-key pulses such as `W` — is permitted under an explicit task scope with target identity, countdown, cancellation, user takeover, cleanup verification and evidence. Snack feeding and client restart are permitted in an authorized live session with an exact policy and verified post-condition; they remain prohibited in unattended background work. Volume changes and Crown Shop purchases are excluded. Passive, read-only decoding of live client traffic through a reviewed, owner-scoped client-side adapter is permitted as diagnostics when it injects nothing, modifies no traffic and sends no data to any server; saved-capture decoding stays offline research. Coordinate teleporting, crafted/replayed/injected packets, traffic rewriting, auth/session manipulation and other network manipulation are excluded; installed game files remain read-only and are not modified because the launcher patches them. Do not re-ask the settled architectural approval, and do not equate authorization with a working integration or activate tools in unrelated tasks. See `docs/W101_CLIENT_SIDE_EXCEPTION_20261110.md`.
- **Marionette scope beyond W101 (owner, 2026-12-09):** "Marionette full permissions allowed for Minecraft, and any game that doesn't have an active anti-cheat in place that would be triggered by it." Stage-0 `detect_anticheat_and_clamp_detent` (`crates/maelstrom-core/src/engine_profiler.rs`) runs before any process handle opens: no anti-cheat signature allows up to Detent 3 (full client interop: reads, hooks, dispatch under the single input owner); any signature, kernel or client, forces Detent 0 (screen only). Game servers, network traffic and installed game files stay out of scope at every detent, as above.
- Live tests require the coordinator's explicit scope and current user authorization. Restore/verify native Idle only within that authorized control window; never evade user takeover to perform cleanup.
- NORMAL (fluid) operation is the default mode. Loading screens, window focus loss and mouse movement pause dispatch; dispatch auto-resumes when those conditions clear (including ≥3 s of sustained quiet after mouse movement), provided (a) no explicit pause or stop latch is set, (b) a visible pre-resume countdown has completed, and (c) target identity, ownership, focus and cleanup are freshly re-verified. SAFE is an explicit per-session caution mode in which resume is never automatic. Explicit pause/stop and the hard-stop keypress are never auto-cleared and take precedence in all modes. No resume may bypass a recovery hold or verified-cleanup requirement.
- **Permission vs. Resume Orthogonality:** Input permission (`Observe` = zero-input read/telemetry only vs. `Calibrate` = bounded actuation that only tries bindings and sweeps parameters vs. `Play` = explicit bounded actuation under a single input owner) is strictly orthogonal to resume policy (`SAFE` = no automatic resume vs. `NORMAL` = guarded auto-resume). Environment or `Dev / Turbo` preferences never authorize a live run or bypass per-run target identity, lease ownership, and cleanup verification.
- **Calibrate tier (owner, 2026-12-08):** `Calibrate` sits between `Observe` and `Play` (`OnboardPermissionMode` in `crates/maelstrom-core/src/onboard_packet.rs`). It has every live gate `Play` has (single-owner lease, pinned build, resolved window, cancellation, takeover, cleanup), may dispatch `Provisional`/`Candidate`/`Verified` bindings and parameter sweeps graded on fresh frames, and pursues no game goal. A binding measured working 3 times in a row is promoted to `Verified` without an owner checkpoint; any failed try resets the count. `Play` dispatches only `Verified` bindings.
- **Live work runs through Maelstrom (owner, 2026-12-08):** Live tests, training and play run inside Maelstrom's host (RustJobDeckHost cards: lease, capture, cleanup and receipts), not in standalone examples or scripts that drive input themselves. `cargo xtask verify-glassbox` (run by the gate) fails on any example that names the input actuator, the input lease or the window capturer; the examples that already do are listed for retirement in `crates/xtask/src/glassbox.rs`, and that list only shrinks.
- **No Windows Task Scheduler:** Do not use Windows Task Scheduler (`schtasks`, `Register-ScheduledTask`, or Task Scheduler COM APIs) to launch `--deck-host`, cross desktop boundaries, or schedule recurring runs. Use Maelstrom's in-process `OperationScheduler` / `W101AccountScheduleRunner` or an explicit user-launched interactive terminal in `WinSta0\Default`.

## Coding standards
- Follow existing patterns in this repo (naming, folder structure, error handling).
- **4-Vector Dependency Admission Rubric (agent-decided inside claimed scope):** No new production dependency may be added without a recorded 4-vector verdict in `docs/coordination/PROPOSED_CHANGES.md` (`alloc`, `ambient`, `abi`, `safety`, each scored `0–4` from the caller's perspective, with an explicit verdict: **Admit**, **Admit with conditions**, **Extract pattern**, or **Reject**). `kernel` crates require `0/0/0/0`. Agents may approve and add dependencies inside a claimed task when the verdict passes; if the verdict fails, redesign or extract the pattern. Owner pre-approval is not required for routine dependency choices.
- **One-way crate profiles & constructor injection:** Every Rust crate declares `[package.metadata.maelstrom] profile = "kernel" | "control" | "presentation"` (`kernel < control < presentation < tools/` tooling). Lower rings must never depend on higher rings, `tools/` never becomes a runtime dependency, and library code receives config, paths, and collaborators via constructor injection (no silent service construction; ambient clocks/env/threads belong only in bootstrap entrypoints/tests/benches).
- Keep public interfaces documented (README / docs / inline docstrings as appropriate).
- **GlassBox commentation standard (no black boxes) & mechanical ratchet (`cargo xtask verify-glassbox`):** Every non-trivial module, state machine, safety gate, IPC/wire protocol, OS hook, or heuristic must make its intent and invariants explicit in code comments/docstrings:
  - **Module & public type headers:** State what the component owns, why it exists, which safety boundary or spec/proposal it enforces, and how it fails closed.
  - **Thresholds, offsets & constants:** Document the source or rationale for non-obvious thresholds, memory offsets, scan codes, bitmasks, and timeouts (never bare unexplained magic numbers).
  - **Safety, state & `unsafe` paths:** Document preconditions, postconditions, and side effects on lease/hook/cleanup paths, and pair every `unsafe` Win32/COM/FFI block with a `// SAFETY:` (or `/// # Safety`) comment explaining why the invariants hold.
  - **Mechanical markers & baselines:** Mark zero-heap scan-loop functions `/// hot_path`, provably infallible unwrap/expect calls `// INFALLIBLE: <reason>`, and maintain `0` `todo!()`/`unimplemented!()`. Per-crate non-test unwrap/undocumented-unsafe/ambient baselines in `tools/glassbox_baseline.json` may only shrink. So may the counts of undocumented `pub` types and of source files without a `//!` header, in `crates/xtask/doc_baseline.json` (`cargo xtask verify-docs`; keep new comments short and about why).
  - **No stale comments:** Update comments in the same commit whenever behavior or invariants change.

## Definition of Done
- Tests pass locally.
- No lint/typecheck errors.
- Clear changelog/notes in PR description or CHANGELOG if you use one.
- Any new behavior has tests and minimal docs.
