using ProjectMaelstrom.Utilities;

namespace ProjectMaelstrom.Tests;

public sealed class DuelingDiegoPosePixelsTests
{
    private static readonly Size Viewport = new(406, 342);
    private const int Stride = 406 * 4 + 16;

    [Fact]
    public void ReadsTheUniquePurpleComponentWithPaddedRows()
    {
        var pixels = new byte[Viewport.Height * Stride];
        DrawCape(pixels, 80);
        Assert.Equal(84.5, DuelingDiegoPosePixels.ReadMarkerY(pixels, Viewport, Stride));
    }

    [Fact]
    public void WithholdsMissingAmbiguousAndIncompatiblePixels()
    {
        var pixels = new byte[Viewport.Height * Stride];
        Assert.Null(DuelingDiegoPosePixels.ReadMarkerY(pixels, Viewport, Stride));
        DrawCape(pixels, 80);
        Assert.Null(DuelingDiegoPosePixels.ReadMarkerY(pixels, new(408, 342), Stride));
        Assert.Null(DuelingDiegoPosePixels.ReadMarkerY(pixels.AsSpan(0, 64), Viewport, Stride));
        Assert.Null(DuelingDiegoPosePixels.ReadMarkerY(pixels, Viewport, 0));
        DrawCape(pixels, 110);
        Assert.Null(DuelingDiegoPosePixels.ReadMarkerY(pixels, Viewport, Stride));
    }

    private static void DrawCape(byte[] pixels, int top)
    {
        for (var y = 55 + top; y < 55 + top + 10; y++)
            for (var x = 75; x < 85; x++)
            {
                var offset = y * Stride + x * 4;
                pixels[offset] = 150;
                pixels[offset + 1] = 70;
                pixels[offset + 2] = 140;
                pixels[offset + 3] = 255;
            }
    }
}
