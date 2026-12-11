# Conversation harvest — owner threads against the code (2026-12-11)

**Status** — Offline review. No code changed and nothing tested live. "Code present" below means
a file names the idea at HEAD `7ea904c0`; it does not mean the idea is wired, called or
qualified. Proposal IDs marked **new** are candidates for the
[Proposed Changes register](../PROPOSED_CHANGES.md). Another agent's register edit was in
progress when this was written, so the rows join the register once that edit is committed.
Everything else extends an entry that already exists.

## Why this exists

The owner asked for every agent's chats to be mined for things that were discussed but never
taken to full depth, so a repeated idea extends its existing proposal instead of being
reinvented. This file is the evidence behind that: which chats were read, what each thread asked
for, where the code stands, and the next test. The register keeps only the summary.

## Sources read

| Source | Where it lives | What was read |
| --- | --- | --- |
| Claude, this project | `~/.claude/projects/F--Modlists-AutoWizard101/*.jsonl` (2 sessions) | All 530 owner messages, filtered from hook and system text |
| Codex | `~/.codex/sessions/**` (`.jsonl` and `.jsonl.zst`) whose `session_meta.cwd` is this repo: 741 sessions | 210 unique owner messages after de-duplication; agent replies not yet read |
| OpenCode | `~/.local/share/opencode/opencode.db`, root sessions whose directory is this repo | 251 unique owner messages; subagent prompts excluded |
| Gemini / Antigravity | `~/.gemini/antigravity/brain/*/.system_generated/logs/transcript.jsonl` (102 brains) | 1,794 unique `USER_EXPLICIT` requests; only keyword-scanned so far (see Saturation) |

All stores were opened read-only. The extraction scripts were scratch tools and are not part of
the repository.

## How to read the tables

Each row gives the owner's ask in short paraphrase with its source chat, the repository reality,
the surviving proposal and one observable acceptance test. The **analogy** column names the
established discipline that already solved the same problem, because the owner reasons best from
those (Studio 5000, robotics, film, flight software) and because a borrowed design comes with
known failure modes.

## 1. Gaps: asked for more than once, no code at HEAD

