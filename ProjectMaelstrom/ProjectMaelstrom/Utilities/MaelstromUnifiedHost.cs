using System.Drawing;
using System.Text.Json;

namespace ProjectMaelstrom.Utilities;

internal enum CaptureGridPane
{
    TopLeft, TopCenter, TopRight,
    MidLeft, Center, MidRight,
    BottomLeft, BottomCenter, BottomRight
}

internal sealed record AppropriatedPaneSlice(CaptureGridPane Pane, CaptureView View, Bitmap Image) : IDisposable
{
    public void Dispose() => Image.Dispose();
}

internal sealed record MemoryBlockSpec(string BlockId, string RegionKind, ulong BaseAddress,
    ulong PointerOffset, uint ByteLength, string BuildHash, bool Readable, bool DeducibleFallback, int Priority);

internal sealed record MemoryShiftRecord(string BlockId, ulong OldBase, ulong NewBase, long OffsetDelta);

internal sealed record MemoryValidationSummary(long FreshRunId, bool BuildHashMatched,
    IReadOnlyList<MemoryShiftRecord> ShiftsDetected, IReadOnlyList<string> ActiveBlocks,
    IReadOnlyList<string> DeducibleBlocks, int DefragmentedSlots);

internal sealed record UnifiedRouteHop(string From, string To, double EstimatedMs, double HeadingDeg,
    double DistanceUnits, string ActionLabel);

internal sealed record UnifiedRouteResult(bool Found, string Origin, string Destination,
    double TotalEstimatedMs, IReadOnlyList<UnifiedRouteHop> Hops, string? Error = null);

/// <summary>
/// Complementary C# host facade uniting <see cref="GameInputRecovery"/>,
/// <see cref="CaptureFrameViews"/> (`Real`, `Reduced`, and `GridPane` selections),
/// fresh-run memory validation/defragmentation, shared <see cref="W101FairgroundsCycle"/>
/// normalized layouts, Google-Maps style routing (`Here -> X`), and <see cref="MaelstromRustBridge"/>.
/// </summary>
internal static class MaelstromUnifiedHost
{
    private static readonly JsonSerializerOptions Json = new(JsonSerializerDefaults.Web);

    internal static Rectangle GridPaneBounds(CaptureGridPane pane, Size frameSize)
    {
        if (frameSize.Width <= 0 || frameSize.Height <= 0)
            throw new ArgumentOutOfRangeException(nameof(frameSize));

        int col = (int)pane % 3;
        int row = (int)pane / 3;
        int x0 = (col * frameSize.Width) / 3;
        int x1 = ((col + 1) * frameSize.Width) / 3;
        int y0 = (row * frameSize.Height) / 3;
        int y1 = ((row + 1) * frameSize.Height) / 3;
        return new Rectangle(x0, y0, Math.Max(1, x1 - x0), Math.Max(1, y1 - y0));
    }

    /// <summary>
    /// Appropriates ONLY the requested views (`Real`, `Reduced`) and 3x3 grid panes from `frame`.
    /// </summary>
    internal static IReadOnlyList<AppropriatedPaneSlice> AppropriateCapture(
        CaptureFrameViews frame,
        CaptureView viewSelection,
        IReadOnlyList<CaptureGridPane> panes)
    {
        ArgumentNullException.ThrowIfNull(frame);
        ArgumentNullException.ThrowIfNull(panes);
        var slices = new List<AppropriatedPaneSlice>();
        try
        {
            foreach (var view in new[] { CaptureView.Real, CaptureView.Reduced })
            {
                if (!viewSelection.HasFlag(view)) continue;
                if (frame.Size(view) is not { } size) continue;
                foreach (var pane in panes)
                {
                    var rect = GridPaneBounds(pane, size);
                    if (frame.Copy(view, rect) is { } bmp)
                        slices.Add(new AppropriatedPaneSlice(pane, view, bmp));
                }
            }
            return slices;
        }
        catch
        {
            foreach (var s in slices) s.Dispose();
            throw;
        }
    }

    /// <summary>
    /// Ensures every Maelstrom run has recovery verification active before releasing controls,
    /// preventing panic-stops while non-idle by running bounded <see cref="GameInputRecovery"/> on failure/stop.
    /// </summary>
    internal static async Task<(bool CompletedCleanly, InputRecoveryResult? Recovery)> RunWithActiveRecoveryAsync(
        string leaseDirectory,
        Func<CancellationToken, Task> runBody,
        Func<InputRecoveryChallenge, CancellationToken, Task<InputRecoverySample>> verifyCleanup,
        Action releaseInputsOnStop,
        CancellationToken token,
        InputRecoveryRuntime? recoveryRuntime = null)
    {
        ArgumentNullException.ThrowIfNull(runBody);
        ArgumentNullException.ThrowIfNull(verifyCleanup);
        ArgumentNullException.ThrowIfNull(releaseInputsOnStop);

        // Pre-flight check that no unrecovered hold exists before starting non-idle execution.
        if (GameInputLease.Current is { RecoveryRequired: true })
        {
            var pre = recoveryRuntime is null
                ? await GameInputRecovery.RunAsync(leaseDirectory, verifyCleanup, token).ConfigureAwait(false)
                : await GameInputRecovery.RunAsync(leaseDirectory, verifyCleanup, token, recoveryRuntime).ConfigureAwait(false);
            if (!pre.Recovered) return (false, pre);
        }

        try
        {
            await runBody(token).ConfigureAwait(false);
            return (true, null);
        }
        finally
        {
            // Never panic-stop with held keys in a non-idle state: unconditionally release latches.
            releaseInputsOnStop();
        }
    }

