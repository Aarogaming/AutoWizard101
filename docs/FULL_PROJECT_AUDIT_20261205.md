# AutoWizard101 / Maelstrom: spec audit and frontier progress, 2026-12-05

Claude. Audited at `b01396f2` on `maelstrom/rust-architecture-v1`, after the C# cut-over. Offline
only: no game, window or input. Not a live qualification and grants no live authority.

## Verdict

The repository is now a Rust codebase that builds and passes CI, but it is **not yet a Rust
product**. The cut-over removed the application that did most of what the specs and the workstream
board describe, and much of that has no Rust replacement. The documents have not caught up.

| Question | Answer |
|---|---|
| Does the committed code build and pass its tests? | CI on PR #77 at `b01396f2`: rust-tests, python-tests, node-tests, supply-chain all pass |
| Full local gate on `HEAD` | `cargo xtask gate --head --full` passed at `b01396f2`: rust 311.6 s, python 59.7 s, board, claims, response, packs, encoding. `gate --audit`: 0 unstamped commits |
| Is anything in Rust qualified in a real game? | No complete game activity. Live evidence is disposable windows, headless Dodge with harness-supplied actions, and narrow observe-only legs |
| Can a user do what they could on 2026-12-04? | No. The C# app, tray, installer and most game players are gone from source (installed copies unaffected; last C# commit `ad62e004`) |
| Are the specs accurate? | No. ROADMAP, PRODUCT, the workstream board and the migration tracker still describe C# |

## Size and health

| Measure | Value |
|---|---|
| Rust | 343 files, 212,694 lines |
| Python | 412 files, 84,690 lines (152 files under `tools/tests`) |
| C# | 0 tracked files (1,117 before the cut-over) |
| Largest crates (src lines) | platform 53k, w101 51k, core 41k, fallback 11k, ide 10k, reflex 8k, xtask 8k, ffi 3k |
| GlassBox | 0 unwrap/expect, 0 undocumented unsafe, 10 ambient; 324 undocumented public types, 2 missing module headers |
| Branch | `main` is far behind: the branch is 1,415 commits ahead of `origin/main`; PR #77 is mergeable and unmerged |
| Uncommitted | about 90 paths, 66 tracked files (+2,982 / -447), oldest 2026-12-02, newest 2026-12-05 14:01 |
| Disk | `target/` is 34 GB again |

## Spec audit

### ROADMAP.md

| Item | State | Basis |
|---|---|---|
| Baseline table "Legacy C# frozen" and stages R1-R3 | **Wrong.** C# removed without the R2/R3 live gates (owner decision 2026-12-05). R1 (retire Python workers) has not happened | `docs/CSHARP_RETIREMENT_20261205.md` |
| O1.1 BuildSpec and intents for Minecraft, Dodge | Done (files present) | `games/*/build-specs.json`, `intents.json` |
| O1.2 externalize W101 tables | Partial; round-trip parity not re-verified here | catalog JSON under `games/w101` |
| O1.3 compiled `.wasm` sidecars | Not met: 7 hand-written `.wat` sidecars, no compiled `.wasm` tracked | `games/*/sidecars` |
| O1.4 platform `default = []` | Done | `crates/maelstrom-platform/Cargo.toml` |
| O2.1 closed-loop simulators | Partial by the roadmap's own note: Dodge closed loop; W101 and Minecraft open loop | ROADMAP O2.1 status |
| O2.2 `imageproc` perception suite | Not audited |  |
| O2.3 Rust scorecard | Partial: `--scorecard` exists; CI still also runs the Python scorecard | `.github/workflows/ci.yml` |
| O3.1-O3.3 Studio panes | Partly built; acceptance not verified. Round Table work uncommitted, with a held checkpoint (IDE Clippy failures recorded in its claim) | claim `RUST-STUDIO-ROUND-TABLE-01` |
| O3.4 egui refresh | Not done; `egui` 0.29 is why `paste` and `ttf-parser` need advisory exceptions | `deny.toml` |
| O4.1 xtask governance | Done | `cargo xtask check` |
| O4.2 cargo-deny, fuzz, kani in CI | Partial: cargo-deny runs since today; no kani job | `ci.yml` |
| O5 offline ML | Not audited |  |

### PRODUCT.md

