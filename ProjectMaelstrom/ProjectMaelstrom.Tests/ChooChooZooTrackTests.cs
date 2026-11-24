using ProjectMaelstrom.Utilities;
using static ProjectMaelstrom.Utilities.TrackPort;

namespace ProjectMaelstrom.Tests;

public sealed class ChooChooZooTrackTests
{
    [Fact]
    public void RoutesToTheAnimalBeforeTheCastleAndReplansAfterCollection()
    {
        ChooChooTile[][] board =
        [
            [new(East), new(North | South, true), new(East | West), new(West)],
            [default, default, default, default]
        ];
        var castle = new Point(3, 0);
        var animal = new Point(2, 0);
        var plan = Assert.IsType<ChooChooRoute>(ChooChooZooTrack.Plan(board, new(0, 0), East, new HashSet<Point> { animal }, castle, true));
        Assert.Equal([new Point(1, 0), animal], plan.Steps.Select(step => step.Tile));
        Assert.Equal(new ChooChooRotation(new(1, 0), 1, North | South, East | West), plan.NextRotation);
        Assert.Equal(North | South, board[0][1].Ports);

        var finish = Assert.IsType<ChooChooRoute>(ChooChooZooTrack.Plan(board, animal, East, new HashSet<Point>(), castle, true));
        Assert.Equal(castle, Assert.Single(finish.Steps).Tile);
        Assert.Null(finish.NextRotation);
    }

    [Fact]
    public void ProposesOneQuarterTurnAtATimeOnAReversedCorner()
    {
        ChooChooTile[][] board =
        [
            [new(East), new(North | East, true)],
            [default, new(North)]
        ];
        var castle = new Point(1, 1);
        var animals = new HashSet<Point>();
        var first = Assert.IsType<ChooChooRoute>(ChooChooZooTrack.Plan(board, new(0, 0), East, animals, castle, true));
        Assert.Equal(2, first.Steps[0].QuarterTurns);
        Assert.Equal(new ChooChooRotation(new(1, 0), 1, North | East, East | South), first.NextRotation);

        board[0][1] = new(East | South, true);
        var second = Assert.IsType<ChooChooRoute>(ChooChooZooTrack.Plan(board, new(0, 0), East, animals, castle, true));
        Assert.Equal(1, second.Steps[0].QuarterTurns);
        Assert.Equal(new ChooChooRotation(new(1, 0), 1, East | South, South | West), second.NextRotation);

        board[0][1] = new(South | West);
        var connected = Assert.IsType<ChooChooRoute>(ChooChooZooTrack.Plan(board, new(0, 0), East, animals, castle, true));
        Assert.Null(connected.NextRotation);
    }

    [Fact]
    public void ReservesTimeForBothQuarterTurnsAndRechecksTheIntermediateTrack()
    {
        ChooChooTile[][] board =
        [
            [new(East), new(North | East, true)],
            [default, new(North)]
        ];
        var tile = new Point(1, 0);
        var observation = new ChooChooTrackObservation(ReplayFrame(100, 'a'), board, new(0, 0), East,
            new HashSet<Point>(), new(1, 1), true);
        var window = new ChooChooArrivalWindow(observation.Frame, tile, 241);
        var tight = window with { EarliestArrivalMs = 240 };
        Assert.Null(ChooChooZooTrack.Propose(observation, tight, 110, 20, 45));
        var first = Assert.IsType<ChooChooTurnProposal>(ChooChooZooTrack.Propose(observation, window, 110, 20, 45));
        var intermediate = new ChooChooTileRead(ReplayFrame(155, 'b'), tile, East | South);
        var released = new RoutineReceipt("turn-first", first.ActionId!, 120, true, true);
        Assert.Null(ChooChooZooTrack.Verify(observation, tight, first with { EarliestArrivalMs = tight.EarliestArrivalMs },
            released.ProposalId, released, intermediate, 160));
        Assert.NotNull(ChooChooZooTrack.Verify(observation, window, first, released.ProposalId, released, intermediate, 160));

        ChooChooTile[][] nextBoard = [[new(East), new(intermediate.Ports, true)], board[1]];
        var advanced = observation with { Frame = intermediate.Frame, Board = nextBoard };
        var refreshed = window with { Frame = intermediate.Frame };
        Assert.Null(ChooChooZooTrack.Propose(advanced, refreshed, 176, 20, 45));
        var second = Assert.IsType<ChooChooTurnProposal>(ChooChooZooTrack.Propose(advanced, refreshed, 160, 20, 45));
        var connected = new ChooChooTileRead(ReplayFrame(210, 'c'), tile, South | West);
        var secondRelease = new RoutineReceipt("turn-second", second.ActionId!, 174, true, true);
        var final = Assert.IsType<ChooChooTurnOutcome>(
            ChooChooZooTrack.Verify(advanced, refreshed, second, secondRelease.ProposalId, secondRelease, connected, 218));
        Assert.Equal(South | West, final.Ports);
    }

