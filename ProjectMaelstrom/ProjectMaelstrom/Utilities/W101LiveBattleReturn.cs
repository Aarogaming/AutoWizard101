using System.Text.Json;

namespace ProjectMaelstrom.Utilities;

/// <summary>One supervised exterior return candidate under the calling battle lease.
/// The starting sigil, zone, combat exit and pose must all agree before any input.</summary>
internal static class W101LiveBattleReturn
{
    private const string Zone = "Khrysalis/KR_Z00_Hub";
    private const string StartPrompt = "Twoface's Lair", EndPrompt = "Mini Game Sigil";
    // Endpoints from the measured foreground approach and stable destination prompt.
    private static readonly W101PosePoint[] SouthApproach =
        [new(89.67, -2525.23, -226.07), new(104.25, -1867.67, -227.90)];
    private const int MaximumReads = 112;
    private static readonly W101PosePoint LandingCandidate = new(-1200.687, -1821.447, -278.128);
    private static readonly W101PosePoint DefeatLanding = new(-260, -7560, 0);
    // Verified archive floor joins from the observed defeat pad to WorldGateRoute[1].
    private static readonly W101PosePoint[] DefeatConnector =
    [
        DefeatLanding,
        new(61.137207, -7525.063477, 0),
        new(61.137207, -7200, -4.280),
        new(61.137207, -7045.063477, -56.763),
        new(61.137207, -6690, -151.756)
    ];
    private static readonly W101PosePoint[] Route =
    [
        new(-1471.9659423828125, -1987.91748046875, -315.31707763671875),
        new(-1238.811767578125, -1986.193359375, -276.5074462890625),
        new(-502.7519226074219, -1980.748291015625, -227.8983154296875),
        new(28, -1744, -227.89849853515625)
    ];
    private static readonly W101PosePoint[] WorldGateRoute =
    [
        new(440, -7048, -44),
        new(61.137207, -6565.063477, -151.498535),
        new(61.137207, -6085.063477, -159.700195),
        new(61.137207, -5605.063477, -159.700195),
        new(61.137207, -5125.063477, -159.700195),
        new(61.137207, -4645.063477, -159.700195),
        new(61.137207, -4165.063477, -159.700195),
        new(61.137207, -3685.063477, -159.803711),
        new(61.137207, -3205.063477, -194.154297),
        new(8.605110, -1816.867310, -227.898437),
        Route[^1]
    ];

