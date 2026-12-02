using ProjectMaelstrom.Utilities;

namespace ProjectMaelstrom.Tests;

[Collection("Windows OCR")]
public sealed class SorceryStonesBoardTests
{
    [Fact]
    public void CountsTheIntersectionOfHorizontalAndVerticalMatchesOnce()
    {
        var board = Board("2312", "3213", "1121");
        var best = SorceryStonesBoard.Plan(board, settled: true);
        Assert.NotNull(best);
        Assert.Equal((2, 2), (best.Row, best.LeftColumn));
        Assert.Equal([(0, 2), (1, 2), (2, 0), (2, 1), (2, 2)], best.Matches);
        Assert.Equal(2, board[2][2].Color);
        Assert.Equal(1, board[2][3].Color);
    }

    [Fact]
    public void RelievesTheHighestSupportedStackBeforeTakingALargerLowClear()
    {
        var board = Board("11210000", "23452312", "34563213", "45671121");
        var best = SorceryStonesBoard.Plan(board, settled: true);
        Assert.NotNull(best);
        Assert.Equal((0, 2), (best.Row, best.LeftColumn));
        Assert.Equal(3, best.Matches.Length);
        Assert.Equal(3, best.HighestStackRelief);
    }

    [Theory]
    [InlineData("1121", "2343", false)]
    [InlineData("112?", "2343", true)]
    [InlineData("112~", "2343", true)]
    [InlineData("112#", "2343", true)]
    [InlineData("1120", "2343", true)]
    [InlineData("1121", "3334", true)]
    [InlineData("121", "213", true)]
    [InlineData("1121", "234", true)]
    public void WithholdsInputOnUnsettledUnsupportedAndNonMatchingFrames(string first, string second, bool settled)
    {
        Assert.Null(SorceryStonesBoard.Plan(Board(first, second), settled));
    }

    [Fact]
    public void ReplaysOrdinaryTilesAndRejectsClearingEffectsInPcFootage()
    {
        var folder = Environment.GetEnvironmentVariable("MAELSTROM_SORCERY_STONES_REPLAY");
        if (string.IsNullOrEmpty(folder)) return;
        using var ordinary = new Bitmap(Path.Combine(folder, "hq2.jpg"));
        using var clearing = new Bitmap(Path.Combine(folder, "pc-sorcery-stones.jpg"));
        var (observer, grid) = ArchivedPhaseReference(ordinary);
        var board = observer.Read(ordinary, grid);
        Assert.NotNull(board);
        Assert.Equal(SorceryStoneState.Empty, board[0][0].State);
        Assert.Equal(new(SorceryStoneState.Ordinary, 1), board[6][2]);
        Assert.Equal(new(SorceryStoneState.Ordinary, 4), board[6][0]);
        Assert.Equal(new(SorceryStoneState.Ordinary, 6), board[6][6]);
        Assert.Equal(SorceryStoneState.Moving, board[10][2].State);
        Assert.Equal(SorceryStoneState.Moving, board[10][3].State);
        Assert.Null(observer.Read(ordinary, grid with { Pitch = new(150, 150) }));
        Assert.Null(SorceryStonesBoard.Plan(board, settled: false));

        var bright = observer.Read(clearing, grid with { TopLeft = new(174, 36) });
        Assert.NotNull(bright);
        Assert.Equal(SorceryStoneState.Moving, bright[2][0].State);
        Assert.Equal(SorceryStoneState.Moving, bright[3][3].State);
        Assert.Null(SorceryStonesBoard.Plan(bright, settled: true));
    }

    [Theory]
    [InlineData("hq2.jpg", 1f, 0, true)]
    [InlineData("sd2.jpg", 4f / 3, 0, true)]
    [InlineData("maxres2.jpg", 2f, 160, true)]
    [InlineData("mq2.jpg", .5f, 40, false)]
    public void FindsTheRisingGridPhaseInEachArchivedEncode(string file, float scale, float offsetX, bool cursorReadable)
    {
        var folder = Environment.GetEnvironmentVariable("MAELSTROM_SORCERY_STONES_REPLAY");
        if (string.IsNullOrEmpty(folder)) return;
        using var reference = new Bitmap(Path.Combine(folder, "hq2.jpg"));
        var path = Path.Combine(folder, file);
        using var image = new Bitmap(path);
        var (vision, _) = ArchivedPhaseReference(reference);
        var frame = new ModuleVisualFrame(GameExperiments.Digest(path), 100, image.Size,
            new("target", "archived-sorcery", "grid-guide"), "manual-annotation");
        var words = ArchivedHudWords(scale, offsetX);
        var hud = Assert.IsType<SorceryStonesHud>(SorceryStonesVision.RecognizeBoard(image, frame, words));
        var guide = Assert.IsType<SorceryStonesVisualGrid>(hud.GridGuide);
        var phase = Assert.IsType<SorceryStonesPhaseRead>(vision.ReadNearPhase(image, guide));
        Assert.InRange(phase.Grid.TopLeft.Y, 42f * scale, 46f * scale);
        Assert.Equal(guide.TopLeft.X, phase.Grid.TopLeft.X);
        Assert.True(phase.OrdinaryCells >= 48);
        Assert.True(phase.UncertainCells > 0);
        Assert.Equal(cursorReadable, phase.Stones[10][2].State == SorceryStoneState.Moving);
        Assert.Equal(cursorReadable, phase.Stones[10][3].State == SorceryStoneState.Moving);
        Assert.Null(SorceryStonesBoard.Plan(phase.Stones, settled: true));
    }

    [Fact]
    public void ObscuringOneCursorRailWithholdsTheMotionLabelAndTheSwap()
    {
        var folder = Environment.GetEnvironmentVariable("MAELSTROM_SORCERY_STONES_REPLAY");
        if (string.IsNullOrEmpty(folder)) return;
        using var image = new Bitmap(Path.Combine(folder, "hq2.jpg"));
        var (vision, grid) = ArchivedPhaseReference(image);
        using (var graphics = Graphics.FromImage(image))
            graphics.FillRectangle(Brushes.Black, 247, 251, 8, 23);
        var stones = Assert.IsType<SorceryStone[][]>(vision.Read(image, grid));
        Assert.Equal(SorceryStoneState.Unknown, stones[10][2].State);
        Assert.Equal(SorceryStoneState.Unknown, stones[10][3].State);
        Assert.Null(SorceryStonesBoard.Plan(stones, settled: true));
    }

    [Fact]
    public void ResolvesAControlledRiseAndWithholdsTheAnimatedBoard()
    {
        var folder = Environment.GetEnvironmentVariable("MAELSTROM_SORCERY_STONES_REPLAY");
        if (string.IsNullOrEmpty(folder)) return;
        using var reference = new Bitmap(Path.Combine(folder, "hq2.jpg"));
        using var shifted = new Bitmap(reference.Width, reference.Height);
        using (var graphics = Graphics.FromImage(shifted))
            graphics.DrawImageUnscaled(reference, 0, -4);
        var (vision, guide) = ArchivedPhaseReference(reference);
        var baseline = Assert.IsType<SorceryStonesPhaseRead>(vision.ReadNearPhase(reference, guide));
        var phase = Assert.IsType<SorceryStonesPhaseRead>(vision.ReadNearPhase(shifted, guide));
        Assert.InRange(baseline.Grid.TopLeft.Y - phase.Grid.TopLeft.Y, 2.5f, 5.5f);

        using var clearing = new Bitmap(Path.Combine(folder, "pc-sorcery-stones.jpg"));
        Assert.Null(vision.ReadNearPhase(clearing, guide with { TopLeft = new(174, 36) }));
        Assert.Null(vision.ReadNearPhase(reference, guide with { FrameSize = Size.Empty }));
        using var blank = new Bitmap(reference.Width, reference.Height);
        Assert.Null(vision.ReadNearPhase(blank, guide));
    }

    private static (SorceryStonesVision Vision, SorceryStonesVisualGrid Grid) ArchivedPhaseReference(Bitmap image)
    {
        var grid = new SorceryStonesVisualGrid(image.Size, new(174, 45), new(21.85f, 21.85f), 14, 7);
        var colors = new Dictionary<Point, int>
        {
            [new(6, 3)] = 1,
            [new(0, 4)] = 2,
            [new(5, 4)] = 3,
            [new(6, 4)] = 4,
            [new(1, 5)] = 5,
            [new(3, 5)] = 6,
            [new(2, 9)] = 7
        };
        return (Assert.IsType<SorceryStonesVision>(SorceryStonesVision.Calibrate(image, grid, colors)), grid);
    }

