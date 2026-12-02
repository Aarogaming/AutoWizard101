using System.Text.Json;
using ProjectMaelstrom.Utilities;

namespace ProjectMaelstrom.Tests;

[Collection("Windows OCR")]
public sealed class PotionMotionBoardTests
{
    [Theory]
    [InlineData(true, 8, 9, W101PotionMotionPanels.Rewards, true)]
    [InlineData(true, 8, 8, W101PotionMotionPanels.Scores, true)]
    [InlineData(true, 0, 1, W101PotionMotionPanels.Rewards, false)]
    [InlineData(true, 8, 8, null, false)]
    [InlineData(false, 8, 9, W101PotionMotionPanels.Rewards, false)]
    [InlineData(false, 1, 1, null, true)]
    public void FullVisitCanFinishWhileIndividualDragsRemainUnverified(bool fullGame, int verifiedSlides,
        int attemptedDrags, string? naturalEnd, bool expected)
    {
        Assert.Equal(expected, W101PotionMotionTrial.OutcomeVerified(fullGame, verifiedSlides, attemptedDrags, naturalEnd));
    }

    [Fact]
    public void ADelayedScoreCannotCreditADragThatRestoredTheOriginalBoard()
    {
        var original = Board("rgb/bgr/gry");
        var changed = Board("gbr/bgr/gry");
        Assert.False(W101PotionMotionTrial.HasSettledSlideOutcome(original, original, original, 60, 90));
        Assert.False(W101PotionMotionTrial.HasSettledSlideOutcome(original, original, changed, 60, 90));
        Assert.False(W101PotionMotionTrial.HasSettledSlideOutcome(original, changed, changed, 60, 60));
        Assert.True(W101PotionMotionTrial.HasSettledSlideOutcome(original, changed, changed, 60, 90));
    }

    [Fact]
    public void LastDragEvidenceDistinguishesScoreReadsFromVerifiedOutcomes()
    {
        var original = Board("rgb/bgr/gry");
        var changed = Board("gbr/bgr/gry");
        var baseline = new W101PotionMotionTrial.Observation(150, 1, 100, original);
        var first = new W101PotionMotionTrial.Observation(619, 1, 200, changed);
        var next = first with { Stamp = 300 };

        Assert.Equal("frame-or-footer-unavailable", W101PotionMotionTrial.ReviewSlideSample(baseline, first, null, 320, true));
        Assert.Equal("waiting-for-readable-board-pair", W101PotionMotionTrial.ReviewSlideSample(baseline, null, next, 320, true));
        Assert.Equal("target-not-ready", W101PotionMotionTrial.ReviewSlideSample(baseline, first, next, 320, false));
        Assert.Equal("stale-frame", W101PotionMotionTrial.ReviewSlideSample(baseline, first, next, 601, true));
        Assert.Equal("score-did-not-advance", W101PotionMotionTrial.ReviewSlideSample(baseline, first, next with { Score = 150 }, 320, true));
        Assert.Equal("score-or-level-changed-between-frames", W101PotionMotionTrial.ReviewSlideSample(baseline, first, next with { Score = 625 }, 320, true));
        Assert.Equal("board-pair-timing-unverified", W101PotionMotionTrial.ReviewSlideSample(baseline, first with { Stamp = double.NaN }, next, 320, true));
        Assert.Equal("changed-settled-grid-unverified", W101PotionMotionTrial.ReviewSlideSample(baseline, first with { Board = original }, next, 320, true));
        Assert.Equal("verified", W101PotionMotionTrial.ReviewSlideSample(baseline, first, next, 320, true));
    }

    [Fact]
    public void FullPlayUsesTwoFreshChangedBoardReadsWhenTheFooterIsUnavailable()
    {
        var original = Board("rgb/bgr/gry");
        var changed = Board("gbr/bgr/gry");
        var baseline = new W101PotionMotionTrial.Observation(1348, 2, 100, original);
        var first = new W101PotionMotionTrial.Observation(null, null, 200, changed);
        var next = first with { Stamp = 300 };
        string Check(W101PotionMotionTrial.Observation candidate, bool ready = true) =>
            W101PotionMotionTrial.ReviewSlideSample(baseline, first, candidate, 320, ready, allowBoardProgress: true);

        Assert.Equal("verified-board-progress", Check(next));
        Assert.Null(next.Score);
        Assert.Null(next.Level);
        Assert.Equal("score-did-not-advance", W101PotionMotionTrial.ReviewSlideSample(baseline, first, next, 320, true));
        Assert.Equal("board-pair-timing-unverified", Check(first));
        Assert.Equal("target-not-ready", Check(next, ready: false));
        Assert.Equal("changed-settled-grid-unverified", Check(next with { Board = original }));
        Assert.Equal("changed-settled-grid-unverified", Check(next with { Board = Board("rgb/ggg/gry") }));
    }

    [Fact]
    public void UnchangedGridRequiresTwoFreshReadsAfterTheGracePeriod()
    {
        var original = Board("rgb/bgr/gry");
        var baseline = new W101PotionMotionTrial.Observation(1348, 2, 100, original);
        var first = baseline with { Score = null, Level = null, Stamp = 15210 };
        var next = first with { Stamp = 15300 };
        string Check(W101PotionMotionTrial.Observation earlier, W101PotionMotionTrial.Observation current,
            double? eligibleSince = 15200, bool ready = true) =>
            W101PotionMotionTrial.ReviewSlideSample(baseline, earlier, current, 15320, ready,
                allowBoardProgress: true, unchangedCheckFrom: eligibleSince);

        Assert.Equal("verified-unchanged-grid", Check(first, next));
        Assert.NotEqual("verified-unchanged-grid", Check(first, next, eligibleSince: null));
        Assert.NotEqual("verified-unchanged-grid", Check(first with { Stamp = 15190 }, next));
        Assert.NotEqual("verified-unchanged-grid", Check(first, next with { Score = 1350 }));
        Assert.NotEqual("verified-unchanged-grid", Check(first, next with { Level = 3 }));
        Assert.NotEqual("verified-unchanged-grid", Check(first, next with { Board = null }));
        Assert.NotEqual("verified-unchanged-grid", Check(first, next, ready: false));
    }