    /// <summary>
    /// Validates mapped memory descriptors against freshly observed client memory slots,
    /// detects memory/offset shifts, and defragments stale entries before broadcast.
    /// </summary>
    internal static MemoryValidationSummary ValidateFreshRunMemoryAndDefragment(
        long runId,
        string expectedBuildHash,
        string observedBuildHash,
        IList<MemoryBlockSpec> registry,
        IReadOnlyDictionary<string, (ulong Base, ulong Offset, bool Readable)> clientSample)
    {
        ArgumentNullException.ThrowIfNull(registry);
        ArgumentNullException.ThrowIfNull(clientSample);

        bool buildMatched = string.IsNullOrEmpty(expectedBuildHash) ||
                            string.Equals(expectedBuildHash, observedBuildHash, StringComparison.OrdinalIgnoreCase);

        var shifts = new List<MemoryShiftRecord>();
        for (int i = 0; i < registry.Count; i++)
        {
            var block = registry[i];
            if (!buildMatched)
            {
                registry[i] = block with { Readable = false };
                continue;
            }

            if (clientSample.TryGetValue(block.BlockId, out var obs))
            {
                if (obs.Base != block.BaseAddress || obs.Offset != block.PointerOffset)
                {
                    long delta = unchecked((long)obs.Offset - (long)block.PointerOffset);
                    shifts.Add(new MemoryShiftRecord(block.BlockId, block.BaseAddress, obs.Base, delta));
                }
                registry[i] = block with { BaseAddress = obs.Base, PointerOffset = obs.Offset, Readable = obs.Readable };
            }
            else
            {
                registry[i] = block with { Readable = false };
            }
        }

        // Defragment availability: purge dead holes (neither readable nor visually deducible), compact by priority.
        int before = registry.Count;
        var compacted = registry
            .Where(b => b.Readable || b.DeducibleFallback)
            .OrderByDescending(b => b.Priority)
            .ThenBy(b => b.BlockId, StringComparer.Ordinal)
            .ToList();
        int removed = before - compacted.Count;
        registry.Clear();
        foreach (var item in compacted) registry.Add(item);

        return new MemoryValidationSummary(
            runId,
            buildMatched,
            shifts,
            compacted.Where(b => b.Readable).Select(b => b.BlockId).ToArray(),
            compacted.Where(b => !b.Readable && b.DeducibleFallback).Select(b => b.BlockId).ToArray(),
            removed);
    }

    /// <summary>
    /// Shared normalized button positions (`[0.0, 1.0]`) shared across all W101 Fairgrounds mini-games,
    /// mirroring Rust's `SharedUiLayout::w101_fairgrounds`.
    /// </summary>
    internal static (PointF Play, PointF Close, PointF PlayAgain) SharedFairgroundsButtonsNormalized() =>
        (new PointF(0.50f, 0.78f), new PointF(0.50f, 0.80f), new PointF(0.38f, 0.80f));

    /// <summary>
    /// Computes next step of the unified mini-game loop
    /// (`Sigil -> Selector -> PlayPage -> Board -> Rewards -> RepeatOrReturnToIdle`)
    /// using the data-driven <see cref="W101FairgroundsCycle"/>.
    /// </summary>
    internal static FairgroundsCycleAction NextFairgroundsStep(
        W101FairgroundsCycle cycle,
        FairgroundsScreen observedScreen,
        int roundsCompleted,
        int targetRounds)
    {
        ArgumentNullException.ThrowIfNull(cycle);
        bool roundsLeft = roundsCompleted < Math.Max(1, targetRounds);
        if (observedScreen == FairgroundsScreen.Rewards && !roundsLeft)
            return FairgroundsCycleAction.Close;
        return cycle.Decide(observedScreen, roundsLeft).Action;
    }