    [Fact]
    public async Task ReadsTheBoardScoreAndLevelFromOneCapture()
    {
        var folder = Environment.GetEnvironmentVariable("MAELSTROM_SORCERY_STONES_REPLAY");
        if (string.IsNullOrEmpty(folder)) return;
        var referencePath = Path.Combine(folder, "hq2.jpg");
        var replayPath = Path.Combine(folder, "maxres2.jpg");
        using var reference = new Bitmap(referencePath);
        using var image = new Bitmap(replayPath);
        var (vision, _) = ArchivedPhaseReference(reference);
        var binding = new RoutineBinding("target", "sorcery-archive", "scored-board");
        var referenceFrame = new ModuleVisualFrame(GameExperiments.Digest(referencePath), 80, reference.Size, binding, "selected-window-capture");
        var frame = referenceFrame with { ImageSha256 = GameExperiments.Digest(replayPath), CapturedMs = 140, Geometry = image.Size };
        var anchors = ArchivedHudWords(1, 0);
        var referenceHud = Assert.IsType<SorceryStonesHud>(SorceryStonesVision.RecognizeBoard(reference, referenceFrame, anchors));
        var level = Assert.IsType<SorceryStonesLevelGlyph>(SorceryStonesVision.ReadLevelGlyph(reference, referenceHud.LevelStrip));
        var levels = new Dictionary<int, SorceryStonesLevelGlyph> { [4] = level };
        var hud = Assert.IsType<SorceryStonesHud>(SorceryStonesVision.MatchGameplayHud(image, frame, reference, anchors));
        var ocr = new PetDanceMenuOcr();
        var observation = Assert.IsType<SorceryStonesScoredGrid>(
            await vision.ReadScoredBoardAsync(image, frame, hud, levels, ocr, CancellationToken.None));
        Assert.Equal((82174, 4), (observation.Score, observation.Level));
        Assert.Equal(frame, observation.Grid.Frame);
        Assert.Equal(SorceryStoneState.Moving, observation.Grid.Stones[10][2].State);
        Assert.Null(SorceryStonesBoard.Plan(observation.Grid.Stones, settled: true));

        var newerFrame = frame with { CapturedMs = 170 };
        Assert.Null(await vision.ReadScoredBoardAsync(image, newerFrame, hud, levels, ocr, CancellationToken.None));
        levels[9] = level;
        Assert.Null(await vision.ReadScoredBoardAsync(image, frame, hud, levels, ocr, CancellationToken.None));
        levels.Remove(9);

        using var obscured = new Bitmap(image);
        using (var graphics = Graphics.FromImage(obscured)) graphics.FillRectangle(Brushes.Black, hud.ScoreStrip);
        var obscuredFrame = newerFrame with { ImageSha256 = new string('a', 64) };
        var obscuredHud = Assert.IsType<SorceryStonesHud>(SorceryStonesVision.MatchGameplayHud(obscured, obscuredFrame, reference, anchors));
        Assert.Null(await vision.ReadScoredBoardAsync(obscured, obscuredFrame, obscuredHud, levels, ocr, CancellationToken.None));
    }

    [Theory]
    [InlineData("hq2.jpg", 1, 0)]
    [InlineData("maxres2.jpg", 2, 160)]
    public void ReplaysGameplayHudAndRequiresAnIndependentCloseGlyph(string file, int scale, int offsetX)
    {
        var folder = Environment.GetEnvironmentVariable("MAELSTROM_SORCERY_STONES_REPLAY");
        if (string.IsNullOrEmpty(folder)) return;
        var path = Path.Combine(folder, file);
        using var image = new Bitmap(path);
        var hash = Convert.ToHexString(System.Security.Cryptography.SHA256.HashData(File.ReadAllBytes(path)));
        var frame = new ModuleVisualFrame(hash, 100, image.Size, new("target", "geometry", "fairgrounds"), "manual-annotation");
        var words = ArchivedHudWords(scale, offsetX);

        Assert.Null(SorceryStonesVision.RecognizeBoard(image, frame, words[..^1]));
        Assert.Null(SorceryStonesVision.RecognizeBoard(image, frame, [.. words, words[2]]));
        Assert.Null(SorceryStonesVision.RecognizeBoard(image, frame, ArchivedHudWords(scale, -25 * scale)));
        var hud = Assert.IsType<SorceryStonesHud>(SorceryStonesVision.RecognizeBoard(image, frame, words));
        var board = hud.Panel;
        Assert.Equal(W101FairgroundsGame.SorceryStones.Board, board.Scene);
        Assert.Equal(frame, board.Frame);
        var control = Assert.Single(board.Controls);
        Assert.Equal(W101FairgroundsGame.SorceryStones.Close.ControlId, control.ControlId);
        Assert.True(control.Bounds.Contains(new PointF(offsetX + 454 * scale, 341 * scale)));

        using var occluded = new Bitmap(image);
        using (var graphics = Graphics.FromImage(occluded))
            graphics.FillRectangle(Brushes.Black, offsetX + 439 * scale, 326 * scale, 30 * scale, 29 * scale);
        var replayFrame = frame with { ImageSha256 = new string('e', 64) };
        var withNoClose = Assert.IsType<SorceryStonesHud>(SorceryStonesVision.RecognizeBoard(occluded, replayFrame, words));
        Assert.Empty(withNoClose.Panel.Controls);
        Assert.Equal(hud.ScoreStrip, withNoClose.ScoreStrip);
    }

    private static PetDanceMenuWord[] ArchivedHudWords(float scale, float offsetX)
    {
        PetDanceMenuWord Word(string text, int x, int y, int width, int height) =>
            new(text, new(offsetX + x * scale, y * scale, width * scale, height * scale), "manual-annotation");
        return
        [
            Word("SORCERY", 158, 1, 83, 19), Word("STONES", 245, 1, 76, 19),
            Word("SCORE", 58, 247, 41, 12), Word("INFO", 385, 247, 24, 12),
            Word("LEVEL", 57, 315, 51, 15)
        ];
    }

    [Theory]
    [InlineData("maxres2.jpg", 82174, true)]
    [InlineData("pc-sorcery-stones.jpg", 83411, false)]
    public async Task ProjectsOneGameplayHudReferenceOntoOtherCaptures(string file, int expected, bool closeVerified)
    {
        var folder = Environment.GetEnvironmentVariable("MAELSTROM_SORCERY_STONES_REPLAY");
        if (string.IsNullOrEmpty(folder)) return;
        var path = Path.Combine(folder, file);
        using var image = new Bitmap(path);
        using var reference = new Bitmap(Path.Combine(folder, "hq2.jpg"));
        var frame = new ModuleVisualFrame(GameExperiments.Digest(path), 100, image.Size,
            new("target", "geometry", "sorcery-board"), "selected-window-capture");
        var words = ArchivedHudWords(1, 0);
        var hud = SorceryStonesVision.MatchGameplayHud(image, frame, reference, words);
        Assert.NotNull(hud);
        if (closeVerified)
            Assert.Equal(W101FairgroundsGame.SorceryStones.Close.ControlId, Assert.Single(hud.Panel.Controls).ControlId);
        else
            Assert.Empty(hud.Panel.Controls);
        Assert.NotNull(hud.GridGuide);
        Assert.Equal(expected, await SorceryStonesVision.ReadScoreAsync(image, hud.ScoreStrip, new PetDanceMenuOcr(), CancellationToken.None));

        using var obscured = new Bitmap(image);
        using (var graphics = Graphics.FromImage(obscured)) graphics.FillRectangle(Brushes.Black, hud.ScoreStrip.Left,
            hud.ScoreStrip.Top - hud.ScoreStrip.Height * 2, hud.ScoreStrip.Width, hud.ScoreStrip.Height * 2);
        Assert.Null(SorceryStonesVision.MatchGameplayHud(obscured, frame with { ImageSha256 = new string('e', 64) }, reference, words));
    }

    [Fact]
    public async Task UsesAnIndependentlyLocatedGameplayPanelWithinALargerCapture()
    {
        var folder = Environment.GetEnvironmentVariable("MAELSTROM_SORCERY_STONES_REPLAY");
        if (string.IsNullOrEmpty(folder)) return;
        using var reference = new Bitmap(Path.Combine(folder, "hq2.jpg"));
        using var gameplay = new Bitmap(Path.Combine(folder, "pc-sorcery-stones.jpg"));
        using var capture = new Bitmap(1280, 720);
        var panel = new Rectangle(380, 150, gameplay.Width, gameplay.Height);
        using (var graphics = Graphics.FromImage(capture))
        {
            graphics.Clear(Color.Black);
            graphics.DrawImageUnscaled(gameplay, panel.Location);
        }
        var frame = new ModuleVisualFrame(new string('c', 64), 100, capture.Size,
            new("target", "geometry", "sorcery-board"), "injected-test-ocr");
        var anchors = ArchivedHudWords(1, 0);
        Assert.Null(SorceryStonesVision.MatchGameplayHud(capture, frame, reference, anchors));
        Assert.Null(SorceryStonesVision.MatchGameplayHud(capture, frame, reference, anchors, new(-1, 150, 480, 360)));
        var hud = SorceryStonesVision.MatchGameplayHud(capture, frame, reference, anchors, panel);
        Assert.NotNull(hud);
        Assert.True(panel.Contains(hud.ScoreStrip));
        Assert.Equal(83411, await SorceryStonesVision.ReadScoreAsync(capture, hud.ScoreStrip, new PetDanceMenuOcr(), CancellationToken.None));
    }

    [Fact]
    public async Task FindsADisplacedPanelWithoutAcceptingAnIsolatedScoreLabel()
    {
        var folder = Environment.GetEnvironmentVariable("MAELSTROM_SORCERY_STONES_REPLAY");
        if (string.IsNullOrEmpty(folder)) return;
        using var reference = new Bitmap(Path.Combine(folder, "hq2.jpg"));
        using var gameplay = new Bitmap(Path.Combine(folder, "pc-sorcery-stones.jpg"));
        using var capture = new Bitmap(1280, 720);
        var hint = new Rectangle(400, 180, gameplay.Width, gameplay.Height);
        var actual = new Point(380, 150);
        var frame = new ModuleVisualFrame(new string('c', 64), 100, capture.Size,
            new("target", "geometry", "sorcery-board"), "injected-test-ocr");
        var anchors = ArchivedHudWords(1, 0);
        using var graphics = Graphics.FromImage(capture);
        graphics.Clear(Color.Black);
        var scoreTarget = new Rectangle(actual.X + 58, actual.Y + 247, 41, 12);
        graphics.DrawImage(reference, scoreTarget, new Rectangle(58, 247, 41, 12), GraphicsUnit.Pixel);
        Assert.Null(SorceryStonesVision.FindGameplayHud(capture, frame, reference, anchors, hint, 36));

        graphics.DrawImageUnscaled(gameplay, actual);
        var playing = frame with { ImageSha256 = new string('d', 64) };
        Assert.Null(SorceryStonesVision.FindGameplayHud(capture, playing, reference, anchors, hint, 12));
        var hud = SorceryStonesVision.FindGameplayHud(capture, playing, reference, anchors, hint, 36);
        Assert.NotNull(hud);
        Assert.Equal(83411, await SorceryStonesVision.ReadScoreAsync(capture, hud.ScoreStrip, new PetDanceMenuOcr(), CancellationToken.None));
    }

