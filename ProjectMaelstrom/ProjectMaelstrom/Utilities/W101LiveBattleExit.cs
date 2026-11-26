using System.Text.Json;

namespace ProjectMaelstrom.Utilities;

/// <summary>Supervised post-victory exit under the visit's existing input owner.
/// The archive supplies a candidate approach. Only a new observed loading edge
/// and two settled Bastion poses verify the exit.</summary>
internal static class W101LiveBattleExit
{
    private const string Interior = "Khrysalis/Interiors/KR_Z00_TwoFaced";
    private const string Exterior = "Khrysalis/KR_Z00_Hub";
    private static readonly W101PosePoint ArenaSeat = new(473.46658, 2397.58496, .04919);
    private static readonly W101PosePoint ArenaEdge = new(386.983, 2339.871, .224);
    private static readonly W101PosePoint ExitLaneAnchor = new(-93.017, 2339.871, .219);
    private static readonly W101PosePoint Staging = new(-40.577, 330, .203);
    private static readonly W101PosePoint Crossing = new(-30.914, 225, .205);
    private const int MaximumReads = 92;
    private const double ArenaCorridorHalfWidth = 20;
    private const double ArenaWaypointTolerance = 16;

    internal static async Task<OperationOutcome> RunAsync(OperationContext owner, WizwalkerTarget target,
        WizwalkerLaunch launch, W101ControlScope scope, CancellationToken token)
    {
        var directory = Directory.CreateDirectory(Path.Combine(owner.Directory, "twofaces-exit")).FullName;
        var context = owner with { Directory = directory };
        using var fallback = owner.FocusBudget is null ? new OperationFocusBudget() : null;
        using var deadline = (owner.FocusBudget ?? fallback!).CreateDeadline(TimeSpan.FromMinutes(5), token);
        var bounded = deadline.Token;
        var steps = new List<object>();
        string? wizard = null;
        long lastPose = 0;
        int reads = 0, resumes = 0, watches = 0;
        bool loadingObserved = false;
        W101PosePoint? landing = null;

        bool Owned() => !bounded.IsCancellationRequested && owner.Request.WritesGame && !owner.Request.DelegatedInput &&
            owner.Request.Target == ModuleOwnedInput.TargetId(target.Window) && owner.Input is { CanDispatch: true } &&
            ReferenceEquals(owner.Input, GameInputLease.Current) && target.IsCurrent();
        bool Ready() => Owned() && scope.Ready();
        async Task<bool> ResumeAsync() => Ready() || Owned() && scope.CanWaitForFocus() &&
            await scope.ResumeWithCountdownAsync(Path.Combine(directory, $"focus-{++resumes:D2}"), bounded).ConfigureAwait(false);

        OperationOutcome Finish(OperationState state, string reason)
        {
            if (owner.Input?.RecoveryRequired == true) state = OperationState.CleanupFailed;
            var report = Path.Combine(directory, "twofaces-exit.json");
            GameExperiments.WriteAtomic(report, new { schemaVersion = 1, state, reason, sourceZone = Interior,
                actualLandingZone = landing is null ? null : Exterior, landing, loadingObserved, reads,
                archiveApproachCandidate = new[] { ArenaSeat, ArenaEdge, ExitLaneAnchor, Staging, Crossing }, steps });
            return new(state, reason, [report]);
        }

        async Task<W101UiTreeResult?> ReadAsync(string zone, int attempts = 1)
        {
            for (var attempt = 0; attempt < attempts; attempt++)
            {
                if (!await ResumeAsync().ConfigureAwait(false) || reads >= MaximumReads) return null;
                var folder = Directory.CreateDirectory(Path.Combine(directory, $"sample-{++reads:D2}")).FullName;
                W101UiTreeResult read;
                try
                {
                    read = await W101UiTreeOperation.ReadOwnedAsync(context with { Directory = folder }, target, launch, 0,
                        bounded, includePoseContext: true, includeCombatContext: true).ConfigureAwait(false);
                }
                catch (W101UiObservationUnavailableException) { continue; }
                if (Ready() && Clear(read, target, owner.Request.Id, zone, DateTime.UtcNow.Ticks) &&
                    read.PoseCandidate is { } pose && pose.ObservedUtcTicks > lastPose && Subject(pose, zone) is { } subject &&
                    (wizard is null || wizard == subject))
                {
                    wizard ??= subject;
                    lastPose = pose.ObservedUtcTicks;
                    return read;
                }
            }
            return null;
        }

        async Task<RoutineReceipt> PulseAsync(string key, int duration, W101UiTreeResult read,
            Func<bool>? watch = null, Action? onPress = null, Func<W101PosePoint, bool>? corridor = null)
        {
            var action = key switch
            {
                "W" => "game.move-forward", "A" => "game.turn-left", "D" => "game.turn-right",
                _ => throw new InvalidDataException("Unknown Twoface exit key.")
            };
            var proposal = new ModuleDecision("twofaces-exit", "movement", "fresh-owned-interior-pose",
                Guid.NewGuid().ToString("N"), action, new(action, "keyboard-pulse", key, duration, "w101.navigation"));
            bool Continue() => Ready() && (watch?.Invoke() ?? true);
            var receipt = await W101NavigationInput.DispatchAsync(proposal, context, owner.Request.Target,
                () => Continue() && Clear(read, target, context.Request.Id, Interior, DateTime.UtcNow.Ticks) &&
                    Subject(read.PoseCandidate!, Interior) == wizard &&
                    (corridor?.Invoke(read.PoseCandidate!.Position!) ?? InLane(read.PoseCandidate!.Position!)),
                (pressed, release) =>
                {
                    var sent = W101NavigationInput.Send(target, pressed, release);
                    if (sent && !release) onPress?.Invoke();
                    return sent;
                }, FrameTimeline.TimestampMs, bounded, Continue).ConfigureAwait(false);
            steps.Add(new { key, duration, source = read.PoseCandidate!.Position, receipt });
            return receipt;
        }

        async Task<W101UiTreeResult?> AlignAsync(W101UiTreeResult read, double heading,
            Func<W101PosePoint, bool> corridor)
        {
            var feedback = new HeadingFeedback(heading, 300);
            while (corridor(read.PoseCandidate!.Position!))
            {
                var pose = read.PoseCandidate!;
                var p = pose.Position!;
                var decision = feedback.Observe(new(p.X, p.Y, p.Z, pose.YawRadians!.Value, pose.ObservedUtcTicks), DateTime.UtcNow.Ticks);
                if (decision.State == "arrived") return read;
                if (decision.State == "stopped") return null;
                if (decision.State == "turn")
                {
                    var receipt = await PulseAsync(decision.Key!, decision.PulseMs, read, corridor: corridor).ConfigureAwait(false);
                    feedback.RecordTurn(decision, receipt.Accepted && receipt.InputReleased);
                    if (!receipt.Accepted || !receipt.InputReleased) return null;
                }
                if (await ReadAsync(Interior).ConfigureAwait(false) is not { } newer) return null;
                read = newer;
            }
            return null;
        }

        async Task<W101UiTreeResult?> FaceAsync(W101UiTreeResult read, W101PosePoint goal,
            Func<W101PosePoint, bool>? corridor = null)
        {
            corridor ??= InLane;
            double desired = Heading(read.PoseCandidate!.Position!, goal);
            double current = read.PoseCandidate.YawRadians!.Value;
            double error = HeadingFeedback.Wrap(desired - current);
            if (Math.Abs(error) <= .055) return read;
            if (Math.Abs(error) > 1.6)
            {
                var half = await AlignAsync(read, Normalize(current + error / 2), corridor).ConfigureAwait(false);
                if (half is null) return null;
                read = half;
                desired = Heading(read.PoseCandidate!.Position!, goal);
            }
            return await AlignAsync(read, desired, corridor).ConfigureAwait(false);
        }

        async Task<bool> CrossAsync(W101UiTreeResult read, int duration)
        {
            var folder = Directory.CreateDirectory(Path.Combine(directory, $"loading-{++watches:D2}")).FullName;
            long lastSample = 0, pressedAt = 0;
            bool? loading = null;
            using var tail = new W101TraceTail(Path.Combine(folder, "ui-observations.jsonl"), line =>
            {
                using var json = JsonDocument.Parse(line);
                var root = json.RootElement;
                if (root.GetProperty("kind").GetString() != "loading") return;
                long stamp = root.GetProperty("observedUtcTicks").GetInt64();
                if (stamp <= lastSample || stamp > DateTime.UtcNow.Ticks) return;
                lastSample = stamp;
                loading = root.GetProperty("loading").ValueKind switch
                { JsonValueKind.True => true, JsonValueKind.False => false, _ => null };
                loadingObserved |= pressedAt > 0 && stamp >= pressedAt && loading == true;
            });
            bool FreshClear()
            {
                tail.Poll();
                return loading == false && !loadingObserved && lastSample > 0 &&
                    DateTime.UtcNow.Ticks - lastSample < TimeSpan.FromMilliseconds(550).Ticks;
            }

            var watch = W101UiTreeOperation.WatchOwnedAsync(context with { Directory = folder }, target, launch, bounded,
                durationSeconds: 5);
            RoutineReceipt? receipt = null;
            try
            {
                var until = FrameTimeline.TimestampMs() + 3500;
                while (Ready() && !watch.IsCompleted && FrameTimeline.TimestampMs() < until && !FreshClear())
                    await Task.Delay(30, bounded).ConfigureAwait(false);
                if (Ready() && !watch.IsCompleted && FreshClear())
                {
                    receipt = await PulseAsync("W", duration, read, FreshClear,
                        () => pressedAt = DateTime.UtcNow.Ticks).ConfigureAwait(false);
                    until = FrameTimeline.TimestampMs() + 900;
                    while (!loadingObserved && !watch.IsCompleted && Owned() && FrameTimeline.TimestampMs() < until)
                    {
                        tail.Poll();
                        if (!loadingObserved) await Task.Delay(30, bounded).ConfigureAwait(false);
                    }
                }
            }
            finally
            {
                if (!watch.IsCompleted) await File.WriteAllTextAsync(Path.Combine(folder, "stop.request"), "stop").ConfigureAwait(false);
                try { await watch.ConfigureAwait(false); }
                finally { tail.Poll(); }
            }
            return receipt is { InputReleased: true } && (receipt.Accepted || loadingObserved) && Owned();
        }

        try
        {
            if (await ReadAsync(Interior, 8).ConfigureAwait(false) is not { } read)
                return Finish(OperationState.Interrupted, "The post-victory wizard did not have a fresh Twoface interior pose.");
            var initial = read.PoseCandidate!.Position!;
            var arenaGoal = ArenaReconnectGoal(initial);
            if (initial.Y < 310 || !InLane(initial) && arenaGoal is null)
                return Finish(OperationState.Interrupted, "The post-victory wizard was not verified on a Twoface exit corridor.");

            for (var moves = 0; arenaGoal is { } goal; moves++)
            {
                if (moves >= 12)
                    return Finish(OperationState.Interrupted, "Twoface exit left the checked arena connector.");
                bool OnLeg(W101PosePoint pose) => InArenaReconnectSegment(pose, goal);
                var aligned = await FaceAsync(read, goal, OnLeg).ConfigureAwait(false);
                if (aligned is null) return Finish(OperationState.Interrupted, "Twoface arena connector heading was unverified.");
                var current = aligned.PoseCandidate!.Position!;
                var action = await PulseAsync("W", Duration(Distance(current, goal), 180), aligned, corridor: OnLeg)
                    .ConfigureAwait(false);
                if (!action.InputReleased || !action.Accepted || await ReadAsync(Interior, 2).ConfigureAwait(false) is not { } next ||
                    !OnLeg(next.PoseCandidate!.Position!) || !Progressed(current, goal, next.PoseCandidate.Position!))
                    return Finish(OperationState.Interrupted, "Twoface arena connector did not verify forward progress.");
                read = next;
                arenaGoal = ArenaReconnectGoal(read.PoseCandidate!.Position!, goal);
            }

            for (var moves = 0; Distance(read.PoseCandidate!.Position!, Staging) > 19; moves++)
            {
                var current = read.PoseCandidate.Position!;
                if (moves >= 34 || current.Y < 314 || !InLane(current))
                    return Finish(OperationState.Interrupted, "Twoface exit approached the trigger outside the verified lane bounds.");
                var goal = current.Y > 950 ? new W101PosePoint(-93.017, Math.Max(865, current.Y - 450), .2) : Staging;
                var aligned = await FaceAsync(read, goal).ConfigureAwait(false);
                if (aligned is null) return Finish(OperationState.Interrupted, "Twoface exit heading was unverified.");
                current = aligned.PoseCandidate!.Position!;
                var action = await PulseAsync("W", Duration(Distance(current, goal), 200), aligned).ConfigureAwait(false);
                if (!action.InputReleased || !action.Accepted || await ReadAsync(Interior, 2).ConfigureAwait(false) is not { } next ||
                    !Advanced(current, goal, next.PoseCandidate!.Position!))
                    return Finish(OperationState.Interrupted, "Twoface exit did not verify forward progress in the central lane.");
                read = next;
            }

            for (var move = 0; move < 5 && !loadingObserved; move++)
            {
                var current = read.PoseCandidate!.Position!;
                if (!CrossingLane(current) || Distance(current, Crossing) < 20)
                    return Finish(OperationState.Interrupted, "No loading at the bounded Twoface trigger approach.");
                var aligned = await FaceAsync(read, Crossing).ConfigureAwait(false);
                if (aligned is null || !CrossingLane(aligned.PoseCandidate!.Position!) ||
                    !await CrossAsync(aligned, Duration(Distance(aligned.PoseCandidate!.Position!, Crossing), 80)).ConfigureAwait(false))
                    return Finish(OperationState.Interrupted, "The Twoface trigger pulse was not verified.");
                if (loadingObserved) break;
                if (await ReadAsync(Interior, 2).ConfigureAwait(false) is not { } next ||
                    !Advanced(aligned.PoseCandidate!.Position!, Crossing, next.PoseCandidate!.Position!))
                    return Finish(OperationState.Interrupted, "The Twoface exit did not observe loading or fresh trigger progress.");
                read = next;
            }

            if (!loadingObserved || await ReadAsync(Exterior, 10).ConfigureAwait(false) is not { } arrival ||
                await ReadAsync(Exterior, 3).ConfigureAwait(false) is not { } settled ||
                Distance(arrival.PoseCandidate!.Position!, settled.PoseCandidate!.Position!) > 4)
                return Finish(OperationState.Interrupted, "The Twoface exit did not verify a settled, same-wizard Bastion landing.");
            landing = settled.PoseCandidate.Position!;
            return Finish(OperationState.Completed, "Twoface exit loaded Bastion and verified the actual landing pose.");
        }
        catch (OperationCanceledException) when (token.IsCancellationRequested)
        { return Finish(OperationState.Cancelled, "Twoface exit cancelled."); }
        catch (OperationCanceledException) when (bounded.IsCancellationRequested)
        { return Finish(OperationState.Interrupted, "Twoface exit observation budget expired."); }
        catch (Exception error) when (error is InvalidOperationException or InvalidDataException or IOException or JsonException)
        { return Finish(OperationState.Interrupted, "Twoface exit evidence unavailable: " + error.GetType().Name); }
    }

