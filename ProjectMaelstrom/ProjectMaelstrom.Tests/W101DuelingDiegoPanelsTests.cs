using System.Drawing.Imaging;
using System.Security.Cryptography;
using System.Text.Json;
using ProjectMaelstrom.Utilities;

namespace ProjectMaelstrom.Tests;

[Collection("Windows OCR")]
public sealed class W101DuelingDiegoPanelsTests
{
    [Theory]
    [InlineData(2)]
    [InlineData(5)]
    public async Task GuidedReaderRecognizesCurrentNativeRewardsBeforeHighScores(int continueSector)
    {
        var folder = Environment.GetEnvironmentVariable("MAELSTROM_DIEGO_GUIDED_REPLAY");
        if (string.IsNullOrEmpty(folder)) return;
        var path = Path.Combine(folder, "frame-265.png");
        using var image = new Bitmap(path);
        float buttonY = 424;
        if (continueSector == 5)
        {
            var bounds = new Rectangle(1190, 402, 166, 44);
            using var buttonPixels = image.Clone(bounds, PixelFormat.Format32bppArgb);
            using var graphics = Graphics.FromImage(image);
            graphics.FillRectangle(Brushes.Black, bounds);
            graphics.DrawImageUnscaled(buttonPixels, bounds.X, bounds.Y + 145);
            buttonY += 145;
        }
        using var framePng = new MemoryStream();
        image.Save(framePng, ImageFormat.Png);
        var frame = new ModuleVisualFrame(Convert.ToHexString(SHA256.HashData(framePng.ToArray())), 265_000, image.Size,
            new("guided-wizard", $"capture-{image.Width}x{image.Height}", "guided-result-replay"), "saved-ocr");
        var ocr = new PetDanceMenuOcr();
        Assert.Equal(177, await W101DuelingDiegoPanels.ReadRewardScoreAsync(image, ocr, CancellationToken.None));
        var panel = await W101DuelingDiegoPanels.ReadAsync(image, frame, ocr, CancellationToken.None,
            expectRewards: true, resultOnly: true);
        var result = Assert.IsType<ModuleVisualRecognition>(panel);
        Assert.Equal(W101FairgroundsGame.DuelingDiego.ContinueRewards.ControlId, W101DuelingDiegoPanels.ResultControl(result));
        var button = Assert.Single(result.Controls);
        Assert.True(button.Bounds.Contains(1274, buttonY));
        Assert.True(ScreenSearchGrid.ContainsCenter(image.Size, continueSector, button.Bounds));
    }

    [Fact]
    public void ScreenSearchGridUsesTheControlCenterAndSharesSectorEdges()
    {
        var size = new Size(1283, 721);
        Assert.Equal(ScreenSearchGrid.Sector(size, 2).Bottom, ScreenSearchGrid.Sector(size, 5).Top);
        Assert.Equal(new Point(size.Width, size.Height), ScreenSearchGrid.Sector(size, 9).Location + ScreenSearchGrid.Sector(size, 9).Size);
        var straddles = new RectangleF(600, 233, 80, 20);
        Assert.False(ScreenSearchGrid.ContainsCenter(size, 2, straddles));
        Assert.True(ScreenSearchGrid.ContainsCenter(size, 5, straddles));
        Assert.False(ScreenSearchGrid.ContainsCenter(size, 5, new RectangleF(10, 300, 50, 20)));
    }

