using System.Buffers;

namespace ProjectMaelstrom.Utilities;

/// <summary>Reads the cape centroid on the calibrated 406 × 342 Diego viewport.</summary>
internal static class DuelingDiegoPosePixels
{
    private const int ViewWidth = 406;
    private const int ViewHeight = 342;
    private const int Left = 40;
    private const int Top = 55;
    private const int Width = 75;
    private const int Height = 177;
    private const int PixelCount = Width * Height;

    /// <summary>Finds the native marker crop for the calibrated capture layout.</summary>
    internal static Rectangle? LocateNativeMarker(Size captureGeometry) => captureGeometry == new Size(2544, 1372)
        ? new Rectangle(864 + Left * 2, 388 + Top * 2, Width * 2, Height * 2)
        : null;

    /// <summary>Returns the marker height relative to the search region, or null for an unknown pose.</summary>
    internal static double? ReadMarkerY(ReadOnlySpan<byte> bgra, Size geometry, int stride)
    {
        if (geometry != new Size(ViewWidth, ViewHeight) || stride < ViewWidth * 4 ||
            bgra.Length < (long)stride * (ViewHeight - 1) + ViewWidth * 4)
            return null;

        return ReadRegion(bgra[(Top * stride + Left * 4)..], stride, 1);
    }

    /// <summary>Reads a crop from LocateNativeMarker in the same units as the normalized viewport.</summary>
    internal static double? ReadNativeMarkerY(ReadOnlySpan<byte> bgra, Size geometry, int stride)
    {
        if (geometry != new Size(Width * 2, Height * 2) || stride < geometry.Width * 4 ||
            bgra.Length < (long)stride * (geometry.Height - 1) + geometry.Width * 4)
            return null;

        return ReadRegion(bgra, stride, 2);
    }

    private static double? ReadRegion(ReadOnlySpan<byte> bgra, int stride, int scale)
    {
        var mask = ArrayPool<byte>.Shared.Rent(PixelCount);
        var pending = ArrayPool<int>.Shared.Rent(PixelCount);
        try
        {
            for (var y = 0; y < Height; y++)
            {
                var row = bgra.Slice(y * scale * stride, Width * scale * 4);
                var lower = scale == 2 ? bgra.Slice((y * scale + 1) * stride, row.Length) : default;
                for (var x = 0; x < Width; x++)
                {
                    var pixel = x * scale * 4;
                    bool cape = scale == 2
                        ? IsCape(AverageChannel(row, lower, pixel + 2), AverageChannel(row, lower, pixel + 1),
                            AverageChannel(row, lower, pixel))
                        : IsCape(row[pixel + 2], row[pixel + 1], row[pixel]);
                    mask[y * Width + x] = cape ? (byte)1 : (byte)0;
                }
            }
            return FindUniqueComponent(mask, pending);
        }
        finally
        {
            ArrayPool<byte>.Shared.Return(mask);
            ArrayPool<int>.Shared.Return(pending);
        }
    }

    private static int AverageChannel(ReadOnlySpan<byte> upper, ReadOnlySpan<byte> lower, int channel) =>
        (upper[channel] + upper[channel + 4] + lower[channel] + lower[channel + 4] + 2) / 4;

    private static double? FindUniqueComponent(byte[] mask, int[] pending)
    {
        double? marker = null;
        for (var index = 0; index < PixelCount; index++)
        {
            if (mask[index] == 0) continue;
            int count = 0, sumX = 0, sumY = 0;
            Enqueue(index);
            for (var i = 0; i < count; i++)
            {
                var pixel = pending[i];
                var x = pixel % Width;
                var y = pixel / Width;
                sumX += x;
                sumY += y;
                for (var yy = Math.Max(0, y - 1); yy <= Math.Min(Height - 1, y + 1); yy++)
                    for (var xx = Math.Max(0, x - 1); xx <= Math.Min(Width - 1, x + 1); xx++)
                        Enqueue(yy * Width + xx);
            }

            if (count is < 90 or > 330 || sumX < 30 * count || sumX > 50 * count) continue;
            if (marker is not null) return null;
            marker = (double)sumY / count;

            void Enqueue(int pixel)
            {
                if (mask[pixel] == 0) return;
                mask[pixel] = 0;
                pending[count++] = pixel;
            }
        }
        return marker;
    }

    private static bool IsCape(int red, int green, int blue)
    {
        var value = Math.Max(red, Math.Max(green, blue));
        var delta = value - Math.Min(red, Math.Min(green, blue));
        if (value is < 25 or > 230 || delta * 255 < value * 45) return false;
        // Violet is between the blue and red primaries by this layout's calibration.
        var hue = value == blue ? 240 + 60.0 * (red - green) / delta :
            value == red ? (green >= blue ? 0 : 360) + 60.0 * (green - blue) / delta : 120;
        return hue is >= 250 and <= 340;
    }
}
