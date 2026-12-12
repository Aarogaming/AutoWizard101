# Copilot six-primitive audit

Mapped against [Ontology normalization](../../architecture/ONTOLOGY_NORMALIZATION.md).
The mapping describes contracts that exist today and identifies where the
native runtime still needs evidence to connect them.

| Primitive | Existing seams | Outstanding boundary |
| --- | --- | --- |
| State | `W101FactsStore`, `JobAliasRegister`, and captured frames hold timestamped state. The Rust combat evaluator consumes caller-supplied combatants, cards and pips. | Retain absent or stale inputs as unknown. Live combat participant types and targeting remain unverified. |
| Transition | `RoutineGraph` steps and `OperationScheduler` link an intent to a dispatch receipt and observed outcome. `W101CombatTurnOperation` has a bounded turn contract. | The registered Battle card still needs a production entry point and independent post-cast verification. |
| Relationship | `ZoneTopologyService` links named zones. A typed UI tree links visible controls to their context. | Zone adjacency alone supplies neither a physical portal anchor nor floor clearance. A visible combat node still needs verified ownership and type. |
| Constraint | `OperationFocusBudget`, `GameInputLease`, and recovery holds govern whether C# may dispatch. Rust evaluates decision constraints in memory. | Freshness, target identity, focus and cleanup must be checked at dispatch even when a proposal passed its pure checks. |
| Trust | `W101FactQualification` carries `Observed`, `Candidate`, and `Unknown`. Reviewed digests bind readers to builds, and receipts bind actions to evidence. | A decoded value, Rust score, or Python replay hit cannot promote a candidate into live action authority. |
| Perspective | The workspace reads client pixels, normalized layout, and world XYZ. Python replay reviews recorded observations. | Preserve capture frame, clock and transformation with the observation. Match UI geometry and world space only through a verified transform. |

Keep the interfaces at those seams. Python supplies replay and observer
evidence, Rust can propose a decision, and the native scheduler owns input
permission and verifies the outcome. This audit changes no runtime behavior.