    [Theory]
    [InlineData(false)]
    [InlineData(true)]
    public async Task GuidedResultCanCloseRecordedRewardsWithoutReadingTheScoreNumber(bool singleDigit)
    {
        var folder = Environment.GetEnvironmentVariable("MAELSTROM_DIEGO_GUIDED_REPLAY");
        if (string.IsNullOrEmpty(folder)) return;
        var game = W101FairgroundsGame.DuelingDiego;
        var ocr = new PetDanceMenuOcr();
        async Task<ModuleVisualRecognition?> Replay(int seconds, double stamp)
        {
            var path = Path.Combine(folder, $"frame-{seconds}.png");
            using var image = new Bitmap(path);
            if (singleDigit)
            {
                using var glyph = image.Clone(new Rectangle(1243, 360, 11, 30), PixelFormat.Format32bppArgb);
                using var graphics = Graphics.FromImage(image);
                graphics.FillRectangle(Brushes.Maroon, 1242, 360, 48, 30);
                graphics.DrawImageUnscaled(glyph, 1267, 360);
            }
            using var evidence = new MemoryStream();
            image.Save(evidence, ImageFormat.Bmp);
            var frame = new ModuleVisualFrame(Convert.ToHexString(SHA256.HashData(evidence.GetBuffer()
                .AsSpan(0, checked((int)evidence.Length)))), stamp, image.Size,
                new("guided-wizard", "capture", "guided-recording"), "saved-ocr");
            return await W101DuelingDiegoPanels.ReadAsync(image, frame, ocr, CancellationToken.None,
                expectRewards: true, resultOnly: true, readNumericScore: false);
        }
        var first = Assert.IsType<ModuleVisualRecognition>(await Replay(265, 265000));
        var second = Assert.IsType<ModuleVisualRecognition>(await Replay(266, 266000));
        Assert.Contains(W101DuelingDiegoPanels.SettledRewardsFact, second.VisualFacts);
        Assert.DoesNotContain(W101DuelingDiegoPanels.FinalScoreFact, second.VisualFacts);
        Assert.True(W101DuelingDiegoPanels.ResultConfirmed(first, second));
        Assert.NotNull(W101FairgroundsRuntime.NamedGamePlan(game, game.ContinueRewards, second));
    }

    [Fact]
    public void GuidedResultRequiresFreshAgreementOnATerminalControl()
    {
        var game = W101FairgroundsGame.DuelingDiego;
        var frame = new ModuleVisualFrame(new('a', 64), 100, new(1280, 720),
            new("selected-wizard", "capture-1280x720", "guided"), "injected-test-ocr");
        ModuleVisualRecognition rewards = new(frame, game.Rewards,
            [new(game.ContinueRewards.ControlId, new(600, 228, 90, 28))],
            [W101DuelingDiegoPanels.FinalScoreFact], "fixture");
        var next = rewards with { Frame = frame with { CapturedMs = 1100 } };
        Assert.True(W101DuelingDiegoPanels.ResultConfirmed(rewards, next));
        Assert.False(W101DuelingDiegoPanels.ResultConfirmed(rewards, rewards));
        Assert.False(W101DuelingDiegoPanels.ResultConfirmed(next, rewards));
        Assert.False(W101DuelingDiegoPanels.ResultConfirmed(rewards, next with { VisualFacts = [] }));
        Assert.False(W101DuelingDiegoPanels.ResultConfirmed(rewards, next with { Controls = [] }));
        Assert.False(W101DuelingDiegoPanels.ResultConfirmed(rewards, next with { Scene = game.Board }));
    }

    [Theory]
    [InlineData(6, false)]
    [InlineData(61, false)]
    [InlineData(109, false)]
    [InlineData(112, true)]
    [InlineData(114, true)]
    public async Task GuidedReaderContinuesThroughPlayAndIncompleteRewards(int index, bool terminal)
    {
        var folder = Environment.GetEnvironmentVariable("MAELSTROM_DIEGO_HUD_REPLAY");
        if (string.IsNullOrEmpty(folder)) return;
        var (image, frame) = Load(folder, index);
        using (image)
        {
            var read = await W101DuelingDiegoPanels.ReadAsync(image, frame, new PetDanceMenuOcr(),
                CancellationToken.None, expectRewards: true, resultOnly: true);
            Assert.Equal(terminal, W101DuelingDiegoPanels.ResultControl(read) is not null);
        }
    }