    [Fact]
    public void ReplanningSkipsTheDisprovenSwipeOnTheSameGrid()
    {
        var board = Board("rgb/bgr/gry");
        var original = Assert.IsType<PotionMotionMove>(board.FindBestMove());
        HashSet<PotionMotionMove> excluded = [original];
        var alternate = Assert.IsType<PotionMotionMove>(board.FindBestMove(true, null, excluded));

        Assert.NotEqual(original, alternate);
        Assert.Equal(original, board.FindBestMove());
        Assert.True(alternate.Score <= original.Score);
    }

    [Theory]
    [InlineData("6bec8a3b92994889a03e1df7405f5875", 5)]
    [InlineData("67c3b564fb234474803dab828db3404e", 6)]
    [InlineData("83cc1b9fd00f4e0496967b28e18035fd", 2)]
    public void DelayedLiveGridCanBeReadIndependentlyOfTheFooter(string operation, int paletteLevel)
    {
        var root = Environment.GetEnvironmentVariable("MAELSTROM_POTION_MOTION_FOUR_REFILLS_REPLAY");
        if (string.IsNullOrEmpty(root)) return;
        var directory = Path.Combine(root, "data", "operations", operation);
        using var trace = JsonDocument.Parse(File.ReadAllText(Path.Combine(directory, W101PotionMotionTrial.ReportName)));
        var baseline = trace.RootElement.GetProperty("lastDragBaseline");
        Assert.Equal(paletteLevel, baseline.GetProperty("Level").GetInt32());
        var oldBoard = new PotionMotionBoard(baseline.GetProperty("rows").Deserialize<string[][]>()!);
        using var crop = new Bitmap(Path.Combine(directory, "potion-motion-delayed-board.png"));
        using var image = new Bitmap(W101PotionMotionVision.QualifiedCaptureSize.Width, W101PotionMotionVision.QualifiedCaptureSize.Height);
        using (var graphics = Graphics.FromImage(image))
            graphics.DrawImage(crop, new Rectangle(new Point(958, 455), crop.Size), new Rectangle(Point.Empty, crop.Size), GraphicsUnit.Pixel);
        var grid = W101PotionMotionVision.BastionOpeningGrid;
        var decoded = W101PotionMotionVision.ReadBoard(image, grid, paletteLevel);
        Assert.True(decoded is not null, string.Join(" / ", W101PotionMotionVision.InspectReplayPalette(image, grid)?
            .Select(row => string.Join(" ", row)) ?? []));
        var newBoard = decoded!;
        Assert.Empty(newBoard.FindMatches());
        Assert.NotNull(newBoard.FindBestMove(allowWrapping: true));
        Assert.Contains(Enumerable.Range(0, oldBoard.Rows), row => Enumerable.Range(0, oldBoard.Cols)
            .Any(column => oldBoard.GetCell(row, column) != newBoard.GetCell(row, column)));
    }

    [Fact]
    public void AReadableBoardAfterTheCascadeCanEarnConfirmationTimeOnlyOnce()
    {
        var board = Board("gbr/bgr/gry");
        var progress = new W101PotionMotionTrial.SlideProgressWindow(1000, 60);
        var moving = new W101PotionMotionTrial.Observation(450, 1, 2000, null);
        progress.Observe(moving, 2020);
        progress.Observe(moving with { Stamp = 4000 }, 4020);
        Assert.False(progress.CanRead(4500));

        progress.Observe(moving with { Stamp = 4400, Board = board }, 4420);
        Assert.True(progress.CanRead(4500));
        progress.Observe(moving with { Stamp = 6600, Board = board, Score = 449 }, 6620);
        progress.Observe(moving with { Stamp = 6650, Board = board }, 6670);
        progress.Observe(moving with { Stamp = 6000, Board = board, Score = 500 }, 6700);
        Assert.True(progress.CanRead(6899));
        Assert.False(progress.CanRead(6900));
    }

    [Fact]
    public void ReleasedSlideAllowsTwoCaptureRefreshes()
    {
        var progress = new W101PotionMotionTrial.SlideProgressWindow(1000, 1550);
        var score = new W101PotionMotionTrial.Observation(1760, 3, 1500, null);
        progress.Observe(score, 1520);
        Assert.False(progress.TryRefresh(3999));
        Assert.True(progress.TryRefresh(4000));
        Assert.True(progress.CanRead(6200));
        Assert.True(progress.TryRefresh(6500));
        Assert.True(progress.CanRead(8999));
        Assert.False(progress.TryRefresh(9000));
        Assert.False(progress.CanRead(9000));
    }

    [Theory]
    [InlineData(1000, 999, false)]
    [InlineData(1000, 6999, false)]
    [InlineData(1000, 7000, true)]
    [InlineData(1000, 9500, true)]
    [InlineData(1000, double.PositiveInfinity, false)]
    [InlineData(double.NaN, 9500, false)]
    public void DelayedBoardEvidenceWaitsForTheReleasedSlidesCascade(double released, double captured, bool retained)
    {
        Assert.Equal(retained, W101PotionMotionTrial.IsDelayedBoardEvidence(released, captured));
    }

