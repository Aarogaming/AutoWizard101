using System.Text.Json;
using ProjectMaelstrom.Data;

namespace ProjectMaelstrom.Utilities;

/// <summary>Budgets cover one encounter, including all fresh reads and turn decisions.
/// TurnLimits supplies the existing one-turn adapter's smaller local budgets.</summary>
internal sealed record W101CombatBattleLimits(int MaximumTurns = 6, int TimeoutSeconds = 180,
    int MaximumReads = 256, W101CombatTurnLimits? TurnLimits = null);

/// <summary>Composes the qualified one-turn adapter under one admitted scheduler job and
/// input lease. This never joins another battle, navigates, retries an uncertain input,
/// or infers loot/quest progress. Runtime callbacks remain trusted application bindings.</summary>
internal static class W101CombatBattleOperation
{
    internal const string Id = "w101.combat-battle";
    internal const string Version = "w101-combat-battle-v4";

    internal static PreparedDeckJob Prepare(WizwalkerTarget target, bool enableCombatActions,
        W101CombatTurnRuntime runtime, W101CombatBattleLimits? limits = null,
        IReadOnlyDictionary<string, string>? sourcePins = null,
        Func<W101CombatSnapshot, bool>? scope = null, W101CombatBattleRecovery? recovery = null,
        Action<IReadOnlyList<string>>? onSpentCardsUpdated = null)
    {
        limits ??= new();
        if (limits.MaximumTurns is < 1 or > 12 || limits.TimeoutSeconds is < 1 or > 600 ||
            limits.MaximumReads is < 2 or > 1024)
            throw new InvalidDataException("Invalid battle turn, time or read limit.");
        if (recovery is { TimeoutSeconds: < 1 or > 600 } or { MaximumReads: < 4 or > 1024 })
            throw new InvalidDataException("Invalid battle finalization time or read limit.");
        var turnLimits = limits.TurnLimits ?? new();
        // Reuse admission validation and pin freezing. No child job is submitted.
        var turn = W101CombatTurnOperation.Prepare(target, enableCombatActions, runtime, turnLimits, sourcePins, scope);
        var request = OperationRequestSnapshot.Freeze(turn.Request with
        {
            Operation = Id,
            Version = Version,
            TimeoutSeconds = limits.TimeoutSeconds + (recovery?.TimeoutSeconds ?? 0) + 5
        });
        var frozenLimits = limits with { TurnLimits = turnLimits };
        return new(request, (context, token) => RunAsync(context, target, runtime, frozenLimits, scope, recovery, onSpentCardsUpdated, token));
    }

    private sealed record Observed(string Id, string? EncounterId, int? Round, string GeometryId,
        long ObservedUtcTicks, W101CombatPhase Phase);
    private sealed record TurnResult(int Number, string ExecutionId, string Report, OperationState State,
        string Reason, int Reads, int Dispatches, bool TurnVerified, bool ActionVerified,
        bool SpellCastObserved, bool VictoryObserved,
        bool CleanupConfirmed, Observed? FinalObservation);