    [Fact]
    public void ChoosesAnAlternateRouteWhenTheFirstTileCanOnlyTurnOnce()
    {
        ChooChooTile[][] board =
        [
            [default, new(North | West, true), new(East | West), new(East | West)],
            [new(East), new(North | East, true), default, default],
            [default, new(North | East), new(East | West), new(East | West)],
            [new(North), default, default, default]
        ];
        var observation = new ChooChooTrackObservation(ReplayFrame(100, 'a'), board, new(0, 1), East,
            new HashSet<Point> { new(2, 0), new(2, 2) }, new(0, 3), true);
        var window = new ChooChooArrivalWindow(observation.Frame, new(1, 1), 241);
        var usual = Assert.IsType<ChooChooTurnProposal>(ChooChooZooTrack.Propose(observation, window, 110, 20, 45));
        Assert.Equal(East | South, usual.Rotation.ExpectedAfter);

        var tighter = window with { EarliestArrivalMs = 200 };
        var alternate = Assert.IsType<ChooChooTurnProposal>(ChooChooZooTrack.Propose(observation, tighter, 110, 20, 45));
        Assert.Equal(North | West, alternate.Rotation.ExpectedAfter);
    }

    [Fact]
    public void UsesCounterclockwiseWhenItConnectsWithFewerTurns()
    {
        ChooChooTile[][] board =
        [
            [default, new(South)],
            [new(East), new(North | East, true)]
        ];
        var plan = Assert.IsType<ChooChooRoute>(ChooChooZooTrack.Plan(board, new(0, 1), East, new HashSet<Point>(), new(1, 0), true));
        Assert.Equal(new ChooChooRotation(new(1, 1), -1, North | East, North | West), plan.NextRotation);
    }

    [Fact]
    public void PrefersTheConnectedRouteToAnAnimalOverAnExtraRotation()
    {
        ChooChooTile[][] board =
        [
            [default, new(South | East), new(West | East), new(West | East)],
            [new(East), new(North | West, true), default, default],
            [default, new(North | South), default, default],
            [default, new(North | South), default, new(North)]
        ];
        var north = new Point(2, 0);
        var south = new Point(1, 2);
        var plan = Assert.IsType<ChooChooRoute>(ChooChooZooTrack.Plan(board, new(0, 1), East, new HashSet<Point> { north, south }, new(3, 3), true));
        Assert.Equal(north, plan.Steps[^1].Tile);
        Assert.Null(plan.NextRotation);
    }

    [Theory]
    [InlineData("unrotatable")]
    [InlineData("unknown")]
    [InlineData("junction")]
    [InlineData("wrong-train-exit")]
    [InlineData("unconnected-castle")]
    [InlineData("castle-before-animal")]
    [InlineData("dead-end-after-animal")]
    [InlineData("collection-pending")]
    [InlineData("ragged-board")]
    public void WithholdsOnInvalidOrUncertainRoutes(string scenario)
    {
        ChooChooTile[][] board =
        [
            [new(East), new(North | South, true), new(East | West), new(West)],
            [default, default, default, default]
        ];
        var train = new Point(0, 0);
        var castle = new Point(3, 0);
        var animals = new HashSet<Point> { new(2, 0) };
        var exit = East;
        switch (scenario)
        {
            case "unrotatable": board[0][1] = board[0][1] with { CanRotate = false }; break;
            case "unknown": board[0][1] = new(None, true); break;
            case "junction": board[0][1] = new(East | North | West, true); break;
            case "wrong-train-exit": exit = West; break;
            case "unconnected-castle": animals.Clear(); board[0][3] = new(East, true); break;
            case "castle-before-animal": castle = new(1, 0); break;
            case "dead-end-after-animal": board[0][3] = default; break;
            case "collection-pending": animals.Add(train); break;
            case "ragged-board": board[1] = [default]; break;
        }
        Assert.Null(ChooChooZooTrack.Plan(board, train, exit, animals, castle, true));
    }