    [Theory]
    [InlineData("MAELSTROM_POTION_MOTION_DELAYED_FOOTER", "5a765b664edbc45bbdb01bcd68a8d8eb889663fbda1a9bf0a6af51b5ee57affc", 2120, 3)]
    [InlineData("MAELSTROM_POTION_MOTION_DELAYED_FOOTER_LEVEL_FIVE", "84a4b53191be4c6e2d6717779ccd953bf4ea6212ebca22710a680cec2632e8df", 3130, 5)]
    public async Task ReadsMissedFootersOnDelayedBoards(string source, string digest, int score, int level)
    {
        var path = Environment.GetEnvironmentVariable(source);
        if (string.IsNullOrEmpty(path)) return;
        Assert.Equal(digest, GameExperiments.Digest(path));
        using var crop = new Bitmap(path);
        var geometry = W101PotionMotionVision.QualifiedCaptureSize;
        using var image = new Bitmap(geometry.Width, geometry.Height);
        using (var graphics = Graphics.FromImage(image))
            graphics.DrawImage(crop, new Rectangle(new Point(958, 455), crop.Size),
                new Rectangle(Point.Empty, crop.Size), GraphicsUnit.Pixel);
        Assert.Equal(crop.GetPixel(210, 595), image.GetPixel(1168, 1050));

        var ocr = new PetDanceMenuOcr();
        var strip = Rectangle.FromLTRB(1144, 1001, 1399, 1097);
        var broad = await ocr.ReadRegionAsync(image, strip, 2, CancellationToken.None, PetDanceTextContrast.DarkText);
        var text = string.Join(" ", broad.OrderBy(word => word.Bounds.Left).Select(word => word.Text));
        Assert.Equal(((int?)null, (int?)null), W101ConjurationMatch.ParseScore("Score: " + text));

        var line = Rectangle.FromLTRB(1144, 1029, 1399, 1070);
        var narrow = await ocr.ReadRegionAsync(image, line, 3, CancellationToken.None,
            PetDanceTextContrast.BlackInk, whitePadding: 8);
        var narrowText = string.Join(" ", narrow.OrderBy(word => word.Bounds.Left).Select(word => word.Text));
        var narrowExpected = level == 3 ? ((int?)score, (int?)level) : ((int?)null, (int?)null);
        Assert.Equal(narrowExpected, W101ConjurationMatch.ParseScore("Score: " + narrowText));
        Assert.Equal(((int?)score, (int?)level), await W101PotionMotionTrial.ReadFooterAsync(image, ocr, CancellationToken.None));
        var board = Assert.IsType<PotionMotionBoard>(
            W101PotionMotionVision.ReadBoard(image, W101PotionMotionVision.BastionOpeningGrid, observedLevel: level));
        Assert.Empty(board.FindMatches());
        Assert.NotNull(board.FindBestMove(allowWrapping: true));

        using (var graphics = Graphics.FromImage(image))
            graphics.FillRectangle(Brushes.White, 1272, 1001, 127, 96);
        Assert.Equal(((int?)null, (int?)null), await W101PotionMotionTrial.ReadFooterAsync(image, ocr, CancellationToken.None));
    }

    [Theory]
    [InlineData("MAELSTROM_POTION_MOTION_LEVEL_ELEVEN_FOOTER", "e826720f10621d886d4b221af10ef830aefec871d0b30cb80c178028712f8901", 8040, 11)]
    [InlineData("MAELSTROM_POTION_MOTION_LEVEL_ELEVEN_REPEAT", "0f64b3c7bffa53550149761a20ec047e215e0c1ae8faa47a3d40c1a3ccd86f0e", 8040, 11)]
    [InlineData("MAELSTROM_POTION_MOTION_LEVEL_FOURTEEN_FOOTER", "8d031f882627427703601ba9ba14b9a94f9cb7786b42a831445dcb353176e680", 10240, 14)]
    [InlineData("MAELSTROM_POTION_MOTION_LEVEL_FIFTEEN_FOOTER", "7ad010e9ecfba4f5c1444ed07f62654fe00e81ab2beeb4a4959a11a0735fa073", 10540, 15)]
    public async Task ReadsWideFootersOnDelayedBoards(string source, string digest, int score, int level)
    {
        var path = Environment.GetEnvironmentVariable(source);
        if (string.IsNullOrEmpty(path)) return;
        Assert.Equal(digest, GameExperiments.Digest(path));
        using var crop = new Bitmap(path);
        var geometry = W101PotionMotionVision.QualifiedCaptureSize;
        using var image = new Bitmap(geometry.Width, geometry.Height);
        using (var graphics = Graphics.FromImage(image))
            graphics.DrawImage(crop, new Rectangle(new Point(958, 455), crop.Size),
                new Rectangle(Point.Empty, crop.Size), GraphicsUnit.Pixel);

        Assert.Equal(((int?)score, (int?)level), await W101PotionMotionTrial.ReadFooterAsync(image,
            new PetDanceMenuOcr(), CancellationToken.None));
    }

    [Theory]
    [InlineData("??r?/yrgb/br?g", false, "column", 1, -1, 30, 3)]
    [InlineData("??gy/rbby/bgy?", false, "row", 2, 1, 60, 6)]
    [InlineData("bry?/bgr?/rr?b", false, "row", 1, -1, 45, 4)]
    [InlineData("bgyr/gbgg/?ry?", false, "column", 1, 1, 45, 4)]
    [InlineData("??r?/yrgb/br?g", true, "column", 1, -1, 30, 3)]
    [InlineData("??gy/rbby/bgy?", true, "row", 2, 1, 60, 6)]
    [InlineData("bry?/bgr?/rr?b", true, "row", 2, 1, 60, 6)]
    [InlineData("bgyr/gbgg/?ry?", true, "column", 1, 1, 45, 4)]
    public void NativeCandidatesMatchThePythonPlannerOnSyntheticBoards(
        string rows, bool wrap, string axis, int index, int displacement, int score, int cells)
    {
        var board = Board(rows);
        Assert.Empty(board.FindMatches());
        Assert.Equal(new PotionMotionMove(axis, index, displacement, score, cells, wrap),
            board.FindBestMove(allowWrapping: wrap));
    }

    [Fact]
    public void WrappedShiftsThatDoNotChangeTheGridCannotBeBest()
    {
        var board = Board("rrr/rrr/rrr");
        Assert.Single(board.FindMatches());
        Assert.Null(board.FindBestMove(allowWrapping: true));
    }