    [Fact]
    public async Task SearchesAlternatePanelHintsAndRejectsTwoMatchingBoards()
    {
        var folder = Environment.GetEnvironmentVariable("MAELSTROM_SORCERY_STONES_REPLAY");
        if (string.IsNullOrEmpty(folder)) return;
        using var reference = new Bitmap(Path.Combine(folder, "hq2.jpg"));
        using var gameplay = new Bitmap(Path.Combine(folder, "pc-sorcery-stones.jpg"));
        using var capture = new Bitmap(1280, 720);
        using var graphics = Graphics.FromImage(capture);
        graphics.Clear(Color.Black);
        graphics.DrawImageUnscaled(gameplay, 100, 150);
        var firstHint = new Rectangle(112, 160, gameplay.Width, gameplay.Height);
        var secondHint = firstHint with { X = 700 };
        var wrongScale = new Rectangle(150, 175, 360, 270);
        var words = ArchivedHudWords(1, 0);
        var frame = new ModuleVisualFrame(new string('d', 64), 100, capture.Size,
            new("target", "geometry", "sorcery-board"), "injected-test-ocr");
        SorceryStonesHud? Find(ModuleVisualFrame observed, params Rectangle[] hints) =>
            SorceryStonesVision.FindGameplayHudFromHints(capture, observed, reference, words, hints, 18);

        Assert.Null(Find(frame, wrongScale));
        var single = Assert.IsType<SorceryStonesHud>(Find(frame, wrongScale, firstHint, secondHint));
        Assert.Equal(83411, await SorceryStonesVision.ReadScoreAsync(capture, single.ScoreStrip, new PetDanceMenuOcr(), CancellationToken.None));
        Assert.Null(Find(frame, wrongScale, firstHint, secondHint, wrongScale));

        graphics.DrawImageUnscaled(gameplay, 690, 150);
        var twoBoards = frame with { ImageSha256 = new string('e', 64) };
        Assert.NotNull(Find(twoBoards, secondHint));
        Assert.Null(Find(twoBoards, firstHint, secondHint));
    }

    [Fact]
    public void CenteredCaptureNeedsTheGameplayHudAndIndependentlyVisibleClose()
    {
        var folder = Environment.GetEnvironmentVariable("MAELSTROM_SORCERY_STONES_REPLAY");
        if (string.IsNullOrEmpty(folder)) return;
        var referencePath = Path.Combine(folder, "hq2.jpg");
        Assert.Equal(SorceryStonesVision.ArchivedHudDigest, GameExperiments.Digest(referencePath));
        using var reference = new Bitmap(referencePath);
        using var capture = new Bitmap(2544, 1372);
        using var graphics = Graphics.FromImage(capture);
        graphics.Clear(Color.Black);
        var frame = new ModuleVisualFrame(new string('c', 64), 100, capture.Size,
            new("target", "geometry", "sorcery-capture"), "injected-test-ocr");
        Assert.Null(SorceryStonesVision.FindCenteredGameplayHud(capture, frame, reference));

        graphics.DrawImage(reference, new Rectangle(763, 304, 1018, 763));
        var hud = Assert.IsType<SorceryStonesHud>(SorceryStonesVision.FindCenteredGameplayHud(capture, frame, reference));
        Assert.Equal(W101FairgroundsGame.SorceryStones.Board, hud.Panel.Scene);
        var close = Assert.Single(hud.Panel.Controls);
        Assert.Equal(W101FairgroundsGame.SorceryStones.Close.ControlId, close.ControlId);

        graphics.FillRectangle(Brushes.Black, RectangleF.Inflate(close.Bounds, 8, 8));
        var withoutClose = Assert.IsType<SorceryStonesHud>(SorceryStonesVision.FindCenteredGameplayHud(capture, frame, reference));
        Assert.Empty(withoutClose.Panel.Controls);
    }

    [Fact]
    public void IdentifiesLiveBastionHudAndItsOwnClose()
    {
        var path = Environment.GetEnvironmentVariable("MAELSTROM_SORCERY_BASTION_BOARD");
        if (string.IsNullOrEmpty(path)) return;
        Assert.Equal(SorceryStonesVision.BastionHudDigest, GameExperiments.Digest(path));
        using var reference = new Bitmap(path);
        using var capture = new Bitmap(reference);
        var frame = new ModuleVisualFrame(GameExperiments.Digest(path), 100, reference.Size,
            new("target", "geometry", "sorcery-capture"), "selected-window-capture");
        var hud = Assert.IsType<SorceryStonesHud>(SorceryStonesVision.FindCenteredGameplayHud(capture, frame, reference));
        var close = Assert.Single(hud.Panel.Controls);
        Assert.Equal(W101FairgroundsGame.SorceryStones.Close.ControlId, close.ControlId);
        Assert.InRange(close.Bounds.Left, 1680, 1740);
        Assert.InRange(close.Bounds.Top, 1010, 1060);
        using var graphics = Graphics.FromImage(capture);
        graphics.FillRectangle(Brushes.Black, RectangleF.Inflate(close.Bounds, 8, 8));
        var withoutClose = Assert.IsType<SorceryStonesHud>(SorceryStonesVision.FindCenteredGameplayHud(capture, frame, reference));
        Assert.Empty(withoutClose.Panel.Controls);
    }

    [Fact]
    public async Task ReadsCloseOnRetainedSorceryScoresPanel()
    {
        var path = Environment.GetEnvironmentVariable("MAELSTROM_SORCERY_BASTION_SCORES");
        var board = Environment.GetEnvironmentVariable("MAELSTROM_SORCERY_BASTION_BOARD");
        if (string.IsNullOrEmpty(path) || string.IsNullOrEmpty(board)) return;
        using var image = new Bitmap(path);
        using var reference = new Bitmap(board);
        var frame = new ModuleVisualFrame(GameExperiments.Digest(path), 100, image.Size,
            new("target", "geometry", "sorcery-capture"), "selected-window-capture");
        var view = Assert.IsType<ModuleVisualRecognition>(await W101MenuRecognition.ReadSorceryStonesBoardOrExitAsync(
            image, frame, reference, expectRewards: true, CancellationToken.None));
        var game = W101FairgroundsGame.SorceryStones;
        Assert.Equal(game.Scores, view.Scene);
        var close = Assert.Single(view.Controls);
        Assert.Equal(game.Close.ControlId, close.ControlId);
        Assert.InRange(close.Bounds.Left, 1695, 1730);
        Assert.InRange(close.Bounds.Top, 1000, 1050);
    }

    [Fact]
    public async Task AVisiblePauseBannerWithholdsActiveBoardAndPermitsOneBoundResume()
    {
        var path = Environment.GetEnvironmentVariable("MAELSTROM_SORCERY_BASTION_PAUSE");
        var board = Environment.GetEnvironmentVariable("MAELSTROM_SORCERY_BASTION_BOARD");
        if (string.IsNullOrEmpty(path) || string.IsNullOrEmpty(board)) return;
        using var image = new Bitmap(path);
        using var reference = new Bitmap(board);
        var frame = new ModuleVisualFrame(GameExperiments.Digest(path), 100, image.Size,
            new("target", "geometry", "sorcery-capture"), "selected-window-capture");
        var view = Assert.IsType<ModuleVisualRecognition>(await W101MenuRecognition.ReadSorceryStonesBoardOrExitAsync(
            image, frame, reference, expectRewards: false, CancellationToken.None));
        Assert.Equal(SorceryStonesVision.PausedScene, view.Scene);
        var game = W101FairgroundsGame.SorceryStones;
        Assert.NotNull(W101FairgroundsRuntime.NamedGamePlan(game, W101FairgroundsVisit.ResumeSorcery, view));
        Assert.Null(W101FairgroundsRuntime.NamedGamePlan(game, W101FairgroundsVisit.ResumeSorcery, view with { VisualFacts = [] }));
        var active = Assert.IsType<ModuleVisualRecognition>(await W101MenuRecognition.ReadSorceryStonesBoardOrExitAsync(
            reference, frame with { ImageSha256 = GameExperiments.Digest(board) }, reference, expectRewards: false, CancellationToken.None));
        Assert.Equal(game.Board, active.Scene);
        Assert.Null(W101FairgroundsRuntime.NamedGamePlan(game, W101FairgroundsVisit.ResumeSorcery, active));
    }

