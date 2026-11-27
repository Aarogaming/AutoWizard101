namespace ProjectMaelstrom.Utilities;

/// <summary>Runs one game-pack destination through the Travel card's scheduler lease.</summary>
internal static class W101NamedNavigation
{
    internal static PreparedDeckJob Prepare(WizwalkerSession session, WizwalkerLaunch launch, bool enabled, string name, Func<JobFacts?>? dataSnapshot = null)
    {
        var calibrate = name == "Bastion Steering Calibration";
        var silentMarketApproach = name == "Silent Market Approach Survey";
        var returnSurvey = name == "Bastion Survey Return";
        var explore = silentMarketApproach || returnSurvey || name == "Bastion Pivot Walk";
        if (calibrate || explore) name = "Mini Game Sigil";
        var target = session.Target;
        var request = W101NavigationVisit.Prepare(session, launch, enabled, "W", 100, measurePose: true).Request;
        var tools = Path.GetDirectoryName(launch.Worker)!;
        var registry = Path.GetFullPath(Path.Combine(tools, "..", "games", "w101", "navigation-destinations.json"));
        var duel = Path.Combine(tools, "w101_duel_reader.py");
        var pins = new Dictionary<string, string>(request.Pins, StringComparer.OrdinalIgnoreCase)
        {
            [registry] = GameExperiments.Digest(registry),
            [Path.Combine(tools, "w101_moving_pose.py")] = "59c279dde2a8e97d03e0fc1823d7fbb85528c85803a9bffc73abec4dd45eb4b6",
            [duel] = W101CombatRuntime.DuelReaderSha256
        };
        return new(request with { Operation = W101TravelCard.Id, Version = "named-walk-v1", Pins = pins,
            PersistentFocusWait = true, TimeoutSeconds = 480 }, async (owner, token) =>
        {
            await using var scope = await W101ControlScope.CreateAsync(owner, target.Window, GameWindows.ClientSize(target.Window),
                token, activateWhenQuiet: true, resumable: true).ConfigureAwait(false);
            var geometry = WindowObserver.GetCaptureSize(target.Window);
            var binding = new RoutineBinding(owner.Request.Target, $"capture-{geometry.Width}x{geometry.Height}", owner.Request.Id);
            var screen = await W101ModuleObserver.ReadAsync(owner, target, launch, 20, binding, geometry, scope.Ready, token).ConfigureAwait(false);
            async Task<W101UiTreeResult> Sample(int index) =>
                await W101UiTreeOperation.ReadOwnedAsync(owner, target, launch, index, token, includePoseContext: true).ConfigureAwait(false);
            var read = await Sample(21).ConfigureAwait(false);
            string? Zone(W101UiTreeResult s) => s.PoseCandidate?.ZoneCandidate is { ValueKind: System.Text.Json.JsonValueKind.Object } z &&
                z.TryGetProperty("zoneName", out var id) ? id.GetString() : null;
            bool Fresh(W101UiTreeResult s) => scope.Ready() && s.Target == target && s.RunId == owner.Request.Id &&
                s.CleanupConfirmed && s.HookRestored && s.PoseCandidate?.Position is not null && s.Loading == false && s.TreeSamples >= 2 &&
                W101UiTreeOperation.ValidPose(s.PoseCandidate, true, DateTime.UtcNow.Ticks);
            if (!Fresh(read) || Zone(read) is not { } zone)
                return new(OperationState.Interrupted, "Current pose or zone unavailable.", []);
            var identity = new NavigationIdentity(zone, "", "", "", "", "", "");
            var world = WorldRegistryReader.Read(registry, target.ImageSha256, identity);
            var destination = new NavigationAtlas(world.Destinations.Where(d => d.DestinationZone == zone)).Resolve(name, identity);
            if (destination?.RequiredPrompt is not { } prompt)
                return new(OperationState.Interrupted, "Destination unavailable for this build and zone.", []);
            bool At(W101UiTreeResult s) => Fresh(s) && Zone(s) == zone &&
                W101UiTreeOperation.ValidInteractionTitle(s, DateTime.UtcNow.Ticks, maximumAgeMs: 5000) &&
                W101NavigationPrompt.Matches(s.InteractionTitle, prompt) && W101NavigationPrompt.Matches(s.StableInteractionTitle, prompt);
            var atDestination = At(read);
            // The shared broadcast is advisory until it identifies this exact client instance.
            var broadcast = dataSnapshot?.Invoke();
            var report = Path.Combine(owner.Directory, "named-navigation.json");
            GameExperiments.WriteAtomic(report, new { destination.Id, zone, pose = read.PoseCandidate!.Position,
                dataService = broadcast is null ? null : new { broadcast.Source, broadcast.TargetId, broadcast.ObservedUtc,
                    area = broadcast.Values.TryGetValue("area", out var area) ? area.ToString() : null },
                visualScene = screen.Recognition.Scene, prompt = read.StableInteractionTitle, atDestination });
            var restart = read.PoseCandidate!.Position!;
            var corridorY = -1816.867 + (restart.X - 8.605) * (23.687 / 794.575);
            var onExploreLeg = explore && !silentMarketApproach && zone == "Khrysalis/KR_Z00_Hub" && restart.X >= 8 && restart.X <= 818 &&
                (Math.Abs(restart.Y - corridorY) <= 16 || returnSurvey && Math.Sqrt(Math.Pow(restart.X - 376.216, 2) + Math.Pow(restart.Y + 1835.245, 2)) <= 4) && Math.Abs(restart.Z + 231) <= 12 &&
                read.Loading == false && read.StableStates.GetValueOrDefault("dialogue") == false &&
                read.StableStates.GetValueOrDefault("menu") == false;
            if ((calibrate || explore) && !atDestination && !onExploreLeg)
                return new(OperationState.Interrupted, "Calibration starts at the verified sigil.", [report]);
            if (atDestination || onExploreLeg)
            {
                bool routeComplete = !explore;
                if (explore && read.PoseCandidate is { Position: { } launchPoint } bound &&
                    W101LiveBattleReturn.ZoneOwner(bound) is { } walkWizard &&
                    (onExploreLeg || Math.Sqrt(Math.Pow(launchPoint.X - 8.605, 2) + Math.Pow(launchPoint.Y + 1816.867, 2)) <= 95))
                {
                    var corner = new PathPoint(8.605, -1816.867, -227.898, 24);
                    var far = silentMarketApproach ? new PathPoint(-513.851, -1872.345, -227.898, 16) :
                        new PathPoint(803.180, -1793.180, -234.860, 24);
                    var previous = new PathPoint(launchPoint.X, launchPoint.Y, launchPoint.Z, 24);
                    bool resumeLeg = onExploreLeg && launchPoint.X > 100;
                    if (resumeLeg && !returnSurvey) previous = corner;
                    int leg = resumeLeg ? 1 : 0;
                    if (returnSurvey) leg = 2;
                    foreach (var goal in returnSurvey ? new[] { corner } : resumeLeg ? new[] { far, corner } : new[] { corner, far, corner })
                    {
                        var folderPath = Path.Combine(owner.Directory, $"pivot-leg-{++leg}");
                        Directory.CreateDirectory(folderPath);
                        var legOwner = owner with { Directory = folderPath };
                        bool reached = false;
                        for (int attempt = 0; attempt < 24; attempt++)
                        {
                            if (!scope.Ready() && (!scope.CanWaitForFocus() ||
                                !await scope.ResumeWithCountdownAsync(Path.Combine(folderPath, $"resume-{attempt}"), token).ConfigureAwait(false))) break;
                            var measured = await W101UiTreeOperation.ReadOwnedAsync(legOwner, target, launch, 31 - attempt,
                                token, true).ConfigureAwait(false);
                            if (measured.PoseCandidate is not { Position: { } point } fresh ||
                                W101LiveBattleReturn.ZoneOwner(fresh) != walkWizard || measured.Loading != false) break;
                            if (Math.Sqrt(Math.Pow(point.X - goal.X, 2) + Math.Pow(point.Y - goal.Y, 2)) <= 16)
                            { reached = true; break; }
                            var burstFolder = Path.Combine(folderPath, $"burst-{attempt}");
                            Directory.CreateDirectory(burstFolder);
                            if (!await W101SteeringCalibration.Burst(legOwner with { Directory = burstFolder }, target,
                                launch, scope, walkWizard, zone, previous, goal, 0, 125, token, pivot: true).ConfigureAwait(false) && owner.Input?.CanDispatch != true) break;
                        }
                        if (!reached) break;
                        previous = goal;
                        routeComplete = leg == 3;
                    }
                }
                if (calibrate && read.PoseCandidate is { Position: { } origin } pose &&
                    W101LiveBattleReturn.ZoneOwner(pose) is { } wizard &&
                    Math.Sqrt(Math.Pow(origin.X - 87.916, 2) + Math.Pow(origin.Y + 2200.246, 2)) < 8)
                {
                    var start = new PathPoint(origin.X, origin.Y, origin.Z, 12);
                    var goal = new PathPoint(8.605, -1816.867, -227.898, 12);
                    for (int index = 0; index < 8; index++)
                    {
                        var position = (await Sample(10 + index).ConfigureAwait(false)).PoseCandidate;
                        if (position?.Position is not { } current || W101LiveBattleReturn.ZoneOwner(position) != wizard ||
                            Math.Sqrt(Math.Pow(current.X - goal.X, 2) + Math.Pow(current.Y - goal.Y, 2)) < 100) break;
                        var remaining = Math.Sqrt(Math.Pow(current.X - goal.X, 2) + Math.Pow(current.Y - goal.Y, 2));
                        if (!await W101SteeringCalibration.Burst(owner, target, launch, scope, wizard, zone, start, goal,
                            index, (int)Math.Clamp((remaining - 70) / 1.1, 45, 180), token).ConfigureAwait(false)) break;
                    }
                }
                if (calibrate && read.PoseCandidate is { Position: { } near } nearPose &&
                    W101LiveBattleReturn.ZoneOwner(nearPose) is { } turnWizard &&
                    Math.Sqrt(Math.Pow(near.X - 14.875, 2) + Math.Pow(near.Y + 1879.014, 2)) <= 8)
                {
                    var start = new PathPoint(near.X, near.Y, near.Z, 100);
                    var goal = new PathPoint(near.X + 45, near.Y + 100, near.Z, 100);
                    await W101SteeringCalibration.Burst(owner, target, launch, scope, turnWizard, zone, start, goal,
                        8, 140, token, nearTurn: true).ConfigureAwait(false);
                }
                var idle = W101IdleCycleOperation.CreateRuntime(target, launch, scope, geometry);
                var folder = Path.Combine(owner.Directory, "arrival-idle");
                Directory.CreateDirectory(folder);
                var cleanup = await W101IdleCycleOperation.RunConfirmedIdleAsync(owner with { Directory = folder }, target, idle, token).ConfigureAwait(false);
                if (cleanup.State != OperationState.Completed) return cleanup;
                var samples = new List<PathObservation>();
                var subject = W101LiveBattleReturn.ZoneOwner(read.PoseCandidate!);
                var final = subject is null ? await Sample(22).ConfigureAwait(false) :
                    await W101UiTreeOperation.ReadOwnedAsync(owner, target, launch, 22, token, true, movingPoseSeconds: 1,
                        expectedWizard: subject, expectedZone: zone, onSample: samples.Add).ConfigureAwait(false);
                GameExperiments.WriteAtomic(Path.Combine(owner.Directory, "arrival-fast-pose.json"), new { zone, samples });
                if (!At(final) && scope.Ready()) final = await Sample(23).ConfigureAwait(false);
                return routeComplete && At(final) && final.StableStates.GetValueOrDefault("nativeIdle") == true
                    ? new(OperationState.Completed, "Named destination prompt and native Idle independently verified.", [report, .. cleanup.Artifacts])
                    : new(OperationState.Interrupted, "Final destination or Idle observation changed.", [report]);
            }
            if (destination.Id != "bastion-mini-game-sigil")
                return new(OperationState.Interrupted, "No reviewed walking route for this destination.", [report]);
            var gate = read.StableInteractionTitle == "World Gate" || W101LiveBattleReturn.DefeatRouteLeg(read.PoseCandidate.Position!) != null;
            return await W101LiveBattleReturn.RunAsync(owner, target, launch, scope, token, fromWorldGate: gate, allowSouthApproach: true).ConfigureAwait(false);
        });
    }
}
