# Claude live R&D handling guide (stand-in for Codex)

Written 2026-11-25 by Claude. A working guide for myself, not an authorization record. It does not extend anyone's authority; where it
says what I may do, the source is the owner's message in chat and the documents cited below. It is a draft until the coordinator
registers a claim for it (`docs/coordination/claims.json` has none yet).

## 1. Authority and scope

- **What the owner said (2026-11-25, chat):** Codex is out of credits for 24 hours; I take over as the live R&D model against the current
  W101 client session; the wizard is in Idle. That is a hand-over of the role. It names no operation, no duration and no stop condition.
- **Standing rules that still apply (both governing documents agree):** one input owner, cancellation, user takeover, cleanup
  verification, bounded work, evidence-backed outcomes, never interrupt the owner's play, installed game files read-only, no unattended
  background mutation (`AGENTS.md` "Runtime boundaries"; `docs/OWNER_CLIENT_AUTHORIZATION_20261123.md` "What still stands").
- **Red lines (owner, 2026-11-23):** no coordinate-injection teleport, no speed hack, no fly hack, nothing the server would flag. Every
  proposed client mutation is classified client-local or server-authoritative first; movement, speed and coordinates are server-authoritative.
- **Unreconciled conflict:** `AGENTS.md` still carries the broader 2026-11-10 restrictions (UI-only default, network manipulation
  excluded). The 2026-11-23 owner statement narrows them and says the owner must confirm the AGENTS.md wording. Until that is done I work
  to the stricter common ground: a live run needs a named scope from the owner in chat (section 5), and I do not use anything the red lines
  or AGENTS.md exclude (crafted or replayed packets, traffic rewriting, auth/session manipulation).
- **Not mine:** the build slot, `claims.json`, the central board, pushing, merging, installs. The coordinator owns them. Other agents'
  uncommitted files are never reset, cleaned or committed by me.

## 2. State of the world at hand-over (read-only checks, 2026-11-25, midday local)

| Item | Finding | How checked |
| --- | --- | --- |
| Client | One `WizardGraphicalClient`, PID 65248, handle 2083523356, start ticks 639312185970514328, started 10:49 today | `--cli windows`, Windows process list |
| Client build | SHA-256 `12fe6958c6b4b993856bdadca1a631263666d57c561d373c748360e43c92b960`, file written 2026-11-24 20:03 | hash of the installed exe |
| Build standing | **Owner-accepted, NOT reviewed.** Last reviewed build is `818dbe66...`. Per project memory this build stays Degraded with memory telemetry off until the Ghidra diff and the hypothesis ledger clear (472 open hypotheses) | `w101_ui_tree.py` constants, W101-FALLBACK-AUDIT-01 |
| Hook signatures in the installed file | root and scratch patterns each match once, entry bytes match, regions do not overlap. A file pre-screen only: the loaded image and the meaning of the matched code are not checked | `tools/w101_hook_signature_scan.py` (first run on a real file) |
| Pins | `w101_ui_tree.py`, `w101_pose_reader.py`, `w101_combat_reader.py`, `w101_duel_reader.py`, `w101_zone_reader.py`, `w101_ui_common.py` on disk equal the constants in the C# source. The Release exe (built 10:52 today) is newer than all of them | sha256 of files vs source constants |
| Input guard | `session-locks\game-input.lock` holds `0` (clear); no recovery warning present; no Maelstrom process running | file read, process list |
| Foreground | **Not Wizard101.** The owner's browser is in front, so the owner is using the PC | `--cli windows` |
| Last live operation | 2026-11-24 00:23 local, on build `818dbe66`. **No Maelstrom operation has ever run against `12fe6958`.** | `--cli status` |
| CLI binary | Release `ProjectMaelstrom.exe` runs: `help`, `windows`, `status` exited 0 | run, outputs in the session scratchpad |

## 3. Review of Codex's work

What I checked is the documents and the receipts that are readable from the repo and the data root. I did not re-run Codex's tests, so none
of the test totals below (for example 4,621 native tests) is re-verified by me.

