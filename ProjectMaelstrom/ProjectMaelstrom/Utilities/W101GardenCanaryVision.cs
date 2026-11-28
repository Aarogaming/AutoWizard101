using System.Drawing.Imaging;
using System.Runtime.InteropServices;

namespace ProjectMaelstrom.Utilities;

/// <summary>
/// Normalized ROIs inside the Wizard101 plant inspection tooltip/popup for reading the designated
/// synced canary plant without cloud/VLM overhead.
/// </summary>
internal sealed record GardenCanaryRoiSpec(
    RectangleF ProgressBarRoi,
    RectangleF NeedBadgeStripRoi);

/// <summary>
/// Deterministic offline/live reading of a gardening canary plant's growth progress bar toward Elder,
/// reader confidence, wilting alert flag, and active needs strip presence.
/// Feeds <c>garden.canary_progress</c> and <c>garden.canary_confidence</c> into <see cref="W101SideActivityOperation"/>
/// and <see cref="W101DailyCircuitOperation"/>.
/// </summary>
internal sealed record GardenCanaryObservation(
    double ProgressToElder,
    double Confidence,
    bool HasActiveNeedsBadge,
    bool IsWiltingTintDetected,
    int SampledColumns,
    int FilledColumns);

/// <summary>
/// Lightweight offline/BGRA tooltip inspector for synced garden patches (no external model calls).
/// </summary>
internal static class W101GardenCanaryVision
{
    internal static readonly GardenCanaryRoiSpec DefaultRoi = new(
        ProgressBarRoi: new RectangleF(0.36f, 0.25f, 0.28f, 0.025f),
        NeedBadgeStripRoi: new RectangleF(0.36f, 0.29f, 0.28f, 0.055f));

    internal static GardenCanaryObservation InspectBitmap(
        Bitmap frame,
        GardenCanaryRoiSpec? roi = null)
    {
        ArgumentNullException.ThrowIfNull(frame);
        var data = frame.LockBits(
            new Rectangle(Point.Empty, frame.Size),
            ImageLockMode.ReadOnly,
            PixelFormat.Format32bppArgb);
        try
        {
            int rowBytes = frame.Width * 4;
            byte[] bgra = new byte[rowBytes * frame.Height];
            for (int y = 0; y < frame.Height; y++)
            {
                Marshal.Copy(IntPtr.Add(data.Scan0, y * data.Stride), bgra, y * rowBytes, rowBytes);
            }
            return InspectBgra(bgra, frame.Width, frame.Height, roi);
        }
        finally
        {
            frame.UnlockBits(data);
        }
    }

