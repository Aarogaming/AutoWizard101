namespace ProjectMaelstrom.Utilities;

[Flags]
internal enum TrackPort { None = 0, North = 1, East = 2, South = 4, West = 8 }

internal readonly record struct ChooChooTile(TrackPort Ports, bool CanRotate = false);
internal sealed record ChooChooTrackStep(Point Tile, TrackPort Ports, int QuarterTurns);
internal sealed record ChooChooRotation(Point Tile, int QuarterTurn, TrackPort Before, TrackPort ExpectedAfter);
internal sealed record ChooChooRoute(ChooChooTrackStep[] Steps, ChooChooRotation? NextRotation);
internal sealed record ChooChooTrackObservation(ModuleVisualFrame Frame, ChooChooTile[][] Board, Point Train,
    TrackPort CommittedExit, IReadOnlySet<Point> Animals, Point? Castle, bool AllAnimalsAccountedFor = false);
internal sealed record ChooChooArrivalWindow(ModuleVisualFrame Frame, Point Tile, double EarliestArrivalMs);
internal sealed record ChooChooTrainPosition(ModuleVisualFrame Frame, Point Tile, TrackPort Exit, double CrossingProgress);
internal sealed record ChooChooMotionLimits(double MaximumTilesPerSecond, double ProgressError, double ObservationLagUpperMs);
internal sealed record ChooChooTurnProposal(ModuleVisualFrame Cue, ChooChooRotation Rotation, double ProposedMs,
    double DispatchUpperMs, double ObservationUpperMs, double EarliestArrivalMs)
{
    internal string? ActionId => Rotation.QuarterTurn switch
    {
        1 => "fairgrounds.choo-choo-zoo.clockwise",
        -1 => "fairgrounds.choo-choo-zoo.counterclockwise",
        _ => null
    };
}
internal sealed record ChooChooTileRead(ModuleVisualFrame Frame, Point Tile, TrackPort Ports);
internal sealed record ChooChooTurnOutcome(string ProposalId, Point Tile, TrackPort Ports,
    double CueToObservationMs, double ReleaseToObservationMs, ModuleVisualFrame Frame);
internal sealed record ChooChooAnimalRead(ModuleVisualFrame Frame, Point Tile, Point Train, bool? AnimalPresent);
internal sealed record ChooChooPickupOutcome(Point Tile, Point TrainAfter, double ApproachToConfirmationMs,
    double CrossingToConfirmationMs, ModuleVisualFrame Frame, ChooChooCastleOutcome? CastleArrival = null);
internal sealed record ChooChooCastleArrival(ModuleVisualFrame Frame, Point Train);
internal sealed record ChooChooCastleOutcome(Point Castle, double ApproachToArrivalMs, ModuleVisualFrame Frame,
    ModuleVisualFrame ApproachFrame);
internal sealed record ChooChooStageRead(ModuleVisualFrame Frame, int? Level, bool? RewardsVisible);
internal enum ChooChooStageKind { NextLevel, Rewards }
internal sealed record ChooChooStageOutcome(ChooChooStageKind Kind, int PreviousLevel, int? CurrentLevel,
    double ArrivalToConfirmationMs, ModuleVisualFrame Frame);

/// <summary>Plans one leg over ordinary tracks. The caller supplies the train's
/// committed exit and which tiles can safely rotate at the current observation.</summary>
internal static class ChooChooZooTrack
{
    private const int MaximumAxis = 16;
    private const int MaximumExpansions = 2048;
    private static readonly int[] QuarterTurns = [0, 1, -1, 2];

    private sealed record RouteNode(ChooChooTrackStep Step, TrackPort Exit, RouteNode? Parent, int Clicks, int Depth);

