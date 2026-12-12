# Unified HEAD duplication audit — 2026-12-05

Status: **read-only audit**. No reset, clean, force, merge, cherry-pick, build, live action, capture, input or install was performed. Tools used were `git` and `cargo xtask`. Claim: `CORE-UNIFIED-HEAD-AUDIT-01`.

## 1. What the three names mean in the checkout

| Name | What it is now | Current evidence |
|---|---|---|
| **ProjectMaelstrom** | The former C# WinForms/application tree. Removed as source at `e8d2f35d`; 241 tracked files remain under `ProjectMaelstrom/`, almost all test data that Rust still reads. | `docs/CSHARP_RETIREMENT_20261205.md`; `git ls-tree -r --name-only HEAD ProjectMaelstrom` |
| **Maelstrom** | The canonical Rust product on `maelstrom/rust-architecture-v1` at the current HEAD. | `docs/ROADMAP.md`; `crates/`; `cargo xtask gate` |
| **AutoWizard101 / `main`** | The repository name and an older product lineage. `main` is `5b5c2400 Rebrand Project Maelstrom to Aaroneous Automation Suite`; it is 1417 commits behind the working branch and has no unique commits ahead. | `git rev-list --left-right --count maelstrom/rust-architecture-v1...main` |

Conclusion: there are **not three active codebases to merge**. There is one git object database with one canonical Rust line, one stale legacy line, and historical data retained for replay/evidence. The task is to stop treating old branches and unmanaged snapshots as live alternatives.

## 2. Worktree inventory

`git worktree list --porcelain` reports:

| Worktree | Branch / HEAD | Uncommitted work | Disposition |
|---|---|---|---|
| `F:/Modlists/AutoWizard101` | `maelstrom/rust-architecture-v1` @ `c85fd93e` | 5033 unstaged diff lines, 897 staged lines, 23 untracked paths | Canonical working tree; needs owner-by-owner integration |
| `.local/encounter-holdout-gate` | `maelstrom/encounter-holdout-gate` @ `688a2f9d` | none | Active branch with 61 unique commits; must be triaged, not deleted |
| `.local/rust-flow-20261202/resident-delivery` | `maelstrom/resident-observation-reads` @ `bc2fc5ab` | none | Clean historical branch/worktree; likely already superseded |
| `.local/watermark-main-integration` | `maelstrom/watermark-main-integration` @ `13ac1e8c` | none | Clean historical integration branch |
| Temp gate worktree `maelstrom-gate-17840...` | detached @ `72343fb3` | none | Gate artifact; prune after verification |
| Temp gate worktree `maelstrom-gate-nivuag60` | detached @ `c635d62e` | none | Marked prunable; prune after verification |

Two **unmanaged snapshots** outside git are also repeated in the qualification record:

- `C:/Users/aarog/.codex/worktrees/quest-potion-integration/AutoWizard101` — 60,940 files, **no `.git` entry**, and `AGENTS.md`, `Cargo.toml` and `README.md` differ from current HEAD. This is a copied evidence environment, not a branch; never merge from it as source.
- `C:/Users/aarog/.codex/worktrees/battle-turn-replay/AutoWizard101` — exists but appears empty of files; treat as a stale directory.

The Aaroneous and devtools directories under `C:/Users/aarog/.codex/worktrees/` are separate repositories and remain reference-only per `docs/ADR_MAELSTROM_INDEPENDENT.md`.

## 3. Branch duplication

There are 10 local branches with commits not present on `maelstrom/rust-architecture-v1`:

| Branch | Unique commits | Patch status |
|---|---:|---|
| `maelstrom/encounter-holdout-gate` | 61 | Large evidence line: encounter promotion grading, healing-weight holdouts, pack rejection/restoration, cross-game identity/recovery. 184 commits behind; needs deliberate merge/cherry-pick review. |
| `codex/native-queue-checkpoint-review` | 1 | Native shared queue recovery and receipts; not in HEAD. |
| `codex/typed-inventory-obs-01-checkpoint` | 1 | Typed inventory observation checkpoint; not in HEAD. |
| `maelstrom/docs-current-state` | 1 | Entry-point alignment docs; not in HEAD. |
| `maelstrom/fairgrounds-round-receipts` | 1 | "local gate snapshot"; likely a checkpoint, not a feature. |
| `maelstrom/gate-affected-parity` | 1 | `git cherry` reports `-`, i.e. the patch is **already in HEAD**. Safe to retire after confirming with its owner. |
| `maelstrom/nav-host-parity` | 1 | C# host parity over saved waypoints; C# was removed, so decide port or retire. |
| `maelstrom/observed-pip-pressure` | 1 | Live enemy pip readings in combat decisions; not in HEAD. |
| `maelstrom/replay-scorecard` | 1 | Offline replay scorecard validator; Rust scorecard now exists, so likely superseded. |
| `maelstrom/solo-battle-rescue` | 1 | Solo battle acquisition at verified planning hand; not in HEAD. |

