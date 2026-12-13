# End-to-end wiring audit (Claude, started 2026-12-03)

Owner request: check that the repository is not only wired but logically sound, from one end to the
other: every part has a caller, inputs, outputs and the support it needs.

This is an offline source audit. It is not a live qualification and nothing here was run against the
game client. Entries are appended as the audit proceeds; corrections are new entries.

Owned path for this audit: this file. Source fixes are committed separately, one concern each.

## Method and limits

- Rust reachability: a name-based scan of `crates/` and `MaelstromNavigation/` at `60cb5517`, with
  comments, strings and `#[cfg(test)]` items removed. Roots are the declared binaries and files with
  exported (`no_mangle`) symbols. Shared names create extra edges, so the scan **under-reports**
  unwired code: "unreachable" is a strong signal, "reachable" is not proof of a live caller.
- Pipe commands: string search for each command name in tracked source. A sender that builds command
  names at run time or passes them through from a user would not be seen.
- Neither scan judges logic. Logic checks are recorded per path below.

## E-001 — Rust modules no entry point reaches

241 non-test modules, 202 reached, 36 with public items not reached (about 7,155 of 166,647 lines).
Largest:

| Module | Lines |
|---|---|
| `crates/maelstrom-core/src/card_instance_tracker.rs` | 851 |
| `crates/maelstrom-fallback/src/pet_dance.rs` | 713 |
| `crates/maelstrom-reflex/src/reflex_coordinator.rs` | 579 |
| `crates/maelstrom-reflex/src/replay_ring.rs` | 544 |
| `crates/maelstrom-core/src/classic_ml.rs` | 501 |
| `crates/maelstrom-platform/src/combat_fusion.rs` | 358 |
| `crates/maelstrom-core/src/subsystem.rs` | 267 |
| `crates/maelstrom-core/src/pack_store.rs` | 243 |
| `crates/maelstrom-core/src/rubric_frame.rs` | 218 |
| `crates/maelstrom-reflex/src/audio_reflex.rs` | 194 |
| `crates/maelstrom-reflex/src/optical_flow.rs` | 186 |

The rest are each under 165 lines: waypoint feedback, state hash, causal DAG, WAD reader, bazaar bot,
calibration, gameplay pause clock, SIMD HDC, trace context, keybind import, pane signature, session
lifecycle, kinetic bus, telemetry oracle, navigation planner/world/qualification/location/prompt,
audio capture, IPC and binary bus, encounter reactions, player controller, reflex `lib.rs`.

Status: open. Each needs a decision: wire to a caller, keep as a tested library, or retire.

## E-002 — Deck pipe commands and who sends them

131 commands are advertised and all 131 have a handler.

| Sent by | Commands |
|---|---|
| Non-test source | 45 |
| Tests only | 41 |
| Documents or data files only | 15 |
| Nothing found | 30 |

So 86 commands have a handler but no sender found in non-test source. Generic pass-through clients may
reach some of them by hand.

## E-003 — Paths with a handler but no operator or runtime caller

| Path | Finding | Status |
|---|---|---|
| `ll-hook-reset` | The only thing that clears the Escape hard-stop and takeover latches (owner decision 2026-12-02). Only tests send it: no Studio, C# or runner control does. | closed in `7ab82568`: Studio has a button that sends it (see E-011 for when hooks are installed) |
| `fn-request-eval`, `w101-fetch-quest-plan-step`, `w101-fetch-quest-reset`, `w101-parse-quest-intent`, `w101-detect-quest-arrow` | The fetch-quest planner and its executor check run only from tests. | open |
| `data-subscribe`, `data-poll-subscriber`, `data-unsubscribe` | No non-test subscriber. | open |
| Resident vitals | The resident data server gets vitals when `evaluate-sensors` is requested, or from `data-ingest-adapter-snapshot` (tests only). No background sampler was found on this path. | open, to confirm |
| `actuate-manifest-action`, `actuate-relative-look`, `steer-relative-look` | Only tests send them. | open, expected until live qualification |

## E-004 — C# and Python

C#: of 662 non-test files declaring types, a name-based walk from the `Main` methods did not reach 90.
Projects with top-level statements (`MaelstromBot.Server`, `DevTools/FunctionalTestRunner`) and the
sample plugin are false positives of that rule.

