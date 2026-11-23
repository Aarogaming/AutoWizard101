# W101-CLIENT-ACTION-SURFACE-AUDIT-01 — launcher, idle/injection, callable action registry, data farming

2026-11-23. Owner-directed audit (read-only): "What can we do with the W101 launcher? …
can we do variable injection in the W101 live client … switch not-in-idle to in-idle …
overwriting, injecting, or simulate the button press from the backend? … turn it into a
callable action registry … do we have a section of Maelstrom dedicated to data farming the
client?"

Method: read the launcher decompile (`C:\Users\aarog\ghidra-tools\projects\qualified-Wizard101.exe.c`),
the idle handler and event bus in the client dumps, the governing boundary doc
`docs/W101_CLIENT_SIDE_EXCEPTION_20261110.md`, and the native observation/idle/MCP code.
No live client was attached, no input sent, no memory read/written, no file modified.

**What this evidence does not prove:** static decompile + source audit only. No idle
transition, event dispatch, memory write or hook was executed or verified against a running
client. "Authorized method" ≠ "functioning integration" (exception doc §26). Server-side
authority of the idle state is inferred from the "idle heartbeat" wording, not confirmed.

## 1. The W101 launcher — thin bootstrap, low control value

Decompiled artifact: `qualified-Wizard101.exe.c` (313 lines), `PatchClientLauncher`
(3 methods) + `std::_Xfsopen/_Fiopen` + `type_info`. Covered in
`docs/W101_CLIENT_DECOMPILATION_PHASE2_20261121.md` §1. It is the **32-bit patch/launch
stub**, not the gameplay client. The constructor reads `AppStart.dat`, opens
`HKEY_CURRENT_USER\Software\KingsIsle\PatchClientLauncher` (`0x80000001`), initializes three
SSO strings, then patches/launches `WizardGraphicalClient.exe`.

- **What we can do with it:** understand the launch/restart sequence (client restart is
  permitted in an authorized live session), target provenance/identity, and config
  locations (`AppStart.dat`, registry key). Useful for the restart/identity adapters.
- **Honest limit:** only 3 methods, generic `vfunction` labels (the launcher has no
  `Class::Method` profiler strings — `STRINGS_CHECKED 0`). It is **not a gameplay control
  surface**; the action-registry material lives in `WizardGraphicalClient.exe` (the 1.8 GB
  `w101-client.rep`), not here. Do not expect callable game actions from the launcher.

## 2. Idle / "variable injection" — the boundary and the three mechanisms

**Boundary correction (important):** the 2026-11-10 exception is **not read-only**. It
explicitly authorizes W101 client-side "required hooks, injection and memory reads/writes"
for reviewed integration/repair/testing (doc §19). **Excluded:** network manipulation
(crafted/replayed/injected packets, traffic rewriting, auth/session manipulation, coordinate
teleporting — §21) and on-disk game-file patching (§22). Client mutations must run under the
single scheduler/input owner, which "must cover client mutations as well as keyboard/mouse
input" (§56). Activation stays optional/disabled-by-default (§23).