    [Theory]
    [InlineData(false)]
    [InlineData(true)]
    public void AVisibleMatchMustSettleBeforePlanningAnotherMove(bool wrap)
    {
        var board = Board("rrr/bgy");
        Assert.Single(board.FindMatches());
        Assert.NotSame(board, board.ApplyRowSlide(1, 1, wrap));
        Assert.Null(board.FindBestMove(allowWrapping: wrap));
    }

    [Theory]
    [InlineData(false, "empty")]
    [InlineData(true, "y")]
    public void ColumnSlidePreservesTheSourceAndOtherColumns(bool wrap, string first)
    {
        var board = Board("rb/gg/yr");
        var shifted = board.ApplyColumnSlide(0, 1, wrap);
        Assert.Equal(new[] { first, "r", "g" }, Enumerable.Range(0, 3).Select(row => shifted.GetCell(row, 0)));
        Assert.Equal(new[] { "b", "g", "r" }, Enumerable.Range(0, 3).Select(row => shifted.GetCell(row, 1)));
        Assert.Equal("r", board.GetCell(0, 0));
    }

    [Fact]
    public void PlannerHonorsZeroAndClampsLargeLimitsToTheBoard()
    {
        var board = Board("??gy/rbby/bgy?");
        Assert.Equal(1, board.FindBestMove(true)?.Displacement);
        Assert.Equal(1, Math.Abs(board.FindBestMove(true, 1)!.Displacement));
        Assert.Equal(board.FindBestMove(true), board.FindBestMove(true, int.MaxValue));
        Assert.Null(board.FindBestMove(true, 0));
        Assert.Throws<ArgumentOutOfRangeException>(() => board.FindBestMove(true, -1));
    }

    [Fact]
    public void RejectsOversizedOrMalformedGrids()
    {
        Assert.Equal(16, Board(new string('r', 16)).Cols);
        Assert.Throws<ArgumentException>(() => Board(new string('r', 17)));
        Assert.Throws<ArgumentException>(() => Board(string.Join('/', Enumerable.Repeat("r", 17))));
        Assert.Throws<ArgumentException>(() => new PotionMotionBoard([["r"], null!]));
    }

    [Fact]
    public void ReadsTheAnnotatedOpeningBoardAndHandsItToTheNativePlanner()
    {
        var path = Environment.GetEnvironmentVariable("MAELSTROM_POTION_MOTION_BOARD_REPLAY");
        if (string.IsNullOrEmpty(path)) return;
        using var image = new Bitmap(path);
        PointF Center(float x, float y) => new(x / 693, y / 800);
        var grid = new PotionMotionGrid(Center(102, 261), Center(510, 250), Center(114, 600), Center(520, 586));
        var board = W101PotionMotionVision.ReadOpeningBoard(image, grid, observedLevel: 1);
        Assert.NotNull(board);
        string[] rows = ["roycgro", "ycgroyc", "groycgr", "oycgroy", "cgroycg", "roycgro"];
        string[] types = ["red", "orange", "yellow", "clover", "green"];
        for (int row = 0; row < rows.Length; row++)
            for (int column = 0; column < rows[row].Length; column++)
                Assert.Equal(types["roycg".IndexOf(rows[row][column])], board.GetCell(row, column));
        Assert.Null(board.FindBestMove(allowWrapping: false));
        Assert.Equal(new PotionMotionMove("column", 1, -3, 45, 4, true), board.FindBestMove(allowWrapping: true));
        Assert.Null(W101PotionMotionVision.ReadOpeningBoard(image, grid, observedLevel: 2));
        Assert.Null(W101PotionMotionVision.ReadOpeningBoard(image, grid with { TopLeft = grid.TopRight }, observedLevel: 1));

        using var obscured = new Bitmap(image);
        using var graphics = Graphics.FromImage(obscured);
        graphics.FillRectangle(Brushes.Black, (int)(grid.TopLeft.X * image.Width) - 9 * image.Width / 693,
            (int)(grid.TopLeft.Y * image.Height) - 9 * image.Height / 800, 18 * image.Width / 693, 18 * image.Height / 800);
        Assert.Null(W101PotionMotionVision.ReadOpeningBoard(obscured, grid, observedLevel: 1));
    }

    [Fact]
    public async Task ReplaysTheLiveOpeningBoardAndTheHighScoresExit()
    {
        var directory = Environment.GetEnvironmentVariable("MAELSTROM_POTION_MOTION_LIVE_REPLAY");
        if (string.IsNullOrEmpty(directory)) return;
        using var boardImage = new Bitmap(Path.Combine(directory, "after-potion-motion.bmp"));
        var board = W101PotionMotionVision.ReadOpeningBoard(boardImage, W101PotionMotionVision.BastionOpeningGrid, 1);
        Assert.NotNull(board);
        var move = Assert.IsType<PotionMotionMove>(board.FindBestMove(allowWrapping: true));
        Assert.Equal(4, move.MatchedCellCount);
        var endpoints = W101PotionMotionVision.MoveEndpoints(move, boardImage.Size);
        Assert.NotNull(endpoints);
        Assert.Equal(endpoints.Value.From.X, endpoints.Value.To.X);
        Assert.True(endpoints.Value.To.Y < endpoints.Value.From.Y);

        using var scores = new Bitmap(Path.Combine(directory, "after-potion-motion-close-2.bmp"));
        var frame = new ModuleVisualFrame(new('a', 64), 100, scores.Size, new("target", "geometry", "potion-motion"), "saved-ocr");
        var panel = await W101MenuRecognition.ReadPotionMotionAsync(scores, frame, false, true, CancellationToken.None);
        if (panel is null)
        {
            var header = Rectangle.FromLTRB(scores.Width * 40 / 100, scores.Height * 38 / 100,
                scores.Width * 60 / 100, scores.Height * 51 / 100);
            var read = await new PetDanceMenuOcr().ReadRegionAsync(scores, header, 2, CancellationToken.None, PetDanceTextContrast.DarkText);
            Assert.Fail(string.Join(" | ", read.Select(word => $"{word.Text} {word.Bounds}")));
        }
        Assert.Equal(W101PotionMotionPanels.Scores, panel.Scene);
        Assert.Contains(panel.Controls, control => control.ControlId == W101PotionMotionPanels.CloseControl);
    }

