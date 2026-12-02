using ProjectMaelstrom.Utilities;

namespace ProjectMaelstrom.Tests;

[Collection("Windows OCR")]
public sealed class W101LiveBattleResultTests
{
    [Theory]
    [InlineData(1060, 572, 487, 72, 86, 20, "VICTORY!")]
    [InlineData(1100, 594, 506, 88, 86, 19, "Victory")]
    public void RecognizesTheBannerAtBothRetainedVictoryPositions(int width, int height,
        int left, int top, int textWidth, int textHeight, string text)
    {
        var banner = new PetDanceMenuWord(text, new(left, top, textWidth, textHeight));
        Assert.Equal(W101CombatPhase.Victory, W101LiveBattleResult.FromOcr(new(width, height), [banner]));
    }

    [Fact]
    public async Task Windowed1440pFleeReadStaysWithinThePaddedOcrBudget()
    {
        using var image = new Bitmap(2544, 1372);
        using (var graphics = Graphics.FromImage(image)) graphics.Clear(Color.White);

        Assert.Null(await W101LiveBattleResult.FleeConfirmationAsync(image, new PetDanceMenuOcr(), CancellationToken.None));
    }

    [Fact]
    public async Task ReadsTheRecordedWindowed1440pFleeConfirmation()
    {
        var path = Environment.GetEnvironmentVariable("MAELSTROM_FLEE_1440_REPLAY");
        if (string.IsNullOrWhiteSpace(path)) return;
        using var image = new Bitmap(path);
        var button = await W101LiveBattleResult.FleeConfirmationAsync(image, new PetDanceMenuOcr(), CancellationToken.None);

        Assert.NotNull(button);
        Assert.InRange(button.Value.Left, 1260, 1300);
        Assert.InRange(button.Value.Top, 870, 895);
    }

    [Fact]
    public void KeepsUnknownOutcomeWithoutAnIsolatedCenteredBanner()
    {
        var size = new Size(1060, 572);
        Assert.Null(W101LiveBattleResult.FromOcr(size, []));
        Assert.Null(W101LiveBattleResult.FromOcr(size, [new("GOAL COMPLETE", new(487, 72, 86, 20))]));
        Assert.Null(W101LiveBattleResult.FromOcr(size, [new("DEFEATED", new(487, 72, 86, 20))]));
        Assert.Null(W101LiveBattleResult.FromOcr(size, [new("VICTORY!", new(487, 446, 86, 20))]));
        Assert.Null(W101LiveBattleResult.FromOcr(size, [new("VICTORY", new(487, 72, 86, 20)), new("DANCE", new(580, 72, 40, 20))]));
    }
}
