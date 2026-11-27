namespace ProjectMaelstrom.Utilities;

/// <summary>One supervised calibration burst. The shared follower chooses keys, the
/// navigation actuator owns releases, and the observer continues through settling.</summary>
internal static class W101SteeringCalibration
{
    internal static async Task<bool> Burst(OperationContext owner, WizwalkerTarget target, WizwalkerLaunch launch,
        W101ControlScope scope, string wizard, string zone, PathPoint start, PathPoint goal, int index,
        int forwardMs, CancellationToken token, bool nearTurn = false, bool pivot = false)
    {
        var samples = new List<PathObservation>();
        var edges = new System.Collections.Concurrent.ConcurrentQueue<object>();
        var clock = System.Diagnostics.Stopwatch.StartNew();
        long lastSample = -1000;
        bool Valid() => scope.Ready() && clock.ElapsedMilliseconds - Interlocked.Read(ref lastSample) < 150;
        var tasks = new List<Task<RoutineReceipt>>();
        PathMotion? decision = null;
        bool revoked = false;
        using var stop = CancellationTokenSource.CreateLinkedTokenSource(token);
        Task<RoutineReceipt> Pulse(string key, int duration)
        {
            string id = key switch { "W" => "game.move-forward", "A" => "game.turn-left", _ => "game.turn-right" };
            var proposal = new ModuleDecision("navigation", "steering-calibration", "grounded-fast-pose",
                Guid.NewGuid().ToString("N"), id, new(id, "keyboard-pulse", key, duration, "w101.navigation"));
            bool Send(string k, bool up)
            {
                var ack = W101NavigationInput.Send(target, k, up);
                edges.Enqueue(new { key = k, release = up, acknowledged = ack, utcTicks = DateTime.UtcNow.Ticks, elapsedMs = clock.Elapsed.TotalMilliseconds });
                return ack;
            }
            return W101NavigationInput.DispatchAsync(proposal, owner, owner.Request.Target, Valid, Send,
                FrameTimeline.TimestampMs, stop.Token, Valid);
        }
        W101UiTreeResult? read = null;
        try
        {
            read = await W101UiTreeOperation.ReadOwnedAsync(owner, target, launch, index, token, true,
                movingPoseSeconds: 2, expectedWizard: wizard, expectedZone: zone, onSample: s =>
                {
                    samples.Add(s);
                    Interlocked.Exchange(ref lastSample, clock.ElapsedMilliseconds);
                    if (!scope.Ready() || Math.Abs(s.Z - start.Z) > 12 ||
                        nearTurn && Math.Sqrt(Math.Pow(s.X - 8.605, 2) + Math.Pow(s.Y + 1816.867, 2)) > 105)
                    { revoked = true; stop.Cancel(); return; }
                    if (revoked || decision is not null || samples.Count < 3) return;
                    var follower = new PathFollower([start, goal], new(zone, s.Context, ArrivalRadius: pivot ? 14 : 25, ForwardAngleLimit: pivot ? .08 : .65));
                    decision = follower.Observe(s, s.TimeMs);
                    if (decision.State != "follow") return;
                    if (decision.Forward) tasks.Add(Pulse("W", pivot ? Math.Clamp((int)((decision.Remaining - 5) / 1.15), 25, forwardMs) : forwardMs));
                    if (decision.Turn != 0 && (!pivot || !decision.Forward)) tasks.Add(Pulse(decision.Turn > 0 ? "A" : "D",
                        (int)Math.Clamp(Math.Abs(decision.HeadingError) * 300, 45, decision.Forward ? (nearTurn ? 135 : 100) : 295)));
                }).ConfigureAwait(false);
        }
        finally
        {
            stop.Cancel();
            await Task.WhenAll(tasks).ConfigureAwait(false);
            GameExperiments.WriteAtomic(Path.Combine(owner.Directory, $"steering-{index}.json"),
                new { start, goal, decision, edges, samples, receipts = tasks.Select(t => t.Result).ToArray() });
        }
        return !revoked && read?.CleanupConfirmed == true && read.HookRestored &&
            tasks.Count > 0 && tasks.All(t => t.Result.Accepted && t.Result.InputReleased);
    }
}