    private static bool Clear(W101UiTreeResult read, WizwalkerTarget target, string runId, string zone, long now) =>
        read.Target == target && read.RunId == runId && read is { Status: "observed", Loading: false, CleanupConfirmed: true,
            HookRestored: true, TreeSamples: >= 2, CombatContext: { PlanningVisible: false, HandVisible: false,
            Controls.Length: 0, DuelCandidates: null, DuelContinuityCandidate: null } } &&
        read.StatesObservedUtcTicks > 0 && read.StatesObservedUtcTicks <= read.ObservedUtcTicks && read.ObservedUtcTicks <= now &&
        now - read.StatesObservedUtcTicks <= TimeSpan.FromSeconds(4).Ticks &&
        read.PoseCandidate is { Position: not null, ObservedUtcTicks: > 0 } pose &&
        W101UiTreeOperation.ValidPose(pose, true, now) && Subject(pose, zone) is not null &&
        new[] { "menu", "dialogue", "nativeIdle" }.All(key => read.States.GetValueOrDefault(key) == false &&
            read.StableStates.GetValueOrDefault(key) == false);

    private static string? Subject(W101PoseCandidate pose, string expectedZone)
    {
        if (pose.ZoneCandidate is not { ValueKind: JsonValueKind.Object } zone ||
            !zone.TryGetProperty("zoneName", out var name) || name.ValueKind != JsonValueKind.String || name.GetString() != expectedZone ||
            !zone.TryGetProperty("ownerBinding", out var binding) || binding.ValueKind != JsonValueKind.String ||
            binding.GetString() != "registry-owner-endpoints-matched" ||
            !zone.TryGetProperty("wizardOwnership", out var wizard) || wizard.ValueKind != JsonValueKind.Object ||
            !wizard.TryGetProperty("ownerMatched", out var matched) || matched.ValueKind != JsonValueKind.True ||
            !wizard.TryGetProperty("characterKey", out var identity) || identity.ValueKind != JsonValueKind.String)
            return null;
        var key = identity.GetString();
        return key is { Length: 64 } && key.All(Uri.IsHexDigit) ? key : null;
    }