| Thread (source) | Repository reality | Analogy | Proposal and acceptance test |
| --- | --- | --- | --- |
| **Executive override, `--force-card 'X'`** — "I'd rather have a CLI command work like --force-card than oneshots"; "the only reason the system should stop is to fix itself, or because ... the user stopping, pausing, or changing the executive action via a --force-card command" (Claude) | No `force_card` anywhere. The closest is the host's `run-card` trial verb (`deck_pipe_server.rs`, `handle_run_card_trial`), which runs once and ends | A Studio 5000 **I/O force**: visible on the HMI, logged, survives scans until removed, and never bypasses the safety circuit | **new `PROP-EXECUTIVE-OVERRIDE-01`**. A force replaces the executive's chosen card with one named card until it is cleared, shows on the receipt and overlay, and still passes lease, takeover and hard-stop. Test: force a card, restart the host, check the force persists and is reported; press the hard stop and check it wins over the force; clear it and check normal arbitration resumes on the next tick |
| **Takeover becomes teaching, and the system asks for help** — "if it doesn't detect any input again, it should try to softly regain control ... treat it as a 'user guiding' circumstance" (Claude); "guided learning, the system does the setup, the user performs" and "play WITH the player" (Codex); "Take me to your farm ... record it from a reference point ... attach it to the profile" (Codex) | Auto-resume after 3 s of quiet exists (`dispatch_supervisor.rs`, `executive_state.rs`). Nothing records the owner's inputs during a takeover as a labelled demonstration, and nothing lets the system ask the player for a demonstration | Robot **teach pendant** and kinesthetic teaching; a driving instructor's dual controls; Tesla shadow mode | **new `PROP-GUIDED-TAKEOVER-01`**. Part A: inputs and frames between takeover and quiet-resume are stored as a demonstration tagged with the card and intent it interrupted, and resume starts from the observed state, not the interrupted step. Part B: a card may raise a bounded `AssistRequest` ("take me to your farm"); the recorded route binds to the wizard profile relative to a named anchor. Test: replay a recorded takeover; the demonstration carries the interrupted card ID, and resume picks the routine node that matches the post-takeover screen |
| **"See a screen, know what's going on, pick up where it left off"** (Claude); "frame recovery even if it's not what the system expected" (OpenCode); the high-score screen that repeatedly stalled Diego and Doug | No screen-to-routine re-entry. Pieces exist: `MenuGraphSpec` in `engine_profiler.rs`, `ui_transaction.rs`, routine graphs | SFC **step re-entry on warm restart** with retentive tags; GPS re-routing from wherever the car actually is | **new `PROP-SCREEN-REENTRY-01`**. Classify the current screen against the menu graph and minigame wrapper states, map it to a routine-graph node, and resume from that node with a receipt naming the match and its confidence. Test: start a minigame routine from each of the shared wrapper screens (instructions, playing, high score, reward) in replay; each run reaches the routine's end state without restarting from the top |
| **Self-check on summon** — "Maelstrom would do the --check-hash --verify-memory --verify-ui --identify-current-player and --update-hash commands to run when Maelstrom is started. It has to build its own context and validate its environment on summons"; "those commands were intended to be game-facing" (Claude) | The pieces exist separately: `build_diff.rs` (differential `--update-hash`), `client_preflight.rs` (PE signature pre-screen), the onboarding FSM, `calibration_restore.rs`. No single summon sequence runs them in order and refuses to arm until it passes | Aircraft **pre-flight checklist**; PLC **first-scan bit** (`S:FS`); POST at boot | **new `PROP-SUMMON-SELFCHECK-01`**. On attach: hash, build diff, memory layout check, UI-tree check, wizard identity, then seed the Calibrate tally (handed to Codex in `CORE-CALIBRATION-RESTORE-01`). Each step writes one receipt line; Play stays disarmed until all pass, Observe runs regardless. Test: a known build passes every step; a changed build routes unchanged items through and lists the new ones as hypotheses; an unreadable build stays in Observe with the failing step named |
| **W101 3×3 sector map** — "break the display into a 3x3 grid ... navigation 2,4,5,6,8; games 2,5,8; menu and teleport 9,2,5,8; health, mana, energy, potions 7; quest 8; social and TEAM UP 3" (Codex) | Implemented in the retired C# app: the fixture `.local/archive/2026-11/*/TestData/Capture/capture_sector_parity_v1.json` holds the nine sectors and seven activity profiles at three window sizes. **No Rust code or W101 pack data carries it**; it was lost in the port | Foveated vision; a **region of interest** set per task, as in machine-vision inspection cells | **new `PROP-SECTOR-PROFILES-01`**. Move the profiles into the W101 pack as data (owner-supplied game fact, provenance noted) and let `delta_vision` and the reduced-capture path read only an activity's sectors. Test: the three archived window sizes reproduce the archived rectangles exactly; a Resources-only read touches sector 7 alone |
| **Recordings as layered commits** — "treat our data like a repository ... we don't want losses, we want layers ... like how they did visual effects in really old movies"; each recording must carry build hash, timestamp, resolution and UI scale (Codex) | `recording_env.rs` stores width and dpi; `replay_index.rs`, `.mpck` and `multiview_agreement.rs` exist. No step overlays two recordings of the same activity, fills a missing field from a matching one, and records which layer supplied each value | **Optical compositing**: each pass stays on its own element and the composite records which plate each pixel came from; git's content-addressed history | **new `PROP-RECORDING-LAYERS-01`**. Merge two recordings of one activity into a composite whose every field names its source layer; never overwrite, only add. Test: merge one recording that lacks UI scale with one that has it; the composite has the scale, cites the second recording, and both originals are byte-unchanged |
| **On-screen start/pause/stop controller** — "the overlay controller already works and was built, we just have to reimplement it ... manual control capture mode" (OpenCode) | The overlay window and tactical glass exist (`overlay_window.rs`, `PROP-TACTICAL-GLASS-01`); no start, pause or stop controls in Rust. The C# controller was retired | An **HMI faceplate** on an operator panel | Extends `PROP-TACTICAL-GLASS-01`. Test: clicking pause latches an explicit pause exactly as the pause hotkey does, and the click itself is excluded from takeover detection |
| **Safe Harbor (fail-active)** — never idle in hostile territory; disengage, go home, verify idle (Gemini via Claude and Codex) | Specified in `docs/coordination/results/W101-SAFE-HARBOR-BINDING-REVIEW-01.md`; `goap.rs` has `SafeZone`. No runtime binding | Automated driving's **minimal risk condition** | Extends that review; no new ID. Test from the review stands: a failed routine on a road ends in a verified safe zone, never mid-street |
| **Queryable boss and enemy codex** — "a built out database we can query and update on-demand"; boss cheats from the wiki (Codex) | `external_prior.rs` and `knowledge_tables.rs` hold priors; no boss-keyed table answering "what does this boss do and when" | A **scouting report** | Extends `PROP-DECISION-CONTEXT-01`. Test: a combat card asks for one boss by name and receives cheats, school and HP, each with its source and trust level, or an explicit "unknown" |