    [Fact]
    public void PartialCoverageAllowsAVisiblePickupOnlyWhenThereIsTrackBeforeTheCastle()
    {
        var (observation, arrival) = TurnReplay();
        var partial = observation with { AllAnimalsAccountedFor = false };
        Assert.Null(ChooChooZooTrack.Propose(partial, arrival, 110, 20, 45));
        Assert.Null(ChooChooZooTrack.Propose(partial with { Animals = new HashSet<Point>() }, arrival, 110, 20, 45));
        Assert.NotNull(ChooChooZooTrack.Propose(observation, arrival, 110, 20, 45));

        ChooChooTile[][] longerBoard =
        [
            [.. partial.Board[0][..3], new(East | West), new(West)],
            [default, default, default, default, default]
        ];
        var longerRoute = partial with { Board = longerBoard, Castle = new(4, 0) };
        Assert.NotNull(ChooChooZooTrack.Propose(longerRoute, arrival, 110, 20, 45));
    }

    [Fact]
    public void WithholdsARecordedTurnWhenTheSourceLacksCastleCoverage()
    {
        var (observation, arrival) = TurnReplay();
        var proposal = Assert.IsType<ChooChooTurnProposal>(ChooChooZooTrack.Propose(observation, arrival, 110, 20, 45));
        var after = new ChooChooTileRead(ReplayFrame(155, 'b'), new(1, 0), East | West);
        var receipt = new RoutineReceipt("turn-1", proposal.ActionId!, 120, true, true);
        var partial = observation with { AllAnimalsAccountedFor = false };
        Assert.Null(ChooChooZooTrack.Verify(partial, arrival, proposal, "turn-1", receipt, after, 165));
    }

    [Fact]
    public void VerifiesOneTimedTurnFromTheChangedTileRead()
    {
        var (observation, arrival) = TurnReplay();
        var proposal = Assert.IsType<ChooChooTurnProposal>(ChooChooZooTrack.Propose(observation, arrival, 110, 20, 45));
        Assert.Equal("fairgrounds.choo-choo-zoo.clockwise", proposal.ActionId);
        var after = new ChooChooTileRead(ReplayFrame(155, 'b'), new(1, 0), East | West);
        var released = new RoutineReceipt("turn-1", proposal.ActionId!, 120, true, true);
        var result = Assert.IsType<ChooChooTurnOutcome>(
            ChooChooZooTrack.Verify(observation, arrival, proposal, "turn-1", released, after, 165));
        Assert.Equal((new Point(1, 0), East | West), (result.Tile, result.Ports));
        Assert.Equal(55, result.CueToObservationMs);
        Assert.Equal(35, result.ReleaseToObservationMs);
    }

    [Fact]
    public void BoundsTheNextTileArrivalBeforeAdmittingATurn()
    {
        var (observation, _) = TurnReplay();
        var previous = new ChooChooTrainPosition(ReplayFrame(60, 'b'), observation.Train, East, .25);
        var current = new ChooChooTrainPosition(observation.Frame, observation.Train, East, .40);
        var limits = new ChooChooMotionLimits(5, .05, 15);
        var arrival = Assert.IsType<ChooChooArrivalWindow>(ChooChooZooTrack.EstimateNextArrival(observation, previous, current, limits, 110));
        Assert.Equal(observation.Frame, arrival.Frame);
        Assert.Equal(new Point(1, 0), arrival.Tile);
        Assert.Equal(195d, arrival.EarliestArrivalMs, precision: 8);
        Assert.NotNull(ChooChooZooTrack.Propose(observation, arrival, 110, 20, 45));
        Assert.Null(ChooChooZooTrack.Propose(observation, arrival, 110, 40, 50));
    }

