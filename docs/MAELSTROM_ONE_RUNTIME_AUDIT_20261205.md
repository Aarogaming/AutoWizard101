# Audit: what stands between this repository and one Maelstrom runtime

Claude, 2026-12-05. Static reading of the source at commit `49c4fb0d`; line numbers refer to it.
Nothing was built, run or tested for this audit (builds were on hold for a disk cleanup). It is not a
live qualification and grants no live authority. It extends
[PROP-RESIDENT-RUNTIME-01](coordination/drafts/PROP-RESIDENT-RUNTIME-01.md), which is still
`proposed`; some of that draft's facts date from `4ec444bd` and are updated below.

## Verdict

There are two runtimes that can each own the game: the C# app and the Rust host. They share a wire
protocol and a lock *format*, but not a lock *location*, a scheduler, a job journal or a data store.
Unifying is mostly a matter of choosing one owner for each of those and making the other a client.

## What runs today

| Entry point | Language | Owns |
| --- | --- | --- |
| `ProjectMaelstrom` app, tray, CLI, `--deck-host` | C# (about 119k tracked lines, plus 69k of tests) | scheduler, input lease, `MaelstromDataHub`, the packaged product |
| `maelstrom-runner` (`--run-host`, `--serve-pipe`, live runs, MCP) | Rust | its own scheduler, input lease, `DataService`, MCP |
| `maelstrom-ffi` (57 imports in `MaelstromRustBridge.cs`) | Rust inside the C# process | calculations, and publish/snapshot into a Rust data store in that process |
| `maelstrom-bridge`, `maelstrom-rust-preview` | Rust | pipe client; Studio preview (optional in the package) |
| Python under `tools/` | Python | W101 readers, wizwalker workers, `pyautogui` activities; 16 C# files mention Python or `.py` (a text match, not 16 verified launch sites) |
| `MaelstromBot.Server`, `MaelstromToolkit`, `HandoffTray`, `Installer`, `DevTools/*`, `Plugins/*` | C# | separate programs, not examined here |

`scripts/build_desktop.ps1` publishes the C# app with Python and FFmpeg, and builds
`maelstrom-ffi` and `maelstrom-platform`. `maelstrom-runner` is not shipped (an earlier decision
awaiting the owner).

## Blockers, most serious first

### 1. The two input leases do not interlock by default
- C# always locks `%LOCALAPPDATA%\Maelstrom\session-locks\game-input.lock`
  (`GameInputLease.cs:33`).
- Rust locks `game-input.lock` in whatever directory it is given: the resident host uses its data
  root (`deck_pipe_server.rs:2900`), live runs use `--data-dir` (`runner_main.rs`).
- No file under `crates/` names `session-locks`.

So unless someone passes that exact directory to Rust, a C# routine and a Rust host can both hold
"the" input lease and drive one client. The file protocol matches; the path does not.
**Fix:** one function in Rust returns the per-user lease directory, every Rust acquisition uses it,
and the data root stops deciding it. Test: C# holds the lease, Rust acquisition fails, and the
reverse. **Until then, do not run both for live testing.**

**Update 2026-12-05, partly fixed.** Live `maelstrom-runner` runs now take the per-user lease
(`user_input_lease.rs`) as well as the `--data-dir` lease. Checked offline against a locally built
C# assembly from 2026-11-28: while the C# lease class held the lock, `--probe-user-lease` failed;
while the probe held it, the C# class was refused; each acquired it after the other let go. The live
run path itself was not executed. **The resident host's `lease-acquire` still locks only its data
root** (`deck_pipe_server.rs`, which carries Codex's claimed uncommitted work), so do not run a C#
routine beside a Rust host for live testing.

### 2. Two schedulers that cannot see each other
- C# holds `<root>\operations\scheduler.lock` (`OperationScheduler.cs:70`); Rust holds
  `<root>\scheduler.lock` (`operation_scheduler.rs`). Different files, so both can run on one root.
- C# journals are a directory, `operations\<id>\journal\`; Rust journals are a file,
  `operations\<id>\journal.jsonl`. Restart reconciliation on one side does not read the other's.

**Fix:** decide that the Rust scheduler is the owner, give it the C# lock path first (mutual
exclusion), then a reader for C# journals so unfinished work is reconciled once.

### 3. More than one source of truth
- C# keeps `MaelstromDataHub`; the Rust host keeps its `DataService`; the FFI bridge feeds a store
  inside the C# process.
