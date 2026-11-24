using ProjectMaelstrom.Utilities;

namespace ProjectMaelstrom.Tests;

public sealed class DoodleDougMazeTests
{
    [Fact]
    public void AChangedHazardRedirectsTheFirstStepAndGem()
    {
        var frame = Frame(new(1, 1), "......", "...G..", "...G..");
        IReadOnlySet<Point> clear = new HashSet<Point>();
        var direct = Assert.IsType<DoodleDougStep>(DoodleDougMaze.Plan(frame, Timeline(frame, clear, clear, clear, clear), 110, 60));
        Assert.Equal((new Point(2, 1), new Point(3, 1), 2), (direct.Next, direct.TargetGem, direct.Steps));

        var hazard = new HashSet<Point> { new(2, 1) };
        var detour = Assert.IsType<DoodleDougStep>(DoodleDougMaze.Plan(frame, Timeline(frame, hazard, clear, clear, clear), 110, 60));
        Assert.Equal((new Point(1, 2), new Point(3, 2), 3), (detour.Next, detour.TargetGem, detour.Steps));
    }

    [Fact]
    public void OneFutureHazardRulesOutAShortRouteEvenWhenTheFirstStepIsOpen()
    {
        var frame = Frame(new(1, 1), "#####", "#..G#", "#####");
        IReadOnlySet<Point> clear = new HashSet<Point>();
        var sweptGemCell = new HashSet<Point> { new(3, 1) };
        Assert.Null(DoodleDougMaze.Plan(frame, Timeline(frame, clear, sweptGemCell), 110, 60));
        Assert.NotNull(DoodleDougMaze.Plan(frame, Timeline(frame, clear, clear), 110, 60));
    }

    [Fact]
    public void BoundsEnemyReachFromOneObservationAndKeepsUncoveredWindowsUnknown()
    {
        var maze = Frame(new(1, 1), "#######", "#..G#.#", "#####.#", "#..?..#", "#######");
        var current = new DoodleDougEnemyRead(maze.Frame, EnemyAt(5, 1));
        var limit = new DoodleDougEnemyReachLimit(120, 500);
        var hazards = Assert.IsType<DoodleDougHazardTimeline>(
            DoodleDougMaze.BoundHazardsFromCurrentEnemies(maze, current, new HashSet<Point>(), [200, 300, 475, 550], limit));

        Assert.Contains(new Point(5, 2), hazards.Windows[0].Blocked!);
        Assert.DoesNotContain(new Point(5, 3), hazards.Windows[0].Blocked!);
        Assert.Contains(new Point(5, 3), hazards.Windows[1].Blocked!);
        Assert.Contains(new Point(3, 3), hazards.Windows[2].Blocked!);
        Assert.DoesNotContain(new Point(3, 1), hazards.Windows[2].Blocked!);
        Assert.Null(hazards.Windows[3].Blocked);
        var move = Assert.IsType<DoodleDougStep>(DoodleDougMaze.Plan(maze, hazards, 110, 60));
        Assert.Equal(new Point(2, 1), move.Next);
    }

    [Fact]
    public void WithholdsARouteNearAnEnemyWithoutAssumingItMovesAway()
    {
        var maze = Frame(new(1, 1), "#####", "#..G#", "#####");
        var current = new DoodleDougEnemyRead(maze.Frame, EnemyAt(3, 1));
        var limit = new DoodleDougEnemyReachLimit(120, 400);
        var hazards = Assert.IsType<DoodleDougHazardTimeline>(
            DoodleDougMaze.BoundHazardsFromCurrentEnemies(maze, current, new HashSet<Point>(), [200, 300], limit));
        Assert.Contains(new Point(2, 1), hazards.Windows[0].Blocked!);
        Assert.Null(DoodleDougMaze.Plan(maze, hazards, 110, 60));
        Assert.Null(DoodleDougMaze.BoundHazardsFromCurrentEnemies(maze, current with { Enemies = null }, new HashSet<Point>(), [200], limit));
        Assert.Null(DoodleDougMaze.BoundHazardsFromCurrentEnemies(maze, current, null, [200], limit));
        Assert.Null(DoodleDougMaze.BoundHazardsFromCurrentEnemies(maze, current, new HashSet<Point>(), [200], limit with { MinimumCellTimeMs = double.NaN }));
    }