    internal static ChooChooRoute? Plan(ChooChooTile[][] board, Point train, TrackPort committedExit,
        IReadOnlySet<Point> animals, Point? castle, bool allAnimalsAccountedFor, int maximumImmediateQuarterTurns = 2)
    {
        if (!HasTrackGrid(board) || animals.Count == 0 && (!allAnimalsAccountedFor || castle is null)) return null;
        bool Fits(Point point) => InGrid(board, point);
        ChooChooTile At(Point point) => board[point.Y][point.X];
        if (!Fits(train) || animals.Contains(train) ||
            castle is { } knownCastle && (!Fits(knownCastle) || train == knownCastle || animals.Contains(knownCastle)) ||
            animals.Any(animal => !Fits(animal)) || !IsDirection(committedExit) ||
            !IsLegalPorts(At(train).Ports, terminal: true) || (At(train).Ports & committedExit) == 0) return null;

        var queue = new PriorityQueue<RouteNode, (int Clicks, int Depth, int Order)>();
        int order = 0;
        var start = new RouteNode(new(train, At(train).Ports, 0), committedExit, null, 0, 0);
        queue.Enqueue(start, (0, 0, order++));
        for (int expanded = 0; expanded < MaximumExpansions && queue.TryDequeue(out var node, out _); expanded++)
        {
            if (node.Exit == TrackPort.None) return BuildRoute(node);
            var next = Adjacent(node.Step.Tile, node.Exit);
            var atCastle = next == castle;
            if (!Fits(next) || Seen(node, next) || atCastle && (!allAnimalsAccountedFor || animals.Count > 0)) continue;
            var tile = At(next);
            if (!IsLegalPorts(tile.Ports, atCastle)) continue;

            var incoming = Rotate(node.Exit, 2);
            var atAnimal = animals.Contains(next);
            int tried = 0;
            foreach (int turn in QuarterTurns)
            {
                if (turn != 0 && (!tile.CanRotate || atCastle)) break;
                if (node.Parent is null && Math.Abs(turn) > maximumImmediateQuarterTurns) continue;
                var ports = Rotate(tile.Ports, turn);
                var mask = 1 << (int)ports;
                if ((tried & mask) != 0) continue;
                tried |= mask;
                if ((ports & incoming) == 0) continue;
                var exit = ports & ~incoming;
                if (atAnimal)
                {
                    // Leave one connected tile beyond collection so the train
                    // can advance while the next observation is resolved.
                    var onward = Adjacent(next, exit);
                    if (!Fits(onward) || Seen(node, onward) || onward == castle && (!allAnimalsAccountedFor || animals.Count > 1) ||
                        !IsLegalPorts(At(onward).Ports, onward == castle) ||
                        (At(onward).Ports & Rotate(exit, 2)) == 0) continue;
                }
                var child = new RouteNode(new(next, ports, turn), atCastle || atAnimal ? TrackPort.None : exit, node,
                    node.Clicks + Math.Abs(turn), node.Depth + 1);
                queue.Enqueue(child, (child.Clicks, child.Depth, order++));
            }
        }
        return null;

        ChooChooRoute BuildRoute(RouteNode destination)
        {
            var route = new ChooChooTrackStep[destination.Depth];
            for (var node = destination; node.Parent is not null; node = node.Parent)
                route[node.Depth - 1] = node.Step;
            var firstEdit = route.FirstOrDefault(step => step.QuarterTurns != 0);
            if (firstEdit is null) return new(route, null);
            var turn = Math.Sign(firstEdit.QuarterTurns);
            var original = At(firstEdit.Tile).Ports;
            return new(route, new(firstEdit.Tile, turn, original, Rotate(original, turn)));
        }
    }

    /// <summary>Bounds entry to the next tile using two train readings and supplied motion limits.</summary>
    internal static ChooChooArrivalWindow? EstimateNextArrival(ChooChooTrackObservation observed,
        ChooChooTrainPosition previous, ChooChooTrainPosition current, ChooChooMotionLimits limits, double nowMs)
    {
        if (current.Frame != observed.Frame || current.Tile != observed.Train || current.Exit != observed.CommittedExit ||
            previous.Tile != current.Tile || previous.Exit != current.Exit || !IsDirection(current.Exit) ||
            !ValidFrame(previous.Frame) || !Fresh(current.Frame, nowMs) || !Follows(previous.Frame, current.Frame, 250) ||
            previous.CrossingProgress is not (>= 0 and < 1) || current.CrossingProgress is not (>= 0 and < 1) ||
            !double.IsFinite(limits.MaximumTilesPerSecond) || limits.MaximumTilesPerSecond <= 0 ||
            limits.ProgressError is not (>= 0 and < .5) || limits.ObservationLagUpperMs is not (>= 0 and <= 300) ||
            !HasTrackGrid(observed.Board) || !InGrid(observed.Board, current.Tile)) return null;

        var destination = Adjacent(current.Tile, current.Exit);
        var ports = observed.Board[current.Tile.Y][current.Tile.X].Ports;
        if (!InGrid(observed.Board, destination) || !IsLegalPorts(ports, terminal: true) || (ports & current.Exit) == 0)
            return null;

        var advanceAfterError = current.CrossingProgress - previous.CrossingProgress - 2 * limits.ProgressError;
        // The earlier pose can be older by the full lag bound. This only
        // changes motion consistency; the arrival bound still assumes the
        // current pose is as old as the lag bound allows.
        var maximumIntervalSeconds = (current.Frame.CapturedMs - previous.Frame.CapturedMs + limits.ObservationLagUpperMs) / 1000;
        if (advanceAfterError <= 0 || advanceAfterError > limits.MaximumTilesPerSecond * maximumIntervalSeconds) return null;

        var distance = 1 - current.CrossingProgress - limits.ProgressError;
        var earliestArrivalMs = current.Frame.CapturedMs + distance / limits.MaximumTilesPerSecond * 1000 - limits.ObservationLagUpperMs;
        return distance > 0 && double.IsFinite(earliestArrivalMs) && earliestArrivalMs > nowMs
            ? new(current.Frame, destination, earliestArrivalMs) : null;
    }