Still names C# shell, C# JobDeckHost and Python as the shipped surfaces. Of the product surfaces
(Play, Overlay, Workshop, Library, Runs, Setup), the Rust side has a Studio preview, a tray module,
an overlay and a CLI; none is qualified as the user's way in. The Workshop launcher is still
Python (`tools/game_pack_workshop.py`), and `Launch Maelstrom MCP.cmd` still starts the Python MCP
server although a Rust one exists.

### Workstream board

30 workstreams: 17 `integration_pending`, 13 `backlog`, 0 `complete`. Last updated 2026-11-11
(snapshot 11-29). Evidence in CORE-TRANSITIONS, CORE-CLEANUP, W101-NAVIGATION, W101-QUESTS and
W101-ENERGY names files removed today. `claims.json`: 15 active (14 Codex, 1 local-agent), 620
released.

### Cards

The old JobDeck sources named 21 card ids; a literal search finds 4 in Rust or packs. Not found:
`w101.auto-idle`, `battle`, `character-switch`, `daily-circuit`, `fairgrounds.unified`, `farming`,
`inventory`, `menu`, `minigame.potion-motion`, `pet.cannon`, `pet.dance`, `pet.dropping`,
`pet.maze`, `potions`, `safe-harbor`, `silver-chest`. Four pack references (`w101.travel`,
`autopilot`, `interact`, `fishing`) are registered as having no source. A Rust feature may exist
under another name; no card-for-card mapping has been written.

## Frontier progress

"C#" is the size of the removed non-test code with that name. Rust presence is by module name and is
a rough guide, not feature parity.

| Frontier | Removed C# | What Rust has | Live status | Next |
|---|---|---|---|---|
| Resident host, pipe, data service | host + hub | Most mature: ~124 commands, data service, subscriptions, journals, many 12-03 pipe PASS results | Disposable-window and pipe evidence only; installed release was behind in recorded parity FAILs | Fix input-ownership gaps; rebuild and reinstall from a named commit |
| Input ownership and safety | lease, takeover | OS lease, per-user lease in live runner, LL hooks, hard stop | P-6, P-8, P-10, P-14 awaiting live | See defects below |
| Capture, OCR, audio | observers | WGC, WinRT OCR, WASAPI, sensors | Frame and OCR legs PASS; some subscriber and HUD legs failed or blocked | Live soak; DPI/layout holdout |
| W101 combat | 5.7k lines | 22 files named for combat; evaluator, orchestrator, coach | No current-build hand through terminal battle and journal advance | One bounded observe-to-verified turn |
| W101 quests | 1.2k | quest domain, planner, WASM planner sidecar; `quest_combat_autopilot` and `quest_objective_executor` have no outside caller | Offline replays only | Wire or delete the unwired two |
| W101 navigation | 5.4k | `MaelstromNavigation` and navigation modules; `navigation_conductor` unwired and being edited | Not qualified (pose, departure, corridor) | Wire conductor after its owner commits |
| Pet Dance | 8.5k | `maelstrom-fallback/pet_dance.rs` with parity test | No Rust visit | Decide: port the visit, or drop the claim |
| Conjuration / Potion Motion | 2.8k | `conjuration.rs`, `potion_motion_board.rs` (solver) | Earlier live PASSes were C#; no Rust visit | Port capture-to-action loop |
| Sorcery Stones, Choo-Choo, Hot Shots, Skull Riders | 2.9k | No module by name | None | Treat as not implemented |
| Doodle Doug, Dueling Diego | 2.7k | Mentions only; Diego has Python observer tools | None | Same |
| Gardening, fishing, bazaar, chests | ~1.3k by name | Orchestrators and catalogs | Outstanding gates open | Offline wiring, then live |
| Minecraft | n/a | Pack, adapter, save decoder, observed controls (much uncommitted) | P-34, P-35, P-36 awaiting live; arrival and sprint/sneak release untested | Codex commits its slices; run P-34-36 |
| Dodge | n/a | Closed-loop simulator, WASM sidecar | Headless movement PASS with harness actions; autonomous avoidance untested | Pixel-observed policy over repeated games |
| Studio / authoring | WinForms, Workshop window | `maelstrom-ide`; Workshop still Python | Not qualified | Make one Rust entry point the user's front door |
| Packaging / install | installer, packager | `rust_installer.rs`, `build_desktop_rust.ps1` | No shortcuts, uninstall registration, signing or clean-machine run | Finish before calling it shippable |
| Governance / toolchain | .NET gate | Rust gate, xtask, CI green, cargo-deny | n/a | Refresh stale specs |