## 1a. Code that contradicts the owner's resume doctrine

The owner's most repeated complaint across the Claude, Codex and OpenCode chats is that
Maelstrom gives up instead of waiting: "didn't have focus, so waited until focus returned, then
verified and passed successfully. what's so damn hard about waiting!" and "it didn't resume when
foreground was given back" (Codex); "pause control functions if it detects mouse movement, then
resume when it doesn't detect movement for 3 seconds or more" (OpenCode). `AGENTS.md` adopted this:
in NORMAL mode, focus loss and mouse movement pause dispatch and resume automatically after quiet,
a countdown and re-verification. `DispatchSupervisor` implements that, including a 60 s
wait-for-focus budget (`dispatch_supervisor.rs`, `implicit_pause` and `observe`). Three callers
bypass it by setting the explicit latch, which by design never clears without an operator:

| Path | What happens | Doctrine says |
| --- | --- | --- |
| `crates/maelstrom-platform/src/focus_supervisor.rs`, `step`, the `ImmediateSafeStop` arm (about line 626) | Focus lost for longer than the 750 ms snap grace calls `explicit_pause` | Implicit `FocusLost` pause; latch only after the 60 s wait budget |
| Same file, user-takeover branch (about line 496) | 400 ms of mouse activity calls `explicit_pause` | Implicit `MouseActivity` pause; resume after 3 s quiet and the countdown |
| `crates/maelstrom-platform/src/deck_pipe_server.rs` tick gate (about line 12861) | A low-level-hook human takeover calls `explicit_pause` | Same as above. The Escape hard stop correctly calls `stop` and stays latched |

Not changed here: `deck_pipe_server.rs` carries another worker's uncommitted edits, and the fix
touches a safety surface that needs its own tests. Fix: route those three paths through
`implicit_pause` with the matching trigger, keep the hard stop, the explicit `pause` command and
invalid-window halts latched, and add tests that a takeover followed by 3 s of quiet resumes after
the countdown, while focus lost past the budget still latches. The snap-back itself (pulling the
window to the front within 750 ms) is a separate owner question that was asked and never answered
in the Claude chat.

## 2. Partly built: the thread survives as a missing caller or test

| Thread (source) | Repository reality | Surviving proposal and next step |
| --- | --- | --- |
| Potion economy: play minigames to refill potions, use one on death or flee, keep three for dungeons (Codex); energy-full scheduling and min-maxing (OpenCode) | `intent_decomposer.rs`, `universal_goal.rs`, `card_stack.rs` name potion refill | `PROP-DECISION-CONTEXT-01`: one replayed loop where a low potion reserve selects a minigame and a full reserve selects the dungeon |
| Snack preference: "don't touch my snacks" people versus "that's what they're there for" people (Codex) | `pet_pavilion_orchestrator.rs` names a snack policy | `PROP-DECISION-CONTEXT-01`: the policy is a profile field the ranker reads, with both settings in a test |
| Wizard-aware combat: crit, resist and gear shift the play; `Inspect Current Wizard --full` (Codex) | Stats appear across `data_service.rs` and `combat_turn_evaluator.rs`; the coach does not yet take a profile | Combat proposals in C1: replay one hand under two profiles and get different choices for a stated reason |
| Deck builder feeds draw odds to combat (Gemini) | `combat_turn_evaluator.rs` mentions draw probability | Same: draw odds come from the actual deck list, tested against a hand-computed hypergeometric value |
| Timer monitors: regen rates, sigil and teleport cooldowns (Gemini; the owner measured the 30 s commons/home cooldown, Codex) | Cooldowns appear in `activities.rs`, `card_stack.rs`, `data_service.rs` | Record the 30 s figure as an owner-observed fact with its source; check one card waits on the observed cooldown, not a fixed sleep |
| Locked inventory items as the sell whitelist (Gemini) | `inventory_manager.rs` names it | Test: a locked item is never offered for sale |
| Event triggers, not fixed timers — "you used fixed time far too often" (Codex, Claude) | Doctrine in `AGENTS.md`; fixed sleeps remain in places | Audit item: list fixed sleeps on actuation paths and convert each to an observed condition with a timeout |
| Natural finishes by default; `--no-limit` (Codex) | Only `mcp_host.rs` names it | `PROP-HOST-CALIBRATION-RUNNER-01`: a trial runs to the game's own end screen unless a stated budget stops it, and the receipt says which ended it |
| Resolution and UI-scale tolerance; locate buttons by area at about 125% (Codex) | `hud_scale.rs`, `adapter_sensors.rs` | Covered once `PROP-SECTOR-PROFILES-01` lands: match by sector, then refine |
| Directional weights for navigation (enemy, obstacle, road), splines, robotics smoothing (OpenCode) | `kinematics.rs` (potential fields, minimum-jerk), `look_servo.rs`, `wasd_modulator` | Built; next is a live Calibrate trial measuring the actual turn response |
| Rover-style fixed allocation, time-tagged buffers, out-of-order retrodiction (OpenCode, 2026-12-11) | `capture_clock.rs` maps capture time; no retrodiction | OpenCode is mapping this now (sessions "Map retrodiction and timestamps", "Map realtime bus primitives"); do not duplicate |

