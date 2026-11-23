namespace ProjectMaelstrom.Utilities;

internal sealed record W101CombatRecoveryReading(string Wizard, W101SafeHarborObservation Harbor);

/// <summary>Trusted bindings for the existing owner's post-battle work. Observe supplies
/// independent, owned evidence of leaving combat, sanctuary, and native Idle.
/// EnterIdle must recheck the supplied gate at dispatch and verify input release.</summary>
internal sealed record W101CombatBattleRecovery(
    Func<OperationContext, CancellationToken, Task<W101CombatRecoveryReading?>> Observe,
    Func<OperationContext, W101SafeHarborDecision, Func<bool>, CancellationToken, Task<W101SafeHarborManeuverReceipt>> Maneuver,
    Func<OperationContext, Func<bool>, CancellationToken, Task<OperationOutcome>> EnterIdle,
    int TimeoutSeconds = 300, int MaximumReads = 512);

internal sealed record W101CombatFinalizationResult(OperationState State, string Reason,
    W101CombatSnapshot? Terminal = null, bool NativeIdleVerified = false);

internal static class W101CombatBattleFinalization
{
    internal static async Task<W101CombatFinalizationResult> RunAsync(OperationContext context, WizwalkerTarget target,
        W101CombatTurnRuntime combat, W101CombatTurnLimits limits, W101CombatBattleRecovery recovery,
        uint baseline, string encounter, string wizard, int knownRound, long lastObservedTicks, HashSet<string> observationIds,
        W101CombatSnapshot? terminal, CancellationToken cancellation)
    {
        using var deadline = new CancellationTokenSource(TimeSpan.FromSeconds(recovery.TimeoutSeconds));
        using var bounded = CancellationTokenSource.CreateLinkedTokenSource(deadline.Token, cancellation);
        var token = bounded.Token;
        var started = combat.Clock();
        int reads = 0;
        bool Owned() => context.Input is { CanDispatch: true } && ReferenceEquals(context.Input, GameInputLease.Current) &&
            combat.IsCurrent(target) && combat.Activity() == baseline;
        bool Expired() => deadline.IsCancellationRequested || !double.IsFinite(combat.Clock()) ||
            combat.Clock() - started >= recovery.TimeoutSeconds * 1000;
        bool Ready() => Owned() && !token.IsCancellationRequested && !Expired() && combat.Ready(target, baseline);
        W101CombatFinalizationResult Finish(OperationState state, string reason) => new(state, reason, terminal);
        W101CombatFinalizationResult Uncertain(string reason)
        {
            context.Input?.RequireRecovery(reason);
            return Finish(OperationState.CleanupFailed, reason);
        }

        try
        {
            while (terminal is null && Owned() && !Expired() && reads < recovery.MaximumReads)
            {
                token.ThrowIfCancellationRequested();
                if (Ready())
                {
                    W101CombatSnapshot? sample;
                    try { sample = await combat.Read(context, target, reads++, token).ConfigureAwait(false); }
                    catch { return Uncertain("combat-terminal-observer-cleanup-unconfirmed"); }
                    if (sample is not { CleanupConfirmed: true }) return Uncertain("combat-terminal-observer-cleanup-unconfirmed");
                    var age = combat.UtcTicks() - sample.ObservedUtcTicks;
                    if (Ready() && sample.Target == target && sample.ObservedUtcTicks > lastObservedTicks &&
                        age >= 0 && age <= TimeSpan.FromMilliseconds(limits.MaximumAgeMilliseconds).Ticks &&
                        W101QuestStep.ValidText(sample.Id, 128) && observationIds.Add(sample.Id) &&
                        sample.Phase is not (W101CombatPhase.Loading or W101CombatPhase.Unknown))
                    {
                        if (sample.EncounterId != encounter || sample.PlayerSubjectId is not null && sample.PlayerSubjectId != wizard)
                            return Finish(OperationState.Interrupted, "combat-finalization-context-changed");
                        lastObservedTicks = sample.ObservedUtcTicks;
                        if (sample.PlayerSubjectId == wizard && sample.Round >= knownRound &&
                            sample.Phase is W101CombatPhase.Victory or W101CombatPhase.Defeat)
                        {
                            terminal = sample;
                            break;
                        }
                        if (sample.PlayerSubjectId == wizard && sample.Round is >= 1 and <= 10000)
                            knownRound = Math.Max(knownRound, sample.Round.Value);
                    }
                }
                await combat.Delay(limits.PollMilliseconds, token).ConfigureAwait(false);
            }

            if (!Owned()) return Finish(OperationState.Interrupted, "combat-finalization-owner-changed");
            token.ThrowIfCancellationRequested();
            if (terminal is null || Expired()) return Finish(OperationState.Interrupted, "combat-terminal-unverified");
            var terminalTime = new DateTime(terminal.ObservedUtcTicks, DateTimeKind.Utc);
            DateTime Now() => new(combat.UtcTicks(), DateTimeKind.Utc);

            async Task<W101SafeHarborObservation?> Observe(OperationContext owner, CancellationToken observeToken)
            {
                while (Owned() && !Expired() && reads < recovery.MaximumReads)
                {
                    observeToken.ThrowIfCancellationRequested();
                    if (Ready())
                    {
                        reads++;
                        var reading = await recovery.Observe(owner, observeToken).ConfigureAwait(false);
                        if (reading is not null && (reading.Wizard != wizard || reading.Harbor.TargetId != owner.Request.Target))
                            throw new InvalidDataException("combat-recovery-context-changed");
                        if (reading?.Harbor is { } harbor && Ready() && harbor.ObservedUtc.Kind == DateTimeKind.Utc &&
                            harbor.ObservedUtc > terminalTime && harbor.ObservedUtc <= Now() && Now() - harbor.ObservedUtc <= TimeSpan.FromSeconds(2) &&
                            W101SafeHarborPolicy.Decide(harbor.State) is not (W101SafeHarborDecision.WaitForObservation or W101SafeHarborDecision.ReturnToCombat))
                            return harbor;
                    }
                    await combat.Delay(limits.PollMilliseconds, observeToken).ConfigureAwait(false);
                }
                return null;
            }

            // Refresh after focus returns before asking Safe Harbor to authorize any actuation.
            if (await Observe(context, token).ConfigureAwait(false) is null)
                return Finish(OperationState.Interrupted, "combat-exit-unverified");
            var harborResult = await W101SafeHarborFinalization.RunAsync(context,
                new(OperationState.Completed, "combat-terminal-observed", []), true,
                new(Ready, Observe, recovery.Maneuver, Now), token).ConfigureAwait(false);
            if (!harborResult.IdleAuthorized) return Finish(harborResult.Outcome.State, harborResult.Outcome.Message);

            var beforeIdle = await Observe(context, token).ConfigureAwait(false);
            if (beforeIdle is null || !Ready() || W101SafeHarborPolicy.Decide(beforeIdle.State) != W101SafeHarborDecision.EnsureIdle)
                return Finish(OperationState.Interrupted, "combat-sanctuary-unverified");

            if (!beforeIdle.NativeIdleVerified)
            {
                bool IdleReady() => Ready() && Now() - beforeIdle.ObservedUtc <= TimeSpan.FromSeconds(2);
                OperationOutcome idle;
                try { idle = await recovery.EnterIdle(context, IdleReady, token).ConfigureAwait(false); }
                catch { return Uncertain("combat-idle-input-release-unconfirmed"); }
                if (idle.State == OperationState.CleanupFailed || context.Input?.RecoveryRequired == true)
                    return Uncertain("combat-idle-input-release-unconfirmed");
                if (idle.State != OperationState.Completed) return Finish(idle.State, "combat-idle-not-completed");
            }

            var afterIdle = await Observe(context, token).ConfigureAwait(false);
            return afterIdle is { NativeIdleVerified: true } && afterIdle.ObservedUtc > beforeIdle.ObservedUtc && Ready() &&
                W101SafeHarborPolicy.Decide(afterIdle.State) == W101SafeHarborDecision.EnsureIdle
                ? new(OperationState.Completed, "combat-terminal-and-safe-idle-verified", terminal, NativeIdleVerified: true)
                : Finish(OperationState.Interrupted, "combat-idle-unverified");
        }
        catch (OperationCanceledException) when (cancellation.IsCancellationRequested)
        { return Finish(OperationState.Cancelled, "combat-finalization-cancelled"); }
        catch (OperationCanceledException)
        { return Finish(OperationState.Interrupted, terminal is null ? "combat-terminal-unverified" : "combat-exit-unverified"); }
        catch (InvalidDataException error)
        { return Finish(OperationState.Interrupted, error.Message); }
        catch (Exception error)
        { return Finish(OperationState.Interrupted, $"combat-finalization-observation-failed ({error.GetType().Name})"); }
    }
}