    [Fact]
    public async Task OpeningCountdownWithholdsActiveBoardAndResume()
    {
        var path = Environment.GetEnvironmentVariable("MAELSTROM_SORCERY_BASTION_COUNTDOWN");
        var board = Environment.GetEnvironmentVariable("MAELSTROM_SORCERY_BASTION_BOARD");
        if (string.IsNullOrEmpty(path) || string.IsNullOrEmpty(board)) return;
        using var image = new Bitmap(path);
        using var reference = new Bitmap(board);
        var frame = new ModuleVisualFrame(GameExperiments.Digest(path), 100, image.Size,
            new("target", "geometry", "sorcery-capture"), "selected-window-capture");
        var view = Assert.IsType<ModuleVisualRecognition>(await W101MenuRecognition.ReadSorceryStonesBoardOrExitAsync(
            image, frame, reference, expectRewards: false, CancellationToken.None));
        Assert.Equal("sorcery-opening-countdown", view.Reason);
        Assert.Equal("Unknown", view.Scene);
        Assert.Empty(view.Controls);
    }

    [Theory]
    [InlineData("MAELSTROM_SORCERY_BASTION_ACTIVE", "71d0bbcc9fd1a1d3609e0c74dbd7dcb94f065d52cfb49ca03b0bb659f21366cf", 42)]
    [InlineData("MAELSTROM_SORCERY_BASTION_ALTERNATE", "8a127d3a09f87d0311595877f8bf9419c20be9ded684108c32d5d56e8e0a6acb", 35)]
    public async Task ReadsScoreLevelAndRisingStonesOnAnIndependentBastionBoard(string fixture, string digest, int ordinary)
    {
        var path = Environment.GetEnvironmentVariable(fixture);
        var board = Environment.GetEnvironmentVariable("MAELSTROM_SORCERY_BASTION_BOARD");
        if (string.IsNullOrEmpty(path) || string.IsNullOrEmpty(board)) return;
        Assert.Equal(digest, GameExperiments.Digest(path));
        using var image = new Bitmap(path);
        using var reference = new Bitmap(board);
        ModuleVisualFrame Frame(string source) => new(GameExperiments.Digest(source), 100, image.Size,
            new("target", "geometry", "sorcery-capture"), "selected-window-capture");
        var referenceHud = Assert.IsType<SorceryStonesHud>(SorceryStonesVision.FindCenteredGameplayHud(reference, Frame(board), reference));
        var knownLevel = Assert.IsType<SorceryStonesLevelGlyph>(SorceryStonesVision.ReadLevelGlyph(reference, referenceHud.LevelStrip));
        var referenceGrid = Assert.IsType<SorceryStonesVisualGrid>(referenceHud.GridGuide);
        var vision = Assert.IsType<SorceryStonesVision>(SorceryStonesVision.CalibrateBastion(reference, referenceGrid));
        var frame = Frame(path);
        var hud = Assert.IsType<SorceryStonesHud>(SorceryStonesVision.FindCenteredGameplayHud(image, frame, reference));
        Assert.Equal(0, await SorceryStonesVision.ReadScoreAsync(image, hud.ScoreStrip, new PetDanceMenuOcr(), CancellationToken.None));
        var level = Assert.IsType<SorceryStonesLevelGlyph>(SorceryStonesVision.ReadLevelGlyph(image, hud.LevelStrip));
        Assert.Equal(1, SorceryStonesVision.MatchLevelGlyph(level, new Dictionary<int, SorceryStonesLevelGlyph> { [1] = knownLevel }));
        Assert.NotNull(vision.ReadNearPhase(image, Assert.IsType<SorceryStonesVisualGrid>(hud.GridGuide)));
        var read = Assert.IsType<SorceryStonesScoredGrid>(await vision.ReadScoredBoardAsync(image, frame, hud,
            new Dictionary<int, SorceryStonesLevelGlyph> { [1] = knownLevel }, new PetDanceMenuOcr(), CancellationToken.None));
        Assert.Equal(0, read.Score);
        Assert.Equal(1, read.Level);
        Assert.Equal(ordinary, read.Grid.Stones.SelectMany(row => row).Count(stone => stone.IsColored));
        Assert.NotNull(SorceryStonesBoard.Plan(read.Grid.Stones, settled: true));
    }

    [Theory]
    [InlineData("MAELSTROM_SORCERY_BLOCKS_START", "845bbed3eabd1140005e94fe0d52e9fbe7c081cf972e4d9ef41ac4596d00ef67", 100, 0)]
    [InlineData("MAELSTROM_SORCERY_BLOCKS_AFTER", "71bfb512ff614962b9533934bdc0c32a3e32a30df65c66ead40c0b7add5bbf56", 94, 600)]
    [InlineData("MAELSTROM_SORCERY_SCORE_2700", "11db8c88ed1db9002811e854b8bc6567a79d79050c8212db2ee0ba3c7aae08fe", 73, 2700)]
    [InlineData("MAELSTROM_SORCERY_AFTER_SCORE_TRANSITION", "0901e397169238cb586f3e21f5de4649de3acdd2a7e52e0de7ff4042c3190d54", 88, 1200)]
    [InlineData("MAELSTROM_SORCERY_SCORE_2100", "623654aef899d674b355edf109b1a355d49e73d6b29b03892851bd912606c53e", 82, 2100)]
    [InlineData("MAELSTROM_SORCERY_SCORE_HOLDOUT_1200", "c0022a5f3243f494a05b5d3562ba0d9f48122a79f7824bcb6cfe221380644ce8", 88, 1200)]
    [InlineData("MAELSTROM_SORCERY_SCORE_2400", "47aefe77e15778e91b37d9c544a04b61d132da4122a0abd8a363bb3270eff3b6", 79, 2400)]
    public async Task ReadsBlocksRemainingAndScoreOnTheLiveBastionHud(string fixture, string digest, int expected, int score)
    {
        var path = Environment.GetEnvironmentVariable(fixture);
        var board = Environment.GetEnvironmentVariable("MAELSTROM_SORCERY_BASTION_BOARD");
        if (string.IsNullOrEmpty(path) || string.IsNullOrEmpty(board)) return;
        Assert.Equal(digest, GameExperiments.Digest(path));
        using var image = new Bitmap(path);
        using var reference = new Bitmap(board);
        var frame = new ModuleVisualFrame(digest, 100, image.Size, new("target", "geometry", "sorcery-capture"), "selected-window-capture");
        var hud = Assert.IsType<SorceryStonesHud>(SorceryStonesVision.FindCenteredGameplayHud(image, frame, reference));
        Assert.Equal(expected, await SorceryStonesVision.ReadBlocksRemainingAsync(image, hud, new PetDanceMenuOcr(), CancellationToken.None));
        Assert.Equal(score, await SorceryStonesVision.ReadScoreAsync(image, hud.ScoreStrip, new PetDanceMenuOcr(), CancellationToken.None));
        Assert.True(SorceryStonesVision.HasMatchingBastionScoreStrokes(image, score));
        if (score is 2100 or 2700)
            Assert.False(SorceryStonesVision.HasMatchingBastionScoreStrokes(image, score == 2100 ? 2700 : 2100));
        if (score is 1200 or 2400)
            Assert.False(SorceryStonesVision.HasMatchingBastionScoreStrokes(image, score == 1200 ? 1400 : 2200));
        using var graphics = Graphics.FromImage(image);
        graphics.FillRectangle(Brushes.Black, Assert.IsType<Rectangle>(hud.BlocksStrip));
        Assert.Null(await SorceryStonesVision.ReadBlocksRemainingAsync(image, hud, new PetDanceMenuOcr(), CancellationToken.None));
    }

    [Fact]
    public async Task SavedRecoveryBoardRemainsPlayableWithALowerOrHiddenScore()
    {
        var path = Environment.GetEnvironmentVariable("MAELSTROM_SORCERY_SCORE_HOLDOUT_1200");
        var board = Environment.GetEnvironmentVariable("MAELSTROM_SORCERY_BASTION_BOARD");
        if (string.IsNullOrEmpty(path) || string.IsNullOrEmpty(board)) return;
        using var image = new Bitmap(path);
        using var reference = new Bitmap(board);
        var binding = new RoutineBinding("target", "bastion", "recorded-holdout");
        var frame = new ModuleVisualFrame(GameExperiments.Digest(path), 100, image.Size, binding, "selected-window-capture");
        var hud = Assert.IsType<SorceryStonesHud>(SorceryStonesVision.FindCenteredGameplayHud(image, frame, reference));
        var referenceHud = Assert.IsType<SorceryStonesHud>(SorceryStonesVision.FindCenteredGameplayHud(reference,
            frame with { ImageSha256 = GameExperiments.Digest(board) }, reference));
        var guide = Assert.IsType<SorceryStonesVisualGrid>(referenceHud.GridGuide);
        var vision = Assert.IsType<SorceryStonesVision>(SorceryStonesVision.CalibrateBastion(reference, guide));
        var level = Assert.IsType<SorceryStonesLevelGlyph>(SorceryStonesVision.ReadLevelGlyph(reference, referenceHud.LevelStrip));
        var levels = new Dictionary<int, SorceryStonesLevelGlyph> { [1] = level };
        var ocr = new PetDanceMenuOcr();
        var settled = Assert.IsType<SorceryStonesScoredGrid>(await vision.ReadScoredBoardAsync(image, frame,
            hud, levels, ocr, CancellationToken.None));
        Assert.Equal(1200, settled.Score);

        using (var graphics = Graphics.FromImage(image)) graphics.FillRectangle(Brushes.Black, hud.ScoreStrip);
        var missing = Assert.IsType<SorceryStonesScoredGrid>(await vision.ReadScoredBoardAsync(image, frame,
            hud, levels, ocr, CancellationToken.None, scoreOptional: true));
        Assert.Null(missing.Score);

        // Rehearse the decision boundary using the recorded board and simulated
        // subsequent observations. Dispatch still needs real fresh frames.
        SorceryStonesScoredGrid At(SorceryStonesScoredGrid value, double stamp, char hash) =>
            value with { Grid = value.Grid with { Frame = frame with { CapturedMs = stamp, ImageSha256 = new(hash, 64) } } };
        var provisional = settled with { Score = 1400 };
        var recent = At(settled, 160, 'b');
        var plan = Assert.IsType<SorceryStonesSwapEvidence>(SorceryStonesSwapGate.Propose(provisional.Grid, recent.Grid, 170));
        Assert.Null(SorceryStonesSwapGate.RefreshProposal(plan, recent with { Score = 1400 }, At(settled, 220, 'c'), 230));
        Assert.NotNull(SorceryStonesSwapGate.RefreshProposal(plan, recent with { Score = 1400 }, At(settled, 220, 'c'), 230, scoreOptional: true));
        Assert.NotNull(SorceryStonesSwapGate.RefreshProposal(plan, recent, At(missing, 220, 'c'), 230, scoreOptional: true));
    }

