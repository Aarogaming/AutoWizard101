namespace ProjectMaelstrom.Utilities;

/// <summary>Mouse intents for pointer minigames, through the single input owner. A concrete adapter is
/// written and live-qualified together with the first calibrated reader; until then nothing implements it
/// for live use, so these games keep the routine host's board-capture path.</summary>
internal interface IFairgroundsPointer
{
    bool SupportsRightClick { get; }
    bool SupportsChargeRelease { get; }
    Task<RoutineReceipt?> ClickAsync(string proposalId, PointF point, bool right, CancellationToken token);
    Task<RoutineReceipt?> ChargeReleaseAsync(string proposalId, PointF aim, int holdMs, CancellationToken token);
}

/// <summary>Calibrated tile grid of a pointer game in capture pixels.</summary>
internal sealed record PointerTileGrid(RectangleF Board, int Columns, int Rows)
{
    internal PointF TileCentre(Point tile) => new(Board.Left + (tile.X + 0.5f) * Board.Width / Columns,
        Board.Top + (tile.Y + 0.5f) * Board.Height / Rows);
}

// ---------------- Choo-Choo Zoo ----------------

/// <summary>One reader output: the planner's board observation, the train position for arrival timing,
/// and the tile grid used to turn a rotation into a click point.</summary>
internal sealed record ChooChooReading(ChooChooTrackObservation Observation, ChooChooTrainPosition Train, PointerTileGrid Grid);

/// <summary>Turns a capture into a Choo-Choo Zoo reading, or null when the board is not positively seen.
/// No implementation exists until real board captures calibrate the grid, tiles, train and animals.</summary>
internal interface IChooChooBoardReader
{
    ChooChooReading? Read(Bitmap capture, ModuleVisualFrame frame);
}

/// <summary>A rotation to perform: left click turns a tile clockwise, right click counterclockwise.</summary>
/// <summary>Replay-measured bounds for a Choo-Choo Zoo layout: train motion, input dispatch and observation lag.</summary>
internal sealed record PointerGameTiming(ChooChooMotionLimits Motion, double DispatchUpperMs, double ObservationUpperMs);

internal sealed record ChooChooClick(ChooChooTurnProposal Proposal, PointF Point, bool Right);

/// <summary>Choo-Choo Zoo decisions are entirely the existing ChooChooZooTrack planner: arrival window from two
/// train readings, then Propose (which plans the route and returns the next rotation bound to the tile the
/// train enters next). This only maps the proposal to a click on the calibrated grid.</summary>
internal static class W101ChooChooZooPlay
{
    /// <summary>Motion and timing bounds are measured from labelled replays and passed in; none are assumed here.</summary>
    internal static ChooChooClick? Decide(ChooChooReading previous, ChooChooReading current, double nowMs,
        PointerGameTiming timing, bool rightClickAvailable = true)
    {
        var arrival = ChooChooZooTrack.EstimateNextArrival(current.Observation, previous.Train, current.Train,
            timing.Motion, nowMs);
        var proposal = ChooChooZooTrack.Propose(current.Observation, arrival, nowMs, timing.DispatchUpperMs, timing.ObservationUpperMs);
        if (proposal is null) return null;
        var right = proposal.Rotation.QuarterTurn < 0;
        if (right && !rightClickAvailable) return null;
        return new(proposal, current.Grid.TileCentre(proposal.Rotation.Tile), right);
    }
}

// ---------------- Hot Shots ----------------

/// <summary>Turns a capture into the planner's cue (playfield, targets, charge readiness, score), or null when
/// the board is not positively seen. No implementation exists until real board captures calibrate it.</summary>
internal interface IHotShotsReader
{
    HotShotsCue? Read(Bitmap capture, ModuleVisualFrame frame);
}