    [Fact]
    public void WaitsWithoutInputForAKnownSafeWindowAndReplansFromAFreshObservation()
    {
        var frame = Frame(new(1, 1), "#####", "#..G#", "#####");
        IReadOnlySet<Point> clear = new HashSet<Point>();
        var blocked = new HashSet<Point> { new(2, 1) };
        var timeline = Timeline(frame, blocked, clear, clear);
        var wait = Assert.IsType<DoodleDougStep>(DoodleDougMaze.Plan(frame, timeline, 110, 60));
        Assert.Equal((frame.Player, frame.Player, new Point(3, 1), 3, 200d),
            (wait.From, wait.Next, wait.TargetGem, wait.Steps, wait.TraversalDeadlineMs));
        Assert.Null(wait.ActionId);

        var fresh = frame with { Frame = frame.Frame with { CapturedMs = 200, ImageSha256 = new('b', 64) } };
        var move = Assert.IsType<DoodleDougStep>(DoodleDougMaze.Plan(fresh, Timeline(fresh, clear, clear), 210, 60));
        Assert.Equal(new Point(2, 1), move.Next);
        Assert.Equal("fairgrounds.doodle-doug.right", move.ActionId);
        Assert.Null(DoodleDougMaze.Plan(frame, timeline, 210, 60));
    }

    [Fact]
    public void WithholdsWaitWhenTheCurrentCellOrLaterRouteLacksCoverage()
    {
        var frame = Frame(new(1, 1), "#####", "#..G#", "#####");
        IReadOnlySet<Point> clear = new HashSet<Point>();
        var blocked = new HashSet<Point> { new(2, 1) };
        Assert.Null(DoodleDougMaze.Plan(frame, Timeline(frame, blocked, null, clear, clear), 110, 60));
        blocked.Add(frame.Player);
        Assert.Null(DoodleDougMaze.Plan(frame, Timeline(frame, blocked, clear, clear), 110, 60));
    }

    [Theory]
    [InlineData("hazard-at-origin")]
    [InlineData("off-grid-hazard")]
    [InlineData("unknown-window")]
    [InlineData("unknown-cell")]
    [InlineData("wall")]
    [InlineData("short-horizon")]
    [InlineData("bad-cue-clock")]
    [InlineData("ragged-maze")]
    public void WithholdsWhenTheWholeLegCannotBeEvaluated(string scenario)
    {
        var frame = Frame(new(1, 1), "#####", "#..G#", "#####");
        IReadOnlySet<Point> clear = new HashSet<Point>();
        IReadOnlySet<Point>?[] windows = [clear, clear];
        double now = 110;
        switch (scenario)
        {
            case "hazard-at-origin": windows[0] = new HashSet<Point> { frame.Player }; break;
            case "off-grid-hazard": windows[0] = new HashSet<Point> { new(-1, 2) }; break;
            case "unknown-window": windows[1] = null; break;
            case "unknown-cell": frame.Cells[1][2] = DoodleDougCell.Unknown; break;
            case "wall": frame.Cells[1][2] = DoodleDougCell.Wall; break;
            case "short-horizon": windows = [clear]; break;
            case "bad-cue-clock": now = 401; break;
            case "ragged-maze": frame.Cells[2] = [DoodleDougCell.Open]; break;
        }
        Assert.Null(DoodleDougMaze.Plan(frame, Timeline(frame, windows), now, 60));
    }

