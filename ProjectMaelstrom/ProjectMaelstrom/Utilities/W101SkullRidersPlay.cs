using System.Drawing.Imaging;
using System.Runtime.InteropServices;

namespace ProjectMaelstrom.Utilities;

/// <summary>Native Skull Riders play from colour reads of the selected window. The player
/// is the saturated red rider; enemies are blue birds. Up taps hold altitude (short gaps
/// climb, long gaps sink), Left/Right face a level enemy and Space fires.</summary>
internal static class W101SkullRidersPlay
{
    internal const string ReportName = "skull-riders-play.json";
    internal const double FreshMs = 120;
    internal const double MaximumDurationMs = 10 * 60 * 1000;
    internal sealed record Result(int Frames, bool NaturalResult);
    internal sealed record Blob(int X, int Y, int Width, int Height, int Count)
    {
        internal int CenterX => X + Width / 2;
        internal int CenterY => Y + Height / 2;
    }
    internal sealed record Read(Blob? Player, IReadOnlyList<Blob> Enemies, double SkyFraction);
    internal sealed record Step(string Key, int HoldMs, bool Fire = false);

    internal static bool IsSky(byte r, byte g, byte b) => b > 170 && b > r + 40 && g > r + 10 && b >= g && r < 190;
    // Measured on the 2026-11-25 owner recording: rider r 102–233 with g/b under ~70; enemy
    // birds b - g >= 70 (sky stays near 45); fireballs are excluded by their high green.
    internal static bool IsRed(byte r, byte g, byte b) => r > 90 && g < 90 && r > g + 60 && r > b + 50;
    internal static bool IsEnemyBlue(byte r, byte g, byte b) => b > g + 70 && b > r + 40;

    /// <summary>The arena of the 2544×1372 window capture (the only calibrated layout).</summary>
    internal static Rectangle? CalibratedArena(Size geometry) =>
        geometry == new Size(2544, 1372) ? Rectangle.FromLTRB(888, 418, 1657, 995) : null;

    /// <summary>Reads the arena pixels (BGRA). Pit rows are excluded from enemy reads.</summary>
    internal static Read ReadArena(byte[] bgra, int width, int height, int stride, Blob? previous = null)
    {
        const int cell = 8;
        int cols = width / cell, rows = height / cell;
        var red = new int[cols * rows];
        var blue = new int[cols * rows];
        var sky = 0;
        var samples = 0;
        for (var y = 0; y < rows * cell; y += 2)
        for (var x = 0; x < cols * cell; x += 2)
        {
            var i = y * stride + x * 4;
            byte b = bgra[i], g = bgra[i + 1], r = bgra[i + 2];
            samples++;
            var c = y / cell * cols + x / cell;
            if (IsRed(r, g, b)) red[c]++;
            else if (IsEnemyBlue(r, g, b)) blue[c]++;
            else if (IsSky(r, g, b)) sky++;
        }
        var pitRow = (int)(rows * 0.9);
        for (var row = pitRow; row < rows; row++)
        for (var col = 0; col < cols; col++) blue[row * cols + col] = 0;
        var players = Cluster(red, cols, rows, cell, 3, 18);
        var enemies = Cluster(blue, cols, rows, cell, 3, 18);
        // Follow the rider: the red blob nearest its last position (other red sprites appear at higher levels),
        // falling back to the largest red blob when there is no recent position or nothing is near it.
        var tracked = previous is null ? null : players
            .Where(blob => Math.Abs(blob.CenterX - previous.CenterX) + Math.Abs(blob.CenterY - previous.CenterY) <= 120)
            .OrderBy(blob => Math.Abs(blob.CenterX - previous.CenterX) + Math.Abs(blob.CenterY - previous.CenterY)).FirstOrDefault();
        return new(tracked ?? players.OrderByDescending(blob => blob.Count).FirstOrDefault(), enemies, samples == 0 ? 0 : sky / (double)samples);
    }