- Updated since the draft: the Rust host now ingests adapter snapshots
  (`deck_pipe_server.rs:5789`) and `runner_main.rs` can start the loopback topic broadcast.
- `mcp_host.rs` still has no reference to the data service, so MCP clients do not read it.

**Fix:** collectors publish only to the resident Rust service; MCP, Studio, FFI callers and C# read
from it. Codex has registry and persistence work for this service outside this checkout; merge that
before adding to it.

### 4. Several input and capture implementations
- Input: Rust `safe_input_actuator.rs`; C# `DodgeInputPulse`, `PetDanceMenuInput`,
  `HomeMovementRun`, and `PlayerController` (`PostMessage`, used by the legacy bot forms, which does
  take the C# lease); Python `activity_runtime.py` through `pyautogui`.
- Capture: Rust `wgc_capture.rs`, `frame_ring.rs` and GDI in `lib.rs`; C# `WindowObserver.cs`.

**Fix:** one actuator and one capture service in the resident host; everything else sends requests.
I did not check that every C# and Python sender takes the lease; that sweep is required first.

### 5. Python is still on live paths
W101 reading and hooking, wizwalker workers and legacy activities are Python, started from C#.
Several Rust readers exist but build `12fe6958` stays `Degraded` and the client memory readers are
not retirable yet.

### 6. The reviewed code and the working tree differ
50 files in core, platform, reflex and W101 carried uncommitted changes from other agents tonight,
and `target/` has been deleted by the cleanup. Any live candidate must be built from a named commit.

## Order of work

| Step | Work | Done when | Live needed |
| --- | --- | --- | --- |
| 0 | Land or set aside the uncommitted runtime changes; full gate on one commit | gate passes on `HEAD`, runner rebuilt from it | no |
| 1 | One input lease directory for both runtimes | cross-runtime refusal test passes both ways | no |
| 2 | One scheduler lock, then C# journal reconciliation | two hosts on one root cannot both start; an interrupted C# job is reported once | no |
| 3 | Sweep every input sender and capture path; each takes the lease or is removed | listed, with a check that fails on a new unlisted sender | no |
| 4 | One data service: MCP and C# read it; `MaelstromDataHub` becomes a client | same fact, same revision from pipe, MCP and FFI consumers | offline replay, then a read-only live check |
| 5 | Move capabilities one at a time behind the resident host, comparing outputs, then delete the C# or Python path | per-capability receipts match | yes, one at a time |
| 6 | Cut over input ownership and packaging to the Rust host | owner approval; installer ships it; rollback proven | yes |

Steps 1 to 3 are small, offline and safety-relevant, and do not require the cut-over.

## Decisions that are the owner's
- Approving PROP-RESIDENT-RUNTIME-01 as the target design.
- Shipping `maelstrom-runner` in the desktop package.
- Moving the input lease from the C# host to Rust (step 6).

## Not covered
Runtime behaviour of any path; the contents of uncommitted work and of Codex's isolated checkouts;
`MaelstromNavigation`, `integrations/node-red` and the side programs; whether each of the Rust
host's pipe commands matches its C# counterpart.

## Addendum: offline readiness of commit `3b4d41f9`

Run after the audit above, once builds resumed. Offline only; no game, window or input.

| Check | Result |
| --- | --- |
| `cargo xtask gate --head --full` | passed: rust, dotnet, python, abi, board, claims, response, packs, encoding |
| Release `maelstrom-runner` from a clean checkout | built |
| `--status`, `--diagnose-pipes`, `--list-mcp-tools` | ran; no active Maelstrom pipes |
| `--probe-lease <temp dir>` | acquired and released |
| `--qualify-pack --slug all` (offline) | dodge and minecraft 6 steps passed, 2 skipped; w101 7 passed, 1 skipped |
| `--dry-run --ticks 3`, default features | refused: the legacy W101 runner flags need `--features w101-builtin` |
| the same with `--features w101-builtin` | completed, actuator clean; the cycles printed reported `SupervisorPaused`, which I did not investigate |

For live work:

- Build the runner with `cargo build --release -p maelstrom-platform --features w101-builtin --bin
  maelstrom-runner`. A plain build of the package alone lacks the live W101 loop.
  `target\release\maelstrom-runner.exe` on this PC is now that variant, from `3b4d41f9`.
- At `3b4d41f9` a live runner interlocks with the C# app only if `--data-dir` is
  `%LOCALAPPDATA%\Maelstrom\session-locks`. Later builds take that lease themselves (blocker 1
  update); the resident host does not yet.
- Passing these checks qualifies nothing in a game.
