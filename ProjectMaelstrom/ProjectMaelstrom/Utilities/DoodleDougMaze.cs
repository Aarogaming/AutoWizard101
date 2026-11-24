namespace ProjectMaelstrom.Utilities;

internal enum DoodleDougCell { Unknown, Wall, Open, Gem }

internal sealed record DoodleDougMazeFrame(ModuleVisualFrame Frame, DoodleDougCell[][] Cells, Point Player);
internal sealed record DoodleDougHazardWindow(double StartMs, double EndMs, IReadOnlySet<Point>? Blocked);
internal sealed record DoodleDougHazardTimeline(ModuleVisualFrame Cue, IReadOnlyList<DoodleDougHazardWindow> Windows);
internal sealed record DoodleDougEnemyRead(ModuleVisualFrame Frame, IReadOnlyDictionary<string, Point>? Enemies);
internal sealed record DoodleDougEnemySegment(DoodleDougEnemyRead End, bool SingleStepBoundVerified,
    IReadOnlySet<Point>? OtherBlocked);
internal sealed record DoodleDougEnemyReachLimit(double MinimumCellTimeMs, double CoverageEndsMs);

/// <summary>A route step with Next equal to From waits for a fresh observation without input.</summary>
internal sealed record DoodleDougStep(ModuleVisualFrame Cue, Point From, Point Next, Point TargetGem, int Steps,
    double ProposedMs, double TraversalDeadlineMs)
{
    internal string? ActionId => (Next.X - From.X, Next.Y - From.Y) switch
    {
        (0, -1) => "fairgrounds.doodle-doug.up",
        (1, 0) => "fairgrounds.doodle-doug.right",
        (0, 1) => "fairgrounds.doodle-doug.down",
        (-1, 0) => "fairgrounds.doodle-doug.left",
        _ => null
    };
}

internal sealed record DoodleDougStepOutcome(string ProposalId, Point Player, bool GemCollected,
    bool MazeCleared, double CueToObservationMs, double ReleaseToObservationMs, ModuleVisualFrame Frame,
    ModuleVisualFrame ApproachFrame);
internal sealed record DoodleDougStageRead(ModuleVisualFrame Frame, int? Level, bool? RewardsVisible);
internal sealed record DoodleDougStageOutcome(int PreviousLevel, int? CurrentLevel, bool RewardsVisible,
    double ClearToObservationMs, ModuleVisualFrame Frame);

/// <summary>Proposes a single movement from a labeled maze. Each supplied
/// hazard window must cover the full traversal of its corresponding step.</summary>
internal static class DoodleDougMaze
{
    private const int MaximumAxis = 32;
    private const int MaximumSteps = 24;
    private const int MaximumReplaySegments = 256;
    private static readonly Size[] TraversalOffsets = [new(0, -1), new(1, 0), new(0, 1), new(-1, 0), Size.Empty];

    internal static DoodleDougStep? Plan(DoodleDougMazeFrame seen, DoodleDougHazardTimeline hazards,
        double nowMs, double traversalUpperMs)
    {
        if (hazards.Cue != seen.Frame || !Valid(seen) || !Fresh(seen.Frame, nowMs) ||
            seen.Cells[seen.Player.Y][seen.Player.X] != DoodleDougCell.Open ||
            hazards.Windows.Count is < 1 or > MaximumSteps || !(traversalUpperMs is > 0 and <= 5000)) return null;
        var firstWindow = hazards.Windows[0];
        if (!double.IsFinite(firstWindow.StartMs) || firstWindow.StartMs < seen.Frame.CapturedMs ||
            firstWindow.StartMs > nowMs || firstWindow.EndMs - nowMs < traversalUpperMs) return null;
        var width = seen.Cells[0].Length;
        var height = seen.Cells.Length;
        var precedingEnd = firstWindow.StartMs;
        foreach (var window in hazards.Windows)
        {
            if (window.StartMs != precedingEnd || !double.IsFinite(window.EndMs) ||
                window.EndMs - window.StartMs < traversalUpperMs ||
                window.Blocked is { } blocked && (blocked.Count > width * height || blocked.Any(point => !Inside(seen, point))))
                return null;
            precedingEnd = window.EndMs;
        }

        var visited = new bool[hazards.Windows.Count + 1, height, width];
        var queue = new Queue<(Point Tile, Point First, int Depth)>();
        queue.Enqueue((seen.Player, seen.Player, 0));
        while (queue.TryDequeue(out var current))
        {
            if (current.Depth >= hazards.Windows.Count || hazards.Windows[current.Depth].Blocked is not { } unsafeCells ||
                unsafeCells.Contains(current.Tile)) continue;
            var nextDepth = current.Depth + 1;
            // Staying in a known safe cell can give a moving hazard time to clear the route.
            foreach (var offset in TraversalOffsets)
            {
                var next = current.Tile + offset;
                if (!Walkable(seen, next) || unsafeCells.Contains(next) || visited[nextDepth, next.Y, next.X]) continue;
                var first = current.Depth == 0 ? next : current.First;
                if (seen.Cells[next.Y][next.X] == DoodleDougCell.Gem)
                    return new(seen.Frame, seen.Player, first, next, nextDepth, nowMs, firstWindow.EndMs);
                visited[nextDepth, next.Y, next.X] = true;
                queue.Enqueue((next, first, nextDepth));
            }
        }
        return null;
    }