    [Theory]
    [InlineData(1272, 686, 0, 0, 1272, 686)]
    [InlineData(1280, 720, 4, 17, 1272, 686)]
    [InlineData(1920, 1080, 6, 25, 1908, 1029)]
    [InlineData(640, 360, 2, 8, 636, 343)]
    public void ReprojectsTheArchivedOpeningGridWithoutQualifyingNewDragGeometry(int width, int height,
        int left, int top, int viewportWidth, int viewportHeight)
    {
        var directory = Environment.GetEnvironmentVariable("MAELSTROM_POTION_MOTION_LIVE_REPLAY");
        if (string.IsNullOrEmpty(directory)) return;
        using var source = new Bitmap(Path.Combine(directory, "after-potion-motion.bmp"));
        var grid = W101PotionMotionVision.BastionOpeningGrid;
        var viewport = new Rectangle(left, top, viewportWidth, viewportHeight);
        using var image = ReplayViewport(source, new(width, height), viewport);
        var projected = Assert.IsType<PotionMotionGrid>(
            W101PotionMotionVision.ProjectReplayGrid(grid, source.Size, image.Size, viewport));
        var before = Assert.IsType<PotionMotionBoard>(W101PotionMotionVision.ReadOpeningBoard(source, grid, 1));
        var replay = Assert.IsType<PotionMotionBoard>(W101PotionMotionVision.ReadOpeningBoard(image, projected, 1));
        AssertSameBoard(before, replay);
        var move = Assert.IsType<PotionMotionMove>(before.FindBestMove(allowWrapping: true));
        Assert.Equal(move, replay.FindBestMove(allowWrapping: true));
        Assert.Null(W101PotionMotionVision.MoveEndpoints(move, image.Size));
    }

    [Fact]
    public void ProjectionRejectsDistortedOutOfFrameAndUncalibratedViewports()
    {
        var grid = W101PotionMotionVision.BastionOpeningGrid;
        var reference = W101PotionMotionVision.QualifiedCaptureSize;
        var replay = new Size(1280, 720);
        var viewport = new Rectangle(4, 17, 1272, 686);
        Assert.Null(W101PotionMotionVision.ProjectReplayGrid(grid, reference, replay, new(Point.Empty, replay)));
        Assert.Null(W101PotionMotionVision.ProjectReplayGrid(grid, reference, replay, viewport with { X = -1 }));
        Assert.Null(W101PotionMotionVision.ProjectReplayGrid(grid, Size.Empty, replay, viewport));
        Assert.Null(W101PotionMotionVision.ProjectReplayGrid(grid with { TopLeft = new(float.NaN, .4f) }, reference, replay, viewport));
    }

    [Fact]
    public void RecognizesTheObservedLevelTwoPaletteWithoutAcceptingItAsAnOpeningBoard()
    {
        var path = Environment.GetEnvironmentVariable("MAELSTROM_POTION_MOTION_LEVEL_TWO_REPLAY");
        if (string.IsNullOrEmpty(path)) return;
        using var image = new Bitmap(path);
        var grid = W101PotionMotionVision.BastionOpeningGrid;
        var levelTwo = W101PotionMotionVision.ReadBoard(image, grid, observedLevel: 2);
        Assert.NotNull(levelTwo);
        Assert.Contains("cyan", Enumerable.Range(0, levelTwo.Rows)
            .SelectMany(row => Enumerable.Range(0, levelTwo.Cols).Select(column => levelTwo.GetCell(row, column))));
        Assert.Null(W101PotionMotionVision.ReadOpeningBoard(image, grid, observedLevel: 1));

        var viewport = new Rectangle(4, 17, 1272, 686);
        using var resized = ReplayViewport(image, new(1280, 720), viewport);
        var projected = Assert.IsType<PotionMotionGrid>(
            W101PotionMotionVision.ProjectReplayGrid(grid, image.Size, resized.Size, viewport));
        var replay = Assert.IsType<PotionMotionBoard>(W101PotionMotionVision.ReadBoard(resized, projected, observedLevel: 2));
        AssertSameBoard(levelTwo, replay);
    }

    [Theory]
    [InlineData("potion-motion-game-20261120-233927", "18e8985189f74dd9b4b17522f6f95312", 1785, 13)]
    [InlineData("potion-motion-game-20261120-234123", "2188b5adf2ed4d4aac205b5e7672dea8", 1504, 12)]
    public async Task ArchivedLevelThreeTransitionsShowKnownColorsAndWithholdIncompleteBoards(string run,
        string operation, int expectedScore, int unknownCells)
    {
        var root = Environment.GetEnvironmentVariable("MAELSTROM_POTION_MOTION_LEVEL_THREE_REPLAY");
        if (string.IsNullOrEmpty(root)) return;
        using var image = new Bitmap(Path.Combine(root, run, "data", "operations", operation, "potion-motion-level-3-unreadable.bmp"));
        Assert.Equal(W101PotionMotionVision.QualifiedCaptureSize, image.Size);
        var strip = Rectangle.FromLTRB(image.Width * 45 / 100, image.Height * 73 / 100,
            image.Width * 55 / 100, image.Height * 80 / 100);
        var words = await new PetDanceMenuOcr().ReadRegionAsync(image, strip, 2, CancellationToken.None, PetDanceTextContrast.DarkText);
        var footer = string.Join(" ", words.OrderBy(word => word.Bounds.Left).Select(word => word.Text));
        Assert.Equal(((int?)expectedScore, (int?)3), W101ConjurationMatch.ParseScore("Score: " + footer));

        var grid = W101PotionMotionVision.BastionOpeningGrid;
        var inspection = Assert.IsType<string[][]>(W101PotionMotionVision.InspectReplayPalette(image, grid));
        var labels = inspection.SelectMany(row => row).ToArray();
        Assert.Equal(42, labels.Length);
        Assert.Equal(unknownCells, labels.Count(label => label == "unknown"));
        Assert.Equal(["clover", "cyan", "green", "orange", "red", "yellow"],
            labels.Where(label => label != "unknown").Distinct().Order(StringComparer.Ordinal));
        Assert.DoesNotContain("unknown", inspection[^1]);
        Assert.Null(W101PotionMotionVision.ReadBoard(image, grid, observedLevel: 2));
        Assert.Null(W101PotionMotionVision.ReadBoard(image, grid, observedLevel: 3));
        using var recorder = new PotionMotionLevelThreeRecorder(Path.Combine(Path.GetTempPath(), Guid.NewGuid().ToString("N")));
        recorder.Observe(image, 1, 100, expectedScore);
        Assert.True(recorder.TryReserveResultSample());
        recorder.Observe(image, 2, 230, expectedScore);
        Assert.Equal("not-observed", recorder.Status);

        var viewport = new Rectangle(4, 17, 1272, 686);
        using var resized = ReplayViewport(image, new(1280, 720), viewport);
        var projected = Assert.IsType<PotionMotionGrid>(
            W101PotionMotionVision.ProjectReplayGrid(grid, image.Size, resized.Size, viewport));
        var scaledRows = Assert.IsType<string[][]>(W101PotionMotionVision.InspectReplayPalette(resized, projected));
        Assert.Contains("unknown", scaledRows.SelectMany(row => row));
        Assert.Null(W101PotionMotionVision.ReadBoard(resized, projected, observedLevel: 3));
    }