    /// <summary>Binds one requested turn to a tile-specific arrival bound
    /// from the same frame. Timing limits come from the supplied replay.</summary>
    internal static ChooChooTurnProposal? Propose(ChooChooTrackObservation observed, ChooChooArrivalWindow? arrival,
        double nowMs, double dispatchUpperMs, double observationUpperMs)
    {
        if (arrival is null || arrival.Frame != observed.Frame || !Fresh(observed.Frame, nowMs) ||
            !IsDirection(observed.CommittedExit) || arrival.Tile != Adjacent(observed.Train, observed.CommittedExit) ||
            !ValidWindow(nowMs, dispatchUpperMs, observationUpperMs, arrival.EarliestArrivalMs)) return null;
        // The first of two edits can leave the tile disconnected. Reserve a
        // full dispatch and observation interval for each edit before entry.
        var turnLimit = ValidWindow(nowMs, dispatchUpperMs, observationUpperMs, arrival.EarliestArrivalMs, quarterTurns: 2) ? 2 : 1;
        var turn = Plan(observed.Board, observed.Train, observed.CommittedExit, observed.Animals, observed.Castle,
            observed.AllAnimalsAccountedFor, turnLimit)?.NextRotation;
        return turn is not null && turn.Tile == arrival.Tile
            ? new(observed.Frame, turn, nowMs, dispatchUpperMs, observationUpperMs, arrival.EarliestArrivalMs)
            : null;
    }

    /// <summary>Rechecks the turn against the original board and arrival bound,
    /// then requires a fresh read of the exact orientation after release.</summary>
    internal static ChooChooTurnOutcome? Verify(ChooChooTrackObservation observed, ChooChooArrivalWindow arrival,
        ChooChooTurnProposal proposal, string expectedProposalId,
        RoutineReceipt receipt, ChooChooTileRead after, double nowMs)
    {
        var cue = proposal.Cue;
        var stamp = after.Frame.CapturedMs;
        var releaseDelay = receipt.TimeMs - proposal.ProposedMs;
        var observationDelay = stamp - receipt.TimeMs;
        if (!Fresh(cue, receipt.TimeMs) || !Fresh(after.Frame, nowMs) ||
            cue.Binding != after.Frame.Binding || cue.Geometry != after.Frame.Geometry ||
            cue.ImageSha256.Equals(after.Frame.ImageSha256, StringComparison.OrdinalIgnoreCase) ||
            proposal.ActionId is not { } action || string.IsNullOrWhiteSpace(expectedProposalId) ||
            expectedProposalId != receipt.ProposalId || receipt.ActionId != action || !receipt.Accepted || !receipt.InputReleased ||
            releaseDelay < 0 || releaseDelay > proposal.DispatchUpperMs ||
            observationDelay <= 0 || observationDelay > proposal.ObservationUpperMs || stamp >= proposal.EarliestArrivalMs ||
            after.Tile != proposal.Rotation.Tile || after.Ports == proposal.Rotation.Before ||
            after.Ports != proposal.Rotation.ExpectedAfter ||
            Propose(observed, arrival, proposal.ProposedMs, proposal.DispatchUpperMs, proposal.ObservationUpperMs) != proposal)
            return null;
        return new(receipt.ProposalId, after.Tile, after.Ports, stamp - cue.CapturedMs, observationDelay, after.Frame);
    }

