namespace ProjectMaelstrom.Utilities;

/// <summary>Normalized centers of the outer bottles on an annotated opening grid.</summary>
internal sealed record PotionMotionGrid(PointF TopLeft, PointF TopRight, PointF BottomLeft, PointF BottomRight);

/// <summary>Reads the reviewed bottle palette from an already identified board.</summary>
internal static class W101PotionMotionVision
{
    private static readonly string[] BottleNames = ["red", "orange", "yellow", "clover", "green", "cyan", "blue", "purple", "pink", "ring"];
    private const int RingLabel = 9;
    private static readonly PointF[] RingDirections =
    [
        new(1, 0), new(.7071f, .7071f), new(0, 1), new(-.7071f, .7071f),
        new(-1, 0), new(-.7071f, -.7071f), new(0, -1), new(.7071f, -.7071f)
    ];
    internal static readonly Size QualifiedCaptureSize = new(2544, 1372);
    internal static readonly PotionMotionGrid BastionOpeningGrid = new(new(513f / 1272, 257f / 686),
        new(760f / 1272, 257f / 686), new(513f / 1272, 462f / 686), new(760f / 1272, 462f / 686));

    /// <summary>Reprojects an annotated grid into a known, uniformly scaled
    /// viewport within a saved image. This does not locate the viewport.</summary>
    internal static PotionMotionGrid? ProjectReplayGrid(PotionMotionGrid grid, Size reference, Size replay, Rectangle viewport)
    {
        if (!ModuleRecognition.ValidGeometry(reference) || !ModuleRecognition.ValidGeometry(replay) ||
            !ModuleRecognition.ValidBounds(viewport, replay) || !HasNormalizedCorners(grid) ||
            Math.Abs(viewport.Width * (double)reference.Height / reference.Width - viewport.Height) > 1)
            return null;

        PointF Project(PointF center) => new((viewport.Left + center.X * viewport.Width) / replay.Width,
            (viewport.Top + center.Y * viewport.Height) / replay.Height);
        return new(Project(grid.TopLeft), Project(grid.TopRight), Project(grid.BottomLeft), Project(grid.BottomRight));
    }

    internal static (PointF From, PointF To)? MoveEndpoints(PotionMotionMove move, Size geometry)
    {
        if (geometry != QualifiedCaptureSize || move.Displacement == 0) return null;
        var column = move.MoveType == "column";
        if (!column && move.MoveType != "row") return null;
        var last = column ? 5 : 6;
        if (move.Displacement < -last || move.Displacement > last ||
            move.Index < 0 || move.Index > (column ? 6 : 5)) return null;
        var start = move.Displacement < 0 ? last : 0;
        var grid = BastionOpeningGrid;
        PointF Center(int along)
        {
            var u = (column ? move.Index : along) / 6f;
            var v = (column ? along : move.Index) / 5f;
            var normalized = Interpolate(Interpolate(grid.TopLeft, grid.TopRight, u),
                Interpolate(grid.BottomLeft, grid.BottomRight, u), v);
            return new(normalized.X * geometry.Width, normalized.Y * geometry.Height);
        }
        return (Center(start), Center(start + move.Displacement));
    }

    internal static PotionMotionBoard? ReadOpeningBoard(Bitmap image, PotionMotionGrid grid, int observedLevel)
        => observedLevel == 1 ? ReadBoard(image, grid, observedLevel) : null;

    internal static PotionMotionBoard? ReadBoard(Bitmap image, PotionMotionGrid grid, int observedLevel)
    {
        if (observedLevel < 1) return null;
        var maximumLabel = Math.Min(observedLevel, BottleNames.Length - 4) + 3;
        var labels = ReadPalette(image, grid, maximumLabel, keepUnknown: false, out var distinct);
        return labels is not null && distinct >= 3 ? new PotionMotionBoard(labels) : null;
    }

    /// <summary>Reports samples even when the board has unresolved cells.
    /// This path supplies row labels for archived replay, not a usable move board.</summary>
    internal static string[][]? InspectReplayPalette(Bitmap image, PotionMotionGrid grid) =>
        ReadPalette(image, grid, maximumLabel: BottleNames.Length - 1, keepUnknown: true, out _);