    [Theory]
    [InlineData("other-visit")]
    [InlineData("other-image")]
    [InlineData("assessed-before-cue")]
    [InlineData("starts-late")]
    [InlineData("short-first-step")]
    [InlineData("short-later-step")]
    [InlineData("expired")]
    [InlineData("gap")]
    [InlineData("overlap")]
    [InlineData("non-finite")]
    [InlineData("unknown-traversal")]
    public void WithholdsWhenHazardEvidenceCannotCoverTheTimedRoute(string fault)
    {
        var frame = Frame(new(1, 1), "#####", "#..G#", "#####");
        IReadOnlySet<Point> clear = new HashSet<Point>();
        var timeline = Timeline(frame, clear, clear);
        var windows = timeline.Windows.ToArray();
        double now = 110, traversal = 60;
        switch (fault)
        {
            case "other-visit":
                timeline = timeline with { Cue = frame.Frame with { Binding = frame.Frame.Binding with { ContextId = "other" } } };
                break;
            case "other-image": timeline = timeline with { Cue = frame.Frame with { ImageSha256 = new('b', 64) } }; break;
            case "assessed-before-cue": windows[0] = windows[0] with { StartMs = 99 }; break;
            case "starts-late": windows[0] = windows[0] with { StartMs = 111 }; break;
            case "short-first-step": now = 141; break;
            case "short-later-step": windows[1] = windows[1] with { EndMs = 259 }; break;
            case "expired": now = 200; break;
            case "gap": windows[1] = windows[1] with { StartMs = 201 }; break;
            case "overlap": windows[1] = windows[1] with { StartMs = 199 }; break;
            case "non-finite": windows[0] = windows[0] with { EndMs = double.PositiveInfinity }; break;
            case "unknown-traversal": traversal = double.NaN; break;
        }
        Assert.Null(DoodleDougMaze.Plan(frame, timeline with { Windows = windows }, now, traversal));
    }

    [Fact]
    public void ReplaysSeveralEnemySamplesPerTraversalAndRedirectsAroundTheirSweep()
    {
        var maze = Frame(new(1, 1), "......", "...G..", "...G..");
        var opening = new DoodleDougEnemyRead(maze.Frame, EnemyAt(4, 1));
        var otherHazard = new Point(5, 2);
        var segments = new[]
        {
            Segment(maze, 150, '1', EnemyAt(3, 1), [otherHazard]),
            Segment(maze, 200, '2', EnemyAt(2, 1)),
            Segment(maze, 250, '3', EnemyAt(2, 0)),
            Segment(maze, 300, '4', EnemyAt(2, 0)),
            Segment(maze, 350, '5', EnemyAt(2, 0)),
            Segment(maze, 400, '6', EnemyAt(2, 0))
        };
        var timeline = Assert.IsType<DoodleDougHazardTimeline>(
            DoodleDougMaze.ReplayHazardsFromTracks(maze, opening, segments, [200, 300, 400], 55));
        var first = timeline.Windows[0];
        Assert.Equal((100d, 200d), (first.StartMs, first.EndMs));
        Assert.Equal(new[] { new Point(2, 1), new(3, 1), new(4, 1), otherHazard },
            first.Blocked!.OrderBy(cell => cell.Y).ThenBy(cell => cell.X));
        var reroute = Assert.IsType<DoodleDougStep>(DoodleDougMaze.Plan(maze, timeline, 110, 60));
        Assert.Equal((new Point(1, 2), new Point(3, 2)), (reroute.Next, reroute.TargetGem));

        var alternate = EnemyAt(4, 0);
        var clearRoute = Assert.IsType<DoodleDougHazardTimeline>(DoodleDougMaze.ReplayHazardsFromTracks(maze,
            opening with { Enemies = alternate }, segments.Select(segment => segment with
            { End = segment.End with { Enemies = alternate } }).ToArray(), [200, 300, 400], 55));
        var direct = Assert.IsType<DoodleDougStep>(DoodleDougMaze.Plan(maze, clearRoute, 110, 60));
        Assert.Equal((new Point(2, 1), new Point(3, 1)), (direct.Next, direct.TargetGem));
    }