    [Fact]
    public async Task FreshPairAcquisitionCanUseTheMeasuredCadenceAfterARecordedScoreTransition()
    {
        var path = Environment.GetEnvironmentVariable("MAELSTROM_SORCERY_AFTER_SCORE_TRANSITION");
        var board = Environment.GetEnvironmentVariable("MAELSTROM_SORCERY_BASTION_BOARD");
        if (string.IsNullOrEmpty(path) || string.IsNullOrEmpty(board)) return;
        using var image = new Bitmap(path);
        using var reference = new Bitmap(board);
        ModuleVisualFrame Frame(string source) => new(GameExperiments.Digest(source), 100, reference.Size,
            new("target", "geometry", "sorcery-capture"), "selected-window-capture");
        var referenceHud = Assert.IsType<SorceryStonesHud>(SorceryStonesVision.FindCenteredGameplayHud(reference, Frame(board), reference));
        var glyph = Assert.IsType<SorceryStonesLevelGlyph>(SorceryStonesVision.ReadLevelGlyph(reference, referenceHud.LevelStrip));
        var frame = Frame(path) with { CapturedMs = 21900 };
        var hud = Assert.IsType<SorceryStonesHud>(SorceryStonesVision.FindCenteredGameplayHud(image, frame, reference));
        var guide = Assert.IsType<SorceryStonesVisualGrid>(hud.GridGuide);
        var vision = Assert.IsType<SorceryStonesVision>(SorceryStonesVision.CalibrateBastion(reference, guide));
        var read = Assert.IsType<SorceryStonesScoredGrid>(await vision.ReadScoredBoardAsync(image, frame, hud,
            new Dictionary<int, SorceryStonesLevelGlyph> { [1] = glyph }, new PetDanceMenuOcr(), CancellationToken.None));
        Assert.Equal(1200, read.Score);
        var previous = read with { Grid = read.Grid with { Frame = frame with { CapturedMs = 21650, ImageSha256 = new('b', 64) } } };
        Assert.Null(SorceryStonesSwapGate.Propose(previous.Grid, read.Grid, 21950));
        var proposal = Assert.IsType<SorceryStonesSwapEvidence>(SorceryStonesSwapGate.Propose(previous.Grid,
            read.Grid, 21950, SorceryStonesSwapGate.MaximumRefreshIntervalMs));
        Assert.Equal((13, 5), (proposal.Move.Row, proposal.Move.LeftColumn));
        Assert.Equal(25950, SorceryStonesSwapGate.ExtendSearchAfterScoreChange(previous, read, 900, 21950, 22000, 27000));
        Assert.Equal(22000, SorceryStonesSwapGate.ExtendSearchAfterScoreChange(previous with { Score = 900 }, read, 900, 21950, 22000, 27000));
        Assert.Equal(22000, SorceryStonesSwapGate.ExtendSearchAfterScoreChange(previous, read, 900, 22500, 22000, 27000));
        Assert.Equal(25000, SorceryStonesSwapGate.ExtendSearchAfterScoreChange(previous, read, 900, 21950, 22000, 25000));
    }

    [Fact]
    public async Task ReadsASettledLateRiseBeyondTheOpeningSearch()
    {
        var path = Environment.GetEnvironmentVariable("MAELSTROM_SORCERY_BASTION_LATE_RISE");
        var board = Environment.GetEnvironmentVariable("MAELSTROM_SORCERY_BASTION_BOARD");
        if (string.IsNullOrEmpty(path) || string.IsNullOrEmpty(board)) return;
        Assert.Equal("da4c692aa163762b19bdbe245988af5b69c5d9f9e92bdf6879278321242bd9c3", GameExperiments.Digest(path));
        using var image = new Bitmap(path);
        using var reference = new Bitmap(board);
        ModuleVisualFrame Frame(string source) => new(GameExperiments.Digest(source), 100, reference.Size,
            new("target", "geometry", "sorcery-capture"), "selected-window-capture");
        var referenceHud = Assert.IsType<SorceryStonesHud>(SorceryStonesVision.FindCenteredGameplayHud(reference, Frame(board), reference));
        var knownLevel = Assert.IsType<SorceryStonesLevelGlyph>(SorceryStonesVision.ReadLevelGlyph(reference, referenceHud.LevelStrip));
        var frame = Frame(path);
        var hud = Assert.IsType<SorceryStonesHud>(SorceryStonesVision.FindCenteredGameplayHud(image, frame, reference));
        var guide = Assert.IsType<SorceryStonesVisualGrid>(hud.GridGuide);
        var vision = Assert.IsType<SorceryStonesVision>(SorceryStonesVision.CalibrateBastion(reference, guide));
        Assert.Null(vision.ReadNearPhase(image, guide));
        var read = Assert.IsType<SorceryStonesScoredGrid>(await vision.ReadScoredBoardAsync(image, frame, hud,
            new Dictionary<int, SorceryStonesLevelGlyph> { [1] = knownLevel }, new PetDanceMenuOcr(), CancellationToken.None));
        Assert.Equal(300, read.Score);
        Assert.Equal(1, read.Level);
        Assert.InRange(read.Grid.Grid.TopLeft.Y, 401, 407);
        var cells = read.Grid.Stones.SelectMany(row => row).ToArray();
        Assert.Equal(39, cells.Count(stone => stone.IsColored));
        Assert.Equal(59, cells.Count(stone => stone.State == SorceryStoneState.Empty));
        Assert.Null(SorceryStonesBoard.Plan(read.Grid.Stones, settled: true));
    }

    [Theory]
    [InlineData("MAELSTROM_SORCERY_INSTRUCTIONS_REPLAY")]
    [InlineData("MAELSTROM_SORCERY_INSTRUCTIONS_HOLDOUT")]
    public async Task ReadsPlayAppearanceAndOnlyTheCloseControlFromRecordedInstructions(string fixture)
    {
        var path = Environment.GetEnvironmentVariable(fixture);
        if (string.IsNullOrEmpty(path)) return;
        using var image = new Bitmap(path);
        var game = W101FairgroundsGame.SorceryStones;
        var frame = new ModuleVisualFrame(GameExperiments.Digest(path), 100, image.Size,
            new("target", "geometry", "sorcery-instructions"), "saved-ocr");
        var panel = Assert.IsType<ModuleVisualRecognition>(
            await W101MenuRecognition.ReadSorceryStonesInstructionsAsync(image, frame, CancellationToken.None));
        Assert.Equal(game.Instructions, panel.Scene);
        Assert.Contains(SorceryStonesVision.PlayAppearanceFact, panel.VisualFacts);
        var close = Assert.Single(panel.Controls);
        Assert.Equal(game.Close.ControlId, close.ControlId);
        Assert.InRange(close.Bounds.Left, image.Width * .66f, image.Width * .69f);
        Assert.InRange(close.Bounds.Top, image.Height * .73f, image.Height * .79f);
        var withPlay = Assert.IsType<ModuleVisualRecognition>(
            await W101MenuRecognition.ReadSorceryStonesInstructionsAsync(image, frame, CancellationToken.None, includePlayControl: true));
        var play = Assert.Single(withPlay.Controls, control => control.ControlId == game.Play.ControlId);
        Assert.InRange(play.Bounds.Left, image.Width * .45f, image.Width * .54f);
        Assert.False(play.Bounds.IntersectsWith(close.Bounds));

        using var occluded = new Bitmap(image);
        using (var graphics = Graphics.FromImage(occluded))
            graphics.FillRectangle(Brushes.Black, RectangleF.Inflate(close.Bounds, 3, 3));
        var withoutClose = Assert.IsType<ModuleVisualRecognition>(
            await W101MenuRecognition.ReadSorceryStonesInstructionsAsync(occluded, frame, CancellationToken.None, includePlayControl: true));
        Assert.Empty(withoutClose.Controls);
        Assert.Contains(SorceryStonesVision.PlayAppearanceFact, withoutClose.VisualFacts);

        using var noPlay = new Bitmap(image);
        var footer = W101MenuRecognition.FairgroundsInstructionsRegions(image.Size).Footer;
        using (var graphics = Graphics.FromImage(noPlay))
            graphics.FillRectangle(Brushes.Black, Rectangle.FromLTRB(footer.Left, footer.Top, image.Width * 54 / 100, footer.Bottom));
        var withoutPlay = Assert.IsType<ModuleVisualRecognition>(
            await W101MenuRecognition.ReadSorceryStonesInstructionsAsync(noPlay, frame, CancellationToken.None, includePlayControl: true));
        Assert.DoesNotContain(SorceryStonesVision.PlayAppearanceFact, withoutPlay.VisualFacts);
        Assert.Equal(close.ControlId, Assert.Single(withoutPlay.Controls).ControlId);
    }