    [Fact]
    public void AllowsBoundedLagVarianceWithoutExtendingTheTurnDeadline()
    {
        var (observation, _) = TurnReplay();
        var previous = new ChooChooTrainPosition(ReplayFrame(60, 'b'), observation.Train, East, .07);
        var current = new ChooChooTrainPosition(observation.Frame, observation.Train, East, .42);
        var limits = new ChooChooMotionLimits(5, .05, 15);

        var arrival = Assert.IsType<ChooChooArrivalWindow>(
            ChooChooZooTrack.EstimateNextArrival(observation, previous, current, limits, 110));
        Assert.Equal(191d, arrival.EarliestArrivalMs, precision: 8);
        Assert.NotNull(ChooChooZooTrack.Propose(observation, arrival, 110, 20, 45));
        Assert.Null(ChooChooZooTrack.Propose(observation, arrival, 110, 40, 45));
        Assert.Null(ChooChooZooTrack.EstimateNextArrival(observation, previous with { CrossingProgress = .02 }, current, limits, 110));
        Assert.Null(ChooChooZooTrack.EstimateNextArrival(observation, previous, current, limits with { ObservationLagUpperMs = 0 }, 110));
    }

    [Fact]
    public void ARouteCanForecastALaterTurnButOnlyTheNextTileAdmitsIt()
    {
        var (board, arrival) = TurnReplay();
        board.Board[0][1] = new(East | West);
        board.Board[0][2] = new(North | South, true);
        var route = Assert.IsType<ChooChooRoute>(ChooChooZooTrack.Plan(board.Board, board.Train, board.CommittedExit,
            board.Animals, board.Castle, board.AllAnimalsAccountedFor));
        var laterTurn = Assert.IsType<ChooChooRotation>(route.NextRotation);
        Assert.Equal(new Point(2, 0), laterTurn.Tile);
        Assert.Null(ChooChooZooTrack.Propose(board, arrival, 110, 20, 45));
        var wrongArrival = arrival with { Tile = laterTurn.Tile };
        Assert.Null(ChooChooZooTrack.Propose(board, wrongArrival, 110, 20, 45));

        var claimed = new ChooChooTurnProposal(board.Frame, laterTurn, 110, 20, 45, wrongArrival.EarliestArrivalMs);
        var receipt = new RoutineReceipt("early-turn", claimed.ActionId!, 120, true, true);
        var rotated = new ChooChooTileRead(ReplayFrame(155, 'b'), laterTurn.Tile, East | West);
        Assert.Null(ChooChooZooTrack.Verify(board, wrongArrival, claimed, "early-turn", receipt, rotated, 165));

        var advanced = board with { Frame = ReplayFrame(210, 'c'), Train = new(1, 0) };
        var next = new ChooChooArrivalWindow(advanced.Frame, laterTurn.Tile, 360);
        var turn = Assert.IsType<ChooChooTurnProposal>(ChooChooZooTrack.Propose(advanced, next, 220, 20, 45));
        Assert.Equal(laterTurn, turn.Rotation);
    }

    [Theory]
    [InlineData("no-resolved-motion")]
    [InlineData("changed-direction")]
    [InlineData("already-crossed")]
    [InlineData("repeated-pixels")]
    [InlineData("different-visit")]
    [InlineData("bad-progress")]
    [InlineData("speed-contradiction")]
    [InlineData("unknown-lag")]
    [InlineData("expired-by-lag")]
    [InlineData("stale-cue")]
    public void WithholdsArrivalWhenTheMotionWindowIsUnverified(string fault)
    {
        var (observation, _) = TurnReplay();
        var previous = new ChooChooTrainPosition(ReplayFrame(60, 'b'), observation.Train, East, .25);
        var current = new ChooChooTrainPosition(observation.Frame, observation.Train, East, .40);
        var limits = new ChooChooMotionLimits(5, .05, 15);
        double nowMs = 110;
        switch (fault)
        {
            case "no-resolved-motion": current = current with { CrossingProgress = .30 }; break;
            case "changed-direction": previous = previous with { Exit = South }; break;
            case "already-crossed": current = current with { Tile = new(1, 0) }; break;
            case "repeated-pixels": previous = previous with { Frame = ReplayFrame(60, 'a') }; break;
            case "different-visit": previous = previous with { Frame = ReplayFrame(60, 'b', "another-visit") }; break;
            case "bad-progress": current = current with { CrossingProgress = double.NaN }; break;
            case "speed-contradiction": limits = limits with { MaximumTilesPerSecond = .8 }; break;
            case "unknown-lag": limits = limits with { ObservationLagUpperMs = double.NaN }; break;
            case "expired-by-lag": limits = limits with { ObservationLagUpperMs = 110 }; break;
            case "stale-cue": nowMs = 401; break;
        }
        Assert.Null(ChooChooZooTrack.EstimateNextArrival(observation, previous, current, limits, nowMs));
    }

