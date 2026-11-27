using ProjectMaelstrom.Utilities;
using Xunit;

namespace ProjectMaelstrom.Tests;

/// <summary>Glue between the pointer-minigame planners and future readers, checked on synthetic readings.</summary>
public sealed class W101FairgroundsPointerGamesTests
{
    private static ModuleVisualFrame Frame(double ms) =>
        new(((long)ms).ToString("x").PadLeft(64, 'b'), ms, new(2544, 1372), new("pid-1-start-2", "capture-2544x1372", "pointer-test"), "selected-window-capture");

    private static readonly PointerTileGrid Grid = new(new RectangleF(1000, 400, 500, 300), 5, 3);

    [Fact]
    public void TileCentresFollowTheCalibratedGrid()
    {
        Assert.Equal(new PointF(1050, 450), Grid.TileCentre(new(0, 0)));
        Assert.Equal(new PointF(1450, 650), Grid.TileCentre(new(4, 2)));
    }

    /// <summary>Train on (0,1) heading east; the tile it enters next must be turned to reach the animal.</summary>
    private static (ChooChooReading Previous, ChooChooReading Current) Readings(TrackPort nextTilePorts, double now)
    {
        var straight = new ChooChooTile(TrackPort.East | TrackPort.West);
        ChooChooTile[][] board =
        [
            [new(TrackPort.None), new(TrackPort.None), new(TrackPort.None), new(TrackPort.None), new(TrackPort.None)],
            [straight, new(nextTilePorts, CanRotate: true), straight, straight, straight],
            [new(TrackPort.None), new(TrackPort.None), new(TrackPort.None), new(TrackPort.None), new(TrackPort.None)]
        ];
        var animals = new HashSet<Point> { new(3, 1) };
        ChooChooReading At(double ms, double progress)
        {
            var frame = Frame(ms);
            return new(new(frame, board, new(0, 1), TrackPort.East, animals, null),
                new(frame, new(0, 1), TrackPort.East, progress), Grid);
        }
        return (At(now - 200, 0.05), At(now, 0.30));
    }

    /// <summary>Synthetic bounds for the test board only (slow train, short lag); live values come from replays.</summary>
    private static readonly PointerGameTiming Timing = new(new(MaximumTilesPerSecond: 1.0, ProgressError: 0.05, ObservationLagUpperMs: 60), 120, 150);

    [Fact]
    public void ChooChooRotatesTheNextTileWithALeftOrRightClickOnItsCentre()
    {
        var now = 10_000;
        var (previous, current) = Readings(TrackPort.North | TrackPort.South, now);   // vertical: one quarter turn fixes it
        var click = W101ChooChooZooPlay.Decide(previous, current, now, Timing);
        Assert.NotNull(click);
        Assert.Equal(new Point(1, 1), click!.Proposal.Rotation.Tile);
        Assert.Equal(Grid.TileCentre(new(1, 1)), click.Point);
        Assert.Equal(click.Proposal.Rotation.QuarterTurn < 0, click.Right);
    }

    [Fact]
    public void ChooChooSendsNothingWhenTheTrackAlreadyConnects()
    {
        var now = 10_000;
        var (previous, current) = Readings(TrackPort.East | TrackPort.West, now);
        Assert.Null(W101ChooChooZooPlay.Decide(previous, current, now, Timing));
    }

    [Fact]
    public void ChooChooWithoutRightClickSkipsCounterclockwiseTurns()
    {
        var now = 10_000;
        var (previous, current) = Readings(TrackPort.North | TrackPort.South, now);
        var click = W101ChooChooZooPlay.Decide(previous, current, now, Timing);
        var withoutRight = W101ChooChooZooPlay.Decide(previous, current, now, Timing, rightClickAvailable: false);
        if (click!.Right) Assert.Null(withoutRight);
        else Assert.NotNull(withoutRight);
    }

    private sealed class QueueReader<T>(params T?[] readings) : IChooChooBoardReader, IHotShotsReader where T : class
    {
        private int _next;
        private T? Next() => _next < readings.Length ? readings[_next++] : null;
        ChooChooReading? IChooChooBoardReader.Read(Bitmap capture, ModuleVisualFrame frame) => Next() as ChooChooReading;
        HotShotsCue? IHotShotsReader.Read(Bitmap capture, ModuleVisualFrame frame) => Next() as HotShotsCue;
    }