    [Fact]
    public void ReadsOnlyAnEightDigitScoreOnOneUnambiguousRow()
    {
        var strip = new Rectangle(10, 25, 120, 22);
        PetDanceMenuWord[] full = [new("00082174", new(16, 28, 103, 15))];
        PetDanceMenuWord[] split = [new("74", new(94, 29, 25, 15)), new("000821", new(16, 28, 76, 15))];

        Assert.Equal(82174, SorceryStonesVision.ParseScore(strip, full));
        Assert.Equal(82174, SorceryStonesVision.ParseScore(strip, split));
        Assert.Null(SorceryStonesVision.ParseScore(strip, [full[0], full[0] with { Text = "00083411" }]));
        Assert.Null(SorceryStonesVision.ParseScore(strip, [full[0] with { Text = "OO082174" }]));
        Assert.Null(SorceryStonesVision.ParseScore(strip, [full[0] with { Text = "0082174" }]));
        Assert.Null(SorceryStonesVision.ParseScore(strip, [split[0] with { Bounds = new(94, 33, 25, 14) }, split[1]]));
        Assert.Null(SorceryStonesVision.ParseScore(strip, [split[0] with { Bounds = new(90, 29, 25, 15) }, split[1]]));
    }

    [Theory]
    [InlineData("hq2.jpg", 1, 0, 82174)]
    [InlineData("maxres2.jpg", 2, 160, 82174)]
    [InlineData("pc-sorcery-stones.jpg", 1, 0, 83411)]
    public async Task ReplaysNativeOcrOnTheArchivedScoreDisplay(string file, int scale, int offsetX, int expected)
    {
        var folder = Environment.GetEnvironmentVariable("MAELSTROM_SORCERY_STONES_REPLAY");
        if (string.IsNullOrEmpty(folder)) return;
        var path = Path.Combine(folder, file);
        using var image = new Bitmap(path);
        var hash = Convert.ToHexString(System.Security.Cryptography.SHA256.HashData(File.ReadAllBytes(path)));
        var frame = new ModuleVisualFrame(hash, 100, image.Size,
            new("target", "geometry", "fairgrounds"), "manual-annotation");
        var hud = Assert.IsType<SorceryStonesHud>(SorceryStonesVision.RecognizeBoard(image, frame, ArchivedHudWords(scale, offsetX)));
        var ocr = new PetDanceMenuOcr();
        Assert.Equal(expected, await SorceryStonesVision.ReadScoreAsync(image, hud.ScoreStrip, ocr, CancellationToken.None));
    }

    [Theory]
    [InlineData("maxres2.jpg", 2, 160)]
    [InlineData("pc-sorcery-stones.jpg", 1, 0)]
    public void ReadsAKnownLevelGlyphAndRejectsAmbiguousAndCoveredReadings(string file, int scale, int offsetX)
    {
        var folder = Environment.GetEnvironmentVariable("MAELSTROM_SORCERY_STONES_REPLAY");
        if (string.IsNullOrEmpty(folder)) return;
        using var reference = new Bitmap(Path.Combine(folder, "hq2.jpg"));
        using var image = new Bitmap(Path.Combine(folder, file));
        ModuleVisualFrame Frame(Bitmap bitmap) => new(new string('b', 64), 100, bitmap.Size,
            new("target", "geometry", "fairgrounds"), "manual-annotation");
        var referenceHud = Assert.IsType<SorceryStonesHud>(SorceryStonesVision.RecognizeBoard(reference, Frame(reference), ArchivedHudWords(1, 0)));
        var known = Assert.IsType<SorceryStonesLevelGlyph>(SorceryStonesVision.ReadLevelGlyph(reference, referenceHud.LevelStrip));
        var hud = Assert.IsType<SorceryStonesHud>(SorceryStonesVision.RecognizeBoard(image, Frame(image), ArchivedHudWords(scale, offsetX)));
        var seen = Assert.IsType<SorceryStonesLevelGlyph>(SorceryStonesVision.ReadLevelGlyph(image, hud.LevelStrip));
        var references = new Dictionary<int, SorceryStonesLevelGlyph> { [4] = known };
        Assert.Equal(4, SorceryStonesVision.MatchLevelGlyph(seen, references));
        references[9] = known;
        Assert.Null(SorceryStonesVision.MatchLevelGlyph(seen, references));
        Assert.Null(SorceryStonesVision.MatchLevelGlyph(seen with { Ink = seen.Ink.Select(pixel => !pixel).ToArray() }, references));

        using var obscured = new Bitmap(image);
        using (var graphics = Graphics.FromImage(obscured)) graphics.FillRectangle(Brushes.Black, hud.LevelStrip);
        Assert.Null(SorceryStonesVision.ReadLevelGlyph(obscured, hud.LevelStrip));
    }

    [Fact]
    public void PlacesTheProposedCursorAtTheLatestObservedPair()
    {
        var earlier = Observation(100, 100);
        var latest = Observation(160, 97);
        var evidence = SorceryStonesSwapGate.Propose(earlier, latest, 190);
        Assert.NotNull(evidence);
        Assert.Equal((0, 2), (evidence.Move.Row, evidence.Move.LeftColumn));
        Assert.Equal(new PointF(200, 97), evidence.PairCenter);
        Assert.Equal(latest.Frame, evidence.Frame);
    }

    [Theory]
    [InlineData("valid")]
    [InlineData("recorded-cadence")]
    [InlineData("refresh-window-expired")]
    [InlineData("same-pixels")]
    [InlineData("unknown-score")]
    [InlineData("changed-score")]
    [InlineData("changed-level")]
    [InlineData("changed-board")]
    [InlineData("large-rise")]
    [InlineData("other-context")]
    [InlineData("stale")]
    [InlineData("edited-plan")]
    public void RefreshesOnlyTheSameScoredPairBeforeDispatch(string scenario)
    {
        var initial = Observation(100, 100);
        var basis = Observation(160, 97);
        var refreshTime = scenario switch { "recorded-cadence" => 410, "refresh-window-expired" => 511, _ => 230 };
        var newer = Observation(refreshTime, scenario == "large-rise" ? 85 : 94);
        newer = newer with
        {
            Frame = newer.Frame with { ImageSha256 = scenario == "same-pixels" ? basis.Frame.ImageSha256 : new('c', 64) },
            Stones = scenario == "changed-board" ? Board("1211", "2343") : newer.Stones
        };
        if (scenario == "other-context") newer = newer with
        {
            Frame = newer.Frame with { Binding = newer.Frame.Binding with { ContextId = "different-visit" } }
        };

        var plan = Assert.IsType<SorceryStonesSwapEvidence>(SorceryStonesSwapGate.Propose(initial, basis, 190));
        if (scenario == "edited-plan") plan = plan with { PairCenter = new(200, 75) };
        var freshScore = scenario == "changed-score" ? 99 : scenario == "unknown-score" ? (int?)null : 82;
        var freshLevel = scenario == "changed-level" ? 5 : 4;
        var refresh = SorceryStonesSwapGate.RefreshProposal(plan, new(basis, 82, 4), new(newer, freshScore, freshLevel),
            scenario == "stale" ? 540 : refreshTime + 20);

        if (scenario is "valid" or "recorded-cadence")
        {
            Assert.NotNull(refresh);
            Assert.Equal(new PointF(200, 94), refresh.PairCenter);
            Assert.Equal(newer.Frame, refresh.Frame);
        }
        else Assert.Null(refresh);
    }