    [Theory]
    [InlineData("no-arrival")]
    [InlineData("wrong-tile")]
    [InlineData("old-cue")]
    [InlineData("future-cue")]
    [InlineData("another-frame")]
    [InlineData("invalid-origin")]
    [InlineData("too-late")]
    [InlineData("unknown-arrival")]
    [InlineData("unknown-dispatch")]
    public void WithholdsTurnWithoutEnoughTimeOnTheExactTile(string fault)
    {
        var (observation, window) = TurnReplay();
        ChooChooArrivalWindow? arrival = window;
        double now = 110;
        double dispatch = 20;
        switch (fault)
        {
            case "no-arrival": arrival = null; break;
            case "wrong-tile": arrival = window with { Tile = new(2, 0) }; break;
            case "old-cue": now = 401; arrival = window with { EarliestArrivalMs = 600 }; break;
            case "future-cue": now = 80; break;
            case "another-frame": arrival = window with { Frame = ReplayFrame(99, 'b') }; break;
            case "invalid-origin":
                observation = observation with { Frame = observation.Frame with { TextOrigin = "unsupported" } };
                arrival = window with { Frame = observation.Frame };
                break;
            case "too-late": arrival = window with { EarliestArrivalMs = 175 }; break;
            case "unknown-arrival": arrival = window with { EarliestArrivalMs = double.PositiveInfinity }; break;
            case "unknown-dispatch": dispatch = double.NaN; break;
        }
        Assert.Null(ChooChooZooTrack.Propose(observation, arrival, now, dispatch, 45));
    }

    [Theory]
    [InlineData("unchanged-tile")]
    [InlineData("unknown-tile")]
    [InlineData("other-tile")]
    [InlineData("wrong-direction")]
    [InlineData("other-proposal")]
    [InlineData("unreleased")]
    [InlineData("rejected")]
    [InlineData("coincident")]
    [InlineData("late-release")]
    [InlineData("late-outcome")]
    [InlineData("stale-outcome")]
    [InlineData("other-visit")]
    [InlineData("identical-image")]
    [InlineData("changed-expected-ports")]
    [InlineData("changed-target-tile")]
    [InlineData("changed-arrival-bound")]
    [InlineData("changed-source-frame")]
    [InlineData("changed-source-board")]
    public void WithholdsOutcomeWhenTheReceiptAndSceneDoNotVerifyATurn(string fault)
    {
        var (observation, arrival) = TurnReplay();
        var proposal = Assert.IsType<ChooChooTurnProposal>(ChooChooZooTrack.Propose(observation, arrival, 110, 20, 45));
        var after = new ChooChooTileRead(ReplayFrame(155, 'b'), new(1, 0), East | West);
        var released = new RoutineReceipt("turn-1", proposal.ActionId!, 120, true, true);
        double now = 170;
        switch (fault)
        {
            case "unchanged-tile": after = after with { Ports = North | South }; break;
            case "unknown-tile": after = after with { Ports = None }; break;
            case "other-tile": after = after with { Tile = new(2, 0) }; break;
            case "wrong-direction": released = released with { ActionId = "fairgrounds.choo-choo-zoo.counterclockwise" }; break;
            case "other-proposal": released = released with { ProposalId = "turn-2" }; break;
            case "unreleased": released = released with { InputReleased = false }; break;
            case "rejected": released = released with { Accepted = false }; break;
            case "coincident": after = after with { Frame = ReplayFrame(120, 'b') }; break;
            case "late-release": released = released with { TimeMs = 131 }; break;
            case "late-outcome": after = after with { Frame = ReplayFrame(166, 'b') }; break;
            case "stale-outcome": now = 500; break;
            case "other-visit": after = after with { Frame = ReplayFrame(155, 'b', "other") }; break;
            case "identical-image": after = after with { Frame = ReplayFrame(155, 'a') }; break;
            case "changed-expected-ports":
                proposal = proposal with { Rotation = proposal.Rotation with { ExpectedAfter = North | East } };
                after = after with { Ports = North | East };
                break;
            case "changed-target-tile":
                proposal = proposal with { Rotation = proposal.Rotation with { Tile = new(2, 0) } };
                after = after with { Tile = new(2, 0) };
                break;
            case "changed-arrival-bound": proposal = proposal with { EarliestArrivalMs = arrival.EarliestArrivalMs + 100 }; break;
            case "changed-source-frame":
                observation = observation with { Frame = ReplayFrame(100, 'c') };
                arrival = arrival with { Frame = observation.Frame };
                break;
            case "changed-source-board": observation.Board[0][1] = new(East | West, true); break;
        }
        Assert.Null(ChooChooZooTrack.Verify(observation, arrival, proposal, "turn-1", released, after, now));
    }