    internal static async Task<OperationOutcome> RunAsync(OperationContext owner, WizwalkerTarget target,
        WizwalkerLaunch launch, W101ControlScope scope, CancellationToken token, bool fromVerifiedExit = false,
        bool fromWorldGate = false, bool toDungeon = false, bool allowSouthApproach = false)
    {
        var directory = Path.Combine(owner.Directory, "bastion-return");
        Directory.CreateDirectory(directory);
        var context = owner with { Directory = directory };
        using var deadline = CancellationTokenSource.CreateLinkedTokenSource(token);
        deadline.CancelAfter(TimeSpan.FromMinutes(fromWorldGate ? 7 : 4));
        var bounded = deadline.Token;
        var route = fromWorldGate ? WorldGateRoute : toDungeon ? Route.Reverse().ToArray() : Route;
        var startPrompt = fromWorldGate ? "World Gate" : toDungeon ? EndPrompt : StartPrompt;
        var endPrompt = toDungeon ? StartPrompt : EndPrompt;
        int reads = 0, reached = 0;
        int resumes = 0;
        long latestPose = 0;
        string? wizard = null;
        bool departureAttempted = false;
        bool departurePositionVerified = false;
        bool defeatConnector = false;
        bool southConnector = false;
        bool finalApproach = false;
        var steps = new List<object>();
        var observations = new List<object>();
        double sessionTurnRate = 2.5;
        var artifacts = new List<string>();
        bool Ready() => !bounded.IsCancellationRequested && owner.Request.WritesGame && !owner.Request.DelegatedInput &&
            owner.Request.Target == ModuleOwnedInput.TargetId(target.Window) && owner.Input is { CanDispatch: true } &&
            ReferenceEquals(owner.Input, GameInputLease.Current) && target.IsCurrent() && scope.Ready();
        OperationOutcome Finish(OperationState state, string reason)
        {
            if (owner.Input?.RecoveryRequired == true) state = OperationState.CleanupFailed;
            var report = Path.Combine(directory, "bastion-return.json");
            GameExperiments.WriteAtomic(report, new { schemaVersion = 1, state, reason, zone = Zone, reads, reached,
                startPrompt, endPrompt, route, nativeIdleVerified = !toDungeon && state == OperationState.Completed,
                evidence = finalApproach ? "observed-minigame-final-leg" : southConnector ? "measured-south-sigil-approach" : defeatConnector ? "observed-defeat-spawn-archive-graph" :
                    fromWorldGate ? "observed-world-gate-archive-graph-candidate" : "reversed-owned-outbound-measurements", steps, observations });
            return new(state, reason, [report, .. artifacts]);
        }

        async Task<W101UiTreeResult?> ReadAsync(bool sampleArrival = false)
        {
            for (var attempt = 0; attempt < 4 && reads < MaximumReads; attempt++)
            {
                if (!Ready() && (!scope.CanWaitForFocus() ||
                    !await scope.ResumeWithCountdownAsync(Path.Combine(directory, $"return-resume-{++resumes:D2}"), bounded).ConfigureAwait(false)))
                    return null;
                var folder = Path.Combine(directory, $"sample-{++reads:D2}");
                Directory.CreateDirectory(folder);
                W101UiTreeResult read;
                try
                {
                    read = await W101UiTreeOperation.ReadOwnedAsync(context with { Directory = folder }, target, launch, 0,
                        bounded, includePoseContext: true, includeCombatContext: true, movingPoseSeconds: sampleArrival ? 1 : 0,
                        expectedWizard: wizard, expectedZone: Zone, onSample: sampleArrival ? sample =>
                            observations.Add(new { sample = reads, fastPose = sample }) : null).ConfigureAwait(false);
                }
                catch (InvalidOperationException) when (Ready() && File.Exists(Path.Combine(folder, "read-00", "ui-result.json")))
                {
                    var rejected = JsonSerializer.Deserialize<W101UiTreeResult>(
                        GameExperiments.BoundedBytes(Path.Combine(folder, "read-00", "ui-result.json"), W101UiTreeOperation.MaximumResultBytes),
                        WizwalkerOperation.Json);
                    if (rejected?.Target != target || rejected.RunId != context.Request.Id ||
                        !rejected.CleanupConfirmed || !rejected.HookRestored || rejected.PoseCandidate is not null ||
                        rejected.PoseFailure is not { ValueKind: JsonValueKind.Object } failure ||
                        !failure.TryGetProperty("kind", out var kind) || kind.GetString() != "TimeoutError")
                        throw;
                    observations.Add(new { sample = reads, rejected = "pose-timeout-with-cleanup", retry = attempt + 1 });
                    continue;
                }
                if (!read.CleanupConfirmed || !read.HookRestored) return null;
                if (!Ready() || !Outside(read, target, context.Request.Id, DateTime.UtcNow.Ticks) ||
                    read.PoseCandidate is not { Position: not null } pose || pose.ObservedUtcTicks <= latestPose)
                    continue;
                if (ZoneOwner(pose) is not { } observedWizard || wizard is not null && observedWizard != wizard) return null;
                wizard ??= observedWizard;
                latestPose = pose.ObservedUtcTicks;
                observations.Add(new { sample = reads, pose.ObservedUtcTicks, pose.Position, pose.YawRadians,
                    idle = Idle(read), prompt = read.StableInteractionTitle });
                return read;
            }
            return null;
        }

        bool Corridor(W101PosePoint pose, W101PosePoint start, W101PosePoint goal) =>
            InCorridor(pose, start, goal, fromWorldGate && start == WorldGateRoute[0] ? 40 : 24);

        bool CanMove(W101UiTreeResult read) => !Idle(read) || departurePositionVerified && !departureAttempted;

        async Task<bool> PulseAsync(string key, int duration, W101UiTreeResult evidence)
        {
            if (!CanMove(evidence)) return false;
            var departure = Idle(evidence);
            var actionId = key switch
            { "W" => "game.move-forward", "A" => "game.turn-left", "D" => "game.turn-right", _ => throw new InvalidDataException("Unknown return key.") };
            var proposal = new ModuleDecision("bastion-return", "bounded-pulse", "fresh-outside-route-pose",
                Guid.NewGuid().ToString("N"), actionId, new(actionId, "keyboard-pulse", key, duration, "w101.navigation"));
            var readiness = scope.ReadinessReason;
            var poseAgeMs = TimeSpan.FromTicks(DateTime.UtcNow.Ticks - evidence.PoseCandidate!.ObservedUtcTicks).TotalMilliseconds;
            bool? pressAcknowledged = null;
            bool Send(string pressed, bool release)
            {
                var acknowledged = W101NavigationInput.Send(target, pressed, release);
                if (!release) pressAcknowledged = acknowledged;
                return acknowledged;
            }
            var receipt = await W101NavigationInput.DispatchAsync(proposal, context, owner.Request.Target,
                () => Ready() && Outside(evidence, target, context.Request.Id, DateTime.UtcNow.Ticks) && CanMove(evidence),
                Send, FrameTimeline.TimestampMs, bounded, Ready).ConfigureAwait(false);
            departureAttempted |= departure;
            steps.Add(new { key, duration, from = evidence.PoseCandidate.Position, readiness, poseAgeMs, pressAcknowledged, receipt });
            return receipt.Accepted && receipt.InputReleased;
        }

        async Task<W101UiTreeResult?> AlignAsync(W101UiTreeResult read, W101PosePoint start, W101PosePoint goal, double heading)
        {
            var controller = new HeadingFeedback(heading, 300, sessionTurnRate);
            while (Ready() && CanMove(read) && Corridor(read.PoseCandidate!.Position!, start, goal))
            {
                var pose = read.PoseCandidate!;
                var p = pose.Position!;
                var decision = controller.Observe(new(p.X, p.Y, p.Z, pose.YawRadians!.Value, pose.ObservedUtcTicks), DateTime.UtcNow.Ticks);
                steps.Add(new { sample = reads, desiredHeading = heading, measuredHeading = pose.YawRadians,
                    decision.HeadingError, decision.RadiansPerSecond, decision.State, decision.Reason });
                if (decision.State == "arrived")
                {
                    sessionTurnRate = decision.RadiansPerSecond;
                    return read;
                }
                if (decision.State == "stopped") return null;
                if (decision.State == "turn")
                {
                    var moved = await PulseAsync(decision.Key!, decision.PulseMs, read).ConfigureAwait(false);
                    controller.RecordTurn(decision, moved);
                    if (!moved && owner.Input?.CanDispatch != true) return null;
                }
                if (await ReadAsync().ConfigureAwait(false) is not { } refreshed) return null;
                read = refreshed;
            }
            return null;
        }

        bool AtMinigame(W101UiTreeResult read) => !toDungeon && Prompt(read, EndPrompt) &&
            (IsNearMinigameApproach(read.PoseCandidate!.Position!) || southConnector && InCorridor(read.PoseCandidate.Position!, SouthApproach[0], SouthApproach[1], 13));

        async Task<OperationOutcome> FinishAtMinigameAsync(W101IdleCycleRuntime idleRuntime)
        {
            if (await ReadAsync().ConfigureAwait(false) is not { } arrived || !AtMinigame(arrived))
                return Finish(OperationState.Interrupted, "The Mini Game Sigil arrival was not independently confirmed.");
            var idle = await W101IdleCycleOperation.RunConfirmedIdleAsync(context with { Directory = Child(directory, "idle") },
                target, idleRuntime, bounded).ConfigureAwait(false);
            artifacts.AddRange(idle.Artifacts);
            if (idle.State != OperationState.Completed || await ReadAsync(sampleArrival: allowSouthApproach).ConfigureAwait(false) is not { } final ||
                !Idle(final) || !AtMinigame(final))
                return Finish(OperationState.Interrupted, "Native Idle or Mini Game Sigil recheck was unverified.");
            return Finish(OperationState.Completed, "Returned to the Mini Game Sigil and independently verified native Idle.");
        }

        try
        {
            var read = await ReadAsync().ConfigureAwait(false);
            if (read is null)
                return Finish(OperationState.Interrupted, "Bastion return needs a verified exterior Twoface's Lair landing.");
            var idleRuntime = W101IdleCycleOperation.CreateRuntime(target, launch, scope, WindowObserver.GetCaptureSize(target.Window));
            if (AtMinigame(read)) return await FinishAtMinigameAsync(idleRuntime).ConfigureAwait(false);
            if (toDungeon && Prompt(read, EndPrompt) && OutboundSigilConnector(read.PoseCandidate!.Position!) is { Length: > 0 } connector)
                route = [.. connector, .. route];
            var firstLeg = 1;
            var startPosition = read.PoseCandidate!.Position!;
            if (allowSouthApproach && !toDungeon && State(read, "interactionPrompt", false) && OnMinigameFinalLeg(startPosition) &&
                await ReadAsync().ConfigureAwait(false) is { } nearSigil && State(nearSigil, "interactionPrompt", false) &&
                OnMinigameFinalLeg(nearSigil.PoseCandidate!.Position!) && Distance(startPosition, nearSigil.PoseCandidate.Position!) <= 2)
            {
                finalApproach = true;
                route = [Route[^2], Route[^1]];
                read = nearSigil;
            }
            else if (allowSouthApproach && !toDungeon && InCorridor(startPosition, SouthApproach[0], SouthApproach[1], 13) &&
                await ReadAsync().ConfigureAwait(false) is { } southSettled && Distance(startPosition, southSettled.PoseCandidate!.Position!) <= 2)
            {
                southConnector = true;
                route = SouthApproach;
                read = southSettled;
            }
            else if (fromWorldGate && !Near(startPosition, WorldGateRoute[0]))
            {
                var recovery = DefeatRoute();
                if (DefeatRouteLeg(recovery, startPosition) is { } leg &&
                    await ReadAsync().ConfigureAwait(false) is { } settled &&
                    DefeatRouteLeg(recovery, settled.PoseCandidate!.Position!) == leg &&
                    Distance(startPosition, settled.PoseCandidate.Position!) <= 2)
                {
                    defeatConnector = true;
                    route = recovery;
                    firstLeg = leg;
                    read = settled;
                }
            }
            bool FromPrompt(W101UiTreeResult value) => Near(value.PoseCandidate!.Position!, route[0]) && Prompt(value, startPrompt);
            bool FromLanding(W101UiTreeResult value) => finalApproach && OnMinigameFinalLeg(value.PoseCandidate!.Position!) ||
                southConnector && InCorridor(value.PoseCandidate!.Position!, SouthApproach[0], SouthApproach[1], 13) ||
                (defeatConnector && DefeatRouteLeg(route, value.PoseCandidate!.Position!) == firstLeg) ||
                !fromWorldGate && fromVerifiedExit &&
                Distance(value.PoseCandidate!.Position!, LandingCandidate) <= 15 &&
                Math.Abs(value.PoseCandidate.Position!.Z - LandingCandidate.Z) <= 8;
            if (!FromPrompt(read) && !FromLanding(read))
                return Finish(OperationState.Interrupted, "The verified Bastion landing did not match either reviewed return connector.");
            var first = finalApproach || southConnector || defeatConnector || FromPrompt(read) ? route[0] : LandingCandidate;

            // The first owned movement doubles as wake. A subsequent movement
            // requires an independently observed awake scene.
            departurePositionVerified = true;

            for (int leg = firstLeg; leg < route.Length; leg++)
            {
                var start = leg == 1 ? first : route[leg - 1];
                var goal = route[leg];
                bool Reached(W101PosePoint pose) => Near(pose, goal) || defeatConnector && leg < DefeatConnector.Length &&
                    Distance(pose, goal) <= 30 && Math.Abs(pose.Z - goal.Z) <= 13;
                for (var move = 0; !Reached(read.PoseCandidate!.Position!); move++)
                {
                    if (AtMinigame(read)) return await FinishAtMinigameAsync(idleRuntime).ConfigureAwait(false);
                    var current = read.PoseCandidate.Position!;
                    if (move >= 15 || !Ready() || !CanMove(read) || !Corridor(current, start, goal))
                        return Finish(OperationState.Interrupted, "Bastion return left its verified observation or movement bounds.");
                    var desired = PositiveHeading(Math.Atan2(current.X - goal.X, current.Y - goal.Y));
                    var heading = read.PoseCandidate.YawRadians!.Value;
                    var error = HeadingFeedback.Wrap(desired - heading);
                    if (Math.Abs(error) > .07)
                    {
                        if (Math.Abs(error) > 1.6)
                        {
                            var turn = await AlignAsync(read, start, goal, PositiveHeading(heading + error / 2)).ConfigureAwait(false);
                            if (turn is null) return Finish(OperationState.Interrupted, "Bastion return midpoint heading was unverified.");
                            read = turn;
                        }
                        var aligned = await AlignAsync(read, start, goal, desired).ConfigureAwait(false);
                        if (aligned is null) return Finish(OperationState.Interrupted, "Bastion return heading was unverified.");
                        read = aligned;
                        current = read.PoseCandidate!.Position!;
                    }

                    // The observed outbound speed was 0.70–0.84 units/ms. Use a
                    // shorter ordinary pulse and require fresh measured progress.
                    var remaining = Distance(current, goal);
                    var duration = (int)Math.Clamp(Math.Floor((remaining - 8) / 1.1), 20,
                        fromWorldGate && leg == 1 ? 100 : 220);
                    if (!Corridor(current, start, goal))
                        return Finish(OperationState.Interrupted, "Bastion return left its verified movement corridor.");
                    var moved = await PulseAsync("W", duration, read).ConfigureAwait(false);
                    if (owner.Input?.CanDispatch != true || await ReadAsync().ConfigureAwait(false) is not { } next || Idle(next) ||
                        !Corridor(next.PoseCandidate!.Position!, start, goal) || Distance(next.PoseCandidate.Position!, current) > 250)
                        return Finish(OperationState.Interrupted, "Bastion return did not observe safe forward progress.");
                    if (Distance(next.PoseCandidate.Position!, goal) > remaining - 2 &&
                        (moved || Distance(next.PoseCandidate.Position!, current) > 2))
                        return Finish(OperationState.Interrupted, "Bastion return did not observe safe forward progress.");
                    read = next;
                }
                reached++;
            }

            if (!toDungeon) return await FinishAtMinigameAsync(idleRuntime).ConfigureAwait(false);
            if (!Prompt(read, endPrompt) || await ReadAsync().ConfigureAwait(false) is not { } arrived ||
                !Near(arrived.PoseCandidate!.Position!, route[^1]) || !Prompt(arrived, endPrompt))
                return Finish(OperationState.Interrupted, "The exact destination prompt was not confirmed after the walk.");
            return Finish(OperationState.Completed, "Arrived at the exact Twoface's Lair prompt.");
        }
        catch (OperationCanceledException) when (token.IsCancellationRequested)
        { return Finish(OperationState.Cancelled, "Bastion return cancelled."); }
        catch (OperationCanceledException) when (bounded.IsCancellationRequested)
        { return Finish(OperationState.Interrupted, "Bastion return observation budget expired."); }
        catch (Exception error) when (error is InvalidOperationException or IOException)
        { return Finish(OperationState.Interrupted, "Bastion return evidence unavailable: " + error.GetType().Name); }
    }

