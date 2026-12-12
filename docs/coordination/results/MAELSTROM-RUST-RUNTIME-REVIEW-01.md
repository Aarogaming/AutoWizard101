# Rust runtime and Dealer checkpoint

Checked November 22, 2026 against source and the retained Conjuration and navigation evidence. This review did not benchmark a language change.

## What runs today

| Component | Current use |
| --- | --- |
| C# deck host and scheduler | `JobDeckService` selects an eligible card, records attempts, and submits one operation to the shared scheduler. The app, CLI, MCP, Node-RED, and Deckbook use this authority. A failed or interrupted receipt pauses the deck. This is the runtime Dealer. |
| Card authoring | Recorded activity can produce a draft. Exact-version replay evidence gates custom-card admission. Automated live promotion and open-ended task planning are still missing. |
| Rust Conjuration matcher | The C# runtime pins and loads `maelstrom_reflex.dll` from the workspace for visual matching. An unattended visit verified nine cleared rounds and 210 released flips, reaching level 10 and 20,192 points before an unverified result and cleanup hold. The default installer does not stage this matcher. |
| Rust native bridge and editor | Optional preview tools can inspect the native host through its read-only pipe. They do not own the deck, game connection, or input. |
| Rust Conductor and navigation | `mission::Conductor` proposes ordered actions and verifies supplied outcomes in tests. Rust heading and waypoint math have parity fixtures. Production navigation still uses C# with an optional Python-backed pose reader. The named-path follower has test callers. |

Sources include [JobDeck.cs](../../../ProjectMaelstrom/ProjectMaelstrom/Utilities/JobDeck.cs), [Conjuration matcher binding](../../../ProjectMaelstrom/ProjectMaelstrom/Utilities/W101ConjurationMatch.cs), [live Conjuration receipts](W101-CONJURATION-LIVE-EVIDENCE-01.md), [native path session](../../../ProjectMaelstrom/ProjectMaelstrom/Utilities/W101PathSession.cs), [Rust Conductor](../../../crates/maelstrom-core/src/mission.rs), and [build packaging](../../../scripts/build_desktop.ps1).

## Port order

1. Pin and ship the Rust matcher through the existing packaging route once its assembled live workflow qualifies. Keep a selectable fallback and include exact table, binary, and fixture versions in the receipt.
2. Measure a qualified C# waypoint leg through capture, estimation, request, release, and observed stop. Replay identical inputs against Rust heading and steering in shadow mode. Compare commands, travel, release timing, and observed stopping distance. Inject stale poses, loading epochs, focus loss, and wrong targets in replay.
3. Switch one pure kernel at a time through a pinned interface. Keep the current scheduler, input owner, and outcome validation while a Rust component earns operational parity. Preserve keyboard release, pause, cancellation, cleanup, and takeover behavior.
4. Migrate UI and control ownership only when the supported Windows behavior, installer, diagnostics, and saved formats have equivalent verification. Measure the end-to-end timing before moving capture or switching the host.

A reuse candidate needs an observation precondition, a bounded action, a release receipt, and a separately observed outcome. Examples already represented in Maelstrom include turn to a verified heading, follow a measured waypoint, walk until a named prompt or loading transition, interact with a refreshed control, and verify Idle. Each can be composed under the same owner from live observations. Continuous path steering still needs field qualification on an unobstructed corridor, then on ramps, moving obstacles, and zone crossings.