    [Theory]
    [InlineData("no-motion-bound")]
    [InlineData("other-hazards-unknown")]
    [InlineData("lost-enemy")]
    [InlineData("enemy-changed")]
    [InlineData("two-cell-jump")]
    [InlineData("gap-too-long")]
    [InlineData("duplicate-image")]
    [InlineData("ends-after-footage")]
    public void KeepsAnUnverifiedReplayIntervalUnknown(string fault)
    {
        var maze = Frame(new(1, 1), ".....", "..G..");
        var opening = new DoodleDougEnemyRead(maze.Frame, EnemyAt(2, 0));
        var segment = Segment(maze, 200, '1', EnemyAt(3, 0));
        double maxGap = 100, windowEnd = 200;
        switch (fault)
        {
            case "no-motion-bound": segment = segment with { SingleStepBoundVerified = false }; break;
            case "other-hazards-unknown": segment = segment with { OtherBlocked = null }; break;
            case "lost-enemy": segment = segment with { End = segment.End with { Enemies = null } }; break;
            case "enemy-changed":
                segment = segment with { End = segment.End with { Enemies = new Dictionary<string, Point> { ["other"] = new(3, 0) } } };
                break;
            case "two-cell-jump": segment = segment with { End = segment.End with { Enemies = EnemyAt(4, 0) } }; break;
            case "gap-too-long": maxGap = 99; break;
            case "duplicate-image": segment = Segment(maze, 200, 'a', EnemyAt(2, 0)); break;
            case "ends-after-footage": windowEnd = 201; break;
        }
        var timeline = Assert.IsType<DoodleDougHazardTimeline>(
            DoodleDougMaze.ReplayHazardsFromTracks(maze, opening, [segment], [windowEnd], maxGap));
        Assert.Null(Assert.Single(timeline.Windows).Blocked);
        Assert.Null(DoodleDougMaze.Plan(maze, timeline, 110, 60));
    }

    [Fact]
    public void ReplayRejectsFramesFromAnotherMazeVisit()
    {
        var maze = Frame(new(1, 1), ".....", "..G..");
        var opening = new DoodleDougEnemyRead(maze.Frame, EnemyAt(2, 0));
        var segment = Segment(maze, 200, '1', EnemyAt(2, 0));
        var frame = segment.End.Frame with { Binding = maze.Frame.Binding with { ContextId = "other-visit" } };
        Assert.Null(DoodleDougMaze.ReplayHazardsFromTracks(maze, opening,
            [segment with { End = segment.End with { Frame = frame } }], [200], 100));
    }