    [Fact]
    public void VerifiesPickupWhenTheTrainLeavesTheObservedAnimalTile()
    {
        var (approach, crossing, cleared) = PickupReplay();
        var result = Assert.IsType<ChooChooPickupOutcome>(
            ChooChooZooTrack.VerifyPickup(approach, crossing, cleared, 250, 80));
        Assert.Equal((new Point(2, 0), new Point(3, 0), 130d, 70d),
            (result.Tile, result.TrainAfter, result.ApproachToConfirmationMs, result.CrossingToConfirmationMs));
        Assert.Equal(cleared.Frame, result.Frame);
        Assert.Null(result.CastleArrival);
    }

    [Fact]
    public void VerifiesFinalPickupAndCastleOnTheSameClearedFrameWithCompleteCoverage()
    {
        var (approach, crossing, cleared) = PickupReplay();
        var pickup = Assert.IsType<ChooChooPickupOutcome>(
            ChooChooZooTrack.VerifyPickup(approach with { AllAnimalsAccountedFor = true }, crossing, cleared, 250, 80));
        var castle = Assert.IsType<ChooChooCastleOutcome>(pickup.CastleArrival);
        Assert.Equal((approach.Castle!.Value, 70d, cleared.Frame, crossing.Frame),
            (castle.Castle, castle.ApproachToArrivalMs, castle.Frame, castle.ApproachFrame));

        var before = new ChooChooStageRead(crossing.Frame, 2, false);
        var after = new ChooChooStageRead(ReplayFrame(550, 'd'), 3, false);
        var stage = Assert.IsType<ChooChooStageOutcome>(
            ChooChooZooTrack.VerifyCastleFollowup(castle, before, after, 570, 400));
        Assert.Equal((ChooChooStageKind.NextLevel, 320d), (stage.Kind, stage.ArrivalToConfirmationMs));
        Assert.Null(ChooChooZooTrack.VerifyCastleFollowup(castle, before, after with { Frame = cleared.Frame }, 250, 400));
    }

    [Fact]
    public void CollectsAnAnimalBeforeTheCastleAppears()
    {
        var (approach, crossing, cleared) = PickupReplay();
        approach = approach with { Castle = null, AllAnimalsAccountedFor = true };
        approach.Board[0][3] = new(East | West);
        var route = Assert.IsType<ChooChooRoute>(ChooChooZooTrack.Plan(approach.Board, approach.Train,
            approach.CommittedExit, approach.Animals, approach.Castle, approach.AllAnimalsAccountedFor));
        Assert.Equal(crossing.Tile, Assert.Single(route.Steps).Tile);
        var pickup = Assert.IsType<ChooChooPickupOutcome>(
            ChooChooZooTrack.VerifyPickup(approach, crossing, cleared, 250, 80));
        Assert.Null(pickup.CastleArrival);

        var postPickup = approach with { Frame = crossing.Frame, Train = crossing.Train, Animals = new HashSet<Point>() };
        Assert.Null(ChooChooZooTrack.Plan(postPickup.Board, postPickup.Train, postPickup.CommittedExit,
            postPickup.Animals, postPickup.Castle, postPickup.AllAnimalsAccountedFor));
        Assert.Null(ChooChooZooTrack.VerifyCastleArrival(postPickup, new(cleared.Frame, cleared.Train), 250, 80));
        Assert.NotNull(ChooChooZooTrack.VerifyCastleArrival(postPickup with { Castle = cleared.Train },
            new(cleared.Frame, cleared.Train), 250, 80));
    }

    [Fact]
    public void CompleteCoverageStillRequiresTheTrainToReachTheCastle()
    {
        var (approach, crossing, cleared) = PickupReplay();
        approach = approach with { Castle = new(3, 1), AllAnimalsAccountedFor = true };
        approach.Board[0][3] = new(East | West);
        var pickup = Assert.IsType<ChooChooPickupOutcome>(
            ChooChooZooTrack.VerifyPickup(approach, crossing, cleared, 250, 80));
        Assert.Equal(cleared.Train, pickup.TrainAfter);
        Assert.Null(pickup.CastleArrival);
    }