    [Theory]
    [InlineData("qualifying")]
    [InlineData("refreshed-qualifying")]
    [InlineData("delayed-settle")]
    [InlineData("delayed-settle-window-expired")]
    [InlineData("late-cascade-settle")]
    [InlineData("late-cascade-window-expired")]
    [InlineData("unrelated-blocker")]
    [InlineData("moved-blocker")]
    [InlineData("removed-blocker")]
    [InlineData("blocker-in-cleared-column")]
    [InlineData("score-only")]
    [InlineData("board-only")]
    [InlineData("score-missing")]
    [InlineData("progress-without-score")]
    [InlineData("progress-with-disagreed-score")]
    [InlineData("unknown-score-unchanged-board")]
    [InlineData("unknown-score-unreleased-input")]
    [InlineData("level-changed")]
    [InlineData("wrong-proposal")]
    [InlineData("wrong-action")]
    [InlineData("not-accepted")]
    [InlineData("unreleased")]
    [InlineData("before-release")]
    [InlineData("late-dispatch")]
    [InlineData("outside-window")]
    [InlineData("stale-observation")]
    [InlineData("same-image")]
    [InlineData("new-context")]
    [InlineData("rise-jump")]
    [InlineData("new-row")]
    [InlineData("clearing-effects")]
    [InlineData("unsupported-column")]
    [InlineData("changed-matched-cells")]
    [InlineData("wrong-cursor-center")]
    [InlineData("confirmation-reuses-image")]
    [InlineData("confirmation-reuses-baseline")]
    [InlineData("confirmation-too-soon")]
    [InlineData("confirmation-too-late")]
    [InlineData("confirmation-live-cadence")]
    [InlineData("confirmation-outside-live-cadence")]
    [InlineData("confirmation-outside-receipt-window")]
    [InlineData("confirmation-score-changed")]
    [InlineData("confirmation-level-changed")]
    [InlineData("confirmation-board-changed")]
    [InlineData("confirmation-rise-jump")]
    public void VerifiesOnlyAnOwnedScoringClearWithTheExpectedSurvivors(string scenario)
    {
        var first = Observation(100, 100);
        var unrelatedBlocker = scenario is "unrelated-blocker" or "moved-blocker" or "removed-blocker";
        var baseline = Observation(160, 97) with
        {
            Grid = first.Grid with { TopLeft = new(100, 97), Rows = 3, Columns = unrelatedBlocker ? 5 : 4 },
            Stones = unrelatedBlocker ? Board("23430", "11210", "3454#")
                : scenario == "blocker-in-cleared-column" ? Board("2343", "1121", "#454")
                : Board("2343", "1121", "3454")
        };
        first = baseline with { Frame = first.Frame, Grid = baseline.Grid with { TopLeft = new(100, 100) } };
        var proposed = Assert.IsType<SorceryStonesSwapEvidence>(SorceryStonesSwapGate.Propose(first, baseline, 170));
        Assert.Equal((1, 2), (proposed.Move.Row, proposed.Move.LeftColumn));
        if (scenario == "refreshed-qualifying")
        {
            var fresh = baseline with
            {
                Frame = baseline.Frame with { CapturedMs = 198, ImageSha256 = new('e', 64) },
                Grid = baseline.Grid with { TopLeft = new(100, 95) }
            };
            proposed = Assert.IsType<SorceryStonesSwapEvidence>(SorceryStonesSwapGate.RefreshProposal(proposed,
                new(baseline, 82, 4), new(fresh, 82, 4), 205));
            baseline = fresh;
        }
        var expectedId = "swap-1";
        var receipt = new RoutineReceipt(expectedId, SorceryStonesSwapGate.SwapActionId,
            scenario == "refreshed-qualifying" ? 210 : 180, true, true);
        var before = new SorceryStonesScoredGrid(baseline, 82, 4);
        var outcome = baseline with
        {
            Frame = baseline.Frame with { CapturedMs = receipt.TimeMs + 50, ImageSha256 = new string('c', 64) },
            Grid = baseline.Grid with { TopLeft = new(100, 94) },
            Stones = unrelatedBlocker ? Board("00030", "23420", "3454#")
                : scenario == "blocker-in-cleared-column" ? Board("0003", "2342", "#454")
                : Board("0003", "2342", "3454")
        };
        int? score = 95;
        int? level = 4;
        double? now = null;
        var allowsDelayedSettle = scenario is "delayed-settle" or "delayed-settle-window-expired";

        switch (scenario)
        {
            case "moved-blocker": outcome = outcome with { Stones = Board("00030", "2342#", "34540") }; break;
            case "removed-blocker": outcome = outcome with { Stones = Board("00030", "23420", "34540") }; break;
            case "score-only": outcome = outcome with { Stones = baseline.Stones }; break;
            case "board-only": score = before.Score; break;
            case "score-missing":
            case "progress-without-score":
            case "unknown-score-unchanged-board":
            case "unknown-score-unreleased-input":
                score = null;
                if (scenario == "unknown-score-unchanged-board") outcome = outcome with { Stones = baseline.Stones };
                if (scenario == "unknown-score-unreleased-input") receipt = receipt with { InputReleased = false };
                break;
            case "level-changed": level++; break;
            case "wrong-proposal": receipt = receipt with { ProposalId = "different-swap" }; break;
            case "wrong-action": receipt = receipt with { ActionId = "interact" }; break;
            case "not-accepted": receipt = receipt with { Accepted = false }; break;
            case "unreleased": receipt = receipt with { InputReleased = false }; break;
            case "before-release": receipt = receipt with { TimeMs = 235 }; break;
            case "late-dispatch":
                receipt = receipt with { TimeMs = 470 };
                outcome = outcome with { Frame = outcome.Frame with { CapturedMs = 480 } };
                break;
            case "delayed-settle":
            case "delayed-settle-window-expired":
                var settleDelay = scenario == "delayed-settle" ? 1800 : SorceryStonesSwapGate.OpeningOutcomeWindowMs;
                outcome = outcome with { Frame = outcome.Frame with { CapturedMs = receipt.TimeMs + settleDelay } };
                break;
            case "late-cascade-settle":
            case "late-cascade-window-expired":
                var cascadeDelay = scenario == "late-cascade-settle" ? 3700 : SorceryStonesSwapGate.MaximumOutcomeWindowMs;
                outcome = outcome with { Frame = outcome.Frame with { CapturedMs = receipt.TimeMs + cascadeDelay } };
                break;
            case "outside-window":
                outcome = outcome with { Frame = outcome.Frame with { CapturedMs = 1500 } };
                break;
            case "stale-observation": now = 600; break;
            case "same-image": outcome = outcome with { Frame = outcome.Frame with { ImageSha256 = baseline.Frame.ImageSha256 } }; break;
            case "new-context":
                outcome = outcome with { Frame = outcome.Frame with { Binding = outcome.Frame.Binding with { ContextId = "other" } } };
                break;
            case "rise-jump": outcome = outcome with { Grid = outcome.Grid with { TopLeft = new(100, 76) } }; break;
            case "new-row": outcome = outcome with { Stones = Board("5123", "2342", "3454") }; break;
            case "clearing-effects": outcome = outcome with { Stones = Board("~003", "2342", "3454") }; break;
            case "unsupported-column": outcome = outcome with { Stones = Board("2003", "0342", "3454") }; break;
            case "changed-matched-cells":
                proposed = proposed with { Move = proposed.Move with { Matches = [(1, 0), (1, 1), (1, 3)] } };
                break;
            case "wrong-cursor-center": proposed = proposed with { PairCenter = proposed.PairCenter + new SizeF(40, 0) }; break;
            case "confirmation-outside-receipt-window":
                outcome = outcome with { Frame = outcome.Frame with { CapturedMs = 1400 } };
                break;
        }
        var followUp = outcome with { Frame = outcome.Frame with { CapturedMs = outcome.Frame.CapturedMs + 55, ImageSha256 = new string('d', 64) } };
        int? confirmedScore = score;
        int? confirmedLevel = level;
        switch (scenario)
        {
            case "confirmation-reuses-image":
                followUp = followUp with { Frame = followUp.Frame with { ImageSha256 = outcome.Frame.ImageSha256.ToUpperInvariant() } };
                break;
            case "confirmation-reuses-baseline":
                followUp = followUp with { Frame = followUp.Frame with { ImageSha256 = baseline.Frame.ImageSha256 } };
                break;
            case "confirmation-too-soon": followUp = followUp with { Frame = followUp.Frame with { CapturedMs = 255 } }; break;
            case "confirmation-too-late": followUp = followUp with { Frame = followUp.Frame with { CapturedMs = 431 } }; break;
            case "confirmation-live-cadence": followUp = followUp with { Frame = followUp.Frame with { CapturedMs = 480 } }; break;
            case "confirmation-outside-live-cadence": followUp = followUp with { Frame = followUp.Frame with { CapturedMs = 581 } }; break;
            case "confirmation-score-changed": confirmedScore++; break;
            case "progress-with-disagreed-score": confirmedScore = 76; break;
            case "confirmation-level-changed": confirmedLevel++; break;
            case "confirmation-board-changed": followUp = followUp with { Stones = Board("5003", "2342", "3454") }; break;
            case "confirmation-rise-jump": followUp = followUp with { Grid = followUp.Grid with { TopLeft = new(100, 87) } }; break;
        }
        var confirmation = new SorceryStonesScoredGrid(followUp, confirmedScore, confirmedLevel);
        var changed = new SorceryStonesScoredGrid(outcome, score, level);
        var checkedAt = now ?? followUp.Frame.CapturedMs + 20;
        var result = scenario switch
        {
            "confirmation-live-cadence" or "confirmation-outside-live-cadence" => SorceryStonesSwapGate.Verify(
                proposed, expectedId, receipt, before, changed, confirmation, checkedAt,
                confirmationIntervalMs: SorceryStonesSwapGate.MaximumRefreshIntervalMs),
            "late-cascade-settle" or "late-cascade-window-expired" => SorceryStonesSwapGate.Verify(
                proposed, expectedId, receipt, before, changed, confirmation, checkedAt, SorceryStonesSwapGate.MaximumOutcomeWindowMs),
            _ when allowsDelayedSettle => SorceryStonesSwapGate.Verify(
                proposed, expectedId, receipt, before, changed, confirmation, checkedAt, SorceryStonesSwapGate.OpeningOutcomeWindowMs),
            _ => SorceryStonesSwapGate.Verify(proposed, expectedId, receipt, before, changed, confirmation, checkedAt,
                scoreOptional: scenario is "progress-without-score" or "progress-with-disagreed-score" or
                    "unknown-score-unchanged-board" or "unknown-score-unreleased-input")
        };
        if (scenario is "progress-without-score" or "progress-with-disagreed-score")
        {
            var verified = Assert.IsType<SorceryStonesSwapOutcome>(result);
            Assert.Null(verified.BeforeScore);
            Assert.Null(verified.AfterScore);
            Assert.Equal(1, verified.ClearWaves);
        }
        else if (scenario is "qualifying" or "refreshed-qualifying" or "unrelated-blocker" or "delayed-settle" or
            "confirmation-live-cadence" or "late-cascade-settle")
        {
            var verified = Assert.IsType<SorceryStonesSwapOutcome>(result);
            Assert.Equal((expectedId, 82, 95, outcome.Frame.CapturedMs - receipt.TimeMs, outcome.Frame, followUp.Frame),
                (verified.ProposalId, verified.BeforeScore, verified.AfterScore, verified.ReleaseToObservationMs, verified.Frame, verified.ConfirmationFrame));
            Assert.Equal(1, verified.ClearWaves);
        }
        else Assert.Null(result);
    }

