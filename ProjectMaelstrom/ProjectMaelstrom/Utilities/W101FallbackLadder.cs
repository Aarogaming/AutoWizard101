namespace ProjectMaelstrom.Utilities;

/// <summary>Operating tiers, named after (and meant to line up with) the Rust
/// <c>DegradationTier</c> in <c>crates/maelstrom-core/src/ontology.rs</c>.</summary>
internal enum W101FallbackTier
{
    /// <summary>Reviewed build, verified memory telemetry, verified UI, no drift.</summary>
    Full = 0,
    /// <summary>Something is missing or unverified, but at least one verified perception channel remains.
    /// Memory telemetry is off unless it is individually verified.</summary>
    Degraded = 1,
    /// <summary>No dispatch. Either no perception channel is verified, or a hard fault is latched.</summary>
    SafeHalt = 2,
}

/// <summary>What the startup self-checks (--check-hash, --verify-memory, --verify-ui, --verify-settings)
/// and the runtime safety state currently say. A null check means "not run": it is treated as
/// unverified, never as healthy.</summary>
internal sealed record W101FallbackSignals(
    BuildReviewResult? Build,
    bool ProcessObservationAllowed,
    bool? MemoryVerified,
    ClientSettingsResult? Settings,
    UiVerificationResult? Ui,
    bool HardStopLatched = false,
    bool CleanupUncertain = false);

internal sealed record W101FallbackDecision(
    W101FallbackTier Tier,
    W101FallbackTier RawTier,
    bool MemoryTelemetryAllowed,
    bool UiPerceptionUsable,
    bool DispatchAllowed,
    IReadOnlyList<string> Reasons);

/// <summary>
/// The missing controller for the degradation ladder. It is pure policy: it reads verified facts
/// and returns a tier plus what each subsystem may still rely on. It never reads memory, never
/// touches input and never grants anything. <see cref="GameInputLease"/> and the dispatch
/// supervisor still gate every actual action; this can only make them stricter.
///
/// Rules (each is a test):
///  - Unverified is not healthy: a missing check, an unreviewed build or a disabled observation policy
///    each turn memory telemetry off.
///  - A reviewed build hash is not a verified memory layout (see W101BuildHashCheck), so Full also
///    needs <c>MemoryVerified == true</c>.
///  - No verified perception channel at all means SafeHalt (fail closed, not "best effort").
///  - Hard-stop, uncertain cleanup and repeated drift latch SafeHalt until <see cref="OperatorRelease"/>.
///  - Worsening applies at once; improving needs <see cref="RecoveryEvaluations"/> consecutive better
///    evaluations, so one lucky read cannot restore Full.
///  - A non-finite drift reading is a fault, never a clean read.
/// </summary>
internal sealed class W101FallbackController
{
    internal const int RecoveryEvaluations = 3;
    internal const int DriftFaultLimit = 2;

    private bool _initialized;
    private W101FallbackTier _current = W101FallbackTier.SafeHalt;
    private W101FallbackTier _streakWorst = W101FallbackTier.Full;
    private int _betterStreak;
    private int _driftFaults;
    private readonly SortedSet<string> _latches = new(StringComparer.Ordinal);

    internal int ConsecutiveDriftFaults => _driftFaults;
    internal IReadOnlyCollection<string> Latches => _latches;

    internal void RecordDrift(double drift, double tolerance)
    {
        // NaN compares false against everything; treating that as "within tolerance" would let a broken
        // reading restore Full, so anything not provably in tolerance is a fault.
        var withinTolerance = double.IsFinite(drift) && double.IsFinite(tolerance) && tolerance >= 0 && drift <= tolerance;
        _driftFaults = withinTolerance ? 0 : _driftFaults + 1;
        if (_driftFaults >= DriftFaultLimit) _latches.Add("drift-fault-limit");
    }