/// <summary>Hot Shots decisions are entirely the existing HotShotsReplay planner (defend incoming first, then the
/// earliest-expiring target, using labelled per-layout charge timings). This only maps the proposal to a
/// charge-and-release at the proposed cursor.</summary>
internal static class W101HotShotsPlay
{
    internal static HotShotsShotProposal? Decide(HotShotsCue cue, IReadOnlyList<HotShotsChargeSample> timings, double nowMs,
        double dispatchUpperMs, bool chargeReleaseAvailable = true) =>
        chargeReleaseAvailable ? HotShotsReplay.Propose(cue, timings, dispatchUpperMs, nowMs) : null;
}

// ---------------- Shared pointer player ----------------

/// <summary>One pointer input chosen for the current frame. HoldMs is set for charge-and-release.</summary>
internal sealed record PointerIntent(string ActionId, PointF Point, bool Right, int? HoldMs = null);

/// <summary>Per-round decision state of a pointer game: reads a frame and returns at most one intent.</summary>
internal interface IPointerGameSession
{
    PointerIntent? Step(Bitmap capture, ModuleVisualFrame frame, double nowMs);
}

/// <summary>Choo-Choo Zoo round: keeps the previous reading so the planner can bound the train's arrival.</summary>
internal sealed class ChooChooSession(IChooChooBoardReader reader, PointerGameTiming timing, bool rightClickAvailable) : IPointerGameSession
{
    private ChooChooReading? _previous;

    public PointerIntent? Step(Bitmap capture, ModuleVisualFrame frame, double nowMs)
    {
        var current = reader.Read(capture, frame);
        var previous = _previous;
        _previous = current;
        if (current is null || previous is null) return null;
        var click = W101ChooChooZooPlay.Decide(previous, current, nowMs, timing, rightClickAvailable);
        return click?.Proposal.ActionId is { } action ? new(action, click.Point, click.Right) : null;
    }
}

/// <summary>Hot Shots round: one charge-and-release per planner proposal.</summary>
internal sealed class HotShotsSession(IHotShotsReader reader, IReadOnlyList<HotShotsChargeSample> timings, double dispatchUpperMs,
    bool chargeReleaseAvailable) : IPointerGameSession
{
    public PointerIntent? Step(Bitmap capture, ModuleVisualFrame frame, double nowMs) =>
        reader.Read(capture, frame) is { } cue &&
        W101HotShotsPlay.Decide(cue, timings, nowMs, dispatchUpperMs, chargeReleaseAvailable) is { } shot
            ? new(HotShotsReplay.ChargeReleaseActionId, shot.Cursor, false, (int)shot.Timing.HoldMs)
            : null;
}

/// <summary>A calibrated pointer game: the live pointer adapter and a session factory (reader + replay-measured
/// timing). Only calibrated games get a player; the rest keep the routine host's board capture.</summary>
internal sealed record PointerGameCalibration(W101FairgroundsGame Game,
    Func<FairgroundsPlayContext, IFairgroundsPointer> Pointer,
    Func<IFairgroundsPointer, IPointerGameSession> Session);

/// <summary>Calibrations that exist. Empty until real Choo-Choo Zoo / Hot Shots board captures calibrate a reader
/// and a pointer adapter is live-qualified; adding one here is what turns its player on.</summary>
internal static class W101FairgroundsPointerCalibrations
{
    internal static IReadOnlyList<PointerGameCalibration> All { get; } = [];
}

/// <summary>Shared play loop for pointer games: owned input, the framework end probe, one intent per fresh frame,
/// dispatched through the pointer adapter. The round ends on the shared end panel or a rejected input.</summary>
internal sealed class PointerGamePlayer(PointerGameCalibration calibration) : IFairgroundsGamePlayer
{
    internal const double FreshMs = 160;
    internal const double MaximumDurationMs = 10 * 60 * 1000;

    public W101FairgroundsGame Game => calibration.Game;