    [Theory]
    [InlineData("settled")]
    [InlineData("first-wave")]
    [InlineData("second-wave")]
    [InlineData("extra-stone")]
    [InlineData("wrong-color")]
    public void VerifiesAnOrdinaryCascadeOnlyAfterTheExactFinalBoardSettles(string scenario)
    {
        var baseline = Observation(160, 97);
        baseline = baseline with
        {
            Grid = baseline.Grid with { Rows = 5, Columns = 5 },
            Stones = Board("13231", "23134", "41124", "12343", "41142")
        };
        var earlier = baseline with
        {
            Frame = baseline.Frame with { CapturedMs = 100, ImageSha256 = new('a', 64) },
            Grid = baseline.Grid with { TopLeft = new(100, 100) }
        };
        var proposal = Assert.IsType<SorceryStonesSwapEvidence>(SorceryStonesSwapGate.Propose(earlier, baseline, 170));
        Assert.Equal((2, 3), (proposal.Move.Row, proposal.Move.LeftColumn));
        var receipt = new RoutineReceipt("cascade-1", SorceryStonesSwapGate.SwapActionId, 180, true, true);
        var after = baseline with
        {
            Frame = baseline.Frame with { CapturedMs = 490, ImageSha256 = new('c', 64) },
            Grid = baseline.Grid with { TopLeft = new(100, 94) },
            Stones = scenario switch
            {
                "first-wave" => Board("13201", "23104", "41102", "12333", "41132"),
                "second-wave" => Board("13000", "23201", "41104", "12102", "41132"),
                "extra-stone" => Board("13000", "23001", "41404", "12002", "41232"),
                "wrong-color" => Board("13000", "23001", "41004", "12002", "41432"),
                _ => Board("13000", "23001", "41004", "12002", "41232")
            }
        };
        var confirmed = after with
        {
            Frame = after.Frame with { CapturedMs = 552, ImageSha256 = new('d', 64) },
            Grid = after.Grid with { TopLeft = new(100, 92) }
        };

        var outcome = SorceryStonesSwapGate.Verify(proposal, receipt.ProposalId, receipt,
            new(baseline, 82, 4), new(after, 130, 4), new(confirmed, 130, 4), 560);

        if (scenario == "settled")
        {
            var verified = Assert.IsType<SorceryStonesSwapOutcome>(outcome);
            Assert.Equal(3, verified.ClearWaves);
            Assert.Equal(310, verified.ReleaseToObservationMs);
        }
        else Assert.Null(outcome);
        Assert.Equal(Board("13231", "23134", "41124", "12343", "41142").SelectMany(row => row),
            baseline.Stones.SelectMany(row => row));
    }

    [Theory]
    [InlineData("duplicate")]
    [InlineData("retimestamped-image")]
    [InlineData("stale")]
    [InlineData("future")]
    [InlineData("other-window")]
    [InlineData("changed-grid")]
    [InlineData("changed-board")]
    [InlineData("unknown-tile")]
    [InlineData("floating-tile")]
    [InlineData("rise-jump")]
    [InlineData("downward")]
    [InlineData("unbound-image")]
    public void HoldsOnAmbiguousOrStaleRisingBoardEvidence(string scenario)
    {
        var earlier = Observation(100, 100);
        var latest = Observation(160, 97);
        double now = 190;
        switch (scenario)
        {
            case "duplicate": latest = earlier; break;
            case "retimestamped-image":
                latest = latest with { Frame = latest.Frame with { ImageSha256 = earlier.Frame.ImageSha256.ToUpperInvariant() } };
                break;
            case "stale": now = 470; break;
            case "future": now = 150; break;
            case "other-window": latest = latest with { Frame = latest.Frame with { Binding = latest.Frame.Binding with { TargetId = "other" } } }; break;
            case "changed-grid": latest = latest with { Grid = latest.Grid with { TopLeft = new(102, 97) } }; break;
            case "changed-board": latest = latest with { Stones = Board("1211", "2343") }; break;
            case "unknown-tile":
                earlier = earlier with { Stones = Board("112?", "2343") };
                latest = latest with { Stones = Board("112?", "2343") };
                break;
            case "floating-tile":
                earlier = earlier with { Stones = Board("1121", "2303") };
                latest = latest with { Stones = Board("1121", "2303") };
                break;
            case "rise-jump": latest = Observation(160, 91); break;
            case "downward": latest = Observation(160, 103); break;
            case "unbound-image": latest = latest with { Frame = latest.Frame with { ImageSha256 = "" } }; break;
        }
        Assert.Null(SorceryStonesSwapGate.Propose(earlier, latest, now));
    }

    [Theory]
    [InlineData("qualified")]
    [InlineData("without-calibration")]
    [InlineData("wrong-survivor")]
    [InlineData("partial-row")]
    [InlineData("no-phase-wrap")]
    public void VerifiesOneObservedRowArrivalDuringAnOrdinaryClear(string scenario)
    {
        var geometry = new Size(2544, 1372);
        var binding = new RoutineBinding("w101", "2544x1372", "row-wrap-replay");
        var grid = new SorceryStonesVisualGrid(geometry, new(1130, 402.65f), new(46.7f, 46.7f), 14, 7);
        var before = Board([.. Enumerable.Repeat("0000000", 9), "0000035", "0032212", "0012451", "2326335", "5533414"]);
        var settled = Board([.. Enumerable.Repeat("0000000", 8), "0000005", "0030031", "0012451", "2326335", "5533414", "4232456"]);
        if (scenario == "wrong-survivor") settled[9][0] = new(SorceryStoneState.Ordinary, 1);
        if (scenario == "partial-row") settled[^1][0] = new(SorceryStoneState.Unknown);

        SorceryStonesGridObservation Read(double time, char digest, float y, SorceryStone[][] stones) =>
            new(new(new(digest, 64), time, geometry, binding, "manual-annotation"), grid with { TopLeft = new(1130, y) }, stones);

        var basis = Read(100, 'b', 402.65f, before);
        var proposal = Assert.IsType<SorceryStonesSwapEvidence>(SorceryStonesSwapGate.Propose(Read(50, 'a', 405.56875f, before), basis, 110));
        Assert.Equal((10, 5), (proposal.Move.Row, proposal.Move.LeftColumn));
        var afterY = scenario == "no-phase-wrap" ? 399.73f : 437.675f;
        var after = Read(1390, 'c', afterY, settled);
        var confirmation = Read(1440, 'd', afterY, settled);
        var receipt = new RoutineReceipt("swap", SorceryStonesSwapGate.SwapActionId, 120, true, true);
        var outcome = SorceryStonesSwapGate.Verify(proposal, "swap", receipt, new(basis, 1200, 1), new(after, 1500, 1),
            new(confirmation, 1500, 1), 1450, SorceryStonesSwapGate.OpeningOutcomeWindowMs,
            allowIncomingRow: scenario != "without-calibration");
        if (scenario == "qualified") Assert.Equal(1, Assert.IsType<SorceryStonesSwapOutcome>(outcome).IncomingRows);
        else Assert.Null(outcome);
    }

    [Theory]
    [InlineData(245, true)]
    [InlineData(401, false)]
    [InlineData(99, false)]
    [InlineData(101, false)]
    [InlineData(412, false)]
    public void ChecksFreshnessAtAdmissionAndSeparatelyBoundsRelease(double admission, bool expected)
    {
        var known = Observation(100, 97);
        var baseline = known with
        {
            Grid = known.Grid with { Rows = 3 },
            Stones = Board("2343", "1121", "3454")
        };
        var previous = baseline with { Frame = baseline.Frame with { CapturedMs = 50, ImageSha256 = new('b', 64) } };
        var proposal = Assert.IsType<SorceryStonesSwapEvidence>(SorceryStonesSwapGate.Propose(previous, baseline, 110));
        var after = baseline with
        {
            Frame = baseline.Frame with { CapturedMs = 980, ImageSha256 = new('c', 64) },
            Stones = Board("0003", "2342", "3454")
        };
        var confirm = after with { Frame = after.Frame with { CapturedMs = 1035, ImageSha256 = new('d', 64) } };
        var receipt = new RoutineReceipt("swap", SorceryStonesSwapGate.SwapActionId, 410, true, true);
        var result = SorceryStonesSwapGate.Verify(proposal, "swap", receipt, new(baseline, 0, 1), new(after, 300, 1),
            new(confirm, 300, 1), 1045, admittedAtMs: admission);
        Assert.Equal(expected, result is not null);
    }

    private static SorceryStonesGridObservation Observation(double stamp, float originY)
    {
        Size geometry = new(480, 360);
        var frame = new ModuleVisualFrame(new(stamp == 100 ? 'a' : 'b', 64), stamp, geometry,
            new("w101", "480x360", "stones"), "manual-annotation");
        var grid = new SorceryStonesVisualGrid(geometry, new(100, originY), new(40, 40), 2, 4);
        return new(frame, grid, Board("1121", "2343"));
    }

    private static SorceryStone[][] Board(params string[] rows) => rows.Select(row => row.Select(cell => cell switch
    {
        '0' => new SorceryStone(SorceryStoneState.Empty),
        '?' => new SorceryStone(SorceryStoneState.Unknown),
        '~' => new SorceryStone(SorceryStoneState.Moving),
        '#' => new SorceryStone(SorceryStoneState.Blocked),
        _ => new SorceryStone(SorceryStoneState.Ordinary, cell - '0')
    }).ToArray()).ToArray();
}