    private static List<Blob> Cluster(int[] counts, int cols, int rows, int cell, int minimumPerCell, int minimumTotal)
    {
        var seen = new bool[counts.Length];
        var blobs = new List<Blob>();
        var stack = new Stack<int>();
        for (var start = 0; start < counts.Length; start++)
        {
            if (seen[start] || counts[start] < minimumPerCell) continue;
            int minX = int.MaxValue, minY = int.MaxValue, maxX = 0, maxY = 0, total = 0;
            stack.Push(start);
            seen[start] = true;
            while (stack.Count > 0)
            {
                var c = stack.Pop();
                int cx = c % cols, cy = c / cols;
                minX = Math.Min(minX, cx); maxX = Math.Max(maxX, cx); minY = Math.Min(minY, cy); maxY = Math.Max(maxY, cy);
                total += counts[c];
                for (var dy = -1; dy <= 1; dy++)
                for (var dx = -1; dx <= 1; dx++)
                {
                    int nx = cx + dx, ny = cy + dy;
                    if (nx < 0 || ny < 0 || nx >= cols || ny >= rows) continue;
                    var n = ny * cols + nx;
                    if (seen[n] || counts[n] < minimumPerCell) continue;
                    seen[n] = true;
                    stack.Push(n);
                }
            }
            var w = (maxX - minX + 1) * cell;
            var h = (maxY - minY + 1) * cell;
            if (total >= minimumTotal && w <= 160 && h <= 160) blobs.Add(new(minX * cell, minY * cell, w, h, total));
        }
        return blobs;
    }

    /// <summary>Flight and fire policy. Positions are arena-local pixels.</summary>
    internal sealed class Policy
    {
        internal double LastFlapMs = double.NegativeInfinity;
        internal double LastFireMs = double.NegativeInfinity;
        internal double LastTurnMs = double.NegativeInfinity;

        /// <summary>Touching another rider costs a heart, so contact is the main thing to avoid.
        /// Priorities: escape anything closing in, shoot a level enemy from range, hold a safe altitude,
        /// keep moving. Positions are arena-local pixels.</summary>
        internal Step? Choose(Read read, Size arena, double now)
        {
            if (read.Player is not { } player) return null;
            var py = player.CenterY;
            var px = player.CenterX;
            var safeX = arena.Width / 5;      // keep at least this far from any rider horizontally
            var safeY = arena.Height / 7;
            var levelBand = Math.Max(28, arena.Height / 20);
            var danger = py > arena.Height * 0.78;

            // 1. Contact risk: an enemy inside the safety box. Climb away if it is level or below,
            //    otherwise drop away by not flapping, and always move horizontally away from it.
            var nearest = read.Enemies.OrderBy(enemy => Math.Abs(enemy.CenterX - px) + Math.Abs(enemy.CenterY - py)).FirstOrDefault();
            if (nearest is not null && Math.Abs(nearest.CenterX - px) < safeX && Math.Abs(nearest.CenterY - py) < safeY)
            {
                var below = nearest.CenterY >= py - levelBand / 2;
                if (below && now - LastFlapMs >= 140)
                {
                    LastFlapMs = now;
                    return new("UP", 45);
                }
                if (now - LastTurnMs >= 180)
                {
                    LastTurnMs = now;
                    return new(nearest.CenterX < px ? "RIGHT" : "LEFT", 70);
                }
            }

            // 2. Shoot a level enemy that is at a safe range, facing it first.
            var aim = read.Enemies.Where(enemy => Math.Abs(enemy.CenterY - py) <= levelBand && Math.Abs(enemy.CenterX - px) >= safeX)
                .OrderBy(enemy => Math.Abs(enemy.CenterX - px)).FirstOrDefault();
            if (aim is not null && !danger && now - LastFireMs >= 380)
            {
                if (now - LastTurnMs >= 900)
                {
                    LastTurnMs = now;
                    return new(aim.CenterX < px ? "LEFT" : "RIGHT", 30);
                }
                LastFireMs = now;
                return new("SPACE", 40, Fire: true);
            }

            // 3. Altitude: line up level with the nearest enemy for a shot (from range), else upper middle.
            var target = nearest is null ? arena.Height * 0.42 : nearest.CenterY;
            target = Math.Clamp(target, arena.Height * 0.15, arena.Height * 0.7);
            var flapGap = danger ? 120 : py > target + 40 ? 170 : py > target ? 260 : double.PositiveInfinity;
            if (double.IsFinite(flapGap) && now - LastFlapMs >= flapGap)
            {
                LastFlapMs = now;
                return new("UP", 45);
            }

            // 4. Range keeping: back off when too close horizontally, never chase into contact.
            if (nearest is not null && Math.Abs(nearest.CenterX - px) < safeX * 1.5 && now - LastTurnMs >= 300)
            {
                LastTurnMs = now;
                return new(nearest.CenterX < px ? "RIGHT" : "LEFT", 60);
            }

            // 5. Never sit still on a platform, but only when not already above the target height
            //    (otherwise it pins itself to the ceiling and is never level with a rider to shoot).
            if (py >= target - 20 && now - LastFlapMs >= 900)
            {
                LastFlapMs = now;
                return new("UP", 45);
            }
            return null;
        }
    }