    private static async Task<OperationOutcome> RunAsync(OperationContext context, WizwalkerTarget target,
        W101CombatTurnRuntime runtime, W101CombatBattleLimits limits, Func<W101CombatSnapshot, bool>? scope,
        W101CombatBattleRecovery? recovery, Action<IReadOnlyList<string>>? onSpentCardsUpdated,
        CancellationToken cancellation)
    {
        using var deadline = new CancellationTokenSource(TimeSpan.FromSeconds(limits.TimeoutSeconds));
        using var bounded = CancellationTokenSource.CreateLinkedTokenSource(cancellation, deadline.Token);
        var token = bounded.Token;
        var started = runtime.Clock();
        var baseline = runtime.Activity();
        var totalReads = 0;
        var totalDispatches = 0;
        var ids = new HashSet<string>(StringComparer.Ordinal);
        long lastObservedTicks = 0;
        string? encounter = null, geometry = null, player = null;
        int? expectedRound = null;
        int knownRound = 0;
        W101CombatSnapshot? terminal = null;
        var turns = new List<TurnResult>();
        var spentCardSubjects = new List<string>();
        var reason = "combat-battle-turn-budget-exceeded";
        var state = OperationState.Failed;
        var victoryObserved = false;
        var unattributedTurns = 0;
        var report = Path.Combine(context.Directory, "combat-battle.json");

        bool Ready(WizwalkerTarget current, uint _) => !token.IsCancellationRequested &&
            context.Request.WritesGame && !context.Request.DelegatedInput &&
            context.Input is { CanDispatch: true } && ReferenceEquals(context.Input, GameInputLease.Current) &&
            current == target && runtime.IsCurrent(target) && runtime.Activity() == baseline && runtime.Ready(target, baseline) &&
            double.IsFinite(started) && double.IsFinite(runtime.Clock()) && runtime.Clock() >= started &&
            runtime.Clock() - started < limits.TimeoutSeconds * 1000;

        try
        {
            runtime.Hub?.PublishContext(c => c with { InCombat = true });
            runtime.Hub?.PublishActions(a => a with
            {
                ActiveOperationId = context.Request.Id,
                ActiveActionKind = Id,
                ActiveTargetId = target.ProcessId.ToString(),
            });
            for (var number = 1; number <= limits.MaximumTurns; number++)
            {
                token.ThrowIfCancellationRequested();
                if (!Ready(target, baseline) && runtime.Resume is { } resume) await resume(token).ConfigureAwait(false);
                if (!Ready(target, baseline)) throw new InvalidOperationException("combat-battle-target-owner-activity-or-deadline-changed");
                if (limits.MaximumReads - totalReads < 2) { reason = "combat-battle-read-budget-exceeded"; break; }
                var remainingSeconds = Math.Max(1, (int)Math.Ceiling(limits.TimeoutSeconds - (runtime.Clock() - started) / 1000));
                var localLimits = limits.TurnLimits! with
                {
                    TimeoutSeconds = Math.Min(limits.TurnLimits!.TimeoutSeconds, remainingSeconds),
                    MaximumReads = Math.Min(limits.TurnLimits.MaximumReads, limits.MaximumReads - totalReads)
                };
                var readsBefore = totalReads;
                var dispatchesBefore = totalDispatches;
                Observed? final = null;
                var firstPlanning = true;
                string? scopeFailure = null;

                bool InScope(W101CombatSnapshot snapshot)
                {
                    // This runs after the turn reader has validated freshness and confirmed
                    // disconnect, so a scope refusal cannot falsely imply failed cleanup.
                    var hasContext = snapshot.Phase is not (W101CombatPhase.Loading or W101CombatPhase.Unknown);
                    string? failure = !ids.Add(snapshot.Id) ? "combat-battle-observation-replayed" :
                        snapshot.ObservedUtcTicks <= lastObservedTicks ? "combat-battle-observation-not-newer" :
                        geometry is not null && snapshot.GeometryId != geometry ? "combat-battle-geometry-changed" :
                        hasContext && encounter is not null && snapshot.EncounterId != encounter ? "combat-battle-encounter-changed" :
                        hasContext && snapshot.PlayerSubjectId is not null && player is not null && snapshot.PlayerSubjectId != player
                            ? "combat-battle-wizard-changed" : null;
                    bool actionablePlanning = snapshot is { Phase: W101CombatPhase.Planning, Round: > 0, SelectedCardSubjectId: null };
                    if (failure is null && actionablePlanning && firstPlanning &&
                        expectedRound is not null && snapshot.Round != expectedRound)
                        failure = "combat-battle-next-round-changed";
                    if (failure is null && hasContext && !(scope?.Invoke(snapshot) ?? true)) failure = "combat-battle-card-scope-changed";
                    if (failure is not null) { scopeFailure = failure; return false; }
                    lastObservedTicks = snapshot.ObservedUtcTicks;
                    geometry ??= snapshot.GeometryId;
                    if (hasContext) encounter ??= snapshot.EncounterId;
                    if (actionablePlanning)
                    {
                        firstPlanning = false;
                        player ??= snapshot.PlayerSubjectId;
                    }
                    if (player is not null && snapshot.PlayerSubjectId == player &&
                        snapshot.Phase is W101CombatPhase.Planning or W101CombatPhase.Targeting or W101CombatPhase.Submitted or W101CombatPhase.Resolving)
                        knownRound = Math.Max(knownRound, snapshot.Round ?? 0);
                    if (player is not null && snapshot.PlayerSubjectId == player && snapshot.Round >= knownRound &&
                        snapshot.Phase is W101CombatPhase.Victory or W101CombatPhase.Defeat)
                        terminal = snapshot;
                    final = new(snapshot.Id, snapshot.EncounterId, snapshot.Round, snapshot.GeometryId,
                        snapshot.ObservedUtcTicks, snapshot.Phase);
                    return true;
                }

                var wrapped = runtime with
                {
                    Ready = Ready,
                    Read = (child, current, index, childToken) =>
                    {
                        totalReads++;
                        return runtime.Read(child, current, index, childToken);
                    },
                    Dispatch = (action, child, gate, childToken) =>
                    {
                        totalDispatches++;
                        return runtime.Dispatch(action, child, gate, childToken);
                    }
                };
                var turn = W101CombatTurnOperation.Prepare(target, true, wrapped, localLimits, context.Request.Pins, InScope,
                    continueOnNextRound: true);
                var folderName = $"turn-{number:D3}";
                var folder = Path.Combine(context.Directory, folderName);
                if (Directory.Exists(folder)) throw new InvalidDataException("combat-battle-turn-evidence-already-exists");
                Directory.CreateDirectory(folder);
                // Separate proposal IDs prevent a later turn from replaying a prior receipt.
                // All admitted pins, target, capability flags and the SAME lease are preserved.
                var child = context with { Directory = folder, Request = context.Request with { Id = turn.Request.Id } };
                var outcome = await turn.Execute(child, token).ConfigureAwait(false);
                var turnReport = Path.Combine(folder, "combat-turn.json");
                if (outcome.Artifacts.Length != 1 || !string.Equals(Path.GetFullPath(outcome.Artifacts[0]),
                    turnReport, StringComparison.OrdinalIgnoreCase))
                    throw new InvalidDataException("combat-battle-turn-report-mismatch");
                using var document = JsonDocument.Parse(GameExperiments.BoundedBytes(turnReport, 1_000_000));
                var evidence = document.RootElement;
                var verified = evidence.GetProperty("turnVerified").GetBoolean();
                var actionVerified = evidence.GetProperty("actionVerified").GetBoolean();
                var spellCastObserved = evidence.GetProperty("spellCastObserved").GetBoolean();
                var victory = evidence.GetProperty("victoryObserved").GetBoolean();
                var cleanup = evidence.GetProperty("cleanupConfirmed").GetBoolean();
                if (evidence.GetProperty("schemaVersion").GetInt32() != 2 ||
                    evidence.GetProperty("reads").GetInt32() != totalReads - readsBefore ||
                    evidence.GetProperty("dispatches").GetInt32() != totalDispatches - dispatchesBefore)
                    throw new InvalidDataException("combat-battle-turn-report-count-mismatch");
                reason = scopeFailure ?? outcome.Message;
                victoryObserved |= victory;
                turns.Add(new(number, child.Request.Id, folderName + "/combat-turn.json", outcome.State, reason,
                    totalReads - readsBefore, totalDispatches - dispatchesBefore, verified, actionVerified,
                    spellCastObserved, victory, cleanup, final));
                if (!cleanup || context.Input?.RecoveryRequired == true) { state = OperationState.CleanupFailed; break; }
                if (final?.Phase == W101CombatPhase.Defeat) { state = OperationState.Failed; reason = "combat-battle-defeat-observed"; break; }
                var nextRoundWithoutAction = outcome.State == OperationState.Unknown &&
                    reason == W101CombatTurnOperation.NextRoundWithoutAction && !verified && !actionVerified &&
                    evidence.GetProperty("roundAdvanced").GetBoolean() && final?.Phase == W101CombatPhase.Planning;
                var cardDiscarded = outcome.State == OperationState.Completed && verified &&
                    reason == "card-discarded-observed" && final?.Phase == W101CombatPhase.Planning;
                if ((spellCastObserved || cardDiscarded) && File.Exists(Path.Combine(folder, "combat-plan.json")))
                {
                    using var planDoc = JsonDocument.Parse(GameExperiments.BoundedBytes(Path.Combine(folder, "combat-plan.json"), 65_536));
                    var planRoot = planDoc.RootElement;
                    if ((planRoot.TryGetProperty("controlSubjectId", out var ctrlProp) || planRoot.TryGetProperty("ControlSubjectId", out ctrlProp)) &&
                        ctrlProp.GetString() is { Length: > 0 } ctrlId)
                        spentCardSubjects.Add(ctrlId);
                    if ((planRoot.TryGetProperty("secondaryControlSubjectId", out var secProp) || planRoot.TryGetProperty("SecondaryControlSubjectId", out secProp)) &&
                        secProp.GetString() is { Length: > 0 } secId)
                        spentCardSubjects.Add(secId);
                    onSpentCardsUpdated?.Invoke(spentCardSubjects.ToArray());
                }
                if (outcome.State != OperationState.Completed && !nextRoundWithoutAction) { state = outcome.State; break; }
                if ((!nextRoundWithoutAction && !cardDiscarded && (!verified || !actionVerified)) || scopeFailure is not null ||
                    totalDispatches == dispatchesBefore || final is null ||
                    final.EncounterId != encounter || final.GeometryId != geometry)
                    throw new InvalidDataException("combat-battle-turn-outcome-unverified");
                if (nextRoundWithoutAction) unattributedTurns++;
                if (victory)
                {
                    if (final.Phase != W101CombatPhase.Victory) throw new InvalidDataException("combat-battle-victory-evidence-missing");
                    victoryObserved = true;
                    state = unattributedTurns == 0 ? OperationState.Completed : OperationState.Unknown;
                    reason = unattributedTurns == 0 ? "combat-battle-victory-observed" : "combat-battle-victory-observed-action-unverified";
                    break;
                }
                if (final.Phase != W101CombatPhase.Planning) throw new InvalidDataException("combat-battle-next-round-evidence-missing");
                expectedRound = final.Round;
                state = OperationState.Unknown;
                reason = "combat-battle-turn-budget-exceeded";
            }
        }
        catch (OperationCanceledException) { state = OperationState.Cancelled; reason = "combat-battle-cancelled"; }
        catch (Exception error)
        {
            state = totalDispatches > 0 ? OperationState.Unknown : OperationState.Failed;
            reason = error.Message.Length <= 400 ? error.Message : error.Message[..400];
        }
        var cleanupConfirmed = context.Input?.RecoveryRequired != true;
        if (!cleanupConfirmed) state = OperationState.CleanupFailed;
        else if (deadline.IsCancellationRequested || (double.IsFinite(runtime.Clock()) && runtime.Clock() - started >= limits.TimeoutSeconds * 1000))
        { state = OperationState.TimedOut; reason = "combat-battle-deadline-exceeded"; }
        else if (cancellation.IsCancellationRequested) { state = OperationState.Cancelled; reason = "combat-battle-cancelled"; }
        if (state == OperationState.Failed && totalDispatches > 0 && reason != "combat-battle-defeat-observed") state = OperationState.Unknown;
        var battleVerified = state == OperationState.Completed && victoryObserved;
        W101CombatFinalizationResult? finalization = null;
        if (recovery is not null && cleanupConfirmed && !cancellation.IsCancellationRequested &&
            encounter is not null && player is not null && knownRound > 0)
        {
            finalization = await W101CombatBattleFinalization.RunAsync(context, target, runtime, limits.TurnLimits!, recovery,
                baseline, encounter, player, knownRound, lastObservedTicks, ids, terminal, cancellation).ConfigureAwait(false);
            if (finalization.Terminal is { Phase: W101CombatPhase.Victory }) victoryObserved = true;
            if (finalization.Terminal is { Phase: W101CombatPhase.Defeat })
            { state = OperationState.Failed; reason = "combat-battle-defeat-observed"; }
            if (!finalization.NativeIdleVerified) { state = finalization.State; reason = finalization.Reason; }
            cleanupConfirmed = context.Input?.RecoveryRequired != true;
            if (!cleanupConfirmed) state = OperationState.CleanupFailed;
        }
        else if (recovery is not null && state == OperationState.Completed)
        { state = OperationState.Interrupted; reason = "combat-finalization-context-unverified"; }
        runtime.Hub?.PublishContext(c => c with
        {
            InCombat = !victoryObserved && state != OperationState.Completed && c.InCombat,
        });
        runtime.Hub?.PublishActions(a => a with
        {
            ActiveOperationId = null,
            ActiveActionKind = null,
            ActiveTargetId = null,
            LastReceiptId = context.Request.Id,
            LastReceiptAction = Id,
            LastReceiptAccepted = state == OperationState.Completed,
            LastReceiptReleased = cleanupConfirmed,
            LastReceiptSummary = reason,
        });
        GameExperiments.WriteAtomic(report, new
        {
            schemaVersion = 3,
            parentOperationId = context.Request.Id,
            target,
            limits,
            encounterId = encounter,
            reason,
            state,
            reads = totalReads,
            dispatches = totalDispatches,
            turns,
            verifiedActions = turns.Count(turn => turn.ActionVerified),
            unattributedTurns,
            observedSpellCasts = turns.Count(turn => turn.SpellCastObserved),
            spentCardSubjects = spentCardSubjects.ToArray(),
            victoryObserved,
            battleVerified,
            terminalOutcome = finalization?.Terminal?.Phase,
            terminalObservationId = finalization?.Terminal?.Id,
            finalization = finalization?.Reason,
            nativeIdleVerified = finalization?.NativeIdleVerified == true,
            handoffRequired = recovery is not null && finalization?.NativeIdleVerified != true,
            questProgressVerified = false,
            cleanupConfirmed,
            elapsedMs = runtime.Clock() - started,
            scope = "One encounter. Explicit observed victory only; no damage, loot, collection or quest completion is inferred."
        });
        return new(state, reason, [report]);
    }
}
