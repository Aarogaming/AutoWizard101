namespace ProjectMaelstrom.Utilities;

/// <summary>Inputs to an offline navigation replay: waypoints, synthetic observations and
/// arrival samples. Every value is supplied by the caller; no lease, window or hook is used.</summary>
internal sealed record NavigationReplayInput(
    IReadOnlyList<PathPoint> Points,
    PathFollowerOptions Options,
    IReadOnlyList<PathObservation> Samples,
    NavigationArrivalContract Arrival,
    IReadOnlyList<NavigationArrivalObservation> ArrivalSamples,
    double DispatchedMs,
    double TimeoutMs,
    double MaximumAgeMs);

internal sealed record NavigationReplayResult(
    int Observations,
    string MotionState,
    string MotionReason,
    NavigationArrivalResult Arrival,
    string Receipt);

/// <summary>Pure replay of a qualified route through the real PathFollower and arrival gate.
/// Produces evidence for qualification; it never sends input and never claims an outcome.</summary>
internal static class NavigationReplayService
{
    internal static NavigationReplayResult Run(NavigationReplayInput input)
    {
        ArgumentNullException.ThrowIfNull(input);
        if (input.Points.Count == 0 || input.Samples.Count == 0 || input.ArrivalSamples.Count == 0)
            throw new InvalidDataException("A replay needs points, samples and arrival observations.");
        if (string.IsNullOrWhiteSpace(input.Options.Zone) || input.Options.Zone != input.Arrival.SourceZone)
            throw new InvalidDataException("Follower zone and arrival contract must agree.");
        var follower = new PathFollower(input.Points, input.Options);
        string state = "none", reason = "no-observations";
        foreach (var sample in input.Samples)
        {
            if (!double.IsFinite(sample.TimeMs) || sample.TimeMs < 0)
                throw new InvalidDataException("Sample timestamps must be finite host-clock values.");
            var motion = follower.Observe(sample, sample.TimeMs);
            state = motion.State;
            reason = motion.Reason;
        }
        var gate = new NavigationArrivalGate(input.Arrival, input.DispatchedMs,
            input.TimeoutMs, input.MaximumAgeMs);
        NavigationArrivalResult? arrival = null;
        foreach (var sample in input.ArrivalSamples)
            arrival = gate.Observe(sample, sample.TimeMs);
        return new(input.Samples.Count, state, reason,
            arrival ?? new(NavigationArrivalState.Waiting, "no-arrival-samples", false, null, null, null),
            "offline-replay-only; no input sent, no gameplay outcome verified");
    }
}