    /// <summary>
    /// Google-Maps style zone/hub routing (`Here -> Destination X`), delegating to the Rust
    /// `MapRouter` over <see cref="MaelstromRustBridge"/> when the native DLL is active, with an
    /// offline deterministic Wizard City shortest-path fallback.
    /// </summary>
    internal static UnifiedRouteResult RouteHereTo(string here, string destinationX, MaelstromRustBridge? rustBridge = null, double nowMs = 0)
    {
        if (rustBridge is { IsCreated: true })
        {
            var json = rustBridge.RouteTo(destinationX, nowMs);
            if (!string.IsNullOrWhiteSpace(json) && !json.Contains("\"error\"", StringComparison.OrdinalIgnoreCase))
            {
                using var doc = JsonDocument.Parse(json);
                var root = doc.RootElement;
                var hops = new List<UnifiedRouteHop>();
                if (root.TryGetProperty("hops", out var arr) && arr.ValueKind == JsonValueKind.Array)
                {
                    foreach (var el in arr.EnumerateArray())
                    {
                        hops.Add(new UnifiedRouteHop(
                            el.GetProperty("from").GetString() ?? "",
                            el.GetProperty("to").GetString() ?? "",
                            el.GetProperty("base_cost_ms").GetDouble(),
                            el.GetProperty("heading_deg").GetDouble(),
                            el.GetProperty("distance_units").GetDouble(),
                            "rust-motion-primitive"));
                    }
                }
                return new UnifiedRouteResult(
                    true,
                    root.GetProperty("origin").GetString() ?? here,
                    root.GetProperty("destination").GetString() ?? destinationX,
                    root.GetProperty("total_estimated_ms").GetDouble(),
                    hops);
            }
        }

        // Canonical Wizard City fallback graph (Here -> X)
        var normalizedOrigin = NormalizeHub(here);
        var normalizedDest = NormalizeHub(destinationX);
        if (string.Equals(normalizedOrigin, normalizedDest, StringComparison.OrdinalIgnoreCase))
            return new UnifiedRouteResult(true, normalizedOrigin, normalizedDest, 0, Array.Empty<UnifiedRouteHop>());

        var edges = new UnifiedRouteHop[]
        {
            new("TheCommons", "Ravenwood", 4500, 0, 140, "Enter Ravenwood"),
            new("Ravenwood", "TheCommons", 4500, 180, 140, "Enter The Commons"),
            new("TheCommons", "PetPavilion", 5200, 90, 160, "Enter Pet Pavilion"),
            new("PetPavilion", "TheCommons", 5200, 270, 160, "Exit Pet Pavilion"),
            new("TheCommons", "Fairegrounds", 3800, 315, 110, "Walk to Fairegrounds"),
            new("Fairegrounds", "TheCommons", 3800, 135, 110, "Walk to Commons"),
            new("TheCommons", "OldeTown", 4800, 45, 150, "Enter Olde Town"),
            new("OldeTown", "TheCommons", 4800, 225, 150, "Enter The Commons"),
            new("OldeTown", "OldeTown.Bazaar", 2600, 90, 80, "Enter Bazaar"),
            new("OldeTown.Bazaar", "OldeTown", 2600, 270, 80, "Exit Bazaar"),
        };

        var dist = new Dictionary<string, double>(StringComparer.OrdinalIgnoreCase) { [normalizedOrigin] = 0 };
        var prev = new Dictionary<string, UnifiedRouteHop>(StringComparer.OrdinalIgnoreCase);
        var queue = new PriorityQueue<string, double>();
        queue.Enqueue(normalizedOrigin, 0);

        while (queue.TryDequeue(out var curr, out var cost))
        {
            if (string.Equals(curr, normalizedDest, StringComparison.OrdinalIgnoreCase))
            {
                var path = new List<UnifiedRouteHop>();
                var cursor = curr;
                while (prev.TryGetValue(cursor, out var hop))
                {
                    path.Add(hop);
                    cursor = hop.From;
                    if (string.Equals(cursor, normalizedOrigin, StringComparison.OrdinalIgnoreCase)) break;
                }
                path.Reverse();
                return new UnifiedRouteResult(true, normalizedOrigin, normalizedDest, cost, path);
            }
            foreach (var edge in edges.Where(e => string.Equals(e.From, curr, StringComparison.OrdinalIgnoreCase)))
            {
                double next = cost + edge.EstimatedMs;
                if (!dist.TryGetValue(edge.To, out var existing) || next < existing)
                {
                    dist[edge.To] = next;
                    prev[edge.To] = edge;
                    queue.Enqueue(edge.To, next);
                }
            }
        }
        return new UnifiedRouteResult(false, normalizedOrigin, normalizedDest, 0, Array.Empty<UnifiedRouteHop>(),
            $"No connected route from '{normalizedOrigin}' to '{normalizedDest}'.");
    }

    private static string NormalizeHub(string raw) => raw.Trim().ToLowerInvariant() switch
    {
        "commons" or "the commons" or "wizardcity_commons" or "wizardcity_thecommons" => "TheCommons",
        "ravenwood" or "wizardcity_ravenwood" => "Ravenwood",
        "fairgrounds" or "fairegrounds" or "wizardcity_fairgrounds" or "wizardcity_fairegrounds" => "Fairegrounds",
        "pet games" or "pet pavilion" or "wizardcity_petpavilion" => "PetPavilion",
        "oldetown" or "wizardcity_oldetown" => "OldeTown",
        "bazaar" => "OldeTown.Bazaar",
        "unicorn way" or "wizardcity_unicornway" => "UnicornWay",
        _ => raw.Trim()
    };