**Solid**
- A disciplined live pattern: exact target identity (handle, PID, start ticks, image hash), one scheduler lease, visible countdown, input
  release verified, native Idle re-verified by a separate read, receipts per operation, fresh output path, stop file. I will reuse it as is.
- Honest failure handling in the write-ups: runs that stopped before any input (Wizard101 behind another window, frame-admission
  rejections) are recorded as such, with zero dispatched inputs.
- Pins and fail-closed checks around the helpers (an observer file change blocked a run on 2026-11-22 and was reported, not bypassed).

**Not proven, or needs care**
1. **Nothing carries over to build `12fe6958`.** Every live result is on `818dbe66` or older (`d410a246`). Each reader and layout
   qualification must be treated as unqualified on the new build.
2. **Combat and the battle adapter are unqualified.** Codex's own 2026-11-23 report says the native host lacks a qualified live Battle
   adapter and the offline replays admit no live cast or standalone entry. The Twoface's Lair visit ended with the deck-evidence capture and
   an Idle check; no fight was started.
3. **Passive feed capture produced no combat fields.** 97 TCP data packets, 30,159 contiguous bytes, no recognizable frame marker; the
   decoder was only exercised on synthetic messages. Message IDs are archive-derived, pending live wire evidence.
4. **Automatic foreground activation is unqualified** (`--activate-when-quiet`: no activation receipt in two live attempts).
5. **Capture can lie after a window change.** In the deck-evidence run the capture showed a stale Idle image while the UI tree said Idle;
   Codex maximized the window to force a refresh and left it maximized. Treat the UI tree and a fresh frame as separate witnesses and
   require them to agree before acting.
6. **Evidence is not reproducible from the repo.** The numbers cite files under `.local/`, which is git-ignored. The two newest result
   documents (`W101-FEED-OWNER-LIVE-01.md`, `W101-LIVE-BATTLE-VISIT-01.md`) are untracked, and `CODEX_WORK.md` has uncommitted edits.
7. **Receipts mark read-only operations `writesGame: true`.** That is accurate: the UI-tree hook writes a small hook into client memory
   and restores it (`RootScope`). So "observation" here still means a scoped client-memory write, and on an unreviewed build I treat it
   as a deliberate step, not a free read.
8. **The activity log is stale.** `CODEX_WORK.md`'s last dated entry is 2026-11-22 even though live work continued on 2026-11-23.
9. **Authority provenance is unsettled** (section 1): the governing documents disagree, and the owner has asked for reconciliation.

## 4. Operating the CLI

### 4.1 Invocation
- Binary: `F:\Modlists\AutoWizard101\ProjectMaelstrom\ProjectMaelstrom\bin\Release\net9.0-windows10.0.22621.0\ProjectMaelstrom.exe`
  (never kill a running Maelstrom process; a running one locks the Release outputs, then use Debug). Do not build; the coordinator owns it.
- It is a GUI executable: launch hidden and wait, then read the report.

```powershell
$p = Start-Process -FilePath $exe -ArgumentList @('--cli','windows','--output',$out) -WindowStyle Hidden -PassThru -Wait; $p.ExitCode
```

- `--output <new-report.json>` is required, must be a new file in an existing folder. Exit codes: 0 completed, 2 run not completed,
  3 cancelled, 1 command or setup error. Reports can carry window titles; do not paste titles of unrelated windows into shared notes.
- Identity flags for client commands: `--workspace <repo> --window <handle> --process-id <pid> --started-utc-ticks <ticks>`, taken fresh
  from `windows`, or `--auto-attach-w101` (only `module-observe` and `idle-cycle`). Handles change; re-read before every run.
- Not CLI commands, despite the project's docs: `--check-hash`, `--verify-ui`, `--verify-settings`, `--verify-memory`, `--update-hash`,
  `--identify-current-player` exist as library code but are not in the CLI command list. My manual equivalents: hash the installed exe and
  compare with the allowlists in `W101BuildHashCheck.cs` / `w101_ui_tree.py`; `tools/w101_hook_signature_scan.py <exe>`; `windows`.

### 4.2 Command tiers

