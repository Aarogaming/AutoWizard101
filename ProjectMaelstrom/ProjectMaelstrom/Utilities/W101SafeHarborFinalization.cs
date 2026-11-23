namespace ProjectMaelstrom.Utilities;

internal sealed record W101SafeHarborObservation(string TargetId, DateTime ObservedUtc, W101SafeHarborState State,
    bool NativeIdleVerified = false);
internal sealed record W101SafeHarborManeuverReceipt(OperationOutcome Outcome, bool ReleaseVerified,
    DateTime ReleasedUtc, bool ArrivalVerified);
internal sealed record W101SafeHarborFinalizationRuntime(Func<bool> Ready,
    Func<OperationContext, CancellationToken, Task<W101SafeHarborObservation?>> Observe,
    Func<OperationContext, W101SafeHarborDecision, Func<bool>, CancellationToken, Task<W101SafeHarborManeuverReceipt>> Maneuver,
    Func<DateTime>? UtcNow = null);
internal sealed record W101SafeHarborFinalizationResult(OperationOutcome Body, OperationOutcome Outcome,
    bool IdleAuthorized, W101SafeHarborDecision? Maneuver, W101SafeHarborManeuverReceipt? ManeuverReceipt);

/// <summary>Runs at most one recovery maneuver under the routine's existing owner. The
/// runtime must keep readiness current across focus, loading, and takeover. The maneuver
/// must honor that guard at dispatch and return only after draining input. A subsequent
/// Idle action must still pass the existing owner's live guards.</summary>
internal static class W101SafeHarborFinalization
{
    /// <summary>Projects only what the existing owned module proves. Observed Idle is
    /// independent of location, combat departure, and nearby patrol coverage.</summary>
    internal static W101SafeHarborObservation? ProjectModuleObservation(OperationContext context, WizwalkerTarget target,
        W101ModuleObservation sample, RoutineBinding binding, W101ControlReadiness control, Size captureGeometry, DateTime now, bool releaseVerified)
    {
        var targetId = FormattableString.Invariant($"pid-{target.ProcessId}-start-{target.StartedUtcTicks}");
        var reading = sample.Sample.Reading;
        if (!context.Request.WritesGame || context.Request.DelegatedInput || !OwnsInput(context) ||
            context.Request.Target != targetId || binding.TargetId != targetId || sample.Recognition.Frame.Binding != binding ||
            target.Handle == 0 || target.ProcessId <= 0 || target.StartedUtcTicks <= 0 || target.ProcessName != "WizardGraphicalClient" ||
            !control.TargetCurrent || control.TargetHandle != target.Handle || control.ExpectedGeometry != control.ActualGeometry ||
            !ModuleRecognition.ValidGeometry(captureGeometry) || sample.Geometry != captureGeometry ||
            control.AdmissionFailure is not null || control.InspectionFailure is not null ||
            reading.Target != target || reading.RunId != context.Request.Id || reading.SchemaVersion != 1 ||
            reading.Operation != W101UiTreeOperation.Version || reading.SourceSha256 != WizwalkerOperation.SourceSha256 ||
            reading.Status != "observed" || !reading.CleanupConfirmed || !reading.HookRestored || now.Kind != DateTimeKind.Utc)
            return null;

        // The worker timestamps loading polls independently and intentionally drops
        // tree evidence while loading. Preserve a positive loading-only sample.
        bool loadingOnly = reading.Loading == true && reading.StatesObservedUtcTicks == 0;
        var stamp = loadingOnly ? reading.ObservedUtcTicks : reading.StatesObservedUtcTicks;
        if (stamp <= 0 || stamp > reading.ObservedUtcTicks || reading.ObservedUtcTicks > now.Ticks ||
            !Fresh(new DateTime(stamp, DateTimeKind.Utc), now) || reading.Loading is not null && reading.LoadingSamples < 1 ||
            !loadingOnly && reading.TreeSamples < 2)
            return null;

        bool idle = control.Ready && reading.Loading == false && W101IdleCycleOperation.Observe(target,
            sample, binding, control.NowMs, now.Ticks).Scene == "NativeIdle";
        return new(targetId, new(stamp, DateTimeKind.Utc), new()
        {
            StopRequested = control.OperatorStopped || control.Cancelled || control.Stopping,
            OperatorPaused = control.OperatorPaused,
            UserTakeover = control.EscapeRequested || control.ActivityRevision != control.Baseline,
            ReleaseVerified = releaseVerified,
            TargetVerified = true,
            InputOwned = true,
            Focused = control.Ready,
            ObservationFresh = true,
            Loading = reading.Loading
        }, NativeIdleVerified: idle);
    }

