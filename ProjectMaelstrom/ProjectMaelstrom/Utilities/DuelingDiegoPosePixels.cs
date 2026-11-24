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

    /// <summary>Returns the marker height relative to the search region, or null for an unknown pose.</summary>
    internal static double? ReadMarkerY(ReadOnlySpan<byte> bgra, Size geometry, int stride)
    {
        if (geometry != new Size(ViewWidth, ViewHeight) || stride < ViewWidth * 4 ||
            bgra.Length < (long)stride * (ViewHeight - 1) + ViewWidth * 4)
            return null;

        var mask = ArrayPool<byte>.Shared.Rent(PixelCount);
        var pending = ArrayPool<int>.Shared.Rent(PixelCount);
        try
        {
            for (var y = 0; y < Height; y++)
            {
                var row = bgra.Slice((Top + y) * stride + Left * 4, Width * 4);
                for (var x = 0; x < Width; x++)
                    mask[y * Width + x] = IsCape(row[x * 4 + 2], row[x * 4 + 1], row[x * 4]) ? (byte)1 : (byte)0;
            }
            return FindUniqueComponent(mask, pending);
        }
        finally
        {
            ArrayPool<byte>.Shared.Return(mask);
            ArrayPool<int>.Shared.Return(pending);
        }
    }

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