    internal static GardenCanaryObservation InspectBgra(
        byte[] bgra,
        int width,
        int height,
        GardenCanaryRoiSpec? roi = null)
    {
        if (bgra is null || width <= 0 || height <= 0 || bgra.Length < width * height * 4)
        {
            return new(0.0, 0.0, false, false, 0, 0);
        }

        var activeRoi = roi ?? DefaultRoi;
        var barRect = ClampNormRect(activeRoi.ProgressBarRoi, width, height);
        if (barRect.Width < 4 || barRect.Height < 1)
        {
            return new(0.0, 0.0, false, false, 0, 0);
        }

        // Measure column-by-column left-to-right monotonic bar fill (green/gold/amber progress bar vs dark track)
        // plus spatial consistency so obscured or unaligned frames drop Confidence < 0.90.
        int filledCols = 0;
        int contiguousPrefixCols = 0;
        bool prefixBroken = false;
        int trackLikeCols = 0;
        int wiltOrangeCols = 0;

        for (int x = barRect.Left; x < barRect.Right; x++)
        {
            int brightHits = 0;
            int darkTrackHits = 0;
            int wiltHits = 0;
            for (int y = barRect.Top; y < barRect.Bottom; y++)
            {
                int idx = (y * width + x) * 4;
                byte b = bgra[idx + 0];
                byte g = bgra[idx + 1];
                byte r = bgra[idx + 2];

                bool isWiltAmber = r >= 180 && g >= 75 && g <= 155 && b <= 65;
                bool isBrightProgress = isWiltAmber || (g >= 145 && g > b + 25) || (r >= 170 && g >= 140 && b <= 95);
                bool isTrackBg = r <= 75 && g <= 75 && b <= 80;

                if (isBrightProgress) brightHits++;
                if (isWiltAmber) wiltHits++;
                if (isTrackBg) darkTrackHits++;
            }

            int h = Math.Max(1, barRect.Height);
            bool colFilled = brightHits * 2 >= h;
            bool colTrack = !colFilled && darkTrackHits * 2 >= h;
            if (colFilled)
            {
                filledCols++;
                if (!prefixBroken)
                    contiguousPrefixCols++;
                if (wiltHits * 2 >= h)
                    wiltOrangeCols++;
            }
            else
            {
                prefixBroken = true;
                if (colTrack)
                    trackLikeCols++;
            }
        }

        int totalCols = barRect.Width;
        double progress = (double)contiguousPrefixCols / totalCols;

        // Confidence tracks how cleanly the ROI divides into contiguous filled progress + dark unfilled track.
        int accountedCols = contiguousPrefixCols + trackLikeCols;
        double structuralCoherence = (double)accountedCols / totalCols;
        double nonPrefixNoise = Math.Max(0, filledCols - contiguousPrefixCols) / (double)totalCols;
        double confidence = Math.Clamp(structuralCoherence - nonPrefixNoise, 0.0, 1.0);

        bool hasNeedBadges = DetectActiveNeedBadges(bgra, width, height, activeRoi.NeedBadgeStripRoi);
        bool isWilting = wiltOrangeCols >= Math.Max(2, filledCols / 2) && filledCols > 0;

        return new(
            ProgressToElder: Math.Round(progress, 4),
            Confidence: Math.Round(confidence, 4),
            HasActiveNeedsBadge: hasNeedBadges,
            IsWiltingTintDetected: isWilting,
            SampledColumns: totalCols,
            FilledColumns: filledCols);
    }

    private static bool DetectActiveNeedBadges(byte[] bgra, int width, int height, RectangleF normStrip)
    {
        var rect = ClampNormRect(normStrip, width, height);
        if (rect.Width <= 0 || rect.Height <= 0)
            return false;

        int saturatedUiPixels = 0;
        int totalPixels = rect.Width * rect.Height;
        for (int y = rect.Top; y < rect.Bottom; y++)
        {
            for (int x = rect.Left; x < rect.Right; x++)
            {
                int idx = (y * width + x) * 4;
                byte b = bgra[idx + 0];
                byte g = bgra[idx + 1];
                byte r = bgra[idx + 2];
                int maxC = Math.Max(r, Math.Max(g, b));
                int minC = Math.Min(r, Math.Min(g, b));
                if (maxC >= 150 && (maxC - minC) >= 70)
                    saturatedUiPixels++;
            }
        }

        // At least 6% saturated icon pixels inside the badge strip signals an active need icon (Water/Sun/Music/Magic/Pollination/Pest).
        return totalPixels > 0 && (double)saturatedUiPixels / totalPixels >= 0.06;
    }

    private static Rectangle ClampNormRect(RectangleF norm, int width, int height)
    {
        int x = Math.Clamp((int)Math.Round(norm.X * width), 0, Math.Max(0, width - 1));
        int y = Math.Clamp((int)Math.Round(norm.Y * height), 0, Math.Max(0, height - 1));
        int right = Math.Clamp((int)Math.Round((norm.X + norm.Width) * width), x, width);
        int bottom = Math.Clamp((int)Math.Round((norm.Y + norm.Height) * height), y, height);
        return Rectangle.FromLTRB(x, y, right, bottom);
    }
}