    [Fact]
    public void ResultSamplingBudgetStopsAfterEightOpportunities()
    {
        using var recorder = new PotionMotionLevelThreeRecorder(Path.GetTempPath());
        for (int sample = 0; sample < 8; sample++)
            Assert.True(recorder.TryReserveResultSample());
        Assert.False(recorder.TryReserveResultSample());
        Assert.False(recorder.TryReserveResultSample());
        Assert.Equal("not-observed", recorder.Status);
    }

    [Theory]
    [InlineData("MAELSTROM_POTION_MOTION_LEVEL_THREE_PAIR", 1545, "column", 1, 1, 75, 7)]
    [InlineData("MAELSTROM_POTION_MOTION_LEVEL_THREE_PAIR_1560", 1560, "row", 1, -3, 90, 9)]
    public void ReplaysTwoFreshSettledBoardsWithTheLevelThreeMoveReader(string source, int score, string axis, int index,
        int displacement, int heuristic, int matches)
    {
        var folder = Environment.GetEnvironmentVariable(source);
        if (string.IsNullOrEmpty(folder)) return;
        using var report = JsonDocument.Parse(File.ReadAllBytes(Path.Combine(folder, PotionMotionLevelThreeRecorder.ReportName)));
        var pair = report.RootElement;
        Assert.Equal(3, pair.GetProperty("observedLevel").GetInt32());
        Assert.Equal(score, pair.GetProperty("score").GetInt32());
        var frames = pair.GetProperty("frames");
        var expectedRows = Assert.IsType<string[][]>(pair.GetProperty("rows").Deserialize<string[][]>());
        var area = pair.GetProperty("crop");
        var origin = new Point(area.GetProperty("X").GetInt32(), area.GetProperty("Y").GetInt32());
        Assert.Equal(2, frames.GetArrayLength());
        Assert.InRange(frames[1].GetProperty("captureMs").GetDouble() - frames[0].GetProperty("captureMs").GetDouble(), 60, 300);
        string[] digests = score == 1545
            ? ["4968bc47e16629d8ec2efbbb5c94f608d5610751a40ab94ee1351810b393a089",
                "30577c1f9db12f907f0d8eb3b73d4f145014282b99817bd97148bb64db4ff401"]
            : ["c56730115c6217e00ffd20375843ef69c784958023c07212817f9e643313311a",
                "0d6d836b2dfac0c9c0379ea7c2a11449b76603c854d00da254c0297d29690432"];
        for (int i = 0; i < frames.GetArrayLength(); i++)
        {
            var path = Path.Combine(folder, $"potion-motion-level-3-pair-{i + 1}.bmp");
            Assert.Equal(digests[i], GameExperiments.Digest(path));
            Assert.Equal(digests[i], frames[i].GetProperty("sha256").GetString());
            using var crop = new Bitmap(path);
            using var full = new Bitmap(W101PotionMotionVision.QualifiedCaptureSize.Width, W101PotionMotionVision.QualifiedCaptureSize.Height);
            using (var graphics = Graphics.FromImage(full))
                graphics.DrawImage(crop, new Rectangle(origin, crop.Size), new Rectangle(Point.Empty, crop.Size), GraphicsUnit.Pixel);
            var grid = W101PotionMotionVision.BastionOpeningGrid;
            var rows = Assert.IsType<string[][]>(W101PotionMotionVision.InspectReplayPalette(full, grid));
            Assert.DoesNotContain("unknown", rows.SelectMany(row => row));
            AssertSameBoard(new(expectedRows), new(rows));
            var board = Assert.IsType<PotionMotionBoard>(W101PotionMotionVision.ReadBoard(full, grid, observedLevel: 3));
            AssertSameBoard(new(rows), board);
            Assert.Empty(board.FindMatches());
            Assert.Equal(new PotionMotionMove(axis, index, displacement, heuristic, matches, true), board.FindBestMove(allowWrapping: true));
            AssertSameBoard(board, Assert.IsType<PotionMotionBoard>(W101PotionMotionVision.ReadBoard(full, grid, observedLevel: 4)));
        }
    }