## Unwired and orphaned code

- 18 of 57 `maelstrom-w101` modules export nothing used outside that crate or the FFI layer
  (about 9.6k lines): `audio_cue`, `catalog_provenance`, `deck_profile_manager`,
  `demonstration_pack_distiller`, `dungeon_instance_conductor`, `encounter_reactions`,
  `interaction_policy`, `inventory_manager`, `ladder_interlock_engine`,
  `minigame_and_fishing_bridge`, `navigation_conductor`, `pet_talent_calculator` (has its own
  small bin), `player_mimicry_card_synthesizer`, `progression_supervisor`, `quest_combat_autopilot`,
  `quest_objective_executor`, `reagent_and_loot_collector`, `side_activity_conductor`. Found by a
  name search, so treat each as a lead to confirm.
- `maelstrom-ffi` (3.4k lines) existed for the C# bridge and now has no consumer.
- The Python W101 readers and workers were launched from C#. I found no Rust launch of them.
- 137 Markdown files outside history, results and drafts still mention `dotnet`, `.cs` files, the
  old packager or `Maelstrom.exe`.

## Open defects recorded earlier (not re-verified today)

Ordered by safety weight. Source: `private/improvement-log.md`.

1. Resident host `lease-acquire` locks only its data root, so it and a live runner, or an installed
   C# copy, can each believe they own input. (`deck_pipe_server.rs`, claimed work)
2. `DispatchSupervisor::start` leaves implicit pause without verification, quiet or countdown, which
   conflicts with the AGENTS.md resume rule.
3. `execute_verified_leaf_step` can judge a postcondition from facts captured before dispatch.
4. End-of-run OS cleanup checks an empty key list, so it verifies nothing.
5. `watchdog-escalate` reads missing inputs as a healthy completion.
6. Installer verify/uninstall does not revalidate manifest paths (read from code, not reproduced).
7. Quest-arrow detection reports success with no observed states; nav budget too short for long
   straight paths; FFI refill ignores max displacement.

Items 1-6 sit in or near files with other agents' uncommitted changes.

## Process state

- Pipeline: 9 items `ready-for-live`, 5 `back-to-gemini` (P-13, P-17, P-21, P-24, P-38), 2
  `blocked`, 30 `no-live-test`. No new Gemini commits during today's watch.
- Client build `12fe6958` remains Degraded with memory telemetry off.
- GitHub reports 1,553 vulnerabilities on the default branch (86 critical). That is `main`, not
  this branch.

## Recommended order

1. **Land or park the uncommitted work.** It blocks most safety fixes and the oldest is three days
   old. Needs the owning agents.
2. **Close defects 1-4**, offline and small.
3. **Rewrite the specs to match reality**: ROADMAP baseline and stages, PRODUCT, the board, the
   migration tracker; mark C#-only features not implemented.
4. **Pick one vertical slice** and take it to a verified live outcome in Rust. Suggested: observe,
   one bounded action, verified result in one game, from one entry point. Breadth is currently far
   ahead of proof.
5. **Cull**: confirm the unwired modules and FFI crate, then wire or delete.
6. **Merge PR #77** so `main` stops showing the old tree and its dependency alerts.

## Second audit committed while this one was running

Another local agent committed `5bd178af`
([FULL_SPEC_PROGRESS_AUDIT_20261205.md](coordination/results/FULL_SPEC_PROGRESS_AUDIT_20261205.md),
claim `CORE-FULL-SPEC-AUDIT-01`). It agrees that spec drift and missing live proof are the main
risks, and adds two things not covered here: the D1-D7 live qualification sequence (D1, the Observe
host, marked red) and a training and tuning coverage gap.

Corrections to apply to it:

- "1,175 C# files were removed": 1,175 was the count of all files in the first removal pass; the
  tracked C# files numbered 1,117.
- O1 lists "the pure-neutral flip" as open: `maelstrom-platform` already has `default = []`.
- It calls Studio and packaging "offline-complete" and does not mention that most removed C#
  features and cards have no Rust replacement beyond the four registered pack cards.

Where its recommended order starts with the D1 Observe host, that is a good candidate for the one
vertical slice in step 4 above.

## Not covered

Line-by-line correctness of any crate; contents of uncommitted work and other agents' checkouts;
O2.2 and O5; `integrations/node-red` beyond CI; Python tool behaviour; anything live.