    public async Task<FairgroundsPlayResult> PlayAsync(FairgroundsPlayContext context, CancellationToken token)
    {
        var owner = context.Owner;
        var gate = new FairgroundsInputGate(context, $"{Game.Id}-gameplay");
        var binding = new RoutineBinding(owner.Request.Target, $"capture-{context.Geometry.Width}x{context.Geometry.Height}", owner.Request.Id);
        var receipts = new List<object>();
        var origin = FrameTimeline.TimestampMs();
        int frames = 0, inputs = 0;
        var natural = false;
        var reason = "gameplay-window-ended";
        double lastStamp = context.AfterPlayMs;
        var timing = new LoopTiming();
        using var endProbe = new FairgroundsEndProbe();
        try
        {
            if (!gate.Owned()) return new(0, false);
            var pointer = calibration.Pointer(context);
            var session = calibration.Session(pointer);
            await using var capture = new WorkspaceCapture(context.Window);
            if (capture.Size != context.Geometry) return new(0, false);
            using var subscription = capture.Views.Subscribe(CaptureView.Real, 30);
            capture.Start();
            while (FrameTimeline.TimestampMs() - origin < MaximumDurationMs)
            {
                token.ThrowIfCancellationRequested();
                var (owned, stop) = await gate.EnsureOwnedAsync(null, token).ConfigureAwait(false);
                if (!owned) { reason = stop!; break; }
                PointerIntent? intent = null;
                var panel = false;
                double captured = double.NaN;
                using var readTime = CancellationTokenSource.CreateLinkedTokenSource(token);
                readTime.CancelAfter(500);
                try
                {
                    if (!await subscription.ReadAsync(frame =>
                    {
                        var stamp = frame.Stamp.CapturedMs;
                        if (stamp <= lastStamp || FrameTimeline.TimestampMs() - stamp is < 0 or > FreshMs) return ValueTask.CompletedTask;
                        lastStamp = stamp;
                        captured = stamp;
                        panel = endProbe.PanelShown(frame, stamp);
                        if (panel || frame.Copy(CaptureView.Real) is not { } image) return ValueTask.CompletedTask;
                        using (image)
                        {
                            frames++;
                            intent = session.Step(image, new(FrameHash(image), stamp, image.Size, binding, "selected-window-capture"),
                                FrameTimeline.TimestampMs());
                        }
                        return ValueTask.CompletedTask;
                    }, readTime.Token).ConfigureAwait(false))
                    {
                        reason = "capture-ended";
                        break;
                    }
                }
                catch (OperationCanceledException) when (!token.IsCancellationRequested) { }
                if (panel) { natural = true; reason = "end-panel"; break; }
                // Reading and deciding happen together inside the frame callback.
                var decided = FrameTimeline.TimestampMs();
                if (intent is null || !gate.Owned()) { timing.Record(captured, decided, decided); continue; }
                var id = $"{Game.Id}-{++inputs}";
                var receipt = intent.HoldMs is { } hold
                    ? await pointer.ChargeReleaseAsync(id, intent.Point, hold, token).ConfigureAwait(false)
                    : await pointer.ClickAsync(id, intent.Point, intent.Right, token).ConfigureAwait(false);
                timing.Record(captured, decided, decided, receipt is { Accepted: true } ? FrameTimeline.TimestampMs() : null);
                receipts.Add(new { id, action = intent.ActionId, x = intent.Point.X, y = intent.Point.Y, right = intent.Right, hold = intent.HoldMs, accepted = receipt?.Accepted });
                if (receipt is not { Accepted: true, InputReleased: true }) { reason = "pointer-rejected"; break; }
            }
        }
        finally
        {
            File.WriteAllText(Path.Combine(owner.Directory, $"{Game.Id}-play.json"), System.Text.Json.JsonSerializer.Serialize(
                new { game = Game.Id, reason, frames, inputs, natural, pauses = gate.Pauses, timing = timing.Summary(), receipts }));
        }
        return new(frames, natural);
    }

    private static string FrameHash(Bitmap image)
    {
        using var encoded = new MemoryStream();
        image.Save(encoded, System.Drawing.Imaging.ImageFormat.Bmp);
        return Convert.ToHexString(System.Security.Cryptography.SHA256.HashData(encoded.GetBuffer().AsSpan(0, (int)encoded.Length)));
    }
}