    [Fact]
    public void ReadsTheBlueBottlesInTheSavedPostSlideBoard()
    {
        var path = Environment.GetEnvironmentVariable("MAELSTROM_POTION_MOTION_BLUE_REPLAY");
        if (string.IsNullOrEmpty(path)) return;
        Assert.Equal("6ead50e924500b9664bfab63d35568a0876986172893c6e13cbd75e6727585bd", GameExperiments.Digest(path));
        using var image = new Bitmap(path);
        var grid = W101PotionMotionVision.BastionOpeningGrid;
        Assert.Null(W101PotionMotionVision.ReadBoard(image, grid, observedLevel: 2));
        var board = Assert.IsType<PotionMotionBoard>(W101PotionMotionVision.ReadBoard(image, grid, observedLevel: 3));
        Assert.Equal("blue", board.GetCell(0, 3));
        Assert.Equal("blue", board.GetCell(1, 4));
        Assert.Equal("blue", board.GetCell(4, 3));
        Assert.Empty(board.FindMatches());
        Assert.Equal(new PotionMotionMove("row", 2, 2, 75, 7, true), board.FindBestMove(allowWrapping: true));
    }

    [Fact]
    public void SavedLevelFourPurpleBottlesSupportTheNextSlideAfterRefresh()
    {
        var directory = Environment.GetEnvironmentVariable("MAELSTROM_POTION_MOTION_LEVEL_FOUR_REPLAY");
        if (string.IsNullOrEmpty(directory)) return;
        var firstPath = Path.Combine(directory, "pending-Unknown.bmp");
        var secondPath = Path.Combine(directory, "after-potion-motion-2.bmp");
        Assert.Equal("af4a316c6e32dac98bc2cef012257a704d39b9c008210d736182611ef8fee8e8", GameExperiments.Digest(firstPath));
        Assert.Equal("df485710ef5e4f089dfa762866cadcbc5cea4146f49e389a1b2ad5895a80334f", GameExperiments.Digest(secondPath));
        using var first = new Bitmap(firstPath);
        using var second = new Bitmap(secondPath);
        var grid = W101PotionMotionVision.BastionOpeningGrid;
        Assert.Null(W101PotionMotionVision.ReadBoard(first, grid, observedLevel: 3));
        var board = Assert.IsType<PotionMotionBoard>(W101PotionMotionVision.ReadBoard(first, grid, observedLevel: 4));
        AssertSameBoard(board, Assert.IsType<PotionMotionBoard>(W101PotionMotionVision.ReadBoard(second, grid, observedLevel: 4)));
        AssertSameBoard(board, Assert.IsType<PotionMotionBoard>(W101PotionMotionVision.ReadBoard(second, grid, observedLevel: 5)));
        Assert.Equal("purple", board.GetCell(1, 2));
        Assert.Equal("purple", board.GetCell(1, 4));
        Assert.Equal("purple", board.GetCell(2, 3));
        Assert.Empty(board.FindMatches());
        Assert.NotNull(board.FindBestMove(allowWrapping: true));
    }

    [Fact]
    public void HigherLevelAcceptsThePinkBottleWithoutMistakingItForPurple()
    {
        using var image = CompleteGridImage();
        using (var graphics = Graphics.FromImage(image))
        using (var pink = new SolidBrush(Color.FromArgb(236, 75, 219)))
        using (var purple = new SolidBrush(Color.FromArgb(164, 110, 255)))
        {
            graphics.FillRectangle(pink, 1016, 504, 21, 21);
            graphics.FillRectangle(purple, 1098, 504, 21, 21);
        }
        var grid = W101PotionMotionVision.BastionOpeningGrid;
        Assert.Null(W101PotionMotionVision.ReadBoard(image, grid, observedLevel: 4));
        var fifthLevel = Assert.IsType<PotionMotionBoard>(W101PotionMotionVision.ReadBoard(image, grid, observedLevel: 5));
        Assert.Equal("pink", fifthLevel.GetCell(0, 0));
        Assert.Equal("purple", fifthLevel.GetCell(0, 1));
    }

    [Fact]
    public async Task ReadsBothGoldRingsOnTheRetainedLevelSixBoard()
    {
        var directory = Environment.GetEnvironmentVariable("MAELSTROM_POTION_MOTION_GOLD_RING_REPLAY");
        if (string.IsNullOrEmpty(directory)) return;
        var fullPath = Path.Combine(directory, "potion-motion-level-6-persistent-unreadable.png");
        var cropPath = Path.Combine(directory, "potion-motion-delayed-board.png");
        Assert.Equal("5a7840efff6bc3d48e1343f3627c5e890704ebea61e03187e2a19a868c64f4e0", GameExperiments.Digest(fullPath));
        Assert.Equal("5b91dbfa04f5290552ed42925fa89d5b8252b41c182e33857ff2de26f10f3ee9", GameExperiments.Digest(cropPath));
        using var full = new Bitmap(fullPath);
        using var crop = new Bitmap(cropPath);
        using var restored = new Bitmap(full.Width, full.Height);
        using (var graphics = Graphics.FromImage(restored))
            graphics.DrawImage(crop, new Rectangle(new Point(958, 455), crop.Size),
                new Rectangle(Point.Empty, crop.Size), GraphicsUnit.Pixel);
        var grid = W101PotionMotionVision.BastionOpeningGrid;

        Assert.Null(W101PotionMotionVision.ReadBoard(full, grid, observedLevel: 5));
        var board = Assert.IsType<PotionMotionBoard>(W101PotionMotionVision.ReadBoard(full, grid, observedLevel: 6));
        AssertSameBoard(board, Assert.IsType<PotionMotionBoard>(W101PotionMotionVision.ReadBoard(restored, grid, observedLevel: 6)));
        Assert.Equal("ring", board.GetCell(0, 6));
        Assert.Equal("ring", board.GetCell(1, 6));
        Assert.Equal(2, Enumerable.Range(0, board.Rows).Sum(row =>
            Enumerable.Range(0, board.Cols).Count(column => board.GetCell(row, column) == "ring")));
        Assert.Empty(board.FindMatches());
        Assert.NotNull(board.FindBestMove(allowWrapping: true));
        Assert.Equal(((int?)3865, (int?)6), await W101PotionMotionTrial.ReadFooterAsync(restored,
            new PetDanceMenuOcr(), CancellationToken.None));

        using (var graphics = Graphics.FromImage(restored))
        using (var holeColor = new SolidBrush(Color.FromArgb(133, 10, 44)))
            graphics.FillRectangle(holeColor, 1492, 486, 56, 56);
        Assert.Null(W101PotionMotionVision.ReadBoard(restored, grid, observedLevel: 6));
    }