## 3. Settled — do not re-propose

Each of these came up again in a later chat; the answer is already in the code, so a repeat
should cite the file and add only a new test.

| Repeated idea | Where it is |
| --- | --- |
| Borrow-checker capability tokens, `Unverified` → `Trusted` | `crates/maelstrom-core/src/capability_token.rs` |
| Evidence checker: released claims need a note and committed paths | `crates/xtask/src/claim_checks.rs` (run by the gate) |
| Data service as the master registry; modules self-declare | `REGISTRY` entries, `module_registries.rs`, the unused-module ratchet in `data_server.rs` |
| Differential `--update-hash` (Explore, Hypothesis, Discover, Investigate, Learn, Refine) | `crates/maelstrom-platform/src/build_diff.rs` |
| Prediction matrix, skill versus luck | `crates/maelstrom-core/src/prediction_ledger.rs` |
| OCR readers that earn trust against memory or UI-tree truth | `crates/maelstrom-core/src/reader_scorecard.rs` |
| Delta-first ingestion, tile masks | `crates/maelstrom-core/src/delta_vision.rs` |
| One universal lexicon that games map onto | `PROP-NATIVE-LEXICON-01` (built offline) |
| Minecraft achievements as measurable intent | `PROP-MC-ACHIEVEMENT-OPERATIONS-01` |
| Calibrate auto-graduation after three passes | `onboard_packet.rs` (`PROMOTE_AFTER_PASSES`), `calibration_restore.rs` |
| Minigame plugin DLL analysis | `crates/maelstrom-w101/src/autonomous_game_engine.rs` and the minigame bridge |

## 4. Owner decisions recorded in chats that the rules do not yet reflect

These are not agent decisions. They are listed so the owner can rule once.

| Owner words | Current rule | Status |
| --- | --- | --- |
| The Escape hard stop "should auto-clear" (Claude, Minecraft session); "I wrote the rules, I can change them" (OpenCode) | `AGENTS.md`: explicit pause, stop and the hard-stop keypress are never auto-cleared; the owner separately approved an explicit reset (`ll-hook-reset`) | Unchanged. Focus loss and mouse movement already auto-resume in NORMAL mode, which may be what was meant |
| "Can we set up auto-sign in, maybe with sign in info in an ENV?" (Codex) | Agents never enter passwords; `AGENTS.md` excludes auth and session manipulation | Not built. Restart, safe login and character select remain open pieces of the multi-wizard loop |
| A faux W101 server for consequence-free practice (OpenCode) | Declined as a derivative of the client; Minecraft single-player was adopted as the practice world | Settled by the owner's follow-up ("would just running minecraft in singleplayer more or less suffice") |

## Saturation ledger

| Source | Mined | Left |
| --- | --- | --- |
| Claude owner messages | All 530 | Claude's own replies: the follow-ups each reply offered and never got |
| Codex owner messages | All 210 unique | Codex agent replies (handoff requests, "next step" lists) |
| OpenCode owner messages | All 251 unique | Assistant replies and the 2026-12-11 rover mapping, which is still running |
| Gemini owner requests | Keyword scan of 1,794 | A full read; most are loop prompts, but 2026-09 to 2026-11 requests predate this register |
| Other repos (`D:\Aaroneous`, `aaroneous-devtools`) | Not in scope for this pass | The owner asked for these after the four chats are saturated |

Next pass: read each agent's own replies for offered follow-ups that were never taken, then finish
the Gemini read. A thread joins the register only with a repository anchor and a test.