    [Theory]
    [InlineData("3", 53, 22, 263)]
    [InlineData("3", 53, 27, null)]
    [InlineData("3", 49, 22, null)]
    [InlineData("3", 61, 22, null)]
    [InlineData("3", 80, 22, null)]
    [InlineData("O", 53, 22, null)]
    [InlineData("123456", 53, 22, null)]
    public void RewardsJoinOnlyAdjacentDigitsOnTheSameRow(string text, int x, int y, int? expected)
    {
        var strip = new Rectangle(20, 20, 65, 20);
        PetDanceMenuWord[] words = [new(text, new(x, y, 8, 12)), new("26", new(34, 22, 16, 12))];

        Assert.Equal(expected, W101DuelingDiegoHud.ParseScoreRow(strip, words));
    }

    [Theory]
    [InlineData(0, "DuelingDiegoInstructions", true, true)]
    [InlineData(1, "DuelingDiegoInstructions", true, true)]
    [InlineData(6, "DuelingDiegoBoard", false, true)]
    [InlineData(61, "Unknown", false, false)]
    [InlineData(62, "Unknown", false, false)]
    [InlineData(63, "DuelingDiegoBoard", false, true)]
    [InlineData(114, "DuelingDiegoScores", false, true)]
    [InlineData(115, "DuelingDiegoScores", false, true)]
    public async Task ReplaysTheSavedVisitPanelsWithOnlyTheirVerifiedControls(int index, string scene, bool play, bool close)
    {
        var folder = Environment.GetEnvironmentVariable("MAELSTROM_DIEGO_HUD_REPLAY");
        if (string.IsNullOrEmpty(folder)) return;
        var (image, frame) = Load(folder, index);
        using (image)
        {
            var result = Assert.IsType<ModuleVisualRecognition>(
                await W101MenuRecognition.ReadDuelingDiegoAsync(image, frame, expectRewards: false, CancellationToken.None));
            ModuleRecognition.Validate(result);
            Assert.Equal(scene, result.Scene);
            Assert.Equal(frame with { TextOrigin = "local-windows-ocr" }, result.Frame);
            var game = W101FairgroundsGame.DuelingDiego;
            Assert.Equal((play ? 1 : 0) + (close ? 1 : 0), result.Controls.Length);
            if (play)
                Assert.Contains(result.Controls, control => control.ControlId == game.Play.ControlId && control.Bounds.Contains(641, 575));
            if (close)
                Assert.Contains(result.Controls, control => control.ControlId == game.Close.ControlId && control.Bounds.Contains(891, 579));
        }
    }

    [Theory]
    [InlineData(true)]
    [InlineData(false)]
    public async Task AHiddenButtonWithholdsItsControlOnRecognizedInstructions(bool hideClose)
    {
        var folder = Environment.GetEnvironmentVariable("MAELSTROM_DIEGO_HUD_REPLAY");
        if (string.IsNullOrEmpty(folder)) return;
        var (image, frame) = Load(folder, 0);
        using (image)
        {
            using (var graphics = Graphics.FromImage(image))
            {
                var mask = hideClose ? new Rectangle(870, 557, 44, 43) : new Rectangle(595, 559, 92, 34);
                graphics.FillRectangle(Brushes.Black, mask);
            }
            using var png = new MemoryStream();
            image.Save(png, ImageFormat.Png);
            frame = frame with { ImageSha256 = Convert.ToHexString(SHA256.HashData(png.ToArray())) };
            var result = Assert.IsType<ModuleVisualRecognition>(
                await W101DuelingDiegoPanels.ReadAsync(image, frame, new PetDanceMenuOcr(), CancellationToken.None));
            var game = W101FairgroundsGame.DuelingDiego;
            Assert.Equal(game.Instructions, result.Scene);
            Assert.Equal(hideClose ? game.Play.ControlId : game.Close.ControlId, Assert.Single(result.Controls).ControlId);
        }
    }