    // -----------------------------------------------------------------------
    // Experience Loop Phase 1 & 2: Episode Recorder, Receipt-Gated Scorer & A/B Profile Registry
    // -----------------------------------------------------------------------

    internal sealed record MovementProfileVersion(int Version, string Name, double EnemyRepelWeight,
        double ReagentAttractWeight, DirectionFieldOptions FieldOptions);

    internal sealed record EpisodeStepSample(double TimestampMs, double GoalHeading, double ResolvedHeading,
        double HazardClearance, double DistanceStep, bool ReceiptConfirmed);

    internal sealed record EpisodeRecord(string EpisodeId, int ProfileVersion, string Zone, string Destination,
        double PlannedDistance, double TraveledDistance, int NearMisses, int RecoveryStops,
        bool GoalCompleted, bool CleanupReceiptConfirmed, IReadOnlyList<EpisodeStepSample> Steps);

    internal sealed record EpisodeScore(double Efficiency, double Smoothness, double Safety,
        double GoalCompletion, double Composite, bool ReceiptVerified);

    internal sealed record AbQualificationResult(int BaselineVersion, int CandidateVersion, bool Qualified,
        string Reason, double BaselineComposite, double CandidateComposite);

    internal static EpisodeScore ScoreEpisode(EpisodeRecord episode)
    {
        ArgumentNullException.ThrowIfNull(episode);
        if (!episode.CleanupReceiptConfirmed || episode.Steps.Any(s => !s.ReceiptConfirmed))
            throw new InvalidOperationException("No episode score without a verified cleanup/completion receipt.");

        double efficiency = episode.TraveledDistance > 1e-6 && episode.PlannedDistance > 0
            ? Math.Clamp(episode.PlannedDistance / episode.TraveledDistance, 0.0, 1.0)
            : episode.GoalCompleted ? 1.0 : 0.0;

        double totalTurn = 0;
        for (int i = 1; i < episode.Steps.Count; i++)
        {
            double delta = Math.Abs(episode.Steps[i].ResolvedHeading - episode.Steps[i - 1].ResolvedHeading);
            if (delta > Math.PI) delta = (2 * Math.PI) - delta;
            totalTurn += delta;
        }
        double smoothness = 1.0 / (1.0 + totalTurn / Math.Max(1, episode.Steps.Count));
        double safety = Math.Clamp(1.0 - (episode.NearMisses * 0.25 + episode.RecoveryStops * 0.20), 0.0, 1.0);
        double goalCompletion = episode.GoalCompleted ? 1.0 : 0.0;
        double composite = efficiency * 0.30 + smoothness * 0.20 + safety * 0.30 + goalCompletion * 0.20;
        return new EpisodeScore(efficiency, smoothness, safety, goalCompletion, composite, true);
    }

    internal sealed class ProfileVersionStore
    {
        private readonly Dictionary<int, MovementProfileVersion> _profiles = new();
        public int ActiveVersion { get; private set; } = 1;
        public int? PreviousVersion { get; private set; }

        public ProfileVersionStore()
        {
            _profiles[1] = new(1, "baseline-v1", 1.4, 0.45, new DirectionFieldOptions());
        }

        public MovementProfileVersion Active => _profiles[ActiveVersion];

        public void Register(MovementProfileVersion profile) => _profiles[profile.Version] = profile;

        public AbQualificationResult QualifyAb(int baselineVersion, int candidateVersion,
            IReadOnlyList<EpisodeRecord> baselineEpisodes, IReadOnlyList<EpisodeRecord> candidateEpisodes)
        {
            if (!_profiles.ContainsKey(baselineVersion) || !_profiles.ContainsKey(candidateVersion))
                throw new InvalidOperationException("Missing profile version for A/B replay qualification.");
            if (baselineEpisodes.Count == 0 || candidateEpisodes.Count == 0)
                throw new InvalidDataException("A/B qualification requires saved episodes for both profiles.");

            var baseScores = baselineEpisodes.Select(ScoreEpisode).ToArray();
            var candScores = candidateEpisodes.Select(ScoreEpisode).ToArray();
            double baseComp = baseScores.Average(s => s.Composite);
            double candComp = candScores.Average(s => s.Composite);
            double baseGoal = baseScores.Average(s => s.GoalCompletion);
            double candGoal = candScores.Average(s => s.GoalCompletion);

            bool ok = candGoal + 1e-9 >= baseGoal && candComp > baseComp;
            string reason = candGoal + 1e-9 < baseGoal ? "Rejected: goal completion regression." :
                candComp <= baseComp ? "Rejected: no composite score improvement." :
                "Qualified: efficiency/safety improved with no goal regression.";
            return new(baselineVersion, candidateVersion, ok, reason, baseComp, candComp);
        }

        public void Adopt(int version, bool ownerApproved)
        {
            if (!ownerApproved) throw new InvalidOperationException("Owner/coordinator approval is required.");
            if (!_profiles.ContainsKey(version)) throw new InvalidOperationException("Profile not registered.");
            if (version != ActiveVersion)
            {
                PreviousVersion = ActiveVersion;
                ActiveVersion = version;
            }
        }

