using ProjectMaelstrom.Utilities;
using Xunit;

namespace ProjectMaelstrom.Tests;

public class W101ClientSettingsTests
{
    [Fact]
    public void ReferenceResolutionMatchesExactly()
    {
        var result = W101ClientSettings.Check(new ClientWindowLayout(120, 2544, 1372, Minimized: false, Maximized: false));
        Assert.True(result.Usable);
        Assert.True(result.MatchesReference);
        Assert.Equal(1.0, result.ScaleX, precision: 6);
        Assert.Equal(1.0, result.ScaleY, precision: 6);
        Assert.Equal(1.0, result.DpiScale, precision: 6);
        Assert.Contains("apply directly", result.Message, System.StringComparison.OrdinalIgnoreCase);
    }

    [Fact]
    public void SmallerWindowReportsScaleFactorsAndNonMatch()
    {
        // A 1080p-class client area at standard 96 DPI (100% scaling).
        var result = W101ClientSettings.Check(new ClientWindowLayout(96, 1908, 1029, Minimized: false, Maximized: false));
        Assert.True(result.Usable);
        Assert.False(result.MatchesReference);
        Assert.True(result.ScaleX < 1.0);
        Assert.True(result.ScaleY < 1.0);
        Assert.True(result.DpiScale < 1.0);
        Assert.Contains("not yet adapted", result.Message);
    }

    [Fact]
    public void MinimizedWindowIsUnusable()
    {
        var result = W101ClientSettings.Check(new ClientWindowLayout(120, 2544, 1372, Minimized: true, Maximized: false));
        Assert.False(result.Usable);
        Assert.Contains("minimized", result.Message);
    }

    [Theory]
    [InlineData(0, 1372)]
    [InlineData(2544, 0)]
    [InlineData(-10, 1372)]
    public void NonPositiveClientAreaIsRejected(int width, int height)
    {
        var result = W101ClientSettings.Check(new ClientWindowLayout(120, width, height, Minimized: false, Maximized: false));
        Assert.False(result.Usable);
        Assert.Contains("Implausible client area", result.Message);
    }

    [Theory]
    [InlineData((uint)1)]
    [InlineData((uint)50)]
    [InlineData((uint)1000)]
    public void ImplausibleDpiIsRejected(uint dpi)
    {
        var result = W101ClientSettings.Check(new ClientWindowLayout(dpi, 2544, 1372, Minimized: false, Maximized: false));
        Assert.False(result.Usable);
        Assert.Contains("Implausible DPI", result.Message);
    }

    [Fact]
    public void MaximizedAtReferenceSizeStillMatches()
    {
        var result = W101ClientSettings.Check(new ClientWindowLayout(120, 2544, 1372, Minimized: false, Maximized: true));
        Assert.True(result.Usable);
        Assert.True(result.MatchesReference);
    }
}