    internal readonly record struct Envelope(float Dx0, float Dx1, float Dy0, float Dy1);

    /// <summary>Rider displacement per action, in arena pixels (769×577), measured from 12 recorded rounds
    /// (2026-11-25/26, 29k+ samples) with tools/skull_riders_motion_calibration.py conservative_sweeps:
    /// clean samples only (no other key inside the window), tracker swaps over 96 px/frame dropped,
    /// p5..p95, rounded outward to 4 px, union of the pooled and both split-half envelopes.
    /// Early = 0..125 ms; Late = 125..250 ms, i.e. the union of the 125 and 250 ms envelopes because the
    /// rider can be anywhere along the way (motion is not linear: a flap gives most of its lift early).
    /// End = median 250 ms displacement. SkullRidersFlight assumes no speeds itself.
    /// tools/tests/test_skull_riders_motion_calibration.py fails if new logs fall outside these.</summary>
    internal static readonly IReadOnlyDictionary<SkullRidersMove, (Envelope Early, Envelope Late, float EndDx, float EndDy)> Sweeps =
        new Dictionary<SkullRidersMove, (Envelope, Envelope, float, float)>
        {
            [SkullRidersMove.Hold] = (new(-28, 24, -64, 40), new(-32, 36, -72, 72), 0, 0),
            [SkullRidersMove.Lift] = (new(-40, 28, -88, 8), new(-52, 48, -128, 8), 0, -88),
            [SkullRidersMove.Left] = (new(-80, 8, -80, 44), new(-168, 8, -80, 64), -44, 20),
            [SkullRidersMove.Right] = (new(-12, 48, -84, 44), new(-12, 80, -88, 72), 40, 20)
        };
    internal const double EnemyPxPerMs = 0.35;   // conservative enemy reach for hazard windows