    [Theory]
    [InlineData("occluded")]
    [InlineData("still-present")]
    [InlineData("no-departure")]
    [InlineData("skipped-crossing")]
    [InlineData("wrong-animal")]
    [InlineData("animal-never-seen")]
    [InlineData("disconnected-approach")]
    [InlineData("disconnected-departure")]
    [InlineData("castle-with-animals")]
    [InlineData("other-visit")]
    [InlineData("different-pixels-same-time")]
    [InlineData("reused-image")]
    [InlineData("gap-too-long")]
    [InlineData("stale-result")]
    public void AnimalDisappearanceAloneDoesNotVerifyPickup(string fault)
    {
        var (approach, crossing, cleared) = PickupReplay();
        double now = 250;
        switch (fault)
        {
            case "occluded": cleared = cleared with { AnimalPresent = null }; break;
            case "still-present":
                crossing = crossing with { AnimalPresent = false };
                cleared = cleared with { AnimalPresent = true };
                break;
            case "no-departure": cleared = cleared with { Train = crossing.Train }; break;
            case "skipped-crossing": crossing = crossing with { Train = cleared.Train }; break;
            case "wrong-animal": cleared = cleared with { Tile = new(1, 1) }; break;
            case "animal-never-seen": approach = approach with { Animals = new HashSet<Point>() }; break;
            case "disconnected-approach": approach.Board[0][1] = new(North | South); break;
            case "disconnected-departure": approach.Board[0][3] = new(East); break;
            case "castle-with-animals": approach = approach with { Animals = new HashSet<Point> { crossing.Tile, new(1, 1) } }; break;
            case "other-visit": cleared = cleared with { Frame = ReplayFrame(230, 'c', "other") }; break;
            case "different-pixels-same-time": cleared = cleared with { Frame = ReplayFrame(160, 'c') }; break;
            case "reused-image": cleared = cleared with { Frame = ReplayFrame(230, 'a') }; break;
            case "gap-too-long": cleared = cleared with { Frame = ReplayFrame(241, 'c') }; break;
            case "stale-result": now = 531; break;
        }
        Assert.Null(ChooChooZooTrack.VerifyPickup(approach with { AllAnimalsAccountedFor = true }, crossing, cleared, now, 80));
    }

    [Theory]
    [InlineData("connected-arrival")]
    [InlineData("animal-count-unknown")]
    [InlineData("animal-remaining")]
    [InlineData("wrong-train-tile")]
    [InlineData("wrong-castle-port")]
    [InlineData("wrong-approach-port")]
    [InlineData("skipped-approach")]
    [InlineData("other-visit")]
    [InlineData("duplicate-image")]
    [InlineData("gap-too-long")]
    [InlineData("stale-arrival")]
    public void CastleArrivalRequiresAConnectedCrossingAfterCollection(string scenario)
    {
        var (prior, crossing, _) = PickupReplay();
        var approach = prior with { Frame = crossing.Frame, Train = crossing.Train, Animals = new HashSet<Point>(), AllAnimalsAccountedFor = true };
        var arrival = new ChooChooCastleArrival(ReplayFrame(230, 'c'), approach.Castle!.Value);
        double now = 250;
        switch (scenario)
        {
            case "animal-count-unknown": approach = approach with { AllAnimalsAccountedFor = false }; break;
            case "animal-remaining": approach = approach with { Animals = new HashSet<Point> { new(1, 1) } }; break;
            case "wrong-train-tile": arrival = arrival with { Train = new(3, 1) }; break;
            case "wrong-castle-port": approach.Board[0][3] = new(East); break;
            case "wrong-approach-port": approach.Board[0][2] = new(North | South); break;
            case "skipped-approach": approach = approach with { Train = prior.Train }; break;
            case "other-visit": arrival = arrival with { Frame = ReplayFrame(230, 'c', "other") }; break;
            case "duplicate-image": arrival = arrival with { Frame = ReplayFrame(230, 'b') }; break;
            case "gap-too-long": arrival = arrival with { Frame = ReplayFrame(241, 'c') }; break;
            case "stale-arrival": now = 531; break;
        }

        var result = ChooChooZooTrack.VerifyCastleArrival(approach, arrival, now, 80);
        if (scenario == "connected-arrival")
        {
            var verified = Assert.IsType<ChooChooCastleOutcome>(result);
            Assert.Equal((approach.Castle!.Value, 70d, arrival.Frame), (verified.Castle, verified.ApproachToArrivalMs, verified.Frame));
        }
        else Assert.Null(result);
    }