    [Theory]
    [InlineData("gem-collected")]
    [InlineData("gem-still-visible")]
    [InlineData("other-gem-remains")]
    [InlineData("other-gem-unexplained")]
    [InlineData("unknown-before")]
    [InlineData("unknown-after")]
    [InlineData("changed-wall")]
    [InlineData("no-position-change")]
    [InlineData("wrong-position")]
    [InlineData("wrong-scene")]
    [InlineData("wrong-receipt")]
    [InlineData("wrong-action")]
    [InlineData("input-held")]
    [InlineData("input-rejected")]
    [InlineData("before-release")]
    [InlineData("release-before-proposal")]
    [InlineData("outside-traversal-window")]
    [InlineData("stale-frame")]
    [InlineData("outside-budget")]
    [InlineData("duplicate-image")]
    [InlineData("rewritten-deadline")]
    [InlineData("rewritten-gem-target")]
    [InlineData("hazard-entered-step")]
    [InlineData("timeline-from-another-frame")]
    [InlineData("step-no-longer-fits-window")]
    public void MovementRequiresIndependentPositionAndCollectionRequiresIndependentGemEvidence(string scenario)
    {
        var before = Frame(new(1, 1), "#####", "#.G.#", "#####");
        if (scenario is "other-gem-remains" or "other-gem-unexplained") before.Cells[1][3] = DoodleDougCell.Gem;
        if (scenario == "unknown-before") before.Cells[0][1] = DoodleDougCell.Unknown;
        var hazards = Timeline(before, new HashSet<Point>());
        double traversalUpperMs = 60;
        var step = Assert.IsType<DoodleDougStep>(DoodleDougMaze.Plan(before, hazards, 110, traversalUpperMs));
        Assert.Equal((110d, 200d), (step.ProposedMs, step.TraversalDeadlineMs));
        var receipt = new RoutineReceipt("movement-1", "fairgrounds.doodle-doug.right", 120, true, true);
        var after = Frame(new(2, 1), "#####", "#...#", "#####");
        after = after with { Frame = after.Frame with { ImageSha256 = new('b', 64), CapturedMs = 168 } };
        double now = 190, budget = 200;

        switch (scenario)
        {
            case "gem-still-visible": after.Cells[1][2] = DoodleDougCell.Gem; break;
            case "other-gem-remains": after.Cells[1][3] = DoodleDougCell.Gem; break;
            case "unknown-after": after.Cells[0][1] = DoodleDougCell.Unknown; break;
            case "changed-wall": after.Cells[0][1] = DoodleDougCell.Open; break;
            case "no-position-change": after = after with { Player = before.Player }; break;
            case "wrong-position": after = after with { Player = new(3, 1) }; break;
            case "wrong-scene":
                after = after with { Frame = after.Frame with { Binding = after.Frame.Binding with { ContextId = "another-round" } } };
                break;
            case "wrong-receipt": receipt = receipt with { ProposalId = "other-movement" }; break;
            case "wrong-action": receipt = receipt with { ActionId = "fairgrounds.doodle-doug.left" }; break;
            case "input-held": receipt = receipt with { InputReleased = false }; break;
            case "input-rejected": receipt = receipt with { Accepted = false }; break;
            case "before-release": receipt = receipt with { TimeMs = 169 }; break;
            case "release-before-proposal": receipt = receipt with { TimeMs = 109 }; break;
            case "outside-traversal-window": after = after with { Frame = after.Frame with { CapturedMs = 201 } }; now = 210; break;
            case "stale-frame": now = 469; break;
            case "outside-budget": budget = 47; break;
            case "duplicate-image": after = after with { Frame = after.Frame with { ImageSha256 = before.Frame.ImageSha256 } }; break;
            case "rewritten-deadline":
                step = step with { TraversalDeadlineMs = 250 };
                after = after with { Frame = after.Frame with { CapturedMs = 220 } };
                now = 230;
                break;
            case "rewritten-gem-target": step = step with { TargetGem = new(3, 1) }; break;
            case "hazard-entered-step": hazards = Timeline(before, new HashSet<Point> { step.Next }); break;
            case "timeline-from-another-frame":
                hazards = hazards with { Cue = before.Frame with { ImageSha256 = new('c', 64) } };
                break;
            case "step-no-longer-fits-window": traversalUpperMs = 91; break;
        }

        var result = DoodleDougMaze.Verify(step, "movement-1", receipt, before, hazards, traversalUpperMs, after, now, budget);
        if (scenario is "gem-collected" or "gem-still-visible" or "other-gem-remains" or "other-gem-unexplained" or
            "unknown-before" or "unknown-after")
        {
            var verified = Assert.IsType<DoodleDougStepOutcome>(result);
            Assert.Equal((new Point(2, 1), scenario != "gem-still-visible", scenario == "gem-collected", 68d, 48d),
                (verified.Player, verified.GemCollected, verified.MazeCleared, verified.CueToObservationMs, verified.ReleaseToObservationMs));
        }
        else Assert.Null(result);
    }