    /// <summary>Bounds possible enemy positions from the current observation and supplied motion limits.</summary>
    internal static DoodleDougHazardTimeline? BoundHazardsFromCurrentEnemies(DoodleDougMazeFrame seen,
        DoodleDougEnemyRead current, IReadOnlySet<Point>? otherBlocked, IReadOnlyList<double> traversalEndsMs,
        DoodleDougEnemyReachLimit limit)
    {
        if (!Valid(seen) || current.Frame != seen.Frame || current.Enemies is not { Count: <= 32 } enemies ||
            otherBlocked is null || traversalEndsMs.Count is < 1 or > MaximumSteps ||
            !(limit.MinimumCellTimeMs is > 0 and <= 5000) || !double.IsFinite(limit.CoverageEndsMs) ||
            limit.CoverageEndsMs < seen.Frame.CapturedMs ||
            enemies.Any(enemy => string.IsNullOrWhiteSpace(enemy.Key) || !Walkable(seen, enemy.Value)) ||
            otherBlocked.Any(cell => !Inside(seen, cell))) return null;

        var distance = new Dictionary<Point, int>();
        var pending = new Queue<Point>();
        foreach (var cell in enemies.Values)
            if (distance.TryAdd(cell, 0)) pending.Enqueue(cell);

        while (pending.TryDequeue(out var cell))
        {
            foreach (var offset in TraversalOffsets.AsSpan(0, 4))
            {
                var next = cell + offset;
                // A hidden cell could be open for an enemy even though the player cannot use it.
                if (Inside(seen, next) && seen.Cells[next.Y][next.X] != DoodleDougCell.Wall &&
                    distance.TryAdd(next, distance[cell] + 1)) pending.Enqueue(next);
            }
        }

        var start = seen.Frame.CapturedMs;
        var windows = new List<DoodleDougHazardWindow>(traversalEndsMs.Count);
        foreach (var end in traversalEndsMs)
        {
            if (!double.IsFinite(end) || end <= start) return null;
            IReadOnlySet<Point>? blocked = null;
            if (end <= limit.CoverageEndsMs)
            {
                // A cell-only observation cannot tell whether an enemy has nearly
                // crossed its first edge. Reserve that edge immediately.
                var elapsed = end - seen.Frame.CapturedMs;
                blocked = otherBlocked.Concat(distance.Where(cell => (cell.Value - 1) * limit.MinimumCellTimeMs <= elapsed)
                    .Select(cell => cell.Key)).ToHashSet();
            }
            windows.Add(new(start, end, blocked));
            start = end;
        }
        return new(seen.Frame, windows);
    }