All other local branches have zero unique commits and are simply behind HEAD. `main` likewise has zero unique commits relative to the working branch.

**Committed duplication risk:** `encounter-holdout-gate` is the only branch with substantial unique work. Its 61 commits include test/result artifacts that may duplicate current result docs; merge by patch review, not by wholesale overwrite. `gate-affected-parity` is a confirmed duplicate and can be formally retired.

## 4. Uncommitted duplication in the canonical working tree

- **Staged (897 lines, 5 files):** `crates/maelstrom-ide/src/bin/maelstrom-rust-preview.rs`, `crates/maelstrom-ide/src/lib.rs`, crates/maelstrom-ide/src/round_table.rs, `crates/maelstrom-ide/tests/phase4_ide.rs`, docs/coordination/results/RUST-STUDIO-ROUND-TABLE-01.md. This is one Studio lane's work and must be committed or returned by its owner.
- **Unstaged (5033 lines):** broad cross-crate modifications, mostly Rust source and coordination docs. These belong to several active lanes; do not mass-format, stage or commit them.
- **Untracked (23 paths):** notable duplicates-in-waiting include crates/maelstrom-core/src/game_card.rs, crates/maelstrom-platform/src/observed_control.rs, crates/maelstrom-platform/src/menu_vlm.rs, crates/maelstrom-reflex/src/menu_controls.rs, `crates/maelstrom-registry/`, `DevTools/RepoOps/rust/`, plus qualification result docs and `games/minecraft/place-and-reacquire.json`. None has a committed counterpart on any branch (`git log --all -- <path>` returned nothing), so they are pending source, not duplicates to delete.

## 5. Duplication by product identity

- `main` retains 3,182 files under `ProjectMaelstrom/`; current HEAD retains 241, almost all test data. This is expected divergence after the C# cut-over, not work to merge back.
- Current HEAD adds 1,798 paths and deletes 3,081 relative to `main` (plus renames), reflecting the Rust product-line change. Treating `main` as a second HEAD would recreate retired C# code.
- Data under `ProjectMaelstrom/ProjectMaelstrom.Tests/TestData/` is still read by Rust replay and qualification paths; keep it, but do not treat it as C# source.

## 6. Unification plan

1. **Declare one canonical HEAD:** `maelstrom/rust-architecture-v1`. `main` and the rebrand branch are historical; do not merge them forward.
2. **Triage the 10 unique branches.** Retire `gate-affected-parity` as already-picked. For the remaining eight single-commit branches, cherry-pick or formally retire each commit with a result/claim reference. For `encounter-holdout-gate`, review its 61 commits in groups and merge/cherry-pick only evidence that is still relevant; keep its worktree until done.
3. **Integrate the staged Studio lane** as one commit by its owner; do not combine it with unrelated unstaged hunks.
4. **Assign owners to the 23 untracked paths.** Commit them under named claims or leave them clearly marked as scratch; never delete them as "duplicates".
5. **Prune only the two temporary gate worktrees** after verifying no running gate uses them. Leave the three clean linked worktrees until their branches are dispositioned.
6. **Quarantine the unmanaged copies** (`quest-potion-integration/AutoWizard101`, `battle-turn-replay/AutoWizard101`) as evidence artifacts. Record their hashes; never cherry-pick or copy source from them.
7. **Update docs** so `docs/ROADMAP.md` R1–R3 and `docs/RUST_MIGRATION_PROGRESS.md` no longer describe the C# dual-host world; this is a documentation follow-up, not a code merge.
8. **Verify after each integration** with `cargo xtask verify-board`, `cargo xtask gate --staged --auto --affected`, `cargo xtask verify-glassbox`, and `cargo xtask gate --audit`.

Do not reset, clean, force, mass-stage or merge whole branches in a shared checkout with other agents' work.

## What this evidence does not prove

This is a static git and filesystem inventory at the current HEAD. It does not prove that the unique patches still apply cleanly, that branch evidence is valid against current code, that untracked source is complete, or that retiring any branch is safe. No git history was rewritten and no other agent's work was modified.