| Tier | Commands | Touches the client? | Opt-in flags (each run) |
| --- | --- | --- | --- |
| 0. No client | `help`, `windows`, `status`, `patch-history` | No (window metadata, receipts, install snapshot) | none |
| 1. Observe | `wizwalker-check`, `wizwalker-watch`, `ui-tree-watch`, `facts-watch`, `module-observe`, `manual-capture` (overlay, never dispatches input) | Scoped hook, restored; no input (`manual-capture`: capture overlay) | `--enable-client-observation`; also `--enable-ui-tree` for `ui-tree-watch`, `facts-watch`, `module-observe` (the parser rejects `--enable-ui-tree` on the others) |
| 2. Input | `idle-cycle`, `navigation-probe`, `navigation-visit`, `interact-once`, `quest-conversation`, `quest-journal`, `character-*`, `world-gate-*`, `travel-card`, `fairgrounds-visit` | Yes: keys and clicks under the lease (`quest-journal`: not read in detail) | `--enable-client-observation`, `--enable-module-actions`, and `--enable-ui-tree` for every one of them except `quest-journal`; `quest-conversation` instead needs `--enable-quest-actions --selection <json>` |
| Recovery | `recover-input` | Clears a recorded input-guard warning | read its help text first |
| Not reviewed | `mcp` | unknown | I have not read what it starts; do not run it |

Screen-only capture (no hook) is available through `--record-w101-encounter ... --screen-only` or `--loading-only`, which the headless
document describes as the way to record pixels on a patched client while its adapter is under review.

### 4.3 Pre-flight (every live run)
1. Owner's scope for this run is in chat: target, operation, maximum duration, what counts as done, who may touch the keyboard.
2. `windows`: exactly one W101 client; handle, PID and start ticks match the scope; note whether it is foreground. Tier 2 additionally
   needs W101 foreground and quiet input. If the owner is using another window I wait or ask; I do not take focus.
3. Client SHA-256 against the allowlist; on `12fe6958` say aloud that it is owner-accepted, unreviewed and Degraded.
4. `status`: no active operation and no recovery warning; `game-input.lock` reads `0`.
5. Pins: the six helper files match the constants in the exe's source (re-hash; they change during other agents' edits).
6. Fresh output path under the scratchpad or `.local/claude-runs/<date>-<name>/`; a stop file path ready (`--stop-file`).
7. State the classification: tier, whether it writes client memory, red-line check, cleanup that proves success.

### 4.4 During a run
- One process at a time; no second controller, capture job, model or build. No polling loops: wait for exit.
- A visible countdown precedes any input. Loading, focus loss and mouse movement pause dispatch; explicit stop and the stop file are
  never auto-cleared; user takeover wins. I never work around a refusal (pin mismatch, frame admission, ambiguity); I report it.
- A dispatch is not an outcome. Success needs an independent read: a fresh tree plus a fresh frame that agree.

### 4.5 After a run
- Exit code, receipt state, `CleanupConfirmed`/`HookRestored`, dispatched-input count, `game-input.lock` back to `0`, native Idle re-verified
  by a separate read, no stray processes. If cleanup is unverified, stop input and ask the owner; `recover-input` only with their say-so.
- Write the report block from `WORKER_MANUAL.md` with numerator, denominator and conditions. Keep raw receipts under `.local/` and name the
  paths, noting that `.local` is not versioned.

## 5. Proposed sequence for the new build (each step needs the owner's go in chat)

0. **Done:** tier-0 reads, file hash, signature pre-screen, pin check (section 2). No input sent, no process touched.
1. **`module-observe --auto-attach-w101`** (tier 1: installs and restores the root hook once, then one capture and local OCR, no input).
   First contact between Maelstrom and `12fe6958`; the worker's signature checks fail closed before any write if the patch moved the hook.
   Needs the owner to say go because it writes a hook into an unreviewed build. Expected: `observed`, `HookRestored: true`.
2. **`ui-tree-watch` with pose context**, 15 to 60 seconds, still no input. Compares the tree against `818dbe66` readings for changed
   layout or offsets. Anything that disagrees becomes a hypothesis in `tools/w101_hypothesis_ledger.py`, not an accepted fact.