    [Fact]
    public void ChooChooSessionNeedsTwoReadingsThenEmitsTheRotationIntent()
    {
        var now = 10_000;
        var (previous, current) = Readings(TrackPort.North | TrackPort.South, now);
        var session = new ChooChooSession(new QueueReader<ChooChooReading>(previous, current), Timing, rightClickAvailable: true);
        using var image = new Bitmap(4, 4);
        Assert.Null(session.Step(image, previous.Train.Frame, now - 200));
        var intent = session.Step(image, current.Train.Frame, now);
        Assert.NotNull(intent);
        Assert.StartsWith("fairgrounds.choo-choo-zoo.", intent!.ActionId);
        Assert.Equal(Grid.TileCentre(new(1, 1)), intent.Point);
        Assert.Null(intent.HoldMs);
    }

    [Fact]
    public void ChooChooSessionForgetsAReadingAfterAMissedFrame()
    {
        var now = 10_000;
        var (previous, current) = Readings(TrackPort.North | TrackPort.South, now);
        var session = new ChooChooSession(new QueueReader<ChooChooReading>(previous, null, current), Timing, rightClickAvailable: true);
        using var image = new Bitmap(4, 4);
        Assert.Null(session.Step(image, previous.Train.Frame, now - 200));
        Assert.Null(session.Step(image, previous.Train.Frame, now - 100));
        Assert.Null(session.Step(image, current.Train.Frame, now));   // only one reading since the gap
    }

    [Fact]
    public void HotShotsSessionEmitsAChargeReleaseWithTheLabelledHold()
    {
        var now = 10_000;
        var cue = Cue(now, new HotShotsTarget("in", HotShotsTargetKind.Incoming, new RectangleF(1200, 500, 40, 40), "near", now + 2000));
        var session = new HotShotsSession(new QueueReader<HotShotsCue>(cue), Timings, 120, chargeReleaseAvailable: true);
        using var image = new Bitmap(4, 4);
        var intent = session.Step(image, cue.Frame, now);
        Assert.Equal(HotShotsReplay.ChargeReleaseActionId, intent?.ActionId);
        Assert.Equal(300, intent!.HoldMs);
    }

    [Fact]
    public void UncalibratedPointerGamesHaveNoPlayerSoTheHostRecordsTheirBoards()
    {
        Assert.Empty(W101FairgroundsPointerCalibrations.All);
        Assert.Null(W101FairgroundsPlayers.For(W101FairgroundsGame.ChooChooZoo));
        Assert.Null(W101FairgroundsPlayers.For(W101FairgroundsGame.HotShots));
        Assert.NotNull(W101FairgroundsPlayers.For(W101FairgroundsGame.DoodleDoug));
    }

    private static HotShotsCue Cue(double now, params HotShotsTarget[] targets) =>
        new(Frame(now), new RectangleF(800, 300, 900, 700), ChargeReady: true, Score: 0, targets);

    private static readonly HotShotsChargeSample[] Timings =
        [new("capture-2544x1372", new(2544, 1372), "near", 300, 40, 150, 100)];

    [Fact]
    public void HotShotsDefendsAnIncomingShotFirstAtItsCentre()
    {
        var now = 10_000;
        var cue = Cue(now,
            new HotShotsTarget("gem", HotShotsTargetKind.Gem, new RectangleF(1000, 400, 40, 40), "near", now + 3000),
            new HotShotsTarget("in", HotShotsTargetKind.Incoming, new RectangleF(1200, 500, 40, 40), "near", now + 2000));
        var shot = W101HotShotsPlay.Decide(cue, Timings, now, 120);
        Assert.Equal("in", shot?.Target.Id);
        Assert.Equal(new PointF(1220, 520), shot!.Cursor);
        Assert.Equal(300, shot.Timing.HoldMs);
    }

    [Fact]
    public void HotShotsHoldsFireWithoutTimingsOrWithoutAChargeReleaseAdapter()
    {
        var now = 10_000;
        var cue = Cue(now, new HotShotsTarget("in", HotShotsTargetKind.Incoming, new RectangleF(1200, 500, 40, 40), "near", now + 2000));
        Assert.Null(W101HotShotsPlay.Decide(cue, [], now, 120));
        Assert.Null(W101HotShotsPlay.Decide(cue, Timings, now, 120, chargeReleaseAvailable: false));
    }
}
