using ProjectMaelstrom.Data;

namespace ProjectMaelstrom.Utilities;

/// <summary>Verifies one potion use under the caller’s scheduler lease from a fresh same-wizard resource change.</summary>
internal static class W101QuestPotionRecovery
{
    internal const string AwaitPotionBaseline = "awaiting-potion-baseline";
    private static readonly RectangleF DefaultPotionFlaskBounds = new(0.225f, 0.925f, 0.04f, 0.05f);

    internal static async Task<OperationOutcome> ExecuteAsync(OperationContext context, WizwalkerTarget target,
        Func<DataBorrow> borrowTruth, Func<OperationContext, RectangleF, Func<bool>, CancellationToken, Task<RoutineReceipt>> clickControl,
        Func<bool> ready, Func<int, CancellationToken, Task> delay, CancellationToken token,
        int pollMilliseconds, RectangleF? flaskBounds, Func<long>? utcTicks)
    {
        var initial = borrowTruth();
        long Now() => utcTicks?.Invoke() ?? DateTime.UtcNow.Ticks;
        var started = Now();
        var before = W101PotionsEvidence.ReadBorrow(initial, target, started);
        if (context.Request.Target != W101QuestStep.TargetBinding(target) || before is null ||
            before.Flask.Usable < 1 || before.Health.Current <= 0 ||
            (before.Health.Current == before.Health.Maximum && before.Mana.Current == before.Mana.Maximum))
            return new(OperationState.Interrupted, AwaitPotionBaseline, []);

        bool SameBaseline()
        {
            if (!ready() || !context.Request.WritesGame || context.Request.DelegatedInput ||
                context.Input is not { CanDispatch: true } || !ReferenceEquals(context.Input, GameInputLease.Current))
                return false;
            var current = borrowTruth();
            return current.TransitionEpoch == initial.TransitionEpoch &&
                W101WizardFacts.SameSubject(initial.LatestFacts!.WizardSubject, current.LatestFacts?.WizardSubject) &&
                W101PotionsEvidence.ReadBorrow(current, target, Now()) is { } sample &&
                sample.Flask.WizardId == before.Flask.WizardId && sample.Flask.Capacity == before.Flask.Capacity &&
                sample.Flask.Charge == before.Flask.Charge && sample.Health == before.Health && sample.Mana == before.Mana;
        }
        if (!SameBaseline()) return new(OperationState.Interrupted, AwaitPotionBaseline, []);
        var rect = flaskBounds ?? DefaultPotionFlaskBounds;
        var receipt = await clickControl(context, rect, SameBaseline, token).ConfigureAwait(false);
        var released = Now();
        if (!receipt.InputReleased)
        {
            context.Input!.RequireRecovery("Potion flask click release was not confirmed.");
            return new OperationOutcome(OperationState.CleanupFailed, "potion-click-release-unconfirmed", []);
        }
        if (!receipt.Accepted)
            return new OperationOutcome(OperationState.Failed, "potion-click-rejected", []);

        // Allow the game to update its resource HUD. Only new observations can finish the step.
        const int recoveryWindowMs = 15_000;
        int pollMs = Math.Clamp(pollMilliseconds, 1, recoveryWindowMs);
        W101PotionsObservation? after = null;
        bool verified = false;
        int remainingMs = recoveryWindowMs;
        while (true)
        {
            token.ThrowIfCancellationRequested();
            var current = borrowTruth();
            if (!ready() || current.TransitionEpoch != initial.TransitionEpoch || current.InCombat ||
                (current.LatestFacts is { } latest && latest.TargetId != context.Request.Target) ||
                (current.LatestFacts?.WizardSubject is { VerifiedCharacterId: not null } wizard &&
                 !W101WizardFacts.SameSubject(initial.LatestFacts!.WizardSubject, wizard)))
                break;
            long now = Now();
            if (current.LatestFacts?.ObservedUtc.Ticks > released &&
                W101PotionsEvidence.ReadBorrow(current, target, now) is { } sample)
            {
                after = sample;
                verified = W101PotionsEvidence.Recovered(before, after, started, released, now);
                if (verified) break;
            }
            if (remainingMs == 0) break;
            int delayMs = Math.Min(pollMs, remainingMs);
            await delay(delayMs, token).ConfigureAwait(false);
            remainingMs -= delayMs;
        }
        var evidence = Path.Combine(context.Directory, "potion-recovery.json");
        GameExperiments.WriteAtomic(evidence, new { before, after, dispatchStartedUtcTicks = started,
            releasedUtcTicks = released, receipt, verified });
        return new(verified ? OperationState.Completed : OperationState.Unknown,
            verified ? "potion-flask-consumed" : "potion-released-recovery-unverified", [evidence]);
    }
}