    /// <summary>One movement step from SkullRidersFlight.Choose: two windows (125/250 ms), each option sweeping
    /// the rider box by the measured envelope (half then full), enemies bounded by their reach.</summary>
    /// <returns>null when the planner has no safe option; Planned with no step when it chose to hold.</returns>
    internal static (bool Planned, Step? Step) FlightPlan(Read read, Size arena, ModuleVisualFrame frame, double now, Policy policy)
    {
        if (read.Player is not { } p) return (false, null);
        // The bone pit is static: the playable arena ends where it starts, so edge clearance keeps the rider out of it.
        var arenaRect = new RectangleF(0, 0, arena.Width, arena.Height * 0.9f);
        var rider = new RectangleF(p.X, p.Y, p.Width, p.Height);
        RectangleF Clip(RectangleF r) => RectangleF.Intersect(arenaRect, r);
        var seen = new SkullRidersFrame(frame, arenaRect, rider, LiftReady: now - policy.LastFlapMs >= 120);
        // Hazards: enemy boxes inside the playable arena (moving, so the planner bounds their reach).
        var hazards = new SkullRidersHazardRead(frame, read.Enemies
            .Select(e => RectangleF.Intersect(arenaRect, new Rectangle(e.X, e.Y, e.Width, e.Height)))
            .Where(r => r.Width > 0 && r.Height > 0).ToArray());
        double[] ends = [125, 250];
        var windows = SkullRidersFlight.BoundHazards(seen, hazards, ends, new(EnemyPxPerMs, EnemyPxPerMs, 6, frame.CapturedMs + 250));
        if (windows is null) return (false, null);
        var options = new List<SkullRidersFlightOption>();
        foreach (var (move, s) in Sweeps)
        {
            RectangleF Sweep(Envelope e) => Clip(RectangleF.FromLTRB(rider.Left + Math.Min(0, e.Dx0), rider.Top + Math.Min(0, e.Dy0),
                rider.Right + Math.Max(0, e.Dx1), rider.Bottom + Math.Max(0, e.Dy1)));
            var (early, late) = (Sweep(s.Early), Sweep(s.Late));
            var end = Clip(new RectangleF(rider.X + s.EndDx, rider.Y + s.EndDy, rider.Width, rider.Height));
            if (move == SkullRidersMove.Hold) end = RectangleF.Inflate(rider, 2, 2);
            if (!late.Contains(end) || !early.Contains(rider)) continue;
            options.Add(new(move, [early, late], end, move == SkullRidersMove.Hold ? null : new(60, 100)));
        }
        var advice = SkullRidersFlight.Choose(seen, windows, options, 6, now);
        if (advice is null) return (false, null);
        return (true, advice.Move switch
        {
            SkullRidersMove.Lift => Flap(policy, now),
            SkullRidersMove.Left => new Step("LEFT", 60),
            SkullRidersMove.Right => new Step("RIGHT", 60),
            _ => null   // Hold: the planner found holding safest
        });
    }

    private static Step Flap(Policy policy, double now) { policy.LastFlapMs = now; return new("UP", 45); }