    private static bool Outside(W101UiTreeResult read, WizwalkerTarget target, string runId, long now) =>
        read.Target == target && read.RunId == runId && read is { Status: "observed", Loading: false, CleanupConfirmed: true,
            HookRestored: true, TreeSamples: >= 2, CombatContext: { PlanningVisible: false, HandVisible: false,
            Controls.Length: 0, DuelCandidates: null, DuelContinuityCandidate: null } } &&
        read.StatesObservedUtcTicks > 0 && read.StatesObservedUtcTicks <= read.ObservedUtcTicks && read.ObservedUtcTicks <= now &&
        now - read.StatesObservedUtcTicks <= TimeSpan.FromSeconds(2).Ticks &&
        read.PoseCandidate is { Position: not null, ObservedUtcTicks: > 0 } pose && now >= pose.ObservedUtcTicks &&
        now - pose.ObservedUtcTicks <= TimeSpan.FromSeconds(2).Ticks && W101UiTreeOperation.ValidPose(pose, true, now) &&
        State(read, "menu", false) && State(read, "dialogue", false) && (Idle(read) || State(read, "nativeIdle", false));

    private static bool State(W101UiTreeResult read, string key, bool value) =>
        read.States.GetValueOrDefault(key) == value && read.StableStates.GetValueOrDefault(key) == value;

