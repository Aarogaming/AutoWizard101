using System.Drawing;
using ProjectMaelstrom.Utilities;

namespace ProjectMaelstrom.Tests;

[Collection("Windows OCR")]
public sealed class W101AutomaticCombatRecordingTests
{
    [Fact]
    public void WaitsThroughAnimationsAndLoadingAndRearmsOnlyAfterVerifiedExit()
    {
        var trigger = new W101CombatRecordingTrigger();
        Assert.Equal(W101RecordingDecision.Wait, trigger.Observe(1, 100, W101RecordingScene.Overworld));
        Assert.Equal(W101RecordingDecision.Wait, trigger.Observe(2, 600, W101RecordingScene.Planning));
        Assert.Equal(W101RecordingDecision.Start, trigger.Observe(3, 1100, W101RecordingScene.Planning));
        Assert.Equal(W101RecordingDecision.Wait, trigger.Observe(4, 8400, W101RecordingScene.Unknown));
        Assert.Equal(W101RecordingDecision.Wait, trigger.Observe(5, 15000, W101RecordingScene.Unknown));
        Assert.Equal(W101RecordingDecision.Wait, trigger.Observe(6, 15500, W101RecordingScene.Overworld));
        Assert.Equal(W101RecordingDecision.Wait, trigger.Observe(7, 16000, W101RecordingScene.Planning));
        Assert.True(trigger.InEncounter);
        Assert.Equal(W101RecordingDecision.Wait, trigger.Observe(8, 16500, W101RecordingScene.Overworld));
        Assert.Equal(W101RecordingDecision.Wait, trigger.Observe(9, 17000, W101RecordingScene.Overworld));
        Assert.Equal(W101RecordingDecision.VerifiedExit, trigger.Observe(10, 17500, W101RecordingScene.Overworld));
        Assert.False(trigger.InEncounter);
        Assert.Equal(W101RecordingDecision.Wait, trigger.Observe(11, 18000, W101RecordingScene.Planning));
        Assert.Equal(W101RecordingDecision.Start, trigger.Observe(12, 18500, W101RecordingScene.Planning));
    }

    [Fact]
    public void DuplicateAndStaleFramesCannotCompleteTheTrigger()
    {
        var trigger = new W101CombatRecordingTrigger();
        Assert.Equal(W101RecordingDecision.Wait, trigger.Observe(1, 100, W101RecordingScene.Planning));
        Assert.Equal(W101RecordingDecision.Wait, trigger.Observe(1, 700, W101RecordingScene.Planning));
        Assert.Equal(W101RecordingDecision.Wait, trigger.Observe(2, 100, W101RecordingScene.Planning));
        Assert.Equal(W101RecordingDecision.Wait, trigger.Observe(3, 3500, W101RecordingScene.Planning));
        Assert.Equal(W101RecordingDecision.Start, trigger.Observe(4, 4000, W101RecordingScene.Planning));
    }

    [Theory]
    [InlineData(0, 500, false, true, false, true)]
    [InlineData(1, 500, false, false, true, true)]
    [InlineData(2, 500, true, false, false, true)]
    [InlineData(0, 240, true, false, true, true)]
    [InlineData(0, 240, true, false, false, false)]
    [InlineData(0, 240, false, false, true, false)]
    [InlineData(1, 500, false, false, false, false)]
    [InlineData(3, 500, false, true, true, false)]
    public async Task ObservedPlanningInstructionsNeedIndependentEvidence(
        int row, int visibleWidth, bool pass, bool flee, bool clock, bool planning)
    {
        var fixtures = Path.Combine(AppContext.BaseDirectory, "TestData", "Combat");
        using var prompts = new Bitmap(Path.Combine(fixtures, "selection-instructions.png"));
        using var labels = new Bitmap(Path.Combine(fixtures, "planning-clock-and-footers.png"));
        using var image = new Bitmap(2544, 1372);
        using (var draw = Graphics.FromImage(image))
        {
            draw.DrawImage(prompts, new Rectangle(1010, 575, visibleWidth, 64),
                new Rectangle(0, row * 64, visibleWidth, 64), GraphicsUnit.Pixel);
            if (pass) draw.DrawImage(labels, new Rectangle(990, 800, 88, 38), new Rectangle(0, 0, 88, 38), GraphicsUnit.Pixel);
            if (flee) draw.DrawImage(labels, new Rectangle(1478, 800, 88, 38), new Rectangle(0, 38, 88, 38), GraphicsUnit.Pixel);
            if (clock) draw.DrawImage(labels, new Rectangle(1160, 490, 224, 95), new Rectangle(0, 76, 224, 95), GraphicsUnit.Pixel);
        }
        using var reader = new W101CombatRecordingCues();
        Assert.Equal(planning ? W101RecordingScene.Planning : W101RecordingScene.Unknown,
            await reader.ReadAsync(image, CancellationToken.None));
    }

    [Fact]
    public void CoveredEnchantSuffixIsRecognizedOnlyForRecording()
    {
        using var controls = new Bitmap(Path.Combine(AppContext.BaseDirectory, "TestData", "Combat", "planning-clock-and-footers.png"));
        using var image = new Bitmap(2544, 1372);
        using (var draw = Graphics.FromImage(image))
            draw.DrawImage(controls, new Rectangle(1090, 583, 180, 46), new Rectangle(0, 180, 180, 46), GraphicsUnit.Pixel);
        using var band = W101CombatHandPlacement.RecordingControlBand(image);
        Assert.NotNull(band);
        Assert.Equal(W101RecordingInstruction.Recognized, W101CombatHandAnchors.ReadRecordingInstruction(band));
        Assert.Null(W101CombatHandAnchors.ReadSelectionPrompt(band));
    }