    private static string[][]? ReadPalette(Bitmap image, PotionMotionGrid grid, int maximumLabel, bool keepUnknown,
        out int distinctCount)
    {
        distinctCount = 0;
        if (!ModuleRecognition.ValidGeometry(image.Size) || !HasNormalizedCorners(grid)) return null;

        const int rows = 6, columns = 7;
        var minWidth = Math.Min(grid.TopRight.X - grid.TopLeft.X, grid.BottomRight.X - grid.BottomLeft.X) * image.Width;
        var minHeight = Math.Min(grid.BottomLeft.Y - grid.TopLeft.Y, grid.BottomRight.Y - grid.TopRight.Y) * image.Height;
        var pitch = Math.Min(minWidth / (columns - 1), minHeight / (rows - 1));
        if (pitch < 14) return null;
        var radius = Math.Max(2, (int)(pitch * .075f));

        var labels = new string[rows][];
        var distinct = new HashSet<int>();
        for (int row = 0; row < rows; row++)
        {
            labels[row] = new string[columns];
            float v = row / (float)(rows - 1);
            for (int column = 0; column < columns; column++)
            {
                float u = column / (float)(columns - 1);
                var top = Interpolate(grid.TopLeft, grid.TopRight, u);
                var bottom = Interpolate(grid.BottomLeft, grid.BottomRight, u);
                var center = Interpolate(top, bottom, v);
                int x = (int)Math.Round(center.X * image.Width);
                int y = (int)Math.Round(center.Y * image.Height);
                if (x < radius || x + radius >= image.Width || y < radius || y + radius >= image.Height) return null;
                var label = maximumLabel >= RingLabel && LooksLikeRing(image, x, y, pitch) ? RingLabel : ReadBottle(image, x, y, radius);
                if (label < 0 || label > maximumLabel)
                {
                    if (!keepUnknown) return null;
                    labels[row][column] = "unknown";
                    continue;
                }
                distinct.Add(label);
                labels[row][column] = BottleNames[label];
            }
        }
        distinctCount = distinct.Count;
        return labels;
    }

    private static bool HasNormalizedCorners(PotionMotionGrid grid)
    {
        PointF[] corners = [grid.TopLeft, grid.TopRight, grid.BottomRight, grid.BottomLeft];
        return corners.All(point => point.X is > 0 and < 1 && point.Y is > 0 and < 1);
    }

    private static PointF Interpolate(PointF start, PointF finish, float fraction) =>
        new(start.X + (finish.X - start.X) * fraction, start.Y + (finish.Y - start.Y) * fraction);

    private static bool LooksLikeRing(Bitmap image, int x, int y, float pitch)
    {
        if (!IsRingHole(image.GetPixel(x, y))) return false;
        var centerOffset = Math.Max(1, (int)Math.Round(pitch * .037f));
        var outerRadius = (int)Math.Round(pitch * .29f);
        if (x < outerRadius || x + outerRadius >= image.Width || y < outerRadius || y + outerRadius >= image.Height ||
            !IsRingHole(image.GetPixel(x - centerOffset, y)) || !IsRingHole(image.GetPixel(x + centerOffset, y)))
            return false;

        // A red hole alone also matches empty slots. Require the bronze rim
        // around the center at the scale measured on the settled board.
        int innerRadius = (int)Math.Round(pitch * .19f);
        int middleRadius = (innerRadius + outerRadius) / 2;
        int supportedDirections = 0;
        foreach (var direction in RingDirections)
        {
            if (IsRingRim(innerRadius, direction) || IsRingRim(middleRadius, direction) ||
                IsRingRim(outerRadius, direction)) supportedDirections++;
        }
        return supportedDirections >= 7;

        bool IsRingRim(int distance, PointF direction)
        {
            var pixel = image.GetPixel(x + (int)Math.Round(direction.X * distance), y + (int)Math.Round(direction.Y * distance));
            return pixel.R >= 128 && 100 * pixel.G >= 72 * pixel.R && pixel.G < pixel.R &&
                100 * pixel.B >= 50 * pixel.R && 100 * pixel.B <= 90 * pixel.R && pixel.G - pixel.B >= 10;
        }
    }

    private static bool IsRingHole(Color pixel) =>
        pixel.R is >= 60 and < 170 && pixel.G <= 42 && pixel.B <= 70 && pixel.R > 2 * pixel.B;

    private static int ReadBottle(Bitmap image, int x, int y, int radius)
    {
        Span<int> votes = stackalloc int[BottleNames.Length];
        votes.Clear();
        for (int dy = -2; dy <= 2; dy++)
            for (int dx = -2; dx <= 2; dx++)
            {
                var pixel = image.GetPixel(x + dx * radius / 2, y + dy * radius / 2);
                var label = Classify(pixel);
                if (label >= 0) votes[label]++;
            }

        // Seventeen agreeing pixels allow antialiasing and highlights without
        // treating a mixed or empty region as a bottle.
        for (int label = 0; label < votes.Length; label++)
            if (votes[label] >= 17) return label;
        return -1;
    }

    private static int Classify(Color pixel)
    {
        int high = Math.Max(pixel.R, Math.Max(pixel.G, pixel.B));
        int low = Math.Min(pixel.R, Math.Min(pixel.G, pixel.B));
        if (high < 138 || high - low < high * .32f) return -1;
        return pixel.GetHue() switch
        {
            >= 343 or <= 12 when high >= 168 => 0,
            >= 20 and <= 46 => 1,
            >= 48 and <= 66 => 2,
            >= 87 and <= 108 => 3,
            >= 111 and <= 142 => 4,
            >= 153 and <= 196 => 5,
            >= 200 and <= 217 => 6,
            >= 250 and <= 275 => 7,
            >= 285 and <= 326 when high >= 168 => 8,
            _ => -1
        };
    }
}