    private static bool Idle(W101UiTreeResult read) => State(read, "nativeIdle", true);

    private static bool Prompt(W101UiTreeResult read, string title) => State(read, "interactionPrompt", true) &&
        W101NavigationPrompt.Matches(read.StableInteractionTitle, title) &&
        W101UiTreeOperation.ValidInteractionTitle(read, DateTime.UtcNow.Ticks);

    internal static string? ZoneOwner(W101PoseCandidate pose)
    {
        if (pose.ZoneCandidate is not { ValueKind: JsonValueKind.Object } zone ||
            !zone.TryGetProperty("zoneName", out var name) || name.GetString() != Zone ||
            !zone.TryGetProperty("ownerBinding", out var binding) || binding.GetString() != "registry-owner-endpoints-matched" ||
            !zone.TryGetProperty("wizardOwnership", out var wizard) || wizard.ValueKind != JsonValueKind.Object ||
            !wizard.TryGetProperty("ownerMatched", out var matched) || matched.ValueKind != JsonValueKind.True ||
            !wizard.TryGetProperty("characterKey", out var identity) || identity.ValueKind != JsonValueKind.String)
            return null;
        var key = identity.GetString();
        return key is { Length: 64 } && key.All(Uri.IsHexDigit) ? key : null;
    }

    private static bool Near(W101PosePoint a, W101PosePoint b) => Distance(a, b) <= 24 && Math.Abs(a.Z - b.Z) <= 13;
    private static double Distance(W101PosePoint a, W101PosePoint b) => Math.Sqrt(Math.Pow(a.X - b.X, 2) + Math.Pow(a.Y - b.Y, 2));
    private static double PositiveHeading(double value) => (value + Math.Tau) % Math.Tau;