    [Fact]
    public void TheCastEnchantmentWordsCanSurviveALeftHandPreview()
    {
        using var prompts = new Bitmap(Path.Combine(AppContext.BaseDirectory, "TestData", "Combat", "selection-instructions.png"));
        using var image = new Bitmap(2544, 1372);
        using (var draw = Graphics.FromImage(image))
            draw.DrawImage(prompts, new Rectangle(1287, 575, 223, 64), new Rectangle(277, 64, 223, 64), GraphicsUnit.Pixel);
        using var band = W101CombatHandPlacement.RecordingControlBand(image);
        Assert.NotNull(band);
        Assert.Equal(W101RecordingInstruction.Recognized, W101CombatHandAnchors.ReadRecordingInstruction(band));
    }

    [Fact]
    public void APlanningClockNeedsAnIsolatedCenteredNumberOfTheRightSize()
    {
        var size = new Size(1280, 720);
        var box = new RectangleF(620, 277, 40, 30);
        Assert.True(W101CombatRecordingCues.HasPlanningClock([new("27", box)], size));
        Assert.False(W101CombatRecordingCues.HasPlanningClock([new("31", box)], size));
        Assert.False(W101CombatRecordingCues.HasPlanningClock([new("-7", box)], size));
        Assert.False(W101CombatRecordingCues.HasPlanningClock([new("7", box), new("HP", box)], size));
        Assert.False(W101CombatRecordingCues.HasPlanningClock([new("7", box with { Y = 323 })], size));
        Assert.False(W101CombatRecordingCues.HasPlanningClock([new("7", box with { Height = 14 })], size));
    }

    [Fact]
    public async Task VictoryTextNeedsTheWorldSpellbookWhenTheBottomBarIsCovered()
    {
        using var image = new Bitmap(1280, 720);
        using var template = new Bitmap(Path.Combine(AppContext.BaseDirectory, "Resources", "2256x1504", "Combat", "Utils", "spellbook.png"));
        using var font = new Font("Arial", 24, FontStyle.Bold, GraphicsUnit.Pixel);
        using var style = new StringFormat { Alignment = StringAlignment.Center, LineAlignment = StringAlignment.Center };
        using (var draw = Graphics.FromImage(image))
        {
            draw.Clear(Color.DarkSlateBlue);
            draw.DrawString("VICTORY!", font, Brushes.LightCyan, new RectangleF(540, 82, 200, 50), style);
        }
        using var reader = new W101CombatRecordingCues();
        Assert.Equal(W101RecordingScene.Unknown, await reader.ReadAsync(image, CancellationToken.None));
        using (var draw = Graphics.FromImage(image))
        {
            draw.DrawImage(template, new Rectangle(1210, 646, 32, 50));
        }
        Assert.Equal(W101RecordingScene.Overworld, await reader.ReadAsync(image, CancellationToken.None));
    }

    [Theory]
    [InlineData(2544, 1372)]
    [InlineData(1280, 720)]
    public void CenteredVictoryTextScalesWithTheGameFrame(int width, int height)
    {
        var size = new Size(width, height);
        var box = new RectangleF(.46f * width, .136f * height, .08f * width, .03f * height);
        Assert.True(W101CombatRecordingCues.HasVictoryBanner([new("VICTORY!", box)], size));
        Assert.True(W101CombatRecordingCues.HasVictoryBanner([new("Victory", box)], size));
        Assert.False(W101CombatRecordingCues.HasVictoryBanner([new("Victory Lane", box)], size));
        Assert.False(W101CombatRecordingCues.HasVictoryBanner([new("Victory", box), new("Lane", box)], size));
        Assert.False(W101CombatRecordingCues.HasVictoryBanner([new("Victory", box with { X = .427f * width })], size));
        Assert.False(W101CombatRecordingCues.HasVictoryBanner([new("Victory", box with { Height = .01f * height })], size));
    }

    [Fact]
    public void AnUncertainOrRepeatedExitFrameCannotFinishTheRecording()
    {
        var trigger = new W101CombatRecordingTrigger();
        Assert.Equal(W101RecordingDecision.Wait, trigger.Observe(1, 10, W101RecordingScene.Planning));
        Assert.Equal(W101RecordingDecision.Start, trigger.Observe(2, 510, W101RecordingScene.Planning));
        Assert.Equal(W101RecordingDecision.Wait, trigger.Observe(3, 1010, W101RecordingScene.Overworld));
        Assert.Equal(W101RecordingDecision.Wait, trigger.Observe(3, 1010, W101RecordingScene.Overworld));
        Assert.Equal(W101RecordingDecision.Wait, trigger.Observe(4, 1510, W101RecordingScene.Unknown));
        Assert.Equal(W101RecordingDecision.Wait, trigger.Observe(5, 2010, W101RecordingScene.Overworld));
        Assert.Equal(W101RecordingDecision.Wait, trigger.Observe(6, 2510, W101RecordingScene.Overworld));
        Assert.True(trigger.InEncounter);
        Assert.Equal(W101RecordingDecision.VerifiedExit, trigger.Observe(7, 3010, W101RecordingScene.Overworld));
        Assert.False(trigger.InEncounter);
    }
}