        public int Rollback()
        {
            if (PreviousVersion is not { } prev) throw new InvalidOperationException("No previous profile for rollback.");
            PreviousVersion = ActiveVersion;
            ActiveVersion = prev;
            return ActiveVersion;
        }
    }

    // -----------------------------------------------------------------------
    // Robotics Phase 0-2 Parity: Catmull-Rom Spline + S-Curve Speed Profile + Replay
    // -----------------------------------------------------------------------

    internal sealed record SpeedProfilePoint(double X, double Y, double ArcDistance, double Curvature,
        double TargetVelocity, double SpeedScale, double LookaheadDistance);

    internal static IReadOnlyList<SpeedProfilePoint> SmoothSpeedProfile(
        IReadOnlyList<(double X, double Y)> waypoints,
        int samplesPerSegment = 8,
        double maxLinearVelocity = 25.0,
        double maxAngularVelocity = 3.0,
        double linearAccel = 50.0,
        double linearDecel = 60.0)
    {
        ArgumentNullException.ThrowIfNull(waypoints);
        if (waypoints.Count < 2) throw new InvalidDataException("A spline needs at least two waypoints.");
        if (samplesPerSegment is < 1 or > 64) throw new ArgumentOutOfRangeException(nameof(samplesPerSegment));
        if (!double.IsFinite(maxLinearVelocity) || maxLinearVelocity <= 0 ||
            !double.IsFinite(maxAngularVelocity) || maxAngularVelocity <= 0 ||
            !double.IsFinite(linearAccel) || linearAccel <= 0 ||
            !double.IsFinite(linearDecel) || linearDecel <= 0)
            throw new InvalidDataException("Kinematic limits must be finite and strictly positive.");
        foreach (var wp in waypoints)
            if (!double.IsFinite(wp.X) || !double.IsFinite(wp.Y))
                throw new InvalidDataException("Waypoints must be finite.");

        var smoothed = new List<(double X, double Y)>((waypoints.Count - 1) * samplesPerSegment + 1);
        for (int i = 0; i < waypoints.Count - 1; i++)
        {
            var p0 = waypoints[Math.Max(0, i - 1)];
            var p1 = waypoints[i];
            var p2 = waypoints[i + 1];
            var p3 = waypoints[Math.Min(waypoints.Count - 1, i + 2)];
            for (int step = 0; step < samplesPerSegment; step++)
            {
                double t = step / (double)samplesPerSegment;
                double t2 = t * t, t3 = t2 * t;
                double Eval(double a, double b, double c, double d) => 0.5 * ((2 * b) + (-a + c) * t +
                    (2 * a - 5 * b + 4 * c - d) * t2 + (-a + 3 * b - 3 * c + d) * t3);
                smoothed.Add((Eval(p0.X, p1.X, p2.X, p3.X), Eval(p0.Y, p1.Y, p2.Y, p3.Y)));
            }
        }
        smoothed.Add(waypoints[^1]);

        int n = smoothed.Count;
        var arc = new double[n];
        for (int i = 1; i < n; i++)
        {
            double dx = smoothed[i].X - smoothed[i - 1].X, dy = smoothed[i].Y - smoothed[i - 1].Y;
            arc[i] = arc[i - 1] + Math.Sqrt(dx * dx + dy * dy);
        }

        var curv = new double[n];
        var vel = Enumerable.Repeat(maxLinearVelocity, n).ToArray();
        for (int i = 1; i < n - 1; i++)
        {
            var (ax, ay) = smoothed[i - 1];
            var (bx, by) = smoothed[i];
            var (cx, cy) = smoothed[i + 1];
            double v1x = bx - ax, v1y = by - ay, v2x = cx - bx, v2y = cy - by;
            double n1 = Math.Sqrt(v1x * v1x + v1y * v1y);
            double n2 = Math.Sqrt(v2x * v2x + v2y * v2y);
            double sx = v1x + v2x, sy = v1y + v2y;
            double n3 = Math.Sqrt(sx * sx + sy * sy);
            double k = (n1 == 0 || n2 == 0 || n3 == 0) ? 0.0 : Math.Abs(v1x * v2y - v1y * v2x) / (n1 * n2 * n3);
            curv[i] = k;
            if (k > 1e-6) vel[i] = Math.Min(maxLinearVelocity, maxAngularVelocity / k);
        }
        vel[n - 1] = 0.0;
        vel[0] = Math.Min(vel[0], Math.Max(1.0, 0.35 * maxLinearVelocity));
        for (int i = 1; i < n; i++)
        {
            double ds = Math.Max(0.0, arc[i] - arc[i - 1]);
            vel[i] = Math.Min(vel[i], Math.Sqrt(vel[i - 1] * vel[i - 1] + 2 * linearAccel * ds));
        }
        for (int i = n - 2; i >= 0; i--)
        {
            double ds = Math.Max(0.0, arc[i + 1] - arc[i]);
            vel[i] = Math.Min(vel[i], Math.Sqrt(vel[i + 1] * vel[i + 1] + 2 * linearDecel * ds));
        }

        var profile = new List<SpeedProfilePoint>(n);
        for (int i = 0; i < n; i++)
        {
            double u = Math.Clamp(vel[i] / maxLinearVelocity, 0.0, 1.0);
            double su = u * u * (3.0 - 2.0 * u);
            double shapedV = su * maxLinearVelocity;
            double scale = i + 1 == n ? 0.0 : Math.Clamp(su, 0.15, 1.0);
            profile.Add(new(smoothed[i].X, smoothed[i].Y, arc[i], curv[i], shapedV, scale, 12.0 + 0.8 * shapedV));
        }
        return profile;
    }