    [Theory]
    [InlineData("next-level")]
    [InlineData("rewards")]
    [InlineData("unchanged-level")]
    [InlineData("unknown-level")]
    [InlineData("unknown-panel")]
    [InlineData("wrong-baseline")]
    [InlineData("prior-level-unknown")]
    [InlineData("wrong-visit")]
    [InlineData("same-image")]
    [InlineData("pre-arrival")]
    [InlineData("stale-evidence")]
    [InlineData("outside-window")]
    public void VerifiesAnIndependentStageChangeAfterCastleArrival(string scenario)
    {
        var (prior, crossing, _) = PickupReplay();
        var approach = prior with { Frame = crossing.Frame, Train = crossing.Train, Animals = new HashSet<Point>(), AllAnimalsAccountedFor = true };
        var arrival = new ChooChooCastleArrival(ReplayFrame(230, 'c'), approach.Castle!.Value);
        var castle = Assert.IsType<ChooChooCastleOutcome>(
            ChooChooZooTrack.VerifyCastleArrival(approach, arrival, 250, 80));
        var before = new ChooChooStageRead(approach.Frame, 2, false);
        var after = new ChooChooStageRead(ReplayFrame(550, 'd'), 3, false);
        double now = 570;
        switch (scenario)
        {
            case "rewards": after = after with { Level = null, RewardsVisible = true }; break;
            case "unchanged-level": after = after with { Level = 2 }; break;
            case "unknown-level": after = after with { Level = null }; break;
            case "unknown-panel": after = after with { RewardsVisible = null }; break;
            case "wrong-baseline": before = before with { Frame = prior.Frame }; break;
            case "prior-level-unknown": before = before with { Level = null }; break;
            case "wrong-visit": after = after with { Frame = ReplayFrame(550, 'd', "other") }; break;
            case "same-image": after = after with { Frame = ReplayFrame(550, 'c') }; break;
            case "pre-arrival": after = after with { Frame = ReplayFrame(225, 'd') }; break;
            case "stale-evidence": now = 851; break;
            case "outside-window":
                after = after with { Frame = ReplayFrame(631, 'd') };
                now = 650;
                break;
        }

        var result = ChooChooZooTrack.VerifyCastleFollowup(castle, before, after, now, 400);
        if (scenario is "next-level" or "rewards")
        {
            var verified = Assert.IsType<ChooChooStageOutcome>(result);
            Assert.Equal(scenario == "next-level" ? ChooChooStageKind.NextLevel : ChooChooStageKind.Rewards, verified.Kind);
            Assert.Equal((2, after.Level, 320d, after.Frame),
                (verified.PreviousLevel, verified.CurrentLevel, verified.ArrivalToConfirmationMs, verified.Frame));
        }
        else Assert.Null(result);
    }

    private static (ChooChooTrackObservation Approach, ChooChooAnimalRead Crossing, ChooChooAnimalRead Cleared) PickupReplay()
    {
        ChooChooTile[][] board =
        [
            [new(East), new(East | West), new(East | West), new(West)],
            [default, default, default, default]
        ];
        var animal = new Point(2, 0);
        var castle = new Point(3, 0);
        return (new(ReplayFrame(100, 'a'), board, new(1, 0), East, new HashSet<Point> { animal }, castle),
            new(ReplayFrame(160, 'b'), animal, animal, null), new(ReplayFrame(230, 'c'), animal, castle, false));
    }

    private static (ChooChooTrackObservation Observation, ChooChooArrivalWindow Arrival) TurnReplay()
    {
        ChooChooTile[][] board =
        [
            [new(East), new(North | South, true), new(East | West), new(West)],
            [default, default, default, default]
        ];
        var cue = ReplayFrame(100, 'a');
        return (new(cue, board, new(0, 0), East, new HashSet<Point> { new(2, 0) }, new(3, 0), AllAnimalsAccountedFor: true),
            new(cue, new(1, 0), 250));
    }

    private static ModuleVisualFrame ReplayFrame(double stamp, char digest, string context = "zoo-visit") =>
        new(new(digest, 64), stamp, new(1280, 720), new("w101", "zoo-720", context), "manual-annotation");
}