    /// <summary>Confirms a pickup after the moving train clears the animal's
    /// tile and a later image shows the now exposed tile without the animal.
    /// Complete animal coverage can also verify castle arrival on that frame.</summary>
    internal static ChooChooPickupOutcome? VerifyPickup(ChooChooTrackObservation approach, ChooChooAnimalRead crossing,
        ChooChooAnimalRead cleared, double nowMs, double maximumSampleGapMs)
    {
        if (!(maximumSampleGapMs is > 0 and <= 5000) || !ValidFrame(approach.Frame) || !ValidFrame(crossing.Frame) ||
            !Fresh(cleared.Frame, nowMs) || !Follows(approach.Frame, crossing.Frame, maximumSampleGapMs) ||
            !Follows(crossing.Frame, cleared.Frame, maximumSampleGapMs) ||
            approach.Frame.ImageSha256.Equals(cleared.Frame.ImageSha256, StringComparison.OrdinalIgnoreCase) ||
            crossing.Tile != cleared.Tile || crossing.Train != crossing.Tile || cleared.AnimalPresent is not false ||
            !approach.Animals.Contains(crossing.Tile) || !IsDirection(approach.CommittedExit)) return null;

        var board = approach.Board;
        if (!HasTrackGrid(board) || !InGrid(board, approach.Train) || !InGrid(board, crossing.Tile) ||
            !InGrid(board, cleared.Train) || approach.Castle is { } knownCastle &&
            (!InGrid(board, knownCastle) || approach.Train == knownCastle || crossing.Tile == knownCastle) ||
            Adjacent(approach.Train, approach.CommittedExit) != crossing.Tile) return null;
        var startPorts = board[approach.Train.Y][approach.Train.X].Ports;
        var pickupPorts = board[crossing.Tile.Y][crossing.Tile.X].Ports;
        var endPorts = board[cleared.Train.Y][cleared.Train.X].Ports;
        var incoming = Rotate(approach.CommittedExit, 2);
        var onward = pickupPorts & ~incoming;
        if (!IsLegalPorts(startPorts, terminal: true) || (startPorts & approach.CommittedExit) == 0 ||
            !IsLegalPorts(pickupPorts, terminal: false) || (pickupPorts & incoming) == 0 ||
            !IsLegalPorts(endPorts, terminal: cleared.Train == approach.Castle) ||
            Adjacent(crossing.Tile, onward) != cleared.Train || (endPorts & Rotate(onward, 2)) == 0 ||
            cleared.Train == approach.Castle && approach.Animals.Count != 1) return null;

        var crossingToConfirmation = cleared.Frame.CapturedMs - crossing.Frame.CapturedMs;
        var castle = approach.AllAnimalsAccountedFor && approach.Castle is { } destination && cleared.Train == destination
            ? new ChooChooCastleOutcome(destination, crossingToConfirmation, cleared.Frame, crossing.Frame)
            : null;
        return new(crossing.Tile, cleared.Train, cleared.Frame.CapturedMs - approach.Frame.CapturedMs,
            crossingToConfirmation, cleared.Frame, castle);
    }

    /// <summary>Verifies the final rail crossing after collection. Level
    /// advancement and rewards still require their own observations.</summary>
    internal static ChooChooCastleOutcome? VerifyCastleArrival(ChooChooTrackObservation approach,
        ChooChooCastleArrival arrival, double nowMs, double maximumSampleGapMs)
    {
        var board = approach.Board;
        var exit = approach.CommittedExit;
        if (approach.Castle is not { } castle || !approach.AllAnimalsAccountedFor || !(maximumSampleGapMs is > 0 and <= 5000) ||
            !ValidFrame(approach.Frame) || !Fresh(arrival.Frame, nowMs) ||
            !Follows(approach.Frame, arrival.Frame, maximumSampleGapMs) || approach.Animals.Count != 0 ||
            !HasTrackGrid(board) || !InGrid(board, approach.Train) || !InGrid(board, castle) ||
            arrival.Train != castle || !IsDirection(exit) || Adjacent(approach.Train, exit) != castle) return null;

        var approachPorts = board[approach.Train.Y][approach.Train.X].Ports;
        var castlePorts = board[castle.Y][castle.X].Ports;
        if (!IsLegalPorts(approachPorts, terminal: true) || (approachPorts & exit) == 0 ||
            !IsLegalPorts(castlePorts, terminal: true) || (castlePorts & Rotate(exit, 2)) == 0) return null;

        return new(castle, arrival.Frame.CapturedMs - approach.Frame.CapturedMs, arrival.Frame, approach.Frame);
    }