    /// <summary>Aggregates annotated recording intervals into traversal windows.
    /// A reviewed one-cell motion bound is required for each enemy segment.</summary>
    internal static DoodleDougHazardTimeline? ReplayHazardsFromTracks(DoodleDougMazeFrame seen,
        DoodleDougEnemyRead opening, IReadOnlyList<DoodleDougEnemySegment> segments,
        IReadOnlyList<double> traversalEndsMs, double maximumSampleGapMs)
    {
        if (!Valid(seen) || opening.Frame != seen.Frame || segments.Count is < 1 or > MaximumReplaySegments ||
            traversalEndsMs.Count is < 1 or > MaximumSteps || !(maximumSampleGapMs is > 0 and <= 5000)) return null;
        var sweeps = new List<DoodleDougHazardWindow>(segments.Count);
        var previous = opening;
        foreach (var segment in segments)
        {
            var current = segment.End;
            if (!ValidFrame(current.Frame) || current.Frame.Binding != seen.Frame.Binding || current.Frame.Geometry != seen.Frame.Geometry ||
                current.Frame.CapturedMs <= previous.Frame.CapturedMs) return null;
            var start = previous.Frame.CapturedMs;
            var end = current.Frame.CapturedMs;
            var blocked = end - start <= maximumSampleGapMs &&
                !previous.Frame.ImageSha256.Equals(current.Frame.ImageSha256, StringComparison.OrdinalIgnoreCase)
                ? ReplaySweep(seen, previous, segment) : null;
            sweeps.Add(new(start, end, blocked));
            previous = current;
        }

        var windows = new List<DoodleDougHazardWindow>(traversalEndsMs.Count);
        var windowStart = opening.Frame.CapturedMs;
        foreach (var windowEnd in traversalEndsMs)
        {
            if (!double.IsFinite(windowEnd) || windowEnd <= windowStart) return null;
            var blocked = new HashSet<Point>();
            var known = windowEnd <= previous.Frame.CapturedMs;
            foreach (var sweep in sweeps)
            {
                if (sweep.StartMs >= windowEnd || sweep.EndMs <= windowStart) continue;
                if (sweep.Blocked is not { } cells)
                {
                    known = false;
                    break;
                }
                blocked.UnionWith(cells);
            }
            windows.Add(new(windowStart, windowEnd, known ? blocked : null));
            windowStart = windowEnd;
        }
        return new(seen.Frame, windows);
    }

    private static HashSet<Point>? ReplaySweep(DoodleDougMazeFrame seen, DoodleDougEnemyRead previous, DoodleDougEnemySegment segment)
    {
        if (!segment.SingleStepBoundVerified || previous.Enemies is not { Count: <= 32 } start ||
            segment.End.Enemies is not { Count: <= 32 } end || start.Count != end.Count ||
            segment.OtherBlocked is not { } other || other.Count > seen.Cells.Length * seen.Cells[0].Length ||
            other.Any(point => !Inside(seen, point))) return null;

        var blocked = new HashSet<Point>(other);
        foreach (var (id, from) in start)
        {
            if (string.IsNullOrWhiteSpace(id) || !end.TryGetValue(id, out var to) || !Walkable(seen, from) || !Walkable(seen, to) ||
                Math.Abs(from.X - to.X) + Math.Abs(from.Y - to.Y) > 1) return null;
            blocked.Add(from);
            blocked.Add(to);
        }
        return blocked;
    }

    /// <summary>Rechecks the movement against the original maze and hazard clock.
    /// The post-release observation must independently show position and pickup.</summary>
    internal static DoodleDougStepOutcome? Verify(DoodleDougStep step, string expectedProposalId, RoutineReceipt receipt,
        DoodleDougMazeFrame before, DoodleDougHazardTimeline hazards, double traversalUpperMs,
        DoodleDougMazeFrame after, double nowMs, double outcomeBudgetMs)
    {
        if (!Valid(before) || !Valid(after) || before.Cells.Length != after.Cells.Length ||
            before.Cells[0].Length != after.Cells[0].Length || before.Frame.Geometry != after.Frame.Geometry ||
            before.Frame.Binding != after.Frame.Binding || step.Next != after.Player ||
            step.ActionId is not { } action || string.IsNullOrWhiteSpace(expectedProposalId) ||
            receipt.ProposalId != expectedProposalId || receipt.ActionId != action || !receipt.Accepted || !receipt.InputReleased ||
            !Fresh(step.Cue, receipt.TimeMs) || receipt.TimeMs < step.ProposedMs || !Fresh(after.Frame, nowMs) ||
            !double.IsFinite(outcomeBudgetMs) ||
            outcomeBudgetMs is <= 0 or > 5000 || after.Frame.CapturedMs <= receipt.TimeMs ||
            after.Frame.CapturedMs - receipt.TimeMs > outcomeBudgetMs || after.Frame.CapturedMs > step.TraversalDeadlineMs ||
            after.Frame.ImageSha256.Equals(before.Frame.ImageSha256, StringComparison.OrdinalIgnoreCase) ||
            !CompatibleWalls(before, after) || Plan(before, hazards, step.ProposedMs, traversalUpperMs) != step) return null;

        var collected = before.Cells[step.Next.Y][step.Next.X] == DoodleDougCell.Gem &&
            after.Cells[step.Next.Y][step.Next.X] == DoodleDougCell.Open;
        var cleared = collected && HasKnownGemCount(before, 1) && HasKnownGemCount(after, 0);
        return new(receipt.ProposalId, after.Player, collected, cleared, after.Frame.CapturedMs - step.Cue.CapturedMs,
            after.Frame.CapturedMs - receipt.TimeMs, after.Frame, before.Frame);
    }