One chain was confirmed by search: nothing outside tests constructs or calls
`W101AccountScheduleRunner`. It is the caller of `W101WholeGameConductor`, which is the only non-test
caller found for `W101AutopilotOperation` and `W101DailyCircuitOperation`. So the C# daily circuit,
autopilot and whole-game conductor have no route from the application. `AGENTS.md` names
`W101AccountScheduleRunner` as one of the two permitted schedulers. Status: closed later. `dc7f434a`
added the deck command that runs it and `cbcfb57f` added `--cli account-schedule` as its sender (E-013,
E-021). Not started on a connected host.

Python: of 195 top-level tools, 76 are named by no non-test code or configuration; 69 of those are
documented manual tools. Named only by their own tests: `audit_combat_turn_receipts.py`,
`build_dodge_exploration_pack.py`, `check_capability_inventory.py`, `loop_timing_report.py`,
`model_event_decoding.py`, `sorcery_stones_special_model.py`, `w101_resources.py`.

## E-005 — Logic trace: standalone runner live loop

Path: `maelstrom-runner` (feature `w101-builtin`, no `--dry-run`) → `run_legacy_w101_cli` →
`PlatformRuntimeRunner::tick` → `AutonomousGameEngine::step` → native actuator.

| ID | Finding | Status |
|---|---|---|
| E-005a | No input lease was taken before native dispatch, so the runner could drive a client alongside the resident host. | fixed in `a9ca8e8e` (`--data-dir` plus byte-0 lease); Rust gate passed |
| E-005b | `run_runner_session` passes `verified = true` as a literal on every tick. The focus supervisor's runaway watchdog counts unverified cycles, so it cannot trigger; the supervisor's verification gate always passes. | fixed in `c871d007` (verified now needs a captured frame and no recovery hold) plus Claude's follow-up: mouse movement no longer counts toward the watchdog. `cli_session.rs` still passes `true`; `tick` still gates it |
| E-005c | The loop supplies no pose, hazards, pips, hand, player or enemies, so pose-driven steering has no input there. | open |
| E-005d | With a hand read from pixels, the runner invents 4 pips, a Fire wizard, one Storm enemy with 1000 health, and card school, cost and damage. Combat choices then rest on made-up inputs; only the health and mana gauges gate them. | fixed in `db848882`: no invented combat data, so no turn is planned until a host supplies it (E-006) |
| E-005e | The actuator's default does not require the window to be foreground, no low-level hooks are installed on this path, and there is no countdown; Escape is polled and the focus supervisor runs. | fixed in `22cee340` (foreground required by default, hooks and a 3 s countdown on the live path) plus Claude's follow-up (prompt mode honours the Escape latch). `ca2534f2` ignores key and button releases and lets a brief mouse move pause and resume in NORMAL mode. Open: movement lasting 400 ms or more reaches the focus supervisor's takeover and stays paused. Offline tests only |
| E-005f | Route hops record `arrival_error_units: 0.0` and `succeeded: true` as training samples without measuring arrival error. | fixed in `c871d007` plus follow-up (poses from other zones are not measured). Limits: the error is against the hand-authored hop vector in the game pack, not a surveyed arrival point, and the runner loop supplies no pose (E-005c), so it records no samples |

## E-006 — Owner decision on combat with missing data (2026-12-03)

Owner: avoid combat if able, but do not flee because of a momentary data loss; a reading that was
full three seconds ago, with no visible damage since, can be tracked and deduced.

Landed as `db848882`; Rust gate passed. The first attempt failed the gate on one platform test that
expected a pixel-only duel to commit a turn; it now expects no plan from pixels alone and a commit
only when a host supplies the combat data.

- A health or mana reading carries for up to 5 s so an ongoing duel can still be planned. It is
  dropped once the engine spends a turn, the window loses focus or the mouse is taken over.
- Flee judges observed health only. A possibly fight-starting interact still needs a direct reading.
- E-005d: the runner no longer invents pips, wizard or enemy from pixel-read cards, so that path
  plans no turn until real combat data is supplied.

Limit: damage that happens while the gauge is hidden is not detected; the 5 s bound is the only guard.
Not carried over at `db848882`: the C# autopilot and the Rust `quest_combat_autopilot` tick.
Gemini's `440441dd` then made both ticks hold on unread vitals. Its C# hub gave a reading no age, so a
single old reading counted indefinitely; Claude's follow-up stamps each gauge and expires it after 5 s.

## E-007 — Full gate on `60cb5517`

`python tools/local_gate.py --head --full` passed, on a throwaway checkout of HEAD:

