# W101-CLIENT-RISK-REGISTER-01 — ban-risk register + configurable enable meter

2026-11-23. Owner-directed: "Proceed with risk registry. It should work like a configurable
enable meter, low risk would be read+capture based, where higher risk is back end injection
and hooks and such." Read-only source audit of the actual client-interaction surface,
classified by ban risk, plus the enable-meter design.

Governing authorization: `docs/OWNER_CLIENT_AUTHORIZATION_20261123.md` — the only hard red
lines are **no coordinate-injection teleport, no speed hack, no fly hack, and nothing the
server would flag as suspicious**. Client-side methods (reads, writes, hooks, injection,
event/command calls) are authorized within those lines.

**What this evidence does not prove:** static source audit only. No method was executed
against a live client; "wired" means present in source under its guards, not qualified live.
Server-authoritativeness of specific state is inferred from the decompile, not confirmed
against the server. Ban risk is reasoned from what the server can observe, not measured.

## 1. The meter scale (risk tiers)

The meter is a **per-session configurable ceiling** on client-interaction risk. A method is
eligible only if its tier ≤ the session ceiling **and** its tier safeguards pass. **R4 is a
hard floor that no ceiling can enable** (the owner's red lines).

| Tier | Name | What it does | Server visibility / ban risk | Default |
| --- | --- | --- | --- | --- |
| **R0** | Observe (read + capture) | Screen capture, OCR, perceptual hash, read-only memory reads, read-only telemetry, read-only root-window hook, facts publication | Server sees nothing; **lowest** | **enabled** |
| **R1** | Input dispatch | Simulated player input: foreground key/mouse under lease, background `WM_KEY*`/click messages, steered walking via keys, UI clicks | Game processes its own input → normal traffic; **low** if paced naturally | opt-in |
| **R2** | Client hooks / event dispatch | Activate client hooks; call `EventDispatcher::SendEvent` / client handlers. Read-only hooks ≈ R0 risk; event-dispatch drives game logic | Alters client execution flow; **medium**; still goes through game logic | explicit enable |
| **R3** | Client-memory write / injection | `WriteProcessMemory`, code caves, DLL injection, flipping **client-local** state | Client-local only if classified so; **medium-high**; desync risk if it touches synced state | explicit enable + classification |
| **R4** | Server-authoritative mutation / network | Coordinate injection (teleport), velocity/speed writes, fly, crafted/replayed packets, traffic rewriting, auth/session manipulation | **What gets flagged/banned** | **PROHIBITED — never enableable** |

**R3 vs R4 is the critical line:** a memory write is R3 (authorized, client-local) only if
the target state is provably client-local; if it is server-authoritative (position, velocity,
movement/physics) it is R4 and prohibited regardless of method. The decompile classification
(client-local vs server-authoritative) is mandatory before any R3 method is admitted.

## 2. The register — actual methods found in source

Status: **wired** = present under guards; **disabled** = available in a dependency but not
activated; **absent** = not implemented; **prohibited** = R4.

| Method / path | Mechanism | Tier | Status | Safeguards present | Evidence |
| --- | --- | --- | --- | --- | --- |
| `BoundedWindowCapture`, Windows Graphics Capture | screen capture | R0 | wired | age acceptance, disposal, cancellation, no input | `Utilities/BoundedWindowCapture.cs` |
| `CaptureOcrFeed`, `LocalVision`, `VisualStateRecognizer`, `WorldBits` dHash | OCR / perception | R0 | wired | read-only, candidate facts | `Utilities/CaptureOcrFeed.cs`, `Circuit/WorldBits.cs` |
| `w101_ui_common.py` `OpenProcess(0x1000,…)` + reads | read-only memory (`PROCESS_QUERY_LIMITED_INFORMATION`) | R0 | wired | identity pin, read budget, no write | `tools/w101_ui_common.py:108–122` |
| `w101_ui_tree.py`, `w101_combat_reader.py`, `w101_duel_reader.py` | read-only memory + type-stub validation | R0 | wired | image-hash allowlist, `_Rejected` fail-closed, read budget | `tools/w101_combat_reader.py` |
| `W101BackgroundReader` / `W101FactsStore` / `facts-watch` | resident memory-only read → candidate facts | R0 | wired | single owner, identity re-validation, TTL, no input/network, 1 h cap | `Utilities/W101BackgroundReader.cs:1–18` |
| `wizwalker_adapter.py` read-only Client | loading + combat hand/member reads, **no hooks** | R0 | wired | "no activate_hooks, input, teleport or network API" | `tools/wizwalker_adapter.py:187` |
| `wizwalker_adapter.py` root-window hook | `activate_root_window_hook` (read-only) | R2 (read-only ≈ R0 risk) | wired | root-window only; no player/quest/stat/movement/drops/duel hooks; "writes nothing… sends nothing to any server"; deactivates on close | `tools/wizwalker_adapter.py:240–279` |
| MCP read-only tools (`maelstrom_get_w101_facts`, `…_telemetry`, `…_circuit_snapshot`, observe/connect) | read-only publication | R0 | wired | `ReadOnlyInspection` class, default-deny mutation | `tools/maelstrom_mcp_server.py:192–218` |
| `DesktopInputActuator.DispatchSteeringAsync` (W/A/D/S) | foreground input pulse under lease | R1 | wired | `WritesGame && !DelegatedInput && Input.CanDispatch && Input==Lease.Current`, or `_isSimulation` | `Utilities/DesktopInputActuator.cs:81–106` |
| `DesktopInputActuator.DispatchKinematicClickAsync` | humanized mouse click under lease | R1 | wired | same lease gate | `Utilities/DesktopInputActuator.cs:201–221` |
| `steered_walker.py` | background `PostMessage` `WM_KEYDOWN/UP`; reads X/Y/Z/yaw | R1 (read R0 + input R1) | wired | "Zero code caves, zero memory writes, zero coordinate teleportation"; releases held keys | `tools/steered_walker.py:1–9,122–133` |
| `W101IdleCycleOperation`, `W101PlayerEmulationFocus` | UI clicks / focus for idle | R1 | wired | "Real clicks use the existing tagged UI transport"; opt-in | `Utilities/W101IdleCycleOperation.cs`, commit `b9ce94ad` |
| `W101ModuleInput`/`W101CombatInput`/`W101DialogueInput`/`W101NavigationInput`/`W101PathInput`/`W101PotionsInput` | game-specific input dispatch | R1 | wired | scheduler + lease | `Utilities/W101*Input.cs` |
| wizwalker full hook bundle (player/quest/stat/client/render/movement/drops/duel) | client hooks | R2 | **disabled** | deliberately not activated; DuelHook byte pattern broken | `tools/wizwalker_adapter.py:240–249` |
| `EventDispatcher::SendEvent` call (client event bus) | hook/call client handler | R2 | **absent** (substrate mapped in decompile) | would need reviewed adapter + owner | `DECOMPILE`/`W101-CLIENT-ACTION-SURFACE-AUDIT-01` (277 refs) |
| `WriteProcessMemory` / code cave / DLL injection | client-memory write | R3 | **absent** | none exist; would need classification + verification | repo-wide grep: 0 hits |
| Coordinate/velocity/movement write; crafted/replayed packets; traffic rewrite; auth/session | server-authoritative / network | **R4** | **prohibited** | owner red lines; never enableable | `OWNER_CLIENT_AUTHORIZATION_20261123.md` |

**Current ceiling in practice:** the wired surface is **R0 + R1 + one read-only R2 hook**.
There is **no R3 write path and no R4 path anywhere** (verified: 0 `WriteProcessMemory`,
0 network send in adapters). The code is already conservative; the meter formalizes and
makes configurable what is currently enforced by hand-written adapter discipline.

## 3. The enable-meter mechanism (design)

Build on the seeds that already exist rather than inventing a parallel gate:

- **`WritesGame` request flag** (`JobDeck.cs:26`, gated in `DesktopInputActuator`,
  `HomeMovementOperation`, `FairgroundsTeacherReplay`) → the R1+ admission seed.
- **MCP capability classes** (`ReadOnlyInspection`/`Verification`/`Proposal`/`Mutation`,
  default-deny) → an **orthogonal axis**: capability class = effect on Maelstrom/state
  authority; **risk tier = ban risk to the game client**. A tool needs both checks.
- **`--enable-client-observation`** → the R0 observation gate.
- **Exception doc §52** "explicit session configuration shared by C# and Python… identify
  the pinned adapter and permitted methods" → the meter **is** that configuration.

Proposed shape (implementation is a bounded follow-up claim, not done here):

1. A shared session setting `client_risk_ceiling ∈ {R0,R1,R2,R3}`, **default R0** (observe).
   R4 is not a value — it is hard-excluded in code, not config.
2. Every client-interaction method declares a `RiskTier` (the register above is the catalog).
3. Admission = `method.Tier <= session.Ceiling` **AND** tier safeguards **AND** (R3 only)
   a recorded **client-local classification** for the exact target state/build.
4. Tier safeguards (cumulative): R0 identity+TTL+candidate-only; R1 + single input lease,
   focus, `WritesGame`, natural pacing; R2 + reviewed adapter, explicit per-hook enable,
   cleanup/deactivate verification; R3 + client-local proof, bounded write, post-condition
   verification, desync check.
5. The single scheduler/input owner covers **all** tiers including mutations (exception §56);
   cancellation, takeover, countdown and cleanup evidence apply at every tier.
6. Raising the ceiling is an explicit, logged, per-session act — never implicit from a pack,
   a default, or a generic automation toggle (exception §23). Lowering is always allowed.
7. UI/CLI/MCP expose the same ceiling and the same denied-reason vocabulary; an unavailable
   method names its tier and the missing safeguard.

## 4. Why this honors the red lines

- **Teleport/speed/fly** are R4 by definition (server-authoritative position/velocity/movement)
  — excluded at the floor, no ceiling enables them.
- **Ban avoidance** is enforced by the R3→R4 classification gate: a memory write is admitted
  only when the target is provably client-local; anything the server validates is R4.
- **Read+capture (R0)** is the safe default the user named; **injection/hooks (R2/R3)** are
  the higher, explicitly-enabled rungs — exactly the requested meter shape.
- Input dispatch (R1) stays low-risk because it drives the game's **own** input → normal
  server traffic, indistinguishable from natural play when paced.

## 5. Follow-ups (bounded, own claims)

1. Implement the shared `client_risk_ceiling` config + `RiskTier` admission in C# and Python,
   wired through the existing scheduler/owner and `WritesGame`/capability-class gates;
   fake-client tests first (wrong target, denied tier, R4 attempt rejected, cleanup).
2. Extend the decompile action catalog (EventDispatcher xref pass) with a **client-local vs
   server-authoritative** tag per action, so R2/R3 candidates arrive pre-classified.
3. Reconcile `AGENTS.md`/exception-doc method restrictions to the owner authorization so the
   meter, not fabricated gates, is the admission authority.

## 6. Evidence index

- No write path: repo-wide `grep WriteProcessMemory|write_memory` → 0; adapter network-send
  grep → 0. `wizwalker_adapter.py:187,240–250` ("writes nothing… sends nothing to any server").
- Read path: `w101_ui_common.py:108–122` (`OpenProcess(0x1000)`); `W101BackgroundReader.cs:1–18`.
- Input path: `DesktopInputActuator.cs:81–106,201–221` (lease gate, `_isSimulation`);
  `steered_walker.py:1–9,122–133` (PostMessage, zero writes/teleport).
- Seeds: `JobDeck.cs:26` (`WritesGame`); `maelstrom_mcp_server.py:173–218` (capability classes,
  default-deny); `MaelstromCli.cs:227,449` (`--enable-client-observation`, candidate-only).
- Hook substrate: `W101-CLIENT-ACTION-SURFACE-AUDIT-01.md` (EventDispatcher 277 refs);
  `OWNER_CLIENT_AUTHORIZATION_20261123.md` (red lines); `W101_CLIENT_SIDE_EXCEPTION_20261110.md`
  §52,§56 (shared session config, owner covers mutations).