    /// <summary>Checks the result on a fresh frame after the last verified pickup.</summary>
    internal static DoodleDougStageOutcome? VerifyStageAfterClear(DoodleDougStepOutcome clear,
        DoodleDougStageRead before, DoodleDougStageRead after, double nowMs, double maximumGapMs)
    {
        var elapsed = after.Frame.CapturedMs - clear.Frame.CapturedMs;
        if (!clear.MazeCleared || !clear.GemCollected || before.Frame != clear.ApproachFrame ||
            before.Level is not > 0 || before.RewardsVisible is not false ||
            !(maximumGapMs is > 0 and <= 15000) || !ValidFrame(clear.Frame) || !ValidFrame(after.Frame) ||
            !Fresh(after.Frame, nowMs) || elapsed <= 0 || elapsed > maximumGapMs ||
            after.Frame.Binding != clear.Frame.Binding || after.Frame.Geometry != clear.Frame.Geometry ||
            after.Frame.ImageSha256.Equals(clear.Frame.ImageSha256, StringComparison.OrdinalIgnoreCase) ||
            after.Frame.ImageSha256.Equals(before.Frame.ImageSha256, StringComparison.OrdinalIgnoreCase)) return null;

        if (after.RewardsVisible is true && (after.Level is null || after.Level == before.Level))
            return new(before.Level.Value, after.Level, true, elapsed, after.Frame);
        if (after.RewardsVisible is false && after.Level == (long)before.Level.Value + 1)
            return new(before.Level.Value, after.Level, false, elapsed, after.Frame);
        return null;
    }

    // Occlusion can hide distant tiles, but two known wall labels cannot disagree within this movement.
    private static bool CompatibleWalls(DoodleDougMazeFrame before, DoodleDougMazeFrame after)
    {
        for (var row = 0; row < before.Cells.Length; row++)
            for (var col = 0; col < before.Cells[row].Length; col++)
            {
                var old = before.Cells[row][col];
                var current = after.Cells[row][col];
                if (old != DoodleDougCell.Unknown && current != DoodleDougCell.Unknown &&
                    (old == DoodleDougCell.Wall) != (current == DoodleDougCell.Wall)) return false;
            }
        return true;
    }

    private static bool HasKnownGemCount(DoodleDougMazeFrame frame, int count)
    {
        var cells = frame.Cells.SelectMany(row => row);
        return cells.All(cell => cell is DoodleDougCell.Wall or DoodleDougCell.Open or DoodleDougCell.Gem) &&
            cells.Count(cell => cell == DoodleDougCell.Gem) == count;
    }

    private static bool Valid(DoodleDougMazeFrame seen) =>
        ValidFrame(seen.Frame) && seen.Cells is { Length: >= 2 and <= MaximumAxis } &&
        seen.Cells[0] is { Length: >= 2 and <= MaximumAxis } first &&
        seen.Cells.All(row => row is not null && row.Length == first.Length) && Walkable(seen, seen.Player);

    private static bool ValidFrame(ModuleVisualFrame frame)
    {
        try { ModuleRecognition.ValidateFrame(frame); }
        catch (InvalidDataException) { return false; }
        return true;
    }

    private static bool Inside(DoodleDougMazeFrame seen, Point point) =>
        (uint)point.Y < seen.Cells.Length && (uint)point.X < seen.Cells[0].Length;

    private static bool Walkable(DoodleDougMazeFrame seen, Point point) =>
        Inside(seen, point) && seen.Cells[point.Y][point.X] is DoodleDougCell.Open or DoodleDougCell.Gem;

    private static bool Fresh(ModuleVisualFrame frame, double nowMs) =>
        double.IsFinite(nowMs) && nowMs - frame.CapturedMs is >= 0 and <= ModuleRecognition.MaximumAgeMs;
}