**What the decompile shows idle actually is:** `SettingsWindow::OnIdleButtonClick`
(@ `140cb9540`, `missed-classes-decompiled.c:72396`) logs "starting idle heartbeat" and calls
`EventDispatcher::SendEvent(...)` with a flag payload. Idle is therefore **event-driven with
a heartbeat**, not a simple static flag — and "heartbeat" implies periodic server signaling.
Maelstrom today detects idle **visually** (`WorldBits.NativeIdleBanner`, "YOU ARE IDLE"
banner dHash) and cycles it via **UI clicks** (`W101IdleCycleOperation`: "Real clicks use the
existing tagged UI transport").

| Mechanism | Boundary status | Correctness | Wired today? |
| --- | --- | --- | --- |
| **(a) Simulate the button press / key (input dispatch)** | Authorized (input dispatch) | Best: runs the game's own `OnIdleButtonClick` → event → heartbeat → its normal server traffic | **Yes** — `W101IdleCycleOperation`, opt-in `W101PlayerEmulation` (commit `b9ce94ad`) |
| **(b) Hook/call `EventDispatcher::SendEvent` directly (client-side hook/injection)** | Authorized method (reviewed/bounded/owned) | Good: bypasses UI but still goes through game logic | **No** — expanded client-side control mode is a skeleton; no `--enable-client-control` flag exists |
| **(c) Overwrite a memory variable (raw idle-flag write)** | Authorized method under the exception | **Suspect:** idle is event/heartbeat-driven, likely server-synced; a local flag flip may not start the heartbeat and may desync client/server | **No** — same skeleton; reads only are wired |
| **(d) Craft/inject the heartbeat packet** | **Excluded** (network manipulation) | — | Never |

**Answer:** yes, idle state can be changed and memory writes are *authorized* — but the
**right** way is to drive the game's own idle path: input simulation today (already works),
a reviewed `EventDispatcher` hook tomorrow. A raw flag overwrite (c) is permitted but is the
*least correct* path because idle is a heartbeat/event, not a static bit. Packet injection
(d) is excluded. Reads/telemetry are wired (Release62, `W101BackgroundReader`, `facts-watch`);
client *mutation* paths still need the reviewed adapter + session integration in the
exception doc's §47–67 sequence before the guards can be replaced.

## 3. Callable action registry — the substrate exists, the mechanism is the gap

- The client routes actions through a pervasive internal **`EventDispatcher`** event bus:
  **277 `SendEvent` references, 229 call sites** (144 in `all-matched`, 85 in `missed-classes`)
  in the *partial* dumps. UI button clicks (`OnIdleButtonClick`, `OnExitButtonClick`,
  `PetGameBase::OnNextButtonClick`, `PetPvPCreateMatchWindow::OnCreateButtonClick`) dispatch
  through it. This is the natural callable-action substrate.
- Plus **2,241 profiler-renamed `Class::Method` functions**, debug/command handlers
  (`CommandTestSpell`, `CommandGotoDeck`, `CommandIsBackpackFull`,
  `CommandFindClientObjectInWorldByTemplateID`, `CommandTestZone`), and window-message input
  handlers (`vfunction3 == 0x201` WM_LBUTTONDOWN, etc.).
- **Limits:** dumps cover 218 classes of ~1,120 qualified (10 combat/quest classes fully).
  A complete registry needs an **event-ID → handler xref pass** against `w101-client.rep`
  (same technique as the `ResolveCombatRound` xref dump in `DECOMPILE-AUDIT-01`). "Callable"
  must mean callable through **authorized input dispatch or reviewed EventDispatcher hooks**
  — not arbitrary memory pokes or packet injection.
- **Connection to the gap audit:** this is the *content* of a W101 adapter pack. The
  *mechanism* — pack → bounded operation binding under the scheduler/owner — is the missing
  core tooling (`GAME-AGNOSTIC-GAP-AUDIT-01` G1 adapter seam, G2 executable pack contract,
  G3 binder). A decompile-derived action registry without that mechanism is just data.

## 4. Dedicated data-farming section — YES, and it is firewalled from control

| Component | Role |
| --- | --- |
| `W101BackgroundReader.cs` | Resident **memory-only** reader; single owner; publishes candidate facts; **no foreground/focus gate** (observation ≠ frontmost); re-validates HWND/PID/start-ticks/image-hash every cycle; **no input, capture, network or game-file access**; 500 ms default, 5 s max, 7200-cycle (1 h) cap |
| `W101FactsStore.cs` | Bounded fact registry, TTL, tiers exactly `Observed`/`Candidate`/`Unknown` (no "Qualified") |
| `W101FactsCycle.cs` / `W101ActivityFlags.cs` | Pinned 5 s observation cycles; gates background publication on accepted observations |
| CLI `facts-watch`, `wizwalker-watch`, `ui-tree-watch`, `module-observe` | Bounded read-only cycles under the scheduler/lease; "publishes only candidate facts. No input or actions are dispatched." Require `--enable-client-observation` each time |
| MCP `maelstrom_get_session_telemetry` + read-only facts tools | Read-only publication; mutation-class tools default-deny (`allow_mutation` gate, no current tool is mutation-class) |
| Rust bridge telemetry (Release62, installed) | Live W101 facts read; telemetry qualification, not gameplay |

This is the "one recorder, many readers" doctrine and the **Facts ≠ Authority ≠ Actions**
invariant: data farming is structurally separated from action. The CLI has
`--enable-client-observation` (reads) but **no client-control/mutation flag** — confirming
observation is wired while mutation is not.

## 5. Recommendations

1. **Idle:** keep using the authorized input-dispatch path (`W101IdleCycleOperation` /
   `W101PlayerEmulation`). Do not pursue a raw idle-flag memory write — the decompile shows
   idle is a heartbeat/event, so a flag poke is likely incorrect and risks desync.
2. **Action registry:** commission a bounded **event-ID/handler xref pass** on
   `w101-client.rep` (read-only) to map `EventDispatcher` events → handlers, producing a
   candidate W101 action catalog. Feed it into the G1/G2/G3 adapter/pack mechanism rather
   than wiring direct calls.
3. **Client mutation mode:** if hooks/injection are wanted, follow the exception doc §47–67
   sequence (reviewed adapter, explicit session config, route through the single owner,
   fake-client tests first, one bounded real operation). The guards are intentionally still
   blocking; do not bypass them.
4. **Data farming:** the dedicated layer exists and is sound; extend it via new read-only
   fact producers behind the same identity/TTL/candidate discipline, not via a second
   controller.

## 6. Evidence index

- Launcher: `qualified-Wizard101.exe.c:2,5,35,49` (PatchClientLauncher), strings
  `AppStart.dat`, `Software\KingsIsle\PatchClientLauncher`; phase-2 doc §1.
- Idle: `missed-classes-decompiled.c:72396–72470` (`SettingsWindow::OnIdleButtonClick`,
  "starting idle heartbeat", `EventDispatcher::SendEvent`); `WorldBits.cs:13`
  (`NativeIdleBanner` dHash); `FastPerceptualAdapter.cs:43–48`; `W101IdleCycleOperation.cs`
  header ("Real clicks use the existing tagged UI transport").
- Event bus: `grep -rho "EventDispatcher::[A-Za-z]*" *.c` → 277 SendEvent; call sites
  144 (all-matched) + 85 (missed-classes). Command handlers: `WizardGraphicalClient::Command*`.
- Boundary: `docs/W101_CLIENT_SIDE_EXCEPTION_20261110.md` §19 (memory writes authorized),
  §21 (network excluded), §22 (on-disk excluded), §23 (activation), §56 (owner covers
  mutations), §71–75 (guards still block; read-only toggle is a skeleton).
- Data farming: `W101BackgroundReader.cs:1–18`; `MaelstromCli.cs:31,227,265–273,449`
  (read-only commands, `--enable-client-observation`, no control flag);
  `tools/maelstrom_mcp_server.py:226–230` (`allow_mutation` default-deny).
- Recent input-emulation work: commit `b9ce94ad` (opt-in `W101PlayerEmulation` + tests).
