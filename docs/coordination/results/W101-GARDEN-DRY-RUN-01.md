# One-plant gardening dry run

November 20, 2026. The first offline care visit uses the shared `RoutineRunner` for one configured plant, need, and spell. The simulated cast proposal requires a fresh matching need, a verified spell control, an observed positive energy cost within the configured limit, enough energy to cover it, and an observed clear cooldown. Loading pauses the decision. The dry run consumes a single simulated dispatch receipt and requires confirmed release plus a newer observation of the same plant's cleared need tied to that proposal.

The existing legacy growth tables are reference material. The rehearsal uses synthetic observed costs and cooldowns and produces no Windows input plan. Cases cover unknown, wrong, or over-budget readings, an unverified control, a stale frame, cancellation, failed input release, and a wrong or premature outcome. There is no gardening scheduler or live input adapter attached to this visit.

## Verification

- Ran `dotnet test ProjectMaelstrom/ProjectMaelstrom.Tests/ProjectMaelstrom.Tests.csproj -c Release --no-restore -m:1 -p:UseSharedCompilation=false -warnaserror --filter 'FullyQualifiedName~W101GardeningCareVisitTests|FullyQualifiedName~RoutineReplayTests|FullyQualifiedName~NativeSuppliedIntegrationsTests'`. Exit 0, 42 passed, including 18 new gardening cases. Receipt `.local/diagnostics/gardening-care-dry-run.trx`.
- Scoped whitespace formatting, whitespace verification, and analyzer verification exited 0.

Next, record one manual plant need, selected spell cost, cooldown, and post-cast screen. Use it to qualify the observation mapping. Live release and cleanup remain a separate requirement. No desktop or game input occurred in this pass.
