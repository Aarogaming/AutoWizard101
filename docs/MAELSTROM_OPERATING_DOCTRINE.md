# Maelstrom Operating Doctrine (MOD) — 2026-11-25

Goal: one reusable, testable **system** of operating rules, so robustness is a property of the
whole app rather than a few isolated components. Applies to Wizard101, Dodge, Diego and future
adapters through `IGame*`/backend context only.

## What already exists (do not duplicate)

| Need | Existing piece |
|---|---|
| One owner, cancellation, takeover | `GameInputLease`, `SharedLease`, `W101ControlScope` (`ResumeWithCountdownAsync`, `ResumeAfterQuietAsync`, `WaitForIdleRetryAsync`) |
| Idle return / finalization | `W101IdleCycleOperation`, `W101IdleFailsafe`, `W101SafeHarborFinalization`, `W101CombatBattleFinalization` |
| Post-game / repeat scenes | `PetDanceLifecycle` (`GameResult`, `Next`, `FinishWithoutSnack`), `PetDancePostGameClassifier`, `PetDanceNativeIdle` |
| Unexpected-state gates | `LoadingTransitionGate`, `W101ControlReadiness`, `OperationFocusBudget`, `GameInputRecovery` |
| Qualified facts + receipts | `IGamePerceptionProvider` candidates, `OperationJournal`, backend registry/`context()` |
| Game-neutral seams | `GameIdentityService`, `GameGeometryService`, `NavigationReplayService`, `W101PackAdapterOperation` |

The gap: these are invoked ad hoc per feature. There is no single policy stack that says what
every routine does when the frame is unexpected, when to repeat, and how recovery is laddered.

## The doctrine (policy stack)

- **P0 — Target & owner.** No routine starts without a verified target instance, an admitted
  lease, a cancellation path and a visible countdown before input. Takeover always wins.
- **P1 — Frame discipline.** Every frame is a candidate with source/time/qualification. Never
  infer a gameplay outcome from a still image or from an operation no longer being active.
- **P2 — Unexpected-frame rule.** An unexpected frame neither fails blindly nor is guessed:
  classify it (expected / loading / focus-lost / stale / unknown), **hold input**, keep the
  evidence, and hand it to P3.
- **P3 — Recovery ladder.** Re-observe after quiet → re-qualify identity/geometry/epoch →
  resume with a fresh countdown → else finalize to verified Idle. Uncertain cleanup latches
  `CleanupFailed`; nothing auto-retries a dispatch.
- **P4 — Repeat rule.** Repeat a minigame **without Idle between** only when the post-game scene
  is independently verified, the owner/target are still current, and a bounded repeat budget
  remains. Any uncertainty ends the loop through P3, never another repeat. No unattended loops.
- **P5 — Evidence rule.** Each transition writes a receipt: what was observed, what was withheld,
  what was sent, what was verified. Outcomes come from independent observation/routines.
- **P6 — Context rule.** Read build/target/route/profile from `context()` (backend registry),
  never a hardcoded constant duplicated in a feature.
- **P7 — Seam rule.** Game logic lives in adapters; P0–P6 are game-neutral and unit-testable.

## Implementation order

0. **Doctrine contracts + pure policy tests** (offline, this pass): frame verdict, recovery
   decision, repeat decision — no window/lease/input in tests.
1. **Frame recorder/receipt seam** (offline): append every frame verdict + decision to an
   operation-local journal; qualify via backend adapter.
2. **Control-scope adoption** (offline seam + live qualification by owner): P3 calls the existing
   resume/countdown/quiet APIs instead of feature-local retry logic.
3. **Repeat-loop adoption** (offline seam): `PetDanceLifecycle`/`W101DuelingDiegoPlay` post-game
   paths ask P4, not their own flags; bounded by repeats/time/presses.
4. **Routine migration** one feature at a time, with tests proving no implicit input/loop.
5. **Live bounded qualification** (Codex/owner), then enable stricter default mode.

## Boundaries
No coordinate injection, speed/movement-state mutation, unattended background jobs, snacks,
Crown Shop, volume changes or client restart. Owner takeover and focus loss always pause;
resume requires fresh re-verification, countdown and no recovery hold.

Claims: `MAELSTROM-DOCTRINE-01`.

## Adoption phases 1–4 status — DONE offline (2026-11-25)

- Phase 1: `DoctrineJournal` — bounded append-only JSONL of frame/recovery/repeat decisions; fails closed on budget.
- Phase 2: `DoctrineRecoveryRunner` — maps `RecoveryStep` to injected trusted host actions (native `W101ControlScope` wiring remains a host change); `RecoveryStep.Fail` performs no host call.
- Phase 3: `DoctrineRepeatSession` — bounded repeat decisions from injected post-game/owner/target/budget evidence; no loop, no input.
- Phase 4: `DoctrineIntegrationTests` — synthetic session composes frame → recovery → journal → repeat; proves no resume before fresh evidence and no host call on uncertain cleanup.

Totals: 9 policy + 4 runtime + 2 integration tests; 536 doctrine/recovery/lifecycle/idle tests green.
Live bounded qualification remains the owner/coordinator's step; no live client, lease or input was used.

## First real routine adoption — PetDanceLifecycle (2026-11-26)

`PetDanceLifecycleOptions` accepts an optional injected `RepeatGate`
(`Func<DoctrineRepeatEvidence, RepeatDecision>`); `Observe(observation, repeatEvidence)` consults it
at the verified `GameResult` decision and withholds `Next` with `doctrine-repeat-withheld` when the
doctrine says Finalize/Stop. Default behavior is unchanged (gate null). 5/5 adoption tests;
694 pet-dance/doctrine tests green. Host wiring of a real gate remains a live-scope change.