    internal static bool IsDefeatLanding(W101PosePoint pose) => Distance(pose, DefeatLanding) <= 15 &&
        Math.Abs(pose.Z - DefeatLanding.Z) <= 8;

    private static W101PosePoint[] DefeatRoute() => [.. DefeatConnector, .. WorldGateRoute.Skip(1)];

    internal static int? DefeatRouteLeg(W101PosePoint pose) => DefeatRouteLeg(DefeatRoute(), pose);

    private static int? DefeatRouteLeg(W101PosePoint[] route, W101PosePoint pose)
    {
        for (var leg = route.Length - 1; leg >= 1; leg--)
            if (InCorridor(pose, route[leg - 1], route[leg], 24) && (leg > 1 || IsDefeatLanding(pose) ||
                Distance(pose, route[0]) > 15))
                return leg;
        return null;
    }

    internal static bool IsNearMinigameApproach(W101PosePoint pose) => Distance(pose, Route[^1]) <= 160 &&
        Math.Abs(pose.Z - Route[^1].Z) <= 13 &&
        (InCorridor(pose, Route[^2], Route[^1], 13) || InCorridor(pose, WorldGateRoute[^3], WorldGateRoute[^2], 13) ||
            InCorridor(pose, WorldGateRoute[^2], WorldGateRoute[^1], 13));