    /// <summary>One contested or refuted recognition (see <see cref="W101RecognitionChallenger"/>) counts as a drift
    /// fault: the model and the world disagree, and agreement must be re-earned.</summary>
    internal void RecordFault()
    {
        _driftFaults++;
        if (_driftFaults >= DriftFaultLimit) _latches.Add("drift-fault-limit");
    }

    /// <summary>Explicit human/operator acknowledgement. Clears the latch and the drift counter and forces
    /// the next evaluations to re-earn their tier from fresh checks. It cannot clear a signal that is still
    /// asserted (a held hard-stop or uncertain cleanup latches again on the next evaluation).</summary>
    internal void OperatorRelease()
    {
        _latches.Clear();
        _driftFaults = 0;
        _betterStreak = 0;
        _streakWorst = W101FallbackTier.Full;
        _initialized = false;
        _current = W101FallbackTier.SafeHalt;
    }

    internal W101FallbackDecision Evaluate(W101FallbackSignals signals)
    {
        ArgumentNullException.ThrowIfNull(signals);
        var reasons = new List<string>();

        if (signals.HardStopLatched) _latches.Add("hard-stop");
        if (signals.CleanupUncertain) _latches.Add("cleanup-uncertain");
        foreach (var latch in _latches) reasons.Add("latched:" + latch);

        var settingsOk = signals.Settings is { Usable: true };
        var uiUsable = signals.Ui is { Usable: true } && signals.Settings is not { Usable: false };
        if (signals.Ui is null) reasons.Add("ui-unverified");
        else if (!signals.Ui.Usable) reasons.Add("ui-unusable:" + (signals.Ui.RejectedReason ?? "unknown"));
        if (signals.Settings is null) reasons.Add("settings-unverified");
        else if (!settingsOk) reasons.Add("client-settings-unusable");

        if (signals.Build is null) reasons.Add("build-unchecked");
        else if (!signals.Build.Reviewed) reasons.Add("build-unreviewed");
        if (!signals.ProcessObservationAllowed) reasons.Add("process-observation-not-enabled");
        if (signals.MemoryVerified is null) reasons.Add("memory-unverified");
        else if (signals.MemoryVerified == false) reasons.Add("memory-verification-failed");

        var memoryOk = signals.Build is { Reviewed: true } && signals.ProcessObservationAllowed &&
            signals.MemoryVerified == true;

        W101FallbackTier raw;
        if (_latches.Count > 0) raw = W101FallbackTier.SafeHalt;
        else if (!memoryOk && !uiUsable) { raw = W101FallbackTier.SafeHalt; reasons.Add("no-verified-perception"); }
        else if (memoryOk && uiUsable && settingsOk && _driftFaults == 0) raw = W101FallbackTier.Full;
        else raw = W101FallbackTier.Degraded;
        if (_driftFaults > 0 && _driftFaults < DriftFaultLimit) reasons.Add("drift-fault");

        var tier = Apply(raw, reasons);
        var memoryAllowed = memoryOk && tier != W101FallbackTier.SafeHalt;
        var dispatch = tier == W101FallbackTier.Full || tier == W101FallbackTier.Degraded && uiUsable;
        return new(tier, raw, memoryAllowed, uiUsable, dispatch, reasons);
    }

    private W101FallbackTier Apply(W101FallbackTier raw, List<string> reasons)
    {
        if (!_initialized)
        {
            _initialized = true;
            _current = raw;
            _betterStreak = 0;
            return _current;
        }
        if (raw >= _current)
        {
            _current = raw;
            _betterStreak = 0;
            _streakWorst = W101FallbackTier.Full;
            return _current;
        }
        _betterStreak++;
        if (raw > _streakWorst) _streakWorst = raw;
        if (_betterStreak >= RecoveryEvaluations)
        {
            _current = _streakWorst;
            _betterStreak = 0;
            _streakWorst = W101FallbackTier.Full;
        }
        else reasons.Add($"recovering:{_betterStreak}/{RecoveryEvaluations}");
        return _current;
    }
}