    [Fact]
    public void RetainsOneBoundedPairOfCompleteLevelThreeObservations()
    {
        var folder = Directory.CreateTempSubdirectory("maelstrom-level-three-");
        try
        {
            using var image = CompleteGridImage();
            using var recorder = new PotionMotionLevelThreeRecorder(folder.FullName);
            recorder.Observe(image, 1, 100, 33);
            Assert.Empty(folder.GetFiles());
            Assert.True(recorder.TryReserveResultSample());
            image.SetPixel(0, 0, Color.White);
            recorder.Observe(image, 2, 235, 33);
            Assert.Equal("not-observed", recorder.Status);
            Assert.Empty(folder.GetFiles());
            image.SetPixel(970, 470, Color.White);
            recorder.Observe(image, 3, 360, 33);
            Assert.Equal("recorded", recorder.Status);
            Assert.False(recorder.TryReserveResultSample());
            recorder.Observe(image, 3, 360, 33);
            Assert.Equal(3, folder.GetFiles().Length);

            using var report = JsonDocument.Parse(File.ReadAllBytes(Path.Combine(folder.FullName, PotionMotionLevelThreeRecorder.ReportName)));
            var root = report.RootElement;
            Assert.Equal(3, root.GetProperty("observedLevel").GetInt32());
            Assert.Equal(33, root.GetProperty("score").GetInt32());
            Assert.Equal(new double[] { 235, 360 }, root.GetProperty("frames").EnumerateArray().Select(frame => frame.GetProperty("captureMs").GetDouble()));
            foreach (var frame in root.GetProperty("frames").EnumerateArray())
            {
                var path = Path.Combine(folder.FullName, frame.GetProperty("file").GetString()!);
                Assert.Equal(GameExperiments.Digest(path), frame.GetProperty("sha256").GetString());
                using var crop = new Bitmap(path);
                Assert.Equal(new Size(617, 630), crop.Size);
            }
        }
        finally
        {
            foreach (var file in folder.GetFiles()) file.Delete();
            folder.Delete();
        }
    }

    [Theory]
    [InlineData(1, 235, 33, false)]
    [InlineData(3, 235, 33, false)]
    [InlineData(2, 132, 33, false)]
    [InlineData(2, 401, 33, false)]
    [InlineData(2, 235, 34, false)]
    [InlineData(2, 235, 33, true)]
    public void ChangedOrOutOfWindowSamplesDoNotProduceAPair(int sequence, double stamp, int score, bool changeBottle)
    {
        using var image = CompleteGridImage();
        using var recorder = new PotionMotionLevelThreeRecorder(Path.Combine(Path.GetTempPath(), Guid.NewGuid().ToString("N")));
        recorder.Observe(image, 1, 100, 33);
        if (changeBottle)
        {
            using var graphics = Graphics.FromImage(image);
            graphics.FillRectangle(Brushes.Orange, 1014, 502, 24, 24);
        }
        recorder.Observe(image, sequence, stamp, score);
        Assert.Equal("not-observed", recorder.Status);
    }

    [Fact]
    public void StorageFailureStaysLocalToThePassiveRecorder()
    {
        using var image = CompleteGridImage();
        using var recorder = new PotionMotionLevelThreeRecorder(Path.Combine(Path.GetTempPath(), Guid.NewGuid().ToString("N")));
        recorder.Observe(image, 1, 100, 33);
        image.SetPixel(970, 470, Color.White);
        recorder.Observe(image, 2, 235, 33);
        Assert.Equal("storage-unavailable", recorder.Status);
        Assert.False(recorder.TryReserveResultSample());
        recorder.Observe(image, 3, 360, 33);
        Assert.Equal("storage-unavailable", recorder.Status);
    }

    private static Bitmap CompleteGridImage()
    {
        var image = new Bitmap(W101PotionMotionVision.QualifiedCaptureSize.Width, W101PotionMotionVision.QualifiedCaptureSize.Height);
        Brush[] bottles = [Brushes.Red, Brushes.Orange, Brushes.Yellow, Brushes.Chartreuse, Brushes.Lime, Brushes.Cyan];
        using var graphics = Graphics.FromImage(image);
        graphics.Clear(Color.Black);
        for (int row = 0; row < 6; row++)
            for (int column = 0; column < 7; column++)
            {
                var x = (int)Math.Round(1026 + 494 * column / 6d);
                var y = 514 + 82 * row;
                graphics.FillRectangle(bottles[(row + column) % bottles.Length], x - 12, y - 12, 24, 24);
            }
        return image;
    }

    private static Bitmap ReplayViewport(Bitmap source, Size geometry, Rectangle viewport)
    {
        var image = new Bitmap(geometry.Width, geometry.Height);
        using var graphics = Graphics.FromImage(image);
        graphics.Clear(Color.Black);
        graphics.InterpolationMode = System.Drawing.Drawing2D.InterpolationMode.HighQualityBicubic;
        graphics.DrawImage(source, viewport);
        return image;
    }

    private static void AssertSameBoard(PotionMotionBoard expected, PotionMotionBoard actual)
    {
        Assert.Equal((expected.Rows, expected.Cols), (actual.Rows, actual.Cols));
        for (int row = 0; row < expected.Rows; row++)
            for (int column = 0; column < expected.Cols; column++)
                Assert.Equal(expected.GetCell(row, column), actual.GetCell(row, column));
    }

    private static PotionMotionBoard Board(string rows) => new(rows.Split('/')
        .Select(row => row.Select(cell => cell.ToString()).ToArray()).ToArray());
}