    internal static async Task<W101SafeHarborFinalizationResult> RunAsync(OperationContext context,
        OperationOutcome body, bool bodyReleaseVerified, W101SafeHarborFinalizationRuntime runtime, CancellationToken token)
    {
        W101SafeHarborDecision? maneuver = null;
        W101SafeHarborManeuverReceipt? receipt = null;
        W101SafeHarborFinalizationResult Finish(OperationState state, string reason)
        {
            var artifacts = receipt is null ? body.Artifacts : body.Artifacts.Concat(receipt.Outcome.Artifacts).ToArray();
            return new(body, new(state, $"{body.Message} Safe Harbor: {reason}.", artifacts), false, maneuver, receipt);
        }
        W101SafeHarborFinalizationResult Uncertain(string reason)
        {
            context.Input?.RequireRecovery(reason);
            return Finish(OperationState.CleanupFailed, reason);
        }
        if (!bodyReleaseVerified || body.State == OperationState.CleanupFailed || context.Input?.RecoveryRequired == true)
            return Uncertain("Routine input release could not be verified");
        if (body.State == OperationState.Cancelled || token.IsCancellationRequested)
            return Finish(OperationState.Cancelled, "Routine cancelled");

        using var deadline = CancellationTokenSource.CreateLinkedTokenSource(token);
        deadline.CancelAfter(TimeSpan.FromSeconds(W101VisitPolicy.IdleBudgetSeconds));
        DateTime Now() => runtime.UtcNow?.Invoke() ?? DateTime.UtcNow;
        bool Ready() => !deadline.IsCancellationRequested && context.Request.WritesGame && !context.Request.DelegatedInput &&
            OwnsInput(context) && runtime.Ready();
        bool Current(W101SafeHarborObservation evidence) => !string.IsNullOrWhiteSpace(context.Request.Target) &&
            evidence.TargetId == context.Request.Target && Fresh(evidence.ObservedUtc, Now());
        W101SafeHarborFinalizationResult Interrupted(string reason) => Finish(context.Input?.RecoveryRequired == true
            ? OperationState.CleanupFailed : token.IsCancellationRequested ? OperationState.Cancelled : OperationState.Interrupted, reason);
        W101SafeHarborFinalizationResult AuthorizeIdle(W101SafeHarborObservation evidence) => Ready() && Current(evidence)
            ? new(body, receipt is null ? body : body with { Artifacts = body.Artifacts.Concat(receipt.Outcome.Artifacts).ToArray() }, true, maneuver, receipt)
            : Interrupted("Idle readiness changed after the sanctuary observation");

        async Task<W101SafeHarborObservation?> ObserveAsync()
        {
            if (!Ready()) return null;
            var evidence = await runtime.Observe(context, deadline.Token).ConfigureAwait(false);
            return evidence is not null && Ready() && Current(evidence) ? evidence : null;
        }

        try
        {
            var before = await ObserveAsync().ConfigureAwait(false);
            if (before is null) return Interrupted("Current owned observation unavailable");
            var decision = W101SafeHarborPolicy.Decide(before.State);
            if (decision == W101SafeHarborDecision.InputRecoveryRequired)
                return Uncertain("Observed input release could not be verified");
            if (decision == W101SafeHarborDecision.EnsureIdle) return AuthorizeIdle(before);
            if (decision is not (W101SafeHarborDecision.Escape or W101SafeHarborDecision.GoHome or W101SafeHarborDecision.GoCommons))
                return Interrupted($"Recovery deferred ({decision})");

            bool MayDispatch() => Ready() && Current(before);
            if (!MayDispatch()) return Interrupted("Recovery readiness changed before dispatch");
            maneuver = decision;
            try
            {
                receipt = await runtime.Maneuver(context, decision, MayDispatch, deadline.Token).ConfigureAwait(false);
            }
            catch (Exception error)
            {
                return Uncertain($"Maneuver ended without a release receipt ({error.GetType().Name})");
            }

            if (!receipt.ReleaseVerified || receipt.Outcome.State == OperationState.CleanupFailed || context.Input?.RecoveryRequired == true)
                return Uncertain("Maneuver input release could not be verified");
            if (!receipt.ArrivalVerified || receipt.Outcome.State != OperationState.Completed ||
                receipt.ReleasedUtc.Kind != DateTimeKind.Utc || receipt.ReleasedUtc < before.ObservedUtc || receipt.ReleasedUtc > Now())
                return Interrupted("Maneuver has no verified arrival after release");

            var after = await ObserveAsync().ConfigureAwait(false);
            if (after is null || after.ObservedUtc <= receipt.ReleasedUtc)
                return Interrupted("Fresh post-release sanctuary evidence unavailable");
            decision = W101SafeHarborPolicy.Decide(after.State);
            if (decision == W101SafeHarborDecision.InputRecoveryRequired)
                return Uncertain("Post-maneuver input release could not be verified");
            return decision == W101SafeHarborDecision.EnsureIdle
                ? AuthorizeIdle(after)
                : Interrupted($"Sanctuary unverified ({decision})");
        }
        catch (Exception error)
        {
            return Interrupted($"Recovery observation interrupted ({error.GetType().Name})");
        }
    }

    private static bool Fresh(DateTime observed, DateTime now) =>
        observed.Kind == DateTimeKind.Utc && observed <= now && now - observed <= TimeSpan.FromSeconds(2);

    private static bool OwnsInput(OperationContext context) =>
        context.Input is { CanDispatch: true } && ReferenceEquals(GameInputLease.Current, context.Input);
}
