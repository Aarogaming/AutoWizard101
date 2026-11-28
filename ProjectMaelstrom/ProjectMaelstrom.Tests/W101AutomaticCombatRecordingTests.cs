using System.Drawing;
using ProjectMaelstrom.Utilities;

namespace ProjectMaelstrom.Tests;

public sealed class W101AutomaticCombatRecordingTests
{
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