    // -----------------------------------------------------------------------
    // Aerospace Dual-Channel Voter & Autonomous-Vehicle Shadow Mode Parity
    // -----------------------------------------------------------------------

    internal sealed record SensorVoteSummary(bool Agreed, string SelectedState, bool FallbackToVisual, string Reason);

    internal static SensorVoteSummary VoteSensorChannels(string memoryState, string visualState)
    {
        string mem = (memoryState ?? string.Empty).Trim();
        string vis = (visualState ?? string.Empty).Trim();
        bool memUnknown = string.IsNullOrEmpty(mem) || mem.Equals("Unknown", StringComparison.OrdinalIgnoreCase);
        bool visUnknown = string.IsNullOrEmpty(vis) || vis.Equals("Unknown", StringComparison.OrdinalIgnoreCase);
        if (memUnknown && visUnknown)
            return new(false, "Unknown", true, "Both memory and visual channels unavailable; fail closed.");
        if (memUnknown)
            return new(true, vis, true, "Memory channel unavailable; using visual deducible state.");
        if (visUnknown)
            return new(true, mem, false, "Visual channel unavailable; using validated memory state.");
        if (mem.Equals(vis, StringComparison.OrdinalIgnoreCase))
            return new(true, vis, false, "Memory and visual channels agree.");
        return new(false, vis, true, $"Dual-channel disagreement (memory='{mem}' vs visual='{vis}'); fail closed to visual.");
    }

    internal sealed record ShadowReplayReport(int SampleCount, double MeanAngularErrorDeg,
        double MeanAgreementCosine, double AlignedRatio);

    /// <summary>
    /// Runs <see cref="PathFollower"/> in zero-input Shadow Mode over real human operator pose traces,
    /// measuring heading alignment and angular divergence without issuing any game input.
    /// </summary>
    internal static ShadowReplayReport EvaluateShadowModeComparison(
        IReadOnlyList<PathPoint> route,
        IReadOnlyList<PathObservation> humanSamples,
        PathFollowerOptions options)
    {
        ArgumentNullException.ThrowIfNull(route);
        ArgumentNullException.ThrowIfNull(humanSamples);
        ArgumentNullException.ThrowIfNull(options);
        var follower = new PathFollower(route, options);
        var errorsRad = new List<double>(humanSamples.Count);
        foreach (var sample in humanSamples)
        {
            var motion = follower.Observe(sample, sample.TimeMs);
            if (motion.State is "stopped" or "invalidated" or "blocked") break;
            if (motion.SequenceId > 0 && (motion.Forward || motion.Turn != 0))
            {
                // Shadow Mode does not actuate hardware; close synthetic shadow observation cycle cleanly.
                follower.RecordApplied(motion, new(motion.SequenceId, true, sample.TimeMs, sample.TimeMs, null, sample.TimeMs));
            }
            if (motion.State is "follow")
            {
                errorsRad.Add(Math.Abs(motion.HeadingError));
            }
        }
        if (errorsRad.Count == 0)
            return new(0, 0, 0, 0);
        double meanErrDeg = errorsRad.Average(r => r * (180.0 / Math.PI));
        double meanCos = errorsRad.Average(Math.Cos);
        double aligned = errorsRad.Count(r => r <= 0.35) / (double)errorsRad.Count;
        return new(errorsRad.Count, meanErrDeg, meanCos, aligned);
    }

    internal static (bool Accepted, double Displacement, double MaxAllowed, string Reason) EvaluateInnovationGate(
        double startX, double startY, double endX, double endY,
        double elapsedMs, double maxSpeedPerSec = 400.0, double marginUnits = 35.0)
    {
        if (!double.IsFinite(startX) || !double.IsFinite(startY) ||
            !double.IsFinite(endX) || !double.IsFinite(endY) ||
            !double.IsFinite(elapsedMs) || elapsedMs < 0)
            return (false, double.NaN, 0, "Non-finite pose or negative elapsed time.");
        double disp = Math.Sqrt(Math.Pow(endX - startX, 2) + Math.Pow(endY - startY, 2));
        double maxAllowed = Math.Max(1.0, maxSpeedPerSec) * (elapsedMs / 1000.0) + marginUnits;
        return disp <= maxAllowed
            ? (true, disp, maxAllowed, "Pose displacement within kinematic envelope.")
            : (false, disp, maxAllowed, $"Pose teleport outlier rejected: disp={disp:F1} > allowed={maxAllowed:F1}.");
    }