    private static bool InLane(W101PosePoint p) => Math.Abs(p.Z) <= 6 && p.Y is >= 205 and <= 4260 &&
        (p.Y < 310 ? CrossingLane(p) : p.X <= 30 && p.X >= (p.Y < 850 ? -115 : -145));

    // The installed TwoFaced archive supplies vertices 40 and 29. The
    // retained live seat joins vertex 40 over continuous floor. Only the
    // surveyed two-leg corridor is admitted from outside the original lane.
    internal static W101PosePoint? ArenaReconnectGoal(W101PosePoint pose, W101PosePoint? continuingTo = null)
    {
        if (continuingTo == ExitLaneAnchor)
            return InArenaReconnectSegment(pose, ExitLaneAnchor) && Distance(pose, ExitLaneAnchor) > ArenaWaypointTolerance
                ? ExitLaneAnchor : null;
        if (InLane(pose)) return null;
        var onApproach = InArenaReconnectSegment(pose, ArenaEdge);
        if ((!onApproach || Distance(pose, ArenaEdge) <= ArenaWaypointTolerance) &&
            InArenaReconnectSegment(pose, ExitLaneAnchor))
            return ExitLaneAnchor;
        return onApproach ? ArenaEdge : null;
    }

    private static bool InArenaReconnectSegment(W101PosePoint pose, W101PosePoint end)
    {
        var start = end == ArenaEdge ? ArenaSeat : ArenaEdge;
        var dx = end.X - start.X;
        var dy = end.Y - start.Y;
        var along = Math.Clamp(((pose.X - start.X) * dx + (pose.Y - start.Y) * dy) / (dx * dx + dy * dy), 0, 1);
        var interpolatedZ = start.Z + (end.Z - start.Z) * along;
        return Math.Abs(pose.Z - interpolatedZ) <= 5 &&
            Math.Sqrt(Math.Pow(pose.X - start.X - dx * along, 2) + Math.Pow(pose.Y - start.Y - dy * along, 2)) <= ArenaCorridorHalfWidth;
    }

    private static bool CrossingLane(W101PosePoint p) => p.X is >= -58 and <= -12 &&
        p.Y is >= 205 and <= 350 && Math.Abs(p.Z) <= 6;
    private static bool Advanced(W101PosePoint from, W101PosePoint goal, W101PosePoint to) =>
        InLane(to) && Progressed(from, goal, to);
    private static bool Progressed(W101PosePoint from, W101PosePoint goal, W101PosePoint to) =>
        Distance(from, to) <= 260 && Math.Abs(from.Z - to.Z) <= 5 &&
        Distance(to, goal) <= Distance(from, goal) - 2;
    private static int Duration(double remaining, int max) =>
        (int)Math.Clamp(Math.Floor((remaining - 7) / 1.12), 18, max);
    private static double Distance(W101PosePoint a, W101PosePoint b) =>
        Math.Sqrt(Math.Pow(a.X - b.X, 2) + Math.Pow(a.Y - b.Y, 2) + Math.Pow(a.Z - b.Z, 2));
    private static double Heading(W101PosePoint from, W101PosePoint to) => Normalize(Math.Atan2(from.X - to.X, from.Y - to.Y));
    private static double Normalize(double radians) => (radians + Math.Tau) % Math.Tau;
}