    [Theory]
    [InlineData("next-level")]
    [InlineData("rewards")]
    [InlineData("maze-not-cleared")]
    [InlineData("unknown-panel")]
    [InlineData("unchanged-level")]
    [InlineData("level-skipped")]
    [InlineData("conflicting-rewards-level")]
    [InlineData("repeated-clear")]
    [InlineData("repeat-baseline")]
    [InlineData("other-visit")]
    [InlineData("wrong-baseline")]
    [InlineData("stale-result")]
    [InlineData("outside-window")]
    public void RequiresAnIndependentStageResultAfterTheLastGem(string scenario)
    {
        var before = Frame(new(1, 1), "#####", "#.G.#", "#####");
        var hazards = Timeline(before, new HashSet<Point>());
        var step = Assert.IsType<DoodleDougStep>(DoodleDougMaze.Plan(before, hazards, 110, 60));
        var receipt = new RoutineReceipt("movement-1", step.ActionId!, 120, true, true);
        var after = Frame(new(2, 1), "#####", scenario == "maze-not-cleared" ? "#.G.#" : "#...#", "#####");
        after = after with { Frame = after.Frame with { CapturedMs = 168, ImageSha256 = new('b', 64) } };
        var cleared = Assert.IsType<DoodleDougStepOutcome>(
            DoodleDougMaze.Verify(step, "movement-1", receipt, before, hazards, 60, after, 190, 200));
        var originalStage = new DoodleDougStageRead(before.Frame, 2, false);
        var result = new DoodleDougStageRead(after.Frame with { CapturedMs = 400, ImageSha256 = new('c', 64) }, 3, false);
        double now = 415, window = 300;
        switch (scenario)
        {
            case "rewards": result = result with { Level = null, RewardsVisible = true }; break;
            case "unknown-panel": result = result with { RewardsVisible = null }; break;
            case "unchanged-level": result = result with { Level = 2 }; break;
            case "level-skipped": result = result with { Level = 4 }; break;
            case "conflicting-rewards-level": result = result with { RewardsVisible = true }; break;
            case "repeated-clear": result = result with { Frame = result.Frame with { ImageSha256 = after.Frame.ImageSha256 } }; break;
            case "repeat-baseline": result = result with { Frame = result.Frame with { ImageSha256 = before.Frame.ImageSha256 } }; break;
            case "other-visit": result = result with { Frame = result.Frame with { Binding = result.Frame.Binding with { ContextId = "other" } } }; break;
            case "wrong-baseline": originalStage = originalStage with { Frame = after.Frame }; break;
            case "stale-result": now = 701; break;
            case "outside-window": window = 231; break;
        }

        var stage = DoodleDougMaze.VerifyStageAfterClear(cleared, originalStage, result, now, window);
        if (scenario is "next-level" or "rewards")
        {
            Assert.NotNull(stage);
            Assert.Equal((2, result.Level, scenario == "rewards", 232d, result.Frame),
                (stage.PreviousLevel, stage.CurrentLevel, stage.RewardsVisible, stage.ClearToObservationMs, stage.Frame));
        }
        else Assert.Null(stage);
    }

    private static DoodleDougHazardTimeline Timeline(DoodleDougMazeFrame frame, params IReadOnlySet<Point>?[] windows) =>
        new(frame.Frame, windows.Select((blocked, index) => new DoodleDougHazardWindow(
            frame.Frame.CapturedMs + index * 100, frame.Frame.CapturedMs + (index + 1) * 100, blocked)).ToArray());

    private static IReadOnlyDictionary<string, Point> EnemyAt(int x, int y) =>
        new Dictionary<string, Point> { ["enemy"] = new(x, y) };

    private static DoodleDougEnemySegment Segment(DoodleDougMazeFrame maze, double stamp, char digest,
        IReadOnlyDictionary<string, Point> enemies, Point[]? otherBlocked = null) =>
        new(new(maze.Frame with { CapturedMs = stamp, ImageSha256 = new(digest, 64) }, enemies), true,
            (otherBlocked ?? []).ToHashSet());

    private static DoodleDougMazeFrame Frame(Point player, params string[] rows)
    {
        var frame = new ModuleVisualFrame(new('a', 64), 100, new(1280, 720), new("target", "geometry", "doodle-doug-round"),
            "manual-annotation");
        return new(frame, rows.Select(row => row.Select(cell => cell switch
        {
            '.' => DoodleDougCell.Open,
            'G' => DoodleDougCell.Gem,
            '#' => DoodleDougCell.Wall,
            _ => DoodleDougCell.Unknown
        }).ToArray()).ToArray(), player);
    }
}