    // -----------------------------------------------------------------------
    // Provider / Consumer + Owner / Borrower Data-Service Truth Bridge
    // -----------------------------------------------------------------------

    /// <summary>
    /// Converts a Rust <c>MaelstromDataServer</c> <c>BroadcastSnapshot</c> JSON payload (the single
    /// Data Service truth) into <see cref="JobFacts"/> for <see cref="JobDeckService"/> and UI consumers.
    /// </summary>
    internal static JobFacts SnapshotToJobFacts(
        string broadcastJson,
        string gameId,
        string targetId,
        DateTime observedUtc)
    {
        if (string.IsNullOrWhiteSpace(broadcastJson))
            throw new InvalidDataException("BroadcastSnapshot JSON cannot be empty.");
        using var doc = JsonDocument.Parse(broadcastJson);
        var root = doc.RootElement;
        var values = new Dictionary<string, JsonElement>(StringComparer.Ordinal);

        if (root.TryGetProperty("zone", out var z) && z.ValueKind == JsonValueKind.String && !string.IsNullOrWhiteSpace(z.GetString()))
            values["area"] = JsonSerializer.SerializeToElement(z.GetString()!);
        if (root.TryGetProperty("potions", out var pot) && pot.ValueKind == JsonValueKind.Number)
            values["potions"] = pot.Clone();
        if (root.TryGetProperty("health_ratio", out var hr) && hr.ValueKind == JsonValueKind.Number)
            values["health"] = JsonSerializer.SerializeToElement(hr.GetDouble() * 100.0);
        if (root.TryGetProperty("mana_ratio", out var mr) && mr.ValueKind == JsonValueKind.Number)
            values["mana"] = JsonSerializer.SerializeToElement(mr.GetDouble() * 100.0);
        if (root.TryGetProperty("in_combat", out var ic) && ic.ValueKind is JsonValueKind.True or JsonValueKind.False)
            values["nativeIdle"] = JsonSerializer.SerializeToElement(!ic.GetBoolean());

        if (root.TryGetProperty("derived_facts", out var df) && df.ValueKind == JsonValueKind.Object)
        {
            static bool TryNum(JsonElement obj, string key, out double val)
            {
                val = 0;
                return obj.TryGetProperty(key, out var p) && p.ValueKind == JsonValueKind.String &&
                       double.TryParse(p.GetString(), System.Globalization.NumberStyles.Float, System.Globalization.CultureInfo.InvariantCulture, out val) &&
                       double.IsFinite(val);
            }
            static bool TryBool(JsonElement obj, string key, out bool val)
            {
                val = false;
                return obj.TryGetProperty(key, out var p) && p.ValueKind == JsonValueKind.String &&
                       bool.TryParse(p.GetString(), out val);
            }

            if (TryNum(df, "timers.energy_regen_per_min", out var er)) values["energy.regen_per_min"] = JsonSerializer.SerializeToElement(er);
            if (TryNum(df, "timers.energy_eta_full_sec", out var ee)) values["energy.eta_full_sec"] = JsonSerializer.SerializeToElement(ee);
            if (TryNum(df, "timers.health_eta_full_sec", out var he)) values["health.eta_full_sec"] = JsonSerializer.SerializeToElement(he);
            if (TryNum(df, "timers.mana_eta_full_sec", out var me)) values["mana.eta_full_sec"] = JsonSerializer.SerializeToElement(me);
            if (TryBool(df, "timers.home_teleport_ready", out var htr)) values["teleport.home_ready"] = JsonSerializer.SerializeToElement(htr);
            if (TryNum(df, "timers.home_cooldown_sec", out var hcs)) values["teleport.home_cooldown_sec"] = JsonSerializer.SerializeToElement(hcs);
            if (TryBool(df, "timers.commons_teleport_ready", out var ctr)) values["teleport.commons_ready"] = JsonSerializer.SerializeToElement(ctr);
            if (TryNum(df, "timers.commons_cooldown_sec", out var ccs)) values["teleport.commons_cooldown_sec"] = JsonSerializer.SerializeToElement(ccs);
            if (TryNum(df, "timers.sigil_remaining_sec", out var srs)) values["sigil.remaining_sec"] = JsonSerializer.SerializeToElement(srs);

            if (df.TryGetProperty("ui_tree_prompt", out var promptEl) && promptEl.ValueKind == JsonValueKind.String)
            {
                bool visible = !string.IsNullOrWhiteSpace(promptEl.GetString());
                values["interactionPrompt"] = JsonSerializer.SerializeToElement(visible);
                if (visible) values["ui.interactionTitle"] = promptEl.Clone();
            }
        }

        return new JobFacts(gameId, targetId, observedUtc, values, "maelstrom.data-service");
    }