    /// <summary>Confirms a separately observed next level or Rewards panel after
    /// the verified rail crossing. Uses annotated stage reads during replay.</summary>
    internal static ChooChooStageOutcome? VerifyCastleFollowup(ChooChooCastleOutcome castle, ChooChooStageRead before,
        ChooChooStageRead after, double nowMs, double maximumSampleGapMs)
    {
        if (!(maximumSampleGapMs is > 0 and <= 15000) || before.Frame != castle.ApproachFrame ||
            before.Level is not > 0 || before.RewardsVisible is not false || !ValidFrame(castle.Frame) ||
            !Fresh(after.Frame, nowMs) || !Follows(castle.Frame, after.Frame, maximumSampleGapMs) ||
            before.Frame.ImageSha256.Equals(after.Frame.ImageSha256, StringComparison.OrdinalIgnoreCase)) return null;

        var elapsed = after.Frame.CapturedMs - castle.Frame.CapturedMs;
        if (after.RewardsVisible is true && (after.Level is null || after.Level == before.Level))
            return new(ChooChooStageKind.Rewards, before.Level.Value, after.Level, elapsed, after.Frame);
        if (after.RewardsVisible is false && after.Level == (long)before.Level.Value + 1)
            return new(ChooChooStageKind.NextLevel, before.Level.Value, after.Level, elapsed, after.Frame);
        return null;
    }

    private static bool Follows(ModuleVisualFrame earlier, ModuleVisualFrame later, double maximumSampleGapMs)
    {
        var gap = later.CapturedMs - earlier.CapturedMs;
        return gap > 0 && gap <= maximumSampleGapMs && earlier.Binding == later.Binding && earlier.Geometry == later.Geometry &&
            !earlier.ImageSha256.Equals(later.ImageSha256, StringComparison.OrdinalIgnoreCase);
    }

    private static bool ValidWindow(double proposedMs, double dispatchMs, double observationMs, double earliestArrivalMs,
        int quarterTurns = 1) =>
        double.IsFinite(earliestArrivalMs) && dispatchMs is > 0 and <= 1000 && observationMs is > 0 and <= 1000 &&
        quarterTurns * (dispatchMs + observationMs) < earliestArrivalMs - proposedMs;

    private static bool Fresh(ModuleVisualFrame frame, double nowMs) =>
        ValidFrame(frame) && double.IsFinite(nowMs) && nowMs - frame.CapturedMs is >= 0 and <= ModuleRecognition.MaximumAgeMs;

    private static bool ValidFrame(ModuleVisualFrame frame)
    {
        try { ModuleRecognition.ValidateFrame(frame); }
        catch (InvalidDataException) { return false; }
        return true;
    }

    private static bool HasTrackGrid(ChooChooTile[][] board) => board is { Length: >= 2 and <= MaximumAxis } &&
        board[0] is { Length: >= 2 and <= MaximumAxis } first && board.All(row => row is not null && row.Length == first.Length);

    private static bool InGrid(ChooChooTile[][] board, Point point) =>
        (uint)point.X < board[0].Length && (uint)point.Y < board.Length;

    private static TrackPort Rotate(TrackPort ports, int quarterTurns)
    {
        var shift = (quarterTurns + 4) % 4;
        return (TrackPort)((((int)ports << shift) | ((int)ports >> (4 - shift))) & 15);
    }

    private static bool IsDirection(TrackPort port) =>
        port is TrackPort.North or TrackPort.East or TrackPort.South or TrackPort.West;

    private static bool IsLegalPorts(TrackPort ports, bool terminal)
    {
        var count = System.Numerics.BitOperations.PopCount((uint)ports);
        return (uint)ports <= 15 && (count == 2 || terminal && count == 1);
    }

    private static bool Seen(RouteNode node, Point point)
    {
        for (RouteNode? prior = node; prior is not null; prior = prior.Parent)
            if (prior.Step.Tile == point) return true;
        return false;
    }

    private static Point Adjacent(Point point, TrackPort exit) => exit switch
    {
        TrackPort.North => new(point.X, point.Y - 1),
        TrackPort.East => new(point.X + 1, point.Y),
        TrackPort.South => new(point.X, point.Y + 1),
        TrackPort.West => new(point.X - 1, point.Y),
        _ => throw new ArgumentOutOfRangeException(nameof(exit))
    };
}
