using ProjectMaelstrom.Utilities;

namespace ProjectMaelstrom.Tests;

/// <summary>Canvas size and bottle proportions are the real values measured from a
/// genuine captured Tiny UI frame (2544x1372, operation 5786b674543c444a8a783c95818e6012),
/// not arbitrary test numbers.</summary>
public sealed class W101PotionsButtonVisionTests
{
    private const int Width = 2544, Height = 1372;
    private static readonly Color Bottle = Color.FromArgb(200, 140, 250);

    [Theory]
    [InlineData(1)]
    [InlineData(2)]
    [InlineData(3)]
    [InlineData(4)]
    public void FindsARowOfBottlesInTheHudCornerAndReturnsImageLocalBounds(int count)
    {
        using var image = new Bitmap(Width, Height);
        var positions = DrawRow(image, count);
        var match = Assert.IsType<RectangleF>(W101PotionsButtonVision.Find(image));
        foreach (var position in positions) Assert.True(match.Contains(position));
        Assert.InRange(match.Width, 10, Width * .20f);
        Assert.InRange(match.Height, 8, Height * .10f);
    }

    [Fact]
    public void ReturnsNullWhenNoBottlesAreVisible()
    {
        using var image = new Bitmap(Width, Height);
        Assert.Null(W101PotionsButtonVision.Find(image));
    }

    [Fact]
    public void RejectsLookalikeColorsOutsideThePurpleGlassSignature()
    {
        using var image = new Bitmap(Width, Height);
        // Reddish and greenish fills in the same spot never satisfy the blue-dominant,
        // green-starved purple-glass test.
        DrawRow(image, 2, Color.FromArgb(220, 60, 50));
        Assert.Null(W101PotionsButtonVision.Find(image));
    }

    [Fact]
    public void RejectsMoreComponentsThanAPlausibleFlaskRowEverHas()
    {
        using var image = new Bitmap(Width, Height);
        var region = SearchWindow();
        using var graphics = Graphics.FromImage(image);
        using var brush = new SolidBrush(Bottle);
        for (var i = 0; i < 8; i++)
        {
            var x = region.Left + 10 + i * 40;
            var y = region.Top + region.Height / 2;
            graphics.FillEllipse(brush, x, y - 16, 20, 32);
        }
        Assert.Null(W101PotionsButtonVision.Find(image));
    }

    [Fact]
    public void IgnoresUnrelatedPurpleContentOutsideTheHudCornerWindow()
    {
        using var image = new Bitmap(Width, Height);
        var positions = DrawRow(image, 3);
        using (var graphics = Graphics.FromImage(image))
        using (var brush = new SolidBrush(Bottle))
            graphics.FillEllipse(brush, Width * .5f, Height * .4f, 48, 48); // e.g. a purple spell effect mid-screen
        var match = Assert.IsType<RectangleF>(W101PotionsButtonVision.Find(image));
        foreach (var position in positions) Assert.True(match.Contains(position));
        Assert.InRange(match.Top, Height * .80f, Height);
    }

    private static Rectangle SearchWindow() =>
        Rectangle.FromLTRB((int)(Width * .06f), (int)(Height * .90f), (int)(Width * .20f), Height);

    private static PointF[] DrawRow(Bitmap image, int count, Color? color = null)
    {
        var region = SearchWindow();
        var positions = new PointF[count];
        using var graphics = Graphics.FromImage(image);
        using var brush = new SolidBrush(color ?? Bottle);
        const int bottleWidth = 44, bottleHeight = 87;
        var startX = region.Left + 10;
        var y = region.Bottom - bottleHeight - 6;
        for (var i = 0; i < count; i++)
        {
            var x = startX + i * (bottleWidth + 8);
            graphics.FillEllipse(brush, x, y, bottleWidth, bottleHeight);
            positions[i] = new PointF(x + bottleWidth / 2f, y + bottleHeight / 2f);
        }
        return positions;
    }
}