| Check | Result |
|---|---|
| Rust tests | passed |
| .NET tests | 5842 passed, 3 skipped, 0 failed |
| Python tests | 1405 run, OK, 15 skipped |
| Board, claim evidence, response format, text encoding | passed |

Not covered by this gate: the node and toolkit CI jobs, and anything live. Passing tests do not
contradict E-001 to E-005: unwired code is tested in isolation.

## E-008 — Pipe fields sent against fields read

41 sender sites with literal command objects, covering 28 commands. For 23 of those commands the
handler reads its fields inline and could be compared: no sender puts a field on a command that the
handler does not read (the one hit is a C# result object in `MaelstromCli`, not a request). Not
compared: `evaluate-sensors`, `host-tick`, `leaf-execute-sequence`, `preflight-window`,
`recording-env-import`, and senders that build commands dynamically. Missing optional fields were not
judged.

## E-009 — Progression chain still fills unread vitals with full

Found while reviewing `440441dd`; read from source, no test run.

- `W101ProgressionConductorOperation` falls back to `1.0` for health and mana when neither facts nor the
  hub supply them. Its `awaiting_owner_vitals` flag covers only a character switch, so a gauge that was
  never read reaches the supervisor as full.
- Its pose request treats `vitalsKnown` the same way, and `ProgressionStepDispatcher`'s dungeon step
  reads both ratios with a `1.0` default.
- `ProgressionContext` in Rust takes plain numbers, so the autopilot tick substitutes `1.0` for the
  supervisor and gates the resulting engage actions afterwards.

Status: fixed in Gemini's `0dc87452` for new engagements: both Rust conductors take optional ratios
and hold mob pulls, sigil entry and dungeon encounters; the C# chain reads gauges with the 5 s limit
(the expiry lives in C#, not in Rust). Claude's follow-up makes a dungeon vitals hold wait and retry
instead of ending the run. Related .NET tests (339) and `maelstrom-w101` tests (379) passed.

Still open: once a duel is already running, `ProgressionSupervisor` and the dungeon conductor still
issue a combat turn with unread vitals, and the C# battle step does not hold; the Rust engine and
autopilot do. Decide after PIPELINE P-6 shows whether the gauges are drawn during card selection.

## E-010 — Resident data service keeps vitals with no age limit

Found while tracing the data service; read from source, no test run.

- A full adapter snapshot that carries no `observed_vitals` leaves the previous reading in
  `ResourcesDomainState` while the context moves on.
- The fetch-quest planner and `fn-request-eval` with `use_resident_context` check only that the
  vitals belong to the same window, so the old reading satisfies preconditions indefinitely.
- Proposed: ignore resident vitals that lag the newest context observation by more than 5 s.

Status: fixed with E-011. The fetch-quest executor test now ends with a later frame carrying no gauges
and expects both the planner and the executor to treat the vitals as lost. Gemini's `afd78691` then
closed the no-newer-frame case: the resident hosts (`--serve-pipe`, `--serve-pipe-once`, `--run-host`)
inject a monotonic clock and a reading expires 5 s after it was received. Offline tests only. Limit:
when providers are merged, a field kept from a sibling slot (at most 2 s older) shares the newer
reading's stamp.

## E-011 — `--with-ll-hooks` never fed the host's latches

Found while reviewing Gemini's `7ab82568`, which closed E-003 with a Studio latch display and an
explicit reset button. The defect is older than that commit.

- `--serve-pipe` and `--run-host` started `LlHookThreadGuard`, which wrote to a state it created itself.
  Dispatch paths check `RustJobDeckHost`'s own `ll_hook_state`. Nothing connected the two, so physical
  Escape and user takeover did not block the host, and `ll-hook-status` reported clear latches.
- Fixed: `RustJobDeckHost::attach_ll_hooks` installs the hooks onto the host's latches; both runners use
  it. `ll-hook-status` reports `hooks_attached`, and Studio shows when no hooks are installed. Studio also
  drops its last latch reading after a failed query or a boss-key stop. The mouse hook now reads
  `MSLLHOOKSTRUCT`, the structure `WH_MOUSE_LL` passes.
- Tested offline: attachment shares the host's state and is reported. Physical Escape and mouse input have
  not been tried (PIPELINE P-8).

Still open: without `--with-ll-hooks` no hooks are installed, and no script or app path in the repository
passes the flag. A takeover latch clears only through the explicit reset; there is no auto-resume here.

## E-012 — Unrecognised zone names were read as The Commons

Found while testing the route-arrival follow-up to `c871d007`: a pose in an invented zone was measured,
because `resolve_canonical_zone` returned The Commons for any name it did not list. `set_current_zone`,
the teleport gatekeeper and the quest route synthesizer all took that answer. Fixed: the resolver returns
nothing for an unlisted name and callers keep the name as given. `maelstrom-w101` and
`maelstrom-platform` tests passed offline.

Still open: the list covers few zones; names such as PetPavilion now pass through unchanged, and nothing
checks that a passed-through name exists.

Update: Gemini's `2a6925b3` lists more zones, returns no hop distance for an unlisted one and refuses to
mark a location with unread mana. Claude's follow-up removes hop distances for Haunted Cave, Dark Cave
and the dorm, which neither the starter repertoire nor the pack topology connects. The remaining
distances are hand-set lower bounds, not read from the pack; the outer worlds' value is not sourced from
it either. `maelstrom-w101` tests passed.

## E-013 — A running account schedule could not be stopped

Found reviewing `dc7f434a`, which wired `account-schedule` into the C# deck (E-004). The command ran
on the deck's single request thread until the whole schedule ended, so stop, pause and status could not
be received; stop and pause did not reach it, and cancelling the schedule did not cancel the operation
it had submitted. Fixed: it starts in the background; stop, pause, drain and disposal cancel it, and
cancellation reaches the submitted operation; connect and disconnect wait for it; status reports
`running` and `lastError`. Tested offline at the runner level; starting it on a connected host has not
been tried.


## E-014 — Onboard attach could pass without checking identity

Found while reviewing Gemini's `4a74a922` (ADAPTER-STALE-PIN), whose digest enforcement reads as claimed
in `verify_target_identity`, `preflight-window` and attach with a resolved window.

- With no resolved window, a Play-mode attach still completed with `live_ready` true, and a caller's
  `expected_build_fingerprint` or `expected_image_sha256` was silently ignored. The same digest was also
  ignored against an unpinned (`auto`) manifest with a window.
- Fixed: all three are now hard blocks. Offline tests with a mock process probe; platform tests passed.
- Open: `AdapterManifest::pin_build_fingerprint` in `maelstrom-core` still produces a 16-hex pin and
  `pin_manifest_from_executable` overwrites it with the full digest (the core file had uncommitted changes).

## E-015 — Logic trace: resident Rust host

Path: `--serve-pipe` / `--run-host` → `serve_resident_named_pipe_loop` or `run_bounded_tick` →
`RustJobDeckHost::handle_command` → actuator.

| ID | Finding | Status |
|---|---|---|
| E-015a | `actuate-relative-look`, and `steer-relative-look` through it, did not read the Escape or takeover latches. | fixed in `b70cce3a` |
| E-015b | Live `actuate-manifest-action` and `leaf-execute-sequence` required only that the manifest pin was not `auto`; the target process was never compared with it. Live relative look read no manifest. | fixed in `b70cce3a`: all three check the target process against the pack's pin at dispatch, then read the latches again; live relative look now needs a workspace. A plain-label pin carries no digest, so it checks only that the process can be sampled |
| E-015c | The multi-view agreement in `run_bounded_tick` labels both of its views `frame_live` and derives both from the same tick, so agreement says nothing independent. Stage timings are the constant 500 µs, not measurements. Nothing was found that gates dispatch on either. | open |
| E-015d | Operation IDs `step-N` and `tick-N` restart at 1 with each host process and append to the earlier journal of the same ID. | open |

Tested offline with an unsampleable window and set latches; no live dispatch was run.

## E-016 — Logic trace: C# application entry and job deck

Path: `Program.Main` → CLI, harness router or home form → `JobDeckHost` (pipe or in-process) →
scheduler.

| ID | Finding | Status |
|---|---|---|
| E-016a | The deck `actuate` command is handled before the shared gates. Live actuation ignored an explicit pause or stop and the read-only combat watch. | fixed in `d11192a9`; a queued or running actuation also stops dispatching once halted |
| E-016b | `step` and `start` cleared the pause and stop latches before checking for a replayed request ID. | fixed in `38dcc82f` |
| E-016c | `account-schedule` is reachable only over the deck pipe: no sender was found in non-test source (E-004). | closed in `cbcfb57f` (E-021) |
| E-016d | Live `actuate` has a bound transport only when the host was launched with `--live-input`, and that transport sends keys but no mouse input. | noted |

85 related .NET tests passed. No live actuation was run.

## E-017 — Logic trace: data service

Paths: `data-ingest-adapter-snapshot` / runner `publish_tick` → `MaelstromDataServer` → topic
subscribers; C# `JobDeckHost` → Rust bridge → `data-service`.

| ID | Finding | Status |
|---|---|---|
| E-017a | `ResourcesDomainState` defaults to health 1.0, mana 1.0, school Fire, level 1, and `publish_tick` leaves a gauge at its previous value when unread. A subscriber reading those fields sees values nobody observed; only `observed_vitals` says unknown. | open: `data_service.rs` is in `maelstrom-core`, which had uncommitted changes |
| E-017b | `LoopbackBroadcastServer` is bound only by tests, and the runner's data server has no other outside reader found. | open, wiring gap against the owner's broadcast goal |
| E-017c | The resident observation endpoint receives Context updates only: no resources, actions or governance. | open, same goal |
| E-017d | The C# deck does feed its Rust bridge from UI tree snapshots; its facts are labelled `offline-rust-runtime`. | noted |

Read from source; no test was added for this trace.

## Remaining

The three traces named earlier are done as source reviews of their command and dispatch paths. Not
traced command by command: the other resident host and deck commands. Open items above are unfixed.

## E-018 — Follow-ups to E-015c and E-015d, and unrecorded onboarding

Gemini's `52d66c22`: restarted hosts resume operation numbering past earlier journals, a reused ID is
refused, and tick timings come from an injected clock. E-015d is closed. E-015c is partly closed: timings
are measured when the clock is injected and zero otherwise, and the multi-view check no longer agrees
with itself, but its two labels name different things, so it can only report Unknown.

Codex's `ONBOARD-AUDIT-RESTART` record (`9aa86038`, in its own worktree): with a damaged audit chain,
`onboard-start` and `onboard-stop` reported success without recording anything. Fixed: an append failure
is a hard block with the reason; start records before it switches target or opens capture; stop still
releases and verifies cleanup. Tested offline with a corrupted log; platform tests passed.

## E-019 — Screen OCR could confirm itself in the multi-view check

Gemini's `69c6b874` compared the frame's `hud.prompt_text` with the resident `active_ui_prompt`, labelled
as a UI-tree view. The host's screen sensors publish that same OCR text into the resident prompt, and the
merged context does not record which provider wrote it. Fixed: the data store keeps a separate UI-tree
prompt that only a provider reporting UI tree nodes can set, never `rust-host-sensors:*`, and the check
reads that. Offline tests only; no shipped provider was shown to report such a prompt live, so expect
Unknown until one does.

The rest of the commit read as claimed: empty journals are marked interrupted, and a killed child process
leaves its operation interrupted and its input lease refused. A torn journal is only listed as damaged and
left unchanged, not reconciled; Studio does not display that list.

## E-020 — Observation endpoint served resource defaults and stale dispatch authority

Gemini's `ac781eeb` closed E-017c: the sibling pipe now serves context, resources, actions and governance,
with boot snapshots withheld until a domain changes. But a changed resources domain carried every boot
default with it (full health and mana, Fire, level 1), and some lease releases and input latches published
no governance change, so `may_dispatch` could stay true. Fixed: resource fields still at their default and
the legacy vital ratios are omitted (`observed_vitals` is the measured reading), the resident loop corrects
published authority after each command, and replayed context never reports `may_dispatch`.

Limits: a latch set while no command arrives shows only with the next one; a real value equal to a default is
also omitted; context frames still carry actions and governance as they stood. E-017a (the core defaults)
and E-017b remain open. Offline tests only.

## E-021 — A live account schedule could start under an operator pause or stop

Gemini's `cbcfb57f` gives E-016c a sender: `--cli account-schedule` and `account-schedule-status` over the
deck pipe. Option bounds, the observe-only clamp and cancellation by pause or stop read as claimed. But the
host did not check the pause or stop latch at start, so a new schedule with actions enabled was accepted
while the operator halt was still in force. Fixed: it is refused until the deck is started again. 89
related .NET tests and the format check passed; offline only.

## E-022 — A crash while reserving a request ID could cross two requests

Gemini's `84b66ba5` answers Codex's retry findings: an existing journal is no longer met with "allocate a
fresh ID", and a caller `request_id` replays a finished result or demands reconciliation. Those read as
claimed. But the binding was written before its operation had any directory, and a restarted host derives
the next operation number from directories. After a crash in between, the next request received the same
operation ID, and the first request would then read that journal as its own success. Fixed: the operation
directory is created before the binding. Covered by an offline test; platform tests passed (212 library).

## E-023 — The loopback broadcast kept a live context after it was cleared

Gemini's `aedd9ab2` wires E-017b: an opt-in `--broadcast-port`, refused for non-loopback addresses, with
resource boot defaults withheld. Those read as claimed. But a newer context without an observation identity
(replayed or cleared) was skipped, so consumers kept receiving the earlier live observation. Fixed: the
mirror withdraws it. The two copies of the resource-default filter are now one. Platform tests and the
GlassBox check passed; offline only.

Limit: the resident observations topic store may still hold an old context after it is cleared. A slow
broadcast client can delay the worker by the per-read 500 ms timeout.

## E-024 — A restarted Studio would reuse step request IDs

Gemini's `2aa02fd1` adds caller-key retry helpers, accepts `requestId`, keeps the resident pipe server
alive after a client drops, and shows journal counts in Studio. Those read as claimed. But Studio built
keys from a counter that restarts at 1, while the host keeps bindings: a later session's first step would
be answered with an earlier session's result. Fixed: each key carries a random nonce. The Python
`lookup_request` helper sent a command the .NET deck host does not have; removed. 43 IDE tests, 16 Python
tests, formatting and GlassBox passed; offline only.

Limits: the subject says the keys are wired into shipped clients, but `step_host_pipe_once` and
`call_deck_step_with_retry` have no caller outside tests. A reconciliation hold keeps its key until Studio
restarts; there is no operator acknowledgement.

## E-025 — The resident bridge snapshot labelled old observations fresh

Gemini's `43648636` versions the resident host's read-only replies and projects observed zone, combat and
position to `maelstrom-bridge`. The projection and its target and replay refusals read as claimed. But the
host marked every alias `fresh` whatever its age (the bridge client checks the timestamp itself, the raw
reply did not), and a cleared resident context did not withdraw the projection. Fixed: live runners inject
a wall clock and the host withholds observations older than 2 s or stamped in the future; a context without
an identity projects nothing. Platform and bridge tests and GlassBox passed; offline only.

## E-026 — A refused retry discarded an unconfirmed Studio step key

Gemini's `e801c27f` saves the pending step key before sending, reloads it after a restart and adds step and
acknowledge controls. Those read as claimed where a journal is bound. But any refusal cleared the key, so a
lost reply followed by a retry refused for an unrelated reason (a paused host) dropped it, and the next step
could repeat the effect. Fixed: such a refusal keeps the key under a reconciliation hold. 42 IDE library
tests plus 3 more and GlassBox passed; offline only.

Gemini's `0396b32a` (Codex `MIXED-TARGET-CONTEXT`) read as claimed; no change.

Limit: the key is saved only once a data folder is set. The preview app starts without one, and the shell
pane's own step button never binds it.


## E-027 — The snapshot loopback server answered refused queries with every domain

Gemini's `5968f9aa` withdraws a cleared context from the current epoch's `topics-latest` and shortens the
loopback read budget to about 50 ms; both read as claimed. But on the snapshot server a stalled or
newline-less query became an empty command and received the full latest snapshot, and
`domains:<garbage>` widened to every domain. Both are now refused. The server is bound only by tests today.

Limit: clients are served one at a time, so several stalled ones still add up. Whether `resources` and
`actions` are withdrawn on disconnect was not checked.

## E-028 — Two new offline commands ignored arguments they did not understand

Gemini's `dedd5042` (knowledge query) and `954bf4b9` (fixture manifest check) add Rust runner
commands. The query dropped a misspelled or valueless filter, so a search meant for one uncertainty
level returned unfiltered claims; the fixture check ignored extra arguments, so a pass could cover
only the first of two manifests. Both now refuse. The fixture test's traversal and self-reference
cases would also have failed with those guards removed, because the files did not exist or had the
wrong size; the cases now use real files and assert the reason, and add a junction escape and a
duplicate target. The offline observer pack's manifest hashes CRLF bytes that nothing pinned;
`.gitattributes` pins them now. Offline only.

## E-029 — Potion proposal planner read a zero limit as unlimited and did not bound large ones

Gemini's `0a78db7b` adds a Rust Potion Motion solver. `find_best_moves` copied the Python tool's
`max_displacement or ...`, so a limit of zero searched every shift, and the unsigned limit was cast
to `i32` unchecked: large values wrapped negative or set a search of billions of shifts. Zero now
yields nothing and larger limits clamp to the line length, as the C# planner does. The shared fixture
test now also fails if its assertions are skipped. The solver has no production caller. Offline only.