    [Theory]
    [InlineData(109, null)]
    [InlineData(110, null)]
    [InlineData(111, null)]
    [InlineData(112, 263)]
    public async Task RewardsWaitForTheFinalScoreBeforeOfferingContinue(int index, int? expectedScore)
    {
        var folder = Environment.GetEnvironmentVariable("MAELSTROM_DIEGO_HUD_REPLAY");
        if (string.IsNullOrEmpty(folder)) return;
        var (image, frame) = Load(folder, index);
        using (image)
        {
            var ocr = new PetDanceMenuOcr();
            Assert.Equal(expectedScore, await W101DuelingDiegoPanels.ReadRewardScoreAsync(image, ocr, CancellationToken.None));
            Assert.Null(await W101DuelingDiegoPanels.ReadAsync(image, frame, ocr, CancellationToken.None));
            var result = Assert.IsType<ModuleVisualRecognition>(
                await W101MenuRecognition.ReadDuelingDiegoAsync(image, frame, expectRewards: true, CancellationToken.None));
            ModuleRecognition.Validate(result);
            Assert.Equal(frame with { TextOrigin = "local-windows-ocr" }, result.Frame);
            var game = W101FairgroundsGame.DuelingDiego;
            if (expectedScore is null)
            {
                Assert.Equal("Unknown", result.Scene);
                Assert.Equal("diego-rewards-awaiting-score", result.Reason);
                Assert.Empty(result.Controls);
                Assert.Empty(result.VisualFacts);
            }
            else
            {
                Assert.Equal(game.Rewards, result.Scene);
                Assert.Equal(W101DuelingDiegoPanels.FinalScoreFact, Assert.Single(result.VisualFacts));
                var button = Assert.Single(result.Controls);
                Assert.Equal(game.ContinueRewards.ControlId, button.ControlId);
                Assert.True(button.Bounds.Contains(641, 240));
            }
        }
    }

    [Fact]
    public async Task AFinalScoreDoesNotSupplyContinueWhenTheButtonIsHidden()
    {
        var folder = Environment.GetEnvironmentVariable("MAELSTROM_DIEGO_HUD_REPLAY");
        if (string.IsNullOrEmpty(folder)) return;
        var (image, frame) = Load(folder, 112);
        using (image)
        {
            using (var graphics = Graphics.FromImage(image))
                graphics.FillRectangle(Brushes.Black, 593, 228, 98, 28);
            using var png = new MemoryStream();
            image.Save(png, ImageFormat.Png);
            frame = frame with { ImageSha256 = Convert.ToHexString(SHA256.HashData(png.ToArray())) };
            var result = Assert.IsType<ModuleVisualRecognition>(
                await W101DuelingDiegoPanels.ReadAsync(image, frame, new PetDanceMenuOcr(), CancellationToken.None, expectRewards: true));
            Assert.Equal(W101FairgroundsGame.DuelingDiego.Rewards, result.Scene);
            Assert.Equal(W101DuelingDiegoPanels.FinalScoreFact, Assert.Single(result.VisualFacts));
            Assert.Empty(result.Controls);
        }
    }

    private static (Bitmap Image, ModuleVisualFrame Frame) Load(string folder, int index)
    {
        using var manifest = JsonDocument.Parse(File.ReadAllBytes(Path.Combine(folder, "recording.json")));
        var source = manifest.RootElement.GetProperty("Frames")[index];
        var path = Path.Combine(folder, $"frame-{index:D4}.png");
        var hash = GameExperiments.Digest(path);
        Assert.Equal(hash, source.GetProperty("Sha256").GetString(), ignoreCase: true);
        var image = new Bitmap(path);
        return (image, new(hash, source.GetProperty("TimeMs").GetDouble(), image.Size,
            new("recorded-wizard", "recorded-1282x752", "recorded-diego-visit"), "saved-ocr"));
    }
}
