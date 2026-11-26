using System.Drawing;
using ProjectMaelstrom.Utilities;
using Xunit;

namespace ProjectMaelstrom.Tests;

public sealed class W101FairgroundsPanelTests
{
    private static string TemplateDirectory()
    {
        for (var dir = new DirectoryInfo(AppContext.BaseDirectory); dir is not null; dir = dir.Parent)
        {
            var candidate = Path.Combine(dir.FullName, "ProjectMaelstrom", "ProjectMaelstrom", "Resources", "Templates", "Fairgrounds");
            if (Directory.Exists(candidate)) return candidate;
        }
        throw new DirectoryNotFoundException("Fairgrounds templates not found above the test output.");
    }

    [Fact]
    public void FindsBothButtonsWhereThePanelDrawsThem()
    {
        var dir = TemplateDirectory();
        using var panel = new W101FairgroundsPanel(dir);
        using var canvas = new Bitmap(2544, 1372);
        using (var g = Graphics.FromImage(canvas))
        {
            g.Clear(Color.SaddleBrown);
            using var play = new Bitmap(Path.Combine(dir, "play.png"));
            using var close = new Bitmap(Path.Combine(dir, "close.png"));
            g.DrawImageUnscaled(play, W101FairgroundsPanel.PlayAt.Location + new Size(3, -2)); // small drift is allowed
            g.DrawImageUnscaled(close, W101FairgroundsPanel.CloseAt.Location);
        }
        var read = Assert.IsType<W101FairgroundsPanel.Buttons>(panel.Read(canvas));
        Assert.NotNull(read.Play);
        Assert.NotNull(read.Close);
        Assert.Equal(W101FairgroundsPanel.PlayAt.Left + 3, read.Play!.Value.Left);
    }

    [Fact]
    public void ReportsNothingOnABlankFrameOrAnotherGeometry()
    {
        using var panel = new W101FairgroundsPanel(TemplateDirectory());
        using var blank = new Bitmap(2544, 1372);
        var read = Assert.IsType<W101FairgroundsPanel.Buttons>(panel.Read(blank));
        Assert.Null(read.Play);
        Assert.Null(read.Close);
        using var other = new Bitmap(1920, 1080);
        Assert.Null(panel.Read(other));
    }

    /// <summary>Opt-in replay: MAELSTROM_PANEL_POSITIVES and MAELSTROM_PANEL_NEGATIVES are ';'-separated
    /// lossless captures. Positives must show both buttons; negatives must show neither.</summary>
    [Fact]
    public void RealCapturesSeparatePanelsFromEverythingElse()
    {
        var positives = Environment.GetEnvironmentVariable("MAELSTROM_PANEL_POSITIVES");
        var negatives = Environment.GetEnvironmentVariable("MAELSTROM_PANEL_NEGATIVES");
        if (string.IsNullOrEmpty(positives) && string.IsNullOrEmpty(negatives)) return;
        using var panel = new W101FairgroundsPanel(TemplateDirectory());
        foreach (var path in (positives ?? "").Split(';', StringSplitOptions.RemoveEmptyEntries))
        {
            using var image = new Bitmap(path);
            var read = panel.Read(image);
            Assert.True(read is { Play: not null, Close: not null }, $"panel missed: {path}");
        }
        foreach (var path in (negatives ?? "").Split(';', StringSplitOptions.RemoveEmptyEntries))
        {
            using var image = new Bitmap(path);
            var read = panel.Read(image);
            Assert.True(read is { Play: null, Close: null }, $"false panel: {path}");
        }
    }
}