    internal static async Task<Result> RunAsync(FairgroundsPlayContext context, CancellationToken token)
    {
        var (owner, target, geometry, after, tag) = (context.Owner, context.Window, context.Geometry, context.AfterPlayMs, context.InputTag);
        var gate = new FairgroundsInputGate(context, "skull-riders-gameplay");
        var path = Path.Combine(owner.Directory, ReportName);
        var origin = FrameTimeline.TimestampMs();
        var samples = new List<object>();
        var receipts = new List<object>();
        var reason = "arena-unavailable";
        var frames = 0;
        var playerFrames = 0;
        var fires = 0;
        var flaps = 0;
        var natural = false;
        Rectangle? arena = null;
        var policy = new Policy();
        var timing = new LoopTiming();
        double lastStamp = after, lastPlayerMs = after, lowSkySince = double.NaN, lastSnapshotMs = double.NegativeInfinity;
        var snapshots = 0;
        var sampleIndex = 0;
        Blob? lastRider = null;
        var arenaSeen = false;

        bool Owned() => gate.Owned();
        var binding = new RoutineBinding(owner.Request.Target, $"arena-{geometry.Width}x{geometry.Height}", owner.Request.Id);
        using var endProbe = new FairgroundsEndProbe();

        try
        {
            arena = CalibratedArena(geometry);
            if (arena is null || !Owned()) return new(0, false);
            var clientSize = GameWindows.ClientSize(target);
            var pulse = new DodgeInputPulse(new WindowsDodgeKeySink(tag, watchSpace: true), Owned);
            await using var capture = new WorkspaceCapture(target);
            if (capture.Size != geometry) return new(0, false);
            using var subscription = capture.Views.Subscribe(CaptureView.Real, 60);
            capture.Start();
            reason = "gameplay-window-ended";
            while (FrameTimeline.TimestampMs() - origin < MaximumDurationMs)
            {
                token.ThrowIfCancellationRequested();
                // Framework pause/resume (NORMAL mode); a new epoch means play resumed after a pause.
                var epoch = gate.Epoch;
                var (owned, stop) = await gate.EnsureOwnedAsync(null, token).ConfigureAwait(false);
                if (!owned) { reason = stop!; break; }
                if (gate.Epoch != epoch)
                {
                    policy = new Policy();
                    lastStamp = FrameTimeline.TimestampMs();
                    lastPlayerMs = lastStamp;
                    lowSkySince = double.NaN;
                    continue;
                }
                Read? read = null;
                var panelShown = false;
                double stamp = 0;
                using var readTime = CancellationTokenSource.CreateLinkedTokenSource(token);
                readTime.CancelAfter(500);
                try
                {
                    if (!await subscription.ReadAsync(frame =>
                    {
                        stamp = frame.Stamp.CapturedMs;
                        if (stamp <= lastStamp || FrameTimeline.TimestampMs() - stamp is < 0 or > FreshMs) return ValueTask.CompletedTask;
                        lastStamp = stamp;
                        using var crop = frame.Copy(CaptureView.Real, arena.Value);
                        if (crop is null || Pixels(crop) is not { } px) return ValueTask.CompletedTask;
                        read = ReadArena(px.Data, crop.Width, crop.Height, px.Stride, lastRider);
                        panelShown = endProbe.PanelShown(frame, stamp);
                        // A small arena snapshot every 10 s shows how the round went.
                        if (stamp - lastSnapshotMs >= 10000 && snapshots < 90)
                        {
                            lastSnapshotMs = stamp;
                            crop.Save(Path.Combine(owner.Directory, $"skull-riders-arena-{++snapshots:D3}.png"), ImageFormat.Png);
                        }
                        return ValueTask.CompletedTask;
                    }, readTime.Token).ConfigureAwait(false))
                    {
                        reason = "capture-ended";
                        break;
                    }
                }
                catch (OperationCanceledException) when (!token.IsCancellationRequested) { }
                if (read is null || arena is not { } bounds) continue;
                frames++;
                // Framework end check: shared PLAY! + close X on the full frame means the round is over.
                if (panelShown) { natural = true; reason = "end-panel-templates"; break; }
                var now = FrameTimeline.TimestampMs();
                if (read.Player is not null) { playerFrames++; lastPlayerMs = stamp; lastRider = read.Player; }
                else if (stamp - lastPlayerMs > 1000) lastRider = null;

                // The game-over panel covers the arena; a long absence of sky and rider ends play.
                if (read.SkyFraction < 0.35) { if (double.IsNaN(lowSkySince)) lowSkySince = stamp; }
                else lowSkySince = double.NaN;
                // The High Scores / rewards art contains red and blue rider drawings, so rider presence
                // cannot gate the end: a covered arena for 2 s is the end of the round.
                if (!double.IsNaN(lowSkySince) && stamp - lowSkySince > 2000)
                {
                    natural = true;
                    reason = "game-over-panel";
                    break;
                }
                if (stamp - lastPlayerMs > 20000) { reason = "rider-lost"; break; }

                // Positive board evidence: the sky-blue arena. Without it nothing is sent; if it never appears, hand back.
                if (read.SkyFraction >= 0.5) arenaSeen = true;
                else if (!arenaSeen && stamp - after > 10000) { reason = "board-never-seen"; break; }
                // No gameplay input unless the arena is actually visible
                // Movement comes from the existing SkullRidersFlight planner (measured sweeps vs enemy reach);
                // the local policy only adds shooting and the fallback when the planner has no safe option.
                Step? step = null;
                if (read.SkyFraction >= 0.5)
                {
                    var local = policy.Choose(read, bounds.Size, now);
                    var planFrame = new ModuleVisualFrame(new string('0', 64), stamp, bounds.Size, binding, "selected-window-capture");
                    var (planned, flight) = FlightPlan(read, bounds.Size, planFrame, now, policy);
                    step = local is { Fire: true } ? local : planned ? flight : local;
                }
                var decided = FrameTimeline.TimestampMs();
                // Keep the whole round: every frame at first, then every 10th.
                if (samples.Count < 6000 && (sampleIndex++ < 2000 || sampleIndex % 10 == 0 || step is not null))
                    samples.Add(new { t = Math.Round(stamp - origin), p = read.Player, e = read.Enemies.Count,
                        sky = Math.Round(read.SkyFraction, 2), a = step?.Key });
                if (step is null) { timing.Record(stamp, now, decided); continue; }
                var result = await pulse.RunAsync(target, clientSize, step.Key, step.HoldMs, stamp, token,
                    maximumCaptureAgeMs: FreshMs + 60, allowJump: true).ConfigureAwait(false);
                timing.Record(stamp, now, decided, result.Status is "dispatched" ? FrameTimeline.TimestampMs() : null);
                if (receipts.Count < 4000) receipts.Add(new { t = Math.Round(stamp - origin), step.Key, result.Status, result.Reason });
                if (result.Status is "dispatched")
                {
                    if (step.Fire) fires++;
                    if (step.Key == "UP") flaps++;
                }
                else if (result.Status is "release-failed" or "release-retried" || result.Reason is "escape")
                {
                    // Escape and key-release faults always end play.
                    reason = "control-interrupted:" + (result.Reason ?? result.Status);
                    break;
                }
                // Focus or activity changes: the top of the loop pauses and uses the resume hook.
            }
        }
        catch (OperationCanceledException) when (!token.IsCancellationRequested) { }
        catch (InvalidOperationException) when (!Owned()) { reason = "control-interrupted"; }
        finally
        {
            GameExperiments.WriteAtomic(path, new { reason, natural, arena, frames, playerFrames, flaps, fires, pauses = gate.Pauses, pausedMs = Math.Round(gate.PausedMs),
                durationMs = Math.Round(FrameTimeline.TimestampMs() - origin), timing = timing.Summary(), receipts, samples });
        }
        return new(frames, natural);
    }

