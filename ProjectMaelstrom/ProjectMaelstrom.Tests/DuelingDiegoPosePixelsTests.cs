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

    [Fact]
    public void ReadsNativeCropInNormalizedPoseUnits()
    {
        var bounds = Assert.IsType<Rectangle>(DuelingDiegoPosePixels.LocateNativeMarker(new(2544, 1372)));
        Assert.Equal(new Rectangle(944, 498, 150, 354), bounds);
        Assert.Null(DuelingDiegoPosePixels.LocateNativeMarker(new(2542, 1333)));
        const int stride = 150 * 4 + 20;
        var pixels = new byte[bounds.Height * stride];
        for (var y = 160; y < 180; y++)
            for (var x = 70; x < 90; x++)
            {
                var offset = y * stride + x * 4;
                pixels[offset] = 150;
                pixels[offset + 1] = 70;
                pixels[offset + 2] = 140;
                pixels[offset + 3] = 255;
            }
        Assert.Equal(84.5, DuelingDiegoPosePixels.ReadNativeMarkerY(pixels, bounds.Size, stride));
        Assert.Null(DuelingDiegoPosePixels.ReadNativeMarkerY(pixels, new(152, 354), stride));
        Assert.Null(DuelingDiegoPosePixels.ReadNativeMarkerY(pixels.AsSpan(0, 512), bounds.Size, stride));
    }

    [Fact]
    public void OpeningJumpRequiresFreshConsecutiveGroundPoseEvidence()
    {
        static DiegoPoseRead Sample(double time, double? marker, string ride = "visit") =>
            new(new(new string('a', 64), time, new(2544, 1372), new("target", "capture-2544x1372", ride), "test"), marker);

        var first = Sample(100, 135);
        Assert.True(W101DuelingDiegoJump.Grounded(null, first));
        Assert.True(W101DuelingDiegoJump.Grounded(first, Sample(116, 137)));
        Assert.False(W101DuelingDiegoJump.Grounded(first, first));
        Assert.False(W101DuelingDiegoJump.Grounded(first, Sample(141, 135)));
        Assert.False(W101DuelingDiegoJump.Grounded(first, Sample(116, 119)));
        Assert.False(W101DuelingDiegoJump.Grounded(first, Sample(116, null)));
        Assert.False(W101DuelingDiegoJump.Grounded(first, Sample(116, 135, "other-visit")));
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
