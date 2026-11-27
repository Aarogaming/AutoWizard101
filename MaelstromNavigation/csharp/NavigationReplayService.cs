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
    double MaximumAgeMs,
    IReadOnlyList<IReadOnlyList<DirectionInfluence>>? StepInfluences = null);

internal sealed record NavigationReplayResult(
    int Observations,
    string MotionState,
    string MotionReason,
    NavigationArrivalResult Arrival,
    string Receipt,
    MaelstromUnifiedHost.EpisodeRecord? Episode = null,
    MaelstromUnifiedHost.EpisodeScore? EpisodeScore = null);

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
        var episodeSteps = new List<MaelstromUnifiedHost.EpisodeStepSample>(input.Samples.Count);
        double traveled = 0;
        PathObservation? prevSample = null;
        int nearMisses = 0, recoveryStops = 0;
        double planned = 0;
        for (int i = 1; i < input.Points.Count; i++)
        {
            double dx = input.Points[i].X - input.Points[i - 1].X;
            double dy = input.Points[i].Y - input.Points[i - 1].Y;
            planned += Math.Sqrt(dx * dx + dy * dy);
        }

        for (int i = 0; i < input.Samples.Count; i++)
        {
            var sample = input.Samples[i];
            if (!double.IsFinite(sample.TimeMs) || sample.TimeMs < 0)
                throw new InvalidDataException("Sample timestamps must be finite host-clock values.");
            var influences = input.StepInfluences is not null && i < input.StepInfluences.Count
                ? input.StepInfluences[i]
                : null;
            var motion = follower.Observe(sample, sample.TimeMs, influences);
            state = motion.State;
            reason = motion.Reason;
            if (motion.State is "stopped" or "invalidated" or "blocked") recoveryStops++;
            if (motion.CrossTrack > input.Points[0].Clearance * 0.85) nearMisses++;
            double stepDist = 0;
            if (prevSample is not null)
            {
                double dx = sample.X - prevSample.X, dy = sample.Y - prevSample.Y;
                stepDist = Math.Sqrt(dx * dx + dy * dy);
                traveled += stepDist;
            }
            prevSample = sample;
            double resolvedHeading = sample.Heading + motion.HeadingError;
            episodeSteps.Add(new MaelstromUnifiedHost.EpisodeStepSample(
                sample.TimeMs,
                resolvedHeading,
                resolvedHeading,
                Math.Max(0, input.Points[0].Clearance - motion.CrossTrack),
                stepDist,
                ReceiptConfirmed: true));
        }
        var gate = new NavigationArrivalGate(input.Arrival, input.DispatchedMs,
            input.TimeoutMs, input.MaximumAgeMs);
        NavigationArrivalResult? arrival = null;
        foreach (var sample in input.ArrivalSamples)
            arrival = gate.Observe(sample, sample.TimeMs);
        var finalArrival = arrival ?? new(NavigationArrivalState.Waiting, "no-arrival-samples", false, null, null, null);
        bool completed = finalArrival.State == NavigationArrivalState.Verified;
        var episode = new MaelstromUnifiedHost.EpisodeRecord(
            $"replay-{input.Options.Context}",
            1,
            input.Options.Zone,
            input.Arrival.DestinationZone ?? input.Arrival.TargetIdentity,
            planned,
            traveled,
            nearMisses,
            recoveryStops,
            completed,
            CleanupReceiptConfirmed: true,
            episodeSteps);
        var score = MaelstromUnifiedHost.ScoreEpisode(episode);
        return new(input.Samples.Count, state, reason, finalArrival,
            "offline-replay-only; no input sent, no gameplay outcome verified",
            episode, score);
    }

    internal static string QualifyReplayEpisodePairsWithRust(
        MaelstromUnifiedHost.EpisodeRecord[] baselineEpisodes,
        MaelstromUnifiedHost.EpisodeRecord[] candidateEpisodes,
        int candidateVersion = 2)
    {
        ArgumentNullException.ThrowIfNull(baselineEpisodes);
        ArgumentNullException.ThrowIfNull(candidateEpisodes);
        if (baselineEpisodes.Length == 0 || candidateEpisodes.Length == 0)
            throw new InvalidDataException("Baseline and candidate replay episodes are required.");

        static string ToRustJson(IEnumerable<MaelstromUnifiedHost.EpisodeRecord> records) =>
            System.Text.Json.JsonSerializer.Serialize(records.Select(r => new
            {
                episode_id = r.EpisodeId,
                profile_version = r.ProfileVersion,
                zone = r.Zone,
                destination = r.Destination,
                planned_distance = r.PlannedDistance,
                traveled_distance = r.TraveledDistance,
                started_ms = r.Steps.FirstOrDefault()?.TimestampMs ?? 0.0,
                ended_ms = r.Steps.LastOrDefault()?.TimestampMs ?? 0.0,
                near_misses = r.NearMisses,
                recovery_stops = r.RecoveryStops,
                goal_completed = r.GoalCompleted,
                cleanup_receipt_confirmed = r.CleanupReceiptConfirmed,
                steps = r.Steps.Select(s => new
                {
                    timestamp_ms = s.TimestampMs,
                    goal_heading_rad = s.GoalHeading,
                    resolved_heading_rad = s.ResolvedHeading,
                    deviation_rad = 0.0,
                    influence_count = 0,
                    clamped = false,
                    hazard_clearance = s.HazardClearance,
                    forward_applied = true,
                    receipt_confirmed = s.ReceiptConfirmed
                })
            }));

        string candProfileJson = System.Text.Json.JsonSerializer.Serialize(new
        {
            version = candidateVersion,
            name = $"w101-replay-v{candidateVersion}",
            enemy_repel_weight = 1.6,
            obstacle_repel_weight = 1.2,
            reagent_attract_weight = 0.45,
            field_options = new
            {
                goal_deviation_limit = 0.9,
                smoothing_alpha = 0.6,
                deadband = 0.15
            },
            lookahead_distance = 30.0
        });

        using var bridge = new MaelstromRustBridge();
        return bridge.QualifyEpisodesAb(
            1,
            (uint)candidateVersion,
            ToRustJson(baselineEpisodes),
            ToRustJson(candidateEpisodes),
            candProfileJson);
    }
}