    /// <summary>
    /// Monotonic consumer subscription borrowing truth from <see cref="MaelstromRustBridge.BroadcastSnapshot"/>
    /// and publishing verified <see cref="JobFacts"/> to all downstream subscribers (<see cref="JobDeckService"/>, UI).
    /// </summary>
    internal sealed class MaelstromDataSubscriber : IDisposable
    {
        private readonly Func<string> _pullJson;
        private readonly string _gameId;
        private readonly string _targetId;
        private readonly Func<DateTime> _clock;
        private readonly List<Action<JobFacts>> _consumers = [];
        private bool _disposed;

        public long LastSequence { get; private set; }
        public JobFacts? LatestFacts { get; private set; }
        public string? CandidateBuildHash { get; private set; }

        internal MaelstromDataSubscriber(MaelstromRustBridge bridge, string gameId = "wizard101",
            string targetId = "w101-client", Func<DateTime>? clock = null)
            : this(() => bridge.BroadcastSnapshot(), gameId, targetId, clock)
        {
            ArgumentNullException.ThrowIfNull(bridge);
        }

        internal MaelstromDataSubscriber(Func<string> pullJson, string gameId = "wizard101",
            string targetId = "w101-client", Func<DateTime>? clock = null)
        {
            _pullJson = pullJson ?? throw new ArgumentNullException(nameof(pullJson));
            _gameId = gameId;
            _targetId = targetId;
            _clock = clock ?? (() => DateTime.UtcNow);
        }

        public void Subscribe(Action<JobFacts> consumer)
        {
            ObjectDisposedException.ThrowIf(_disposed, this);
            ArgumentNullException.ThrowIfNull(consumer);
            _consumers.Add(consumer);
        }

        public JobFacts? PollAndNotify()
        {
            ObjectDisposedException.ThrowIf(_disposed, this);
            string json = _pullJson();
            if (string.IsNullOrWhiteSpace(json)) return null;

            using var doc = JsonDocument.Parse(json);
            var root = doc.RootElement;
            long seq = root.TryGetProperty("sequence", out var s) && s.TryGetInt64(out var val) ? val : 0;
            if (seq > 0 && seq <= LastSequence) return null; // Ignore stale/duplicate broadcast frame

            if (root.TryGetProperty("derived_facts", out var df) &&
                df.ValueKind == JsonValueKind.Object &&
                df.TryGetProperty("build_hash_candidate", out var ch) &&
                ch.ValueKind == JsonValueKind.String)
            {
                CandidateBuildHash = ch.GetString();
            }

            LastSequence = Math.Max(LastSequence, seq);
            var facts = SnapshotToJobFacts(json, _gameId, _targetId, _clock());
            LatestFacts = facts;
            foreach (var consumer in _consumers) consumer(facts);
            return facts;
        }

        public void Dispose()
        {
            _disposed = true;
            _consumers.Clear();
        }
    }

    // -----------------------------------------------------------------------
    // Front-End Allowed by Default vs Per-Game Gated Back-End Interaction Layer
    // -----------------------------------------------------------------------

    internal enum InteractionChannel { FrontendUi, BackendMemoryRead, BackendHook, BackendWrite, PacketOrBinaryInjection }

    internal sealed record BackendInteractionPolicy(string GameId, bool AllowBackendMemoryReads = false,
        bool AllowBackendHooks = false, bool AllowBackendWrites = false)
    {
        internal static BackendInteractionPolicy W101ExceptionDefault() =>
            new("wizard101", AllowBackendMemoryReads: true, AllowBackendHooks: true, AllowBackendWrites: false);
    }

    internal sealed record InteractionDecision(bool Allowed, InteractionChannel Channel, string Reason);

    internal static InteractionDecision AuthorizeInteraction(
        InteractionChannel channel,
        BackendInteractionPolicy policy,
        bool buildHashMatched = true) => channel switch
    {
        InteractionChannel.FrontendUi => new(true, channel, "Frontend UI controller allowed by default."),
        InteractionChannel.PacketOrBinaryInjection => new(false, channel, "Packet/binary injection is permanently excluded."),
        InteractionChannel.BackendMemoryRead => policy.AllowBackendMemoryReads
            ? new(true, channel, $"Backend memory read permitted for {policy.GameId}.")
            : new(false, channel, $"Backend memory read denied by {policy.GameId} policy."),
        InteractionChannel.BackendHook => policy.AllowBackendHooks && buildHashMatched
            ? new(true, channel, $"Backend hook permitted for {policy.GameId}.")
            : new(false, channel, !buildHashMatched
                ? "Backend hook blocked: unreviewed/mismatched build hash."
                : $"Backend hook denied by {policy.GameId} policy."),
        InteractionChannel.BackendWrite => policy.AllowBackendWrites && buildHashMatched
            ? new(true, channel, $"Backend write permitted for {policy.GameId}.")
            : new(false, channel, $"Backend write denied for {policy.GameId} policy."),
        _ => new(false, channel, "Unknown interaction channel.")
    };
}