    internal static double SkyFraction(Bitmap arena) =>
        Pixels(arena) is { } px ? ReadArena(px.Data, arena.Width, arena.Height, px.Stride).SkyFraction : 0;

    /// <summary>Recognizes the end-of-round High Scores panel without OCR: the arena is
    /// covered (little sky) and the panel's close X sits on its fixed footer row.</summary>
    internal static ModuleVisualRecognition? RecognizeEndPanel(Bitmap image, ModuleVisualFrame frame)
    {
        if (image.Size != frame.Geometry || CalibratedArena(image.Size) is not { } arena) return null;
        using (var crop = image.Clone(arena, PixelFormat.Format32bppArgb))
        {
            if (Pixels(crop) is not { } px || ReadArena(px.Data, crop.Width, crop.Height, px.Stride).SkyFraction >= 0.35) return null;
        }
        var width = image.Width;
        var y = image.Height * 0.764f;
        var region = Rectangle.Round(RectangleF.FromLTRB(width * .65f, y - width * .026f, width * .72f, y + width * .026f));
        if (W101FairgroundsClose.FindInRegion(image, region, y, width * .12f, shadedArtwork: true) is not { } close) return null;
        var game = W101FairgroundsGame.SkullRiders;
        return new(frame, game.Scores, [new(game.Close.ControlId, close)], [], "skull-riders-covered-arena-and-close");
    }

    private sealed record PixelData(byte[] Data, int Stride);

    private static PixelData? Pixels(Bitmap bitmap)
    {
        var data = bitmap.LockBits(new(Point.Empty, bitmap.Size), ImageLockMode.ReadOnly, PixelFormat.Format32bppArgb);
        try
        {
            var bytes = new byte[data.Stride * bitmap.Height];
            Marshal.Copy(data.Scan0, bytes, 0, bytes.Length);
            return new(bytes, data.Stride);
        }
        finally { bitmap.UnlockBits(data); }
    }
}