3. **Hypothesis investigation (offline, no client):** start with the 41 changed `GameClient` methods, since they bear on the memory-telemetry
   offsets. This is the path that can move the build from owner-accepted toward reviewed.
4. **Tier 2 only after 1 and 2 are clean and the owner is present:** `idle-cycle --cycle-mode idle` first (verify or enter Idle), nothing
   with movement, quests, combat, purchases, snacks, restart or Crown Shop.

## 6. Hard stops

Stop and report, do not retry or work around, on: more than one candidate window or any change of PID or start ticks; pin or hash mismatch;
recovery warning or non-zero input guard; loading or disconnect; unexpected foreground change or owner activity; a refused frame
admission; unverified cleanup; anything that would need coordinate, speed or movement-state mutation; anything that would send data to
a server. I do not feed snacks, restart the client, change volume, touch the Crown Shop, or run anything unattended in the background.

## 7. Run log

### 2026-11-25 - step 1, `module-observe --auto-attach-w101` on build `12fe6958` (owner said "Yes, go" in chat; scope: this one run, no input)

- **Command:** `--cli module-observe --auto-attach-w101 --workspace <repo> --enable-client-observation --enable-ui-tree --stop-file <path> --output <new>`;
  report `.local/claude-runs/20261125-module-observe-12fe6958/module-observe.json` (not versioned); operation `3378314a8ede40429b3231627fccbc69`
  under `%LOCALAPPDATA%\Maelstrom\operations\`.
- **Result:** exit 0, receipt state `Completed`, about 3 s. Attached to PID 65248, start ticks 639312185970514328, image hash `12fe6958...`.
  `inputCount: 0`, `cleanupConfirmed: true`, `HookRestored: true`, 2 tree samples, 0 tree failures, 5 loading samples, `Loading: false`.
- **What it read:** tree states `nativeIdle: true`, `interactionPrompt: true` ("Mini Game Sigil"), no menu or dialogue; quest objective text
  "Defeat Morganthe in Shadow Palace". The independent window capture (2544 x 1372, local Windows OCR) classified the scene as `NativeIdle`
  with `wizard101.fairgrounds.prompt-visible`, so tree and pixels agree. Frame age 107 ms, tree age 955 ms.
- **After:** `game-input.lock` still `0`, no Maelstrom process left, client still responding, no recovery warning.
- **What this does and does not show:** the worker's signature checks and the root hook work on the patched client, and the basic UI-tree
  fields (Idle, prompt, objective) read. The report itself says `liveQualified: false`, `actionReady: false`. Not shown: any offset or layout
  for pose, combat, resources or memory telemetry (none were requested), movement, or input. The build stays owner-accepted, unreviewed.
- **Window note:** the client window was 2544 x 1372 here; Codex's last runs recorded 2560 x 1440 with the window maximized. Layout-dependent
  readers (OCR crops, control rectangles) must be re-checked at this size.

### 2026-11-25 - step 2, `ui-tree-watch --include-pose-context --duration-seconds 15` on build `12fe6958` (owner: "if its running without foreground interference, just run it")

- **Pre-flight (all passed):** one client, PID 65248, hash `12fe6958...`, six pins matched, input guard `0`, no Maelstrom process, handle and start ticks
  matched `windows`. The foreground window was another application (OpenCode), not Wizard101.
- **Result:** exit 0, receipt `Completed`, 18 s wall, `DurationMs` 17250. 15 tree samples, 60 loading samples, 0 tree failures, `HookRestored: true`,
  `CleanupConfirmed: true`, "no game inputs sent". Report `.local/claude-runs/20261125-ui-tree-pose-12fe6958/ui-tree-pose.json` (not versioned);
  operation `1660b2f779bf469980cafd1c7e9404f2`. States stable: `nativeIdle`, `interactionPrompt` ("Mini Game Sigil"), no menu, dialogue or loading.
- **Pose candidate (layout `archived-wizwalker-actor-body`):** position (-8, -1756, -227.8985), yaw 0, identical in all 8 moving-window samples (the
  character did not move). Zone candidate `Khrysalis/KR_Z00_Hub` (the Bastion hub). Body height 157.61, scale 1.0.
- **Cross-build evidence:** Codex's 818dbe66-era Bastion readings in `W101-LIVE-BATTLE-VISIT-01.md` have Z = -227.89850 and Y between about -1762 and
  -1871 near the sigils. The new Z agrees to four decimals and Y sits in the same range, in the same zone. That makes it likely the actor-body
  layout still reads the same fields after the patch. It is consistent evidence, not qualification.
- **Still unqualified, as the report says:** `LiveQualified: false`, `MovementAuthorized: false`, `atomicityVerified: false`, `contextQualified: false`;
  wizard ownership is `unknown` (`owner-profile-unreviewed`), so the reading is "an actor at this spot", not yet "the owner's wizard". No combat, resource,
  or quest context was requested. Build remains owner-accepted, unreviewed.
- **Foreground changed during the run:** just before the run the foreground was OpenCode; after it, Wizard101. Maelstrom's observation commands do not
  activate windows and I sent no input, but I cannot prove who changed it; most likely the owner clicked the game. I treat that as a signal the owner
  may be about to play and run nothing further until told.

### 2026-11-25 - step 3, offline `GameClient` hypothesis review for build `12fe6958` (owner: "Yes, start it"; no client contact)

- **Inputs:** reviewed export `.local/old-reviewed-concat.c` and the new Ghidra export `qualified-WizardGraphicalClient.exe.c` (2026-11-25, analysis with the
  Microsoft demangler, address-table creation and switch analysis off). Scripts and outputs: `.local/claude-runs/20261125-gameclient-review/` (not versioned).
  Ledger backup before the change: `.local/hypothesis-ledger-12fe6958.before-gameclient-20261125.json`.
- **Method:** compare the 41 changed `GameClient` methods after normalizing Ghidra auto-names, addresses, variable names, casts, and the symbol and demangler
  differences that the changed analysis settings introduce. Falsification of the method itself: injected changes into otherwise identical bodies were
  all detected (field offset 49/49, integer constant 47/47, comparison 48/48, dropped statement 55/55, extra call 55/55). Callee identity: every call
  resolvable in both exports was checked against how the surrounding code moved (2,270 checked, 109 unresolvable).
- **Findings:** no struct-field offset changed in any `GameClient` method. 31 of the 41 are identical after normalization; the rest differ only by labels,
  a banner comment, address-of formatting, a function-pointer constant (`0x41762b70` = low 32 bits of `GameClient::OnQuit`, moved with it by 0xf50),
  string-relative pointer expressions, and calls into one unanchored code stretch that moved 0x10c0 while the nearest named functions moved 0xf50 and 0x5d50.
- **Ledger:** 30 hypotheses now `holds` (static equivalence modulo artifacts; not executed); 11 stay `investigating`: `ConnectFailed` (a second constant
  that is probably a code address), `AppSessionEstablished`, `CommandSendServerMessage`, `CommandSendServerProcessMessage`, `MSG_LoginComplete`
  (string-relative pointers need a disassembly-level check), and `AppCloseConnection`, `HandleReconnectTimeout`, `LoadZone`, `MSG_AddEffect`, `MSG_DeleteObject`,
  `ParseQuickChatXString` (callees in the 0x10c0 stretch, consistent with inserted code but not proven to be the same functions). None found `broken`.
- **Standing:** 442 of 472 hypotheses still block promotion. The build remains owner-accepted, unreviewed, Degraded; this review changes no allowlist.
- **Caveat on "holds":** it means the decompiled logic is the same after removing known artifacts. Callees are covered by their own hypotheses, and the
  comparison inherits any blind spot the different analysis settings created (for example, functions with switch statements decompiled without switch
  recovery).

### 2026-11-25 - step 4, offline comparison of all remaining open hypotheses for build `12fe6958` (owner: "Yes, run it"; no client contact)

- **Scripts/outputs:** `.local/claude-runs/20261125-all-review/` (`review_all.py`, `review_all4.py`, `apply_ledger.py`, JSON results). Ledger backups:
  `.local/hypothesis-ledger-12fe6958.before-all-20261125.json` and `.before-shift-fix-20261125.json`.
- **Method:** pass 4 = the GameClient normalization plus multi-line export banners, decompiler comments, whitespace before punctuation, switch-default
  labels and string-literal-vs-global call arguments; callee identity against the code-shift profile (21,452 calls checked, 611 unresolvable); a function
  could only `hold` if the new export added no string literal. Full-scale sensitivity on functions that came out identical: field offset 901/901, integer
  constant 919/919, comparison 924/924, dropped assignment 954/954, extra call 954/954, string literal in a call argument 486/735 (closed by the
  new-literal rule above). My first sensitivity run used two biased mutations (they hit declarations and comments); they were fixed and re-measured.
- **Ledger now:** 387 `holds`, 76 `investigating`, 6 `broken`, 3 `open` (functions absent from the new export: `Patcher::ProcessTransition`,
  `PetGameSiege::SetSiegeState`, `QuestInfoWindow::GetRewardInfo`). 85 of 472 still block promotion. Investigating reasons: 50 residual differing statements,
  11 from the GameClient pass, 10 new string literals (mostly empty strings and path/crypto strings that look like pointer-arithmetic artifacts), 3 callees
  outside the shift profile, 2 one-sided offset or statement-count changes.
- **Broken = real layout change, uniform +8 bytes** (line-aligned; my first set-based reading of "0x450 -> 0x460" was wrong and was corrected through the
  ledger's reopen path): `CombatantDataControl` (constructor, `UpdateHealth`), `CombatPlanningPhaseWindow::AddParticipant` / `EnablePlayers` (fields of the
  CombatantDataControl elements; the window's own fields did not move), `InventoryPageWindow::FeedPetConfirm`, `RecipeWindow::UpdatePortrait`. Consistent with
  an 8-byte insertion in a shared control base class somewhere in (0x31f, 0x408]; the exact point is not in either export.
- **Reader impact (read-only subagent mapping, every new offset a hypothesis):** `w101_combat_reader.py` participant pointer +0x760 is now +0x768 in the
  decompile; SpellCheckBox spell pointer +0x450 and grayed +0x4B8 probably moved +8; `checked` +0x404 not determinable. Not moved: Window base fields,
  QuestHelperHud fields, CombatParticipant fields (about 35 methods identical), Duel fields, ClientZone load paths. Pose (ActorBody) and zone-object layouts
  are not determinable statically, so the step-2 live pose read stays candidate evidence. `w101_duel_reader.py` image offsets are 818dbe66-only.
- **Consequence for live work (hard stop added):** do not pass `--include-combat-context` (or run any combat, battle or deck-reading operation) on `12fe6958`.
  `profile_for` maps this build to `r13-current`, so the old deimos combat offsets would run against the moved layout, guarded only by type checks.
  Combat stays off until the offsets are updated in a reviewed change and re-qualified.

### 2026-11-25 - step 5, draft combat-reader layout for `12fe6958` (owner: "Yes, draft it"; offline, not applied)

- **Where:** `docs/coordination/drafts/combat-layout-12fe6958/` (tracked; scratch copy in `.local/claude-runs/20261125-combat-layout-draft/`) (draft module, 50-line patch, tests, README). `tools/w101_combat_reader.py` is unchanged
  and still matches its native pin, so the working pose observations are unaffected.
- **Draft:** new layout `deimos-12fe6958-draft` (participant pointer 0x768; spell pointer 0x458 and grayed 0x4C0 inferred; `checked` not read), plus a
  build gate that refuses the old layout on 12fe6958 and the draft layout everywhere else, before any memory read. The 818dbe66 runtime-type variants are
  not carried over.
- **Checks:** 30/30 tests (the existing 23 against the draft, plus 7 new); the original suite still 23/23; `black` clean; three planted regressions
  (old participant pointer, old spell pointer, reading `checked`) each fail the tests.
- **Not done, needs owners:** apply the patch and update `W101CombatRuntime.FieldReaderSha256` plus rebuild (coordinator); change the hard-coded layout
  selection in `w101_ui_tree.py` (reviewed change); a paired live combat observation on 12fe6958 under explicit owner scope. Combat context stays off.