    internal static bool OnMinigameFinalLeg(W101PosePoint pose) =>
        Distance(pose, Route[^1]) <= 160 && InCorridor(pose, Route[^2], Route[^1], 13);

    internal static W101PosePoint[]? OutboundSigilConnector(W101PosePoint pose)
    {
        if (!IsNearMinigameApproach(pose)) return null;
        if (Near(pose, Route[^1])) return [];
        if (InCorridor(pose, WorldGateRoute[^3], WorldGateRoute[^2], 13) && !Near(pose, WorldGateRoute[^2]))
            return [pose, WorldGateRoute[^2]];
        return [pose];
    }

    private static bool InCorridor(W101PosePoint pose, W101PosePoint start, W101PosePoint goal, double verticalTolerance)
    {
        var dx = goal.X - start.X;
        var dy = goal.Y - start.Y;
        var along = Math.Clamp(((pose.X - start.X) * dx + (pose.Y - start.Y) * dy) / (dx * dx + dy * dy), 0, 1);
        var expected = new W101PosePoint(start.X + along * dx, start.Y + along * dy, start.Z + along * (goal.Z - start.Z));
        return Distance(pose, expected) <= 32 && Math.Abs(pose.Z - expected.Z) <= verticalTolerance;
    }

    private static string Child(string directory, string name) => Directory.CreateDirectory(Path.Combine(directory, name)).FullName;
}
