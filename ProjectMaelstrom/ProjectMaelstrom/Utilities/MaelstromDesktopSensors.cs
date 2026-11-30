namespace ProjectMaelstrom.Utilities;

/// <summary>
/// Game-agnostic desktop BGRA perception primitives driven purely by normalized [0..1] ROIs
/// from any game adapter's calibration files. Reusable across Wizard101, Minecraft, Dodge, and
/// general desktop workflows without hardcoding game-specific schemas.
/// </summary>
internal static class MaelstromDesktopSensors
{
    internal static double MeasureColorFraction(
        byte[] bgra,
        int width,
        int height,
        RectangleF normRect,
        Func<byte, byte, byte, bool> predicate,
        int strideStep = 2)
    {
        var px = ToPixelRect(normRect, width, height);
        if (px.Width <= 0 || px.Height <= 0 || bgra is null || bgra.Length < width * height * 4)
            return 0.0;

        int step = Math.Max(1, strideStep);
        int total = 0, hits = 0;
        for (int y = px.Top; y < px.Bottom; y += step)
        {
            for (int x = px.Left; x < px.Right; x += step)
            {
                int idx = (y * width + x) * 4;
                if (idx + 2 >= bgra.Length)
                    continue;
                total++;
                if (predicate(bgra[idx], bgra[idx + 1], bgra[idx + 2]))
                    hits++;
            }
        }
        return total == 0 ? 0.0 : (double)hits / total;
    }

    internal static bool IsRedChromaInvariant(byte b, byte g, byte r)
    {
        // Illumination-invariant red/warmth chroma check (resilient to night/fog dimming).
        int max = Math.Max(r, Math.Max(g, b));
        int min = Math.Min(r, Math.Min(g, b));
        if (max < 48)
            return false;
        double saturation = (double)(max - min) / max;
        return saturation >= 0.45 && r >= g * 1.45 && r >= b * 1.45;
    }

    internal static double ReadBarGaugeHorizontal(
        byte[] bgra,
        int width,
        int height,
        RectangleF normRect,
        Func<byte, byte, byte, bool> filledPredicate)
    {
        var px = ToPixelRect(normRect, width, height);
        if (px.Width <= 0 || px.Height <= 0 || bgra is null || bgra.Length < width * height * 4)
            return 0.0;

        int filledCols = 0;
        for (int x = px.Left; x < px.Right; x++)
        {
            int colHits = 0;
            for (int y = px.Top; y < px.Bottom; y++)
            {
                int idx = (y * width + x) * 4;
                if (idx + 2 < bgra.Length && filledPredicate(bgra[idx], bgra[idx + 1], bgra[idx + 2]))
                    colHits++;
            }
            if (colHits * 2 >= Math.Max(1, px.Height))
                filledCols++;
        }
        return (double)filledCols / Math.Max(1, px.Width);
    }

    internal static List<(double Nx, double Ny)> FindCentroidsInGrid(
        byte[] bgra,
        int width,
        int height,
        RectangleF normArea,
        int cols,
        int rows,
        Func<byte, byte, byte, bool> predicate,
        double minFraction,
        int maxCount)
    {
        var result = new List<(double Nx, double Ny)>();
        float cw = normArea.Width / Math.Max(1, cols);
        float ch = normArea.Height / Math.Max(1, rows);
        for (int r = 0; r < rows; r++)
        {
            for (int c = 0; c < cols; c++)
            {
                var cell = new RectangleF(normArea.Left + c * cw, normArea.Top + r * ch, cw, ch);
                if (MeasureColorFraction(bgra, width, height, cell, predicate) >= minFraction)
                {
                    result.Add((cell.Left + cw * 0.5, cell.Top + ch * 0.5));
                    if (result.Count >= maxCount)
                        return result;
                }
            }
        }
        return result;
    }

    internal static Rectangle ToPixelRect(RectangleF norm, int width, int height)
    {
        int x1 = Math.Clamp((int)Math.Floor(norm.Left * width), 0, Math.Max(0, width - 1));
        int y1 = Math.Clamp((int)Math.Floor(norm.Top * height), 0, Math.Max(0, height - 1));
        int x2 = Math.Clamp((int)Math.Ceiling(norm.Right * width), x1, width);
        int y2 = Math.Clamp((int)Math.Ceiling(norm.Bottom * height), y1, height);
        return Rectangle.FromLTRB(x1, y1, x2, y2);
    }
}

/// <summary>
/// Resolution- and UI-scale-aware ROI specification. Supports flat [0..1] normalized rects
/// as well as anchored logical-pixel rects (<c>minecraft-gui</c>, <c>height-ratio</c>, <c>fit-aspect</c>).
/// </summary>
internal sealed record MaelstromRoiSpec(
    RectangleF Normalized,
    string? Anchor = null,
    double Dx = 0,
    double Dy = 0,
    double Dw = 0,
    double Dh = 0,
    string ScaleMode = "proportional",
    int ReferenceWidth = 1280,
    int ReferenceHeight = 720,
    int? UiScale = null)
{
    internal bool IsAnchored => !string.IsNullOrWhiteSpace(Anchor);

    internal Rectangle ResolvePixelRect(int width, int height, int? explicitUiScale = null)
    {
        if (width <= 0 || height <= 0)
            return Rectangle.Empty;
        if (!IsAnchored)
            return MaelstromDesktopSensors.ToPixelRect(Normalized, width, height);

        double scale = ResolveScale(width, height, explicitUiScale);
        var (ox, oy) = Anchor!.ToLowerInvariant() switch
        {
            "top-left" => (0.0, 0.0),
            "top-right" => ((double)width, 0.0),
            "bottom-left" => (0.0, (double)height),
            "bottom-right" => ((double)width, (double)height),
            "bottom-center" => (width * 0.5, (double)height),
            "center" => (width * 0.5, height * 0.5),
            _ => throw new InvalidDataException($"Unsupported ROI anchor '{Anchor}'."),
        };

        int x1 = Math.Clamp((int)Math.Floor(ox + Dx * scale), 0, Math.Max(0, width - 1));
        int y1 = Math.Clamp((int)Math.Floor(oy + Dy * scale), 0, Math.Max(0, height - 1));
        int x2 = Math.Clamp((int)Math.Ceiling(ox + (Dx + Dw) * scale), x1, width);
        int y2 = Math.Clamp((int)Math.Ceiling(oy + (Dy + Dh) * scale), y1, height);
        return Rectangle.FromLTRB(x1, y1, x2, y2);
    }

    internal RectangleF ToNormalizedRect(int width, int height, int? explicitUiScale = null)
    {
        if (!IsAnchored || width <= 0 || height <= 0)
            return Normalized;
        var px = ResolvePixelRect(width, height, explicitUiScale);
        return new RectangleF(
            px.X / (float)width,
            px.Y / (float)height,
            Math.Max(0.0001f, px.Width / (float)width),
            Math.Max(0.0001f, px.Height / (float)height));
    }

    private double ResolveScale(int width, int height, int? explicitUiScale)
    {
        return ScaleMode.ToLowerInvariant() switch
        {
            "minecraft-gui" => Math.Clamp(
                explicitUiScale ?? UiScale ?? Math.Min(width / 320, height / 240),
                1,
                4),
            "height-ratio" => height / (double)(ReferenceHeight > 0 ? ReferenceHeight : 720),
            "fit-aspect" => Math.Min(
                width / (double)(ReferenceWidth > 0 ? ReferenceWidth : 1280),
                height / (double)(ReferenceHeight > 0 ? ReferenceHeight : 720)),
            _ => 1.0,
        };
    }
}
