using System.Collections.Concurrent;
using System.Diagnostics;
using System.Drawing.Drawing2D;
using System.Drawing.Imaging;
using System.Runtime.InteropServices;

namespace ProjectMaelstrom.Utilities;

/// <summary>
/// Result of locating a labeled button/control template inside a screenshot across
/// resolution, UI-scale, and position changes.
/// </summary>
internal sealed record ButtonMatchResult(
    string Label,
    Rectangle PixelBounds,
    RectangleF NormalizedBounds,
    PointF NormalizedCenter,
    double Scale,
    double Confidence,
    double SearchDurationMs);

/// <summary>
/// Pure-C# multi-scale zero-mean normalized cross-correlation (ZNCC) template matcher
/// ("find this button in the image") so teaching/learning routines survive resolution,
/// UI-scale, and button-position changes.
/// </summary>
internal static class TemplateButtonFinder
{
    private sealed record CachedScaledTemplate(int Width, int Height, float[] Luma, double Mean, double Std);

    internal static readonly double[] DefaultScales = [0.65, 0.75, 0.85, 1.0, 1.15, 1.25, 1.40];
    private static readonly ConcurrentDictionary<(long Signature, double Scale), CachedScaledTemplate> ScaleCache = new();
    private static double _lastMatchedScale = 1.0;

    /// <summary>
    /// Searches <paramref name="frame"/> for <paramref name="template"/> (labeled <paramref name="label"/>),
    /// trying <paramref name="hintRegion"/> first if provided, then falling back to the full frame.
    /// Returns <see langword="null"/> if no match meets <paramref name="minConfidence"/>.
    /// </summary>
    internal static ButtonMatchResult? Find(
        Bitmap frame,
        Bitmap template,
        string label,
        Rectangle? hintRegion = null,
        double[]? scales = null,
        double minConfidence = 0.80)
    {
        ArgumentNullException.ThrowIfNull(frame);
        ArgumentNullException.ThrowIfNull(template);
        ArgumentException.ThrowIfNullOrWhiteSpace(label);
        if (frame.Width < 4 || frame.Height < 4 || template.Width < 4 || template.Height < 4)
            return null;

        var sw = Stopwatch.StartNew();
        var scaleList = scales is { Length: > 0 }
            ? scales
            : OrderScalesAroundLastMatched(DefaultScales, Volatile.Read(ref _lastMatchedScale));
        long tplSig = ComputeTemplateSignature(template);

        // Fast path: check expanded hint region first if supplied.
        if (hintRegion is { } hint)
        {
            var clippedHint = Rectangle.Intersect(hint, new Rectangle(0, 0, frame.Width, frame.Height));
            if (clippedHint.Width >= 8 && clippedHint.Height >= 8)
            {
                if (scales is null && TryNativeRustFind(frame, template, label, clippedHint, minConfidence, sw) is { } nativeLocal)
                    return nativeLocal;
                var local = SearchRegion(frame, template, tplSig, label, clippedHint, scaleList, minConfidence, sw);
                if (local is not null)
                {
                    Volatile.Write(ref _lastMatchedScale, local.Scale);
                    return local;
                }
            }
        }

        // Full-frame fallback when button moved or resolution/scale shifted outside hint.
        var fullRegion = new Rectangle(0, 0, frame.Width, frame.Height);
        if (scales is null && TryNativeRustFind(frame, template, label, fullRegion, minConfidence, sw) is { } nativeFull)
            return nativeFull;
        var match = SearchRegion(frame, template, tplSig, label, fullRegion, scaleList, minConfidence, sw);
        if (match is not null) Volatile.Write(ref _lastMatchedScale, match.Scale);
        return match;
    }

    private static ButtonMatchResult? TryNativeRustFind(
        Bitmap frame,
        Bitmap template,
        string label,
        Rectangle region,
        double minConfidence,
        Stopwatch sw)
    {
        var frameBgra = ExtractBgra(frame, region);
        var tplBgra = ExtractBgra(template, new Rectangle(0, 0, template.Width, template.Height));
        if (!MaelstromRustBridge.TryFindTemplateBgra(
            frameBgra, region.Width, region.Height,
            tplBgra, template.Width, template.Height,
            minConfidence, out var hit))
            return null;

        Volatile.Write(ref _lastMatchedScale, hit.Scale);
        var bounds = new Rectangle(region.X + hit.X, region.Y + hit.Y, hit.Width, hit.Height);
        var norm = new RectangleF(
            bounds.X / (float)frame.Width,
            bounds.Y / (float)frame.Height,
            bounds.Width / (float)frame.Width,
            bounds.Height / (float)frame.Height);
        return new ButtonMatchResult(
            Label: label,
            PixelBounds: bounds,
            NormalizedBounds: norm,
            NormalizedCenter: new PointF(norm.X + norm.Width / 2f, norm.Y + norm.Height / 2f),
            Scale: hit.Scale,
            Confidence: Math.Round(hit.Confidence, 4),
            SearchDurationMs: Math.Round(sw.Elapsed.TotalMilliseconds, 3));
    }

    private static byte[] ExtractBgra(Bitmap bitmap, Rectangle region)
    {
        var data = bitmap.LockBits(region, ImageLockMode.ReadOnly, PixelFormat.Format32bppArgb);
        try
        {
            int rowBytes = region.Width * 4;
            var bgra = new byte[rowBytes * region.Height];
            for (int y = 0; y < region.Height; y++)
                Marshal.Copy(IntPtr.Add(data.Scan0, y * data.Stride), bgra, y * rowBytes, rowBytes);
            return bgra;
        }
        finally
        {
            bitmap.UnlockBits(data);
        }
    }

    private static double[] OrderScalesAroundLastMatched(double[] scales, double preferred) =>
        scales.OrderBy(s => Math.Abs(s - preferred)).ToArray();

    private static long ComputeTemplateSignature(Bitmap template)
    {
        var luma = ExtractLuma(template, new Rectangle(0, 0, template.Width, template.Height), out int w, out int h);
        unchecked
        {
            long hash = 17;
            hash = hash * 31 + w;
            hash = hash * 31 + h;
            int step = Math.Max(1, luma.Length / 32);
            for (int i = 0; i < luma.Length; i += step)
                hash = hash * 31 + (int)luma[i];
            return hash;
        }
    }

    private static CachedScaledTemplate? GetOrCreateScaledTemplate(Bitmap template, long sig, double scale)
    {
        if (ScaleCache.Count > 128) ScaleCache.Clear();
        return ScaleCache.GetOrAdd((sig, scale), key =>
        {
            int tW = Math.Max(4, (int)Math.Round(template.Width * key.Scale));
            int tH = Math.Max(4, (int)Math.Round(template.Height * key.Scale));
            using var scaledTpl = ResizeBitmap(template, tW, tH);
            var tplLuma = ExtractLuma(scaledTpl, new Rectangle(0, 0, tW, tH), out _, out _);
            if (!ComputeTemplateStats(tplLuma, out double tplMean, out double tplStd))
                return new CachedScaledTemplate(tW, tH, tplLuma, 0, 0);
            return new CachedScaledTemplate(tW, tH, tplLuma, tplMean, tplStd);
        });
    }

    private static ButtonMatchResult? SearchRegion(
        Bitmap frame,
        Bitmap template,
        long tplSig,
        string label,
        Rectangle region,
        double[] scales,
        double minConfidence,
        Stopwatch sw)
    {
        var frameLuma = ExtractLuma(frame, region, out int fW, out int fH);
        ButtonMatchResult? best = null;

        foreach (var scale in scales)
        {
            var cached = GetOrCreateScaledTemplate(template, tplSig, scale);
            if (cached is null || cached.Std < 1e-3) continue;
            int tW = cached.Width, tH = cached.Height;
            if (tW > fW || tH > fH) continue;
            var tplLuma = cached.Luma;
            double tplMean = cached.Mean, tplStd = cached.Std;

            int coarseStep = Math.Max(1, Math.Min(tW, tH) >= 24 ? 3 : 2);
            double bestCoarseScore = double.NegativeInfinity;
            int bestCoarseX = 0, bestCoarseY = 0;

            for (int y = 0; y <= fH - tH; y += coarseStep)
            {
                for (int x = 0; x <= fW - tW; x += coarseStep)
                {
                    double score = ComputeZncc(frameLuma, fW, x, y, tplLuma, tW, tH, tplMean, tplStd, sampleStride: coarseStep);
                    if (score > bestCoarseScore)
                    {
                        bestCoarseScore = score;
                        bestCoarseX = x;
                        bestCoarseY = y;
                    }
                }
            }

            if (bestCoarseScore < minConfidence - 0.15) continue;

            // Fine refinement in +/- coarseStep neighborhood at full pixel precision.
            int minX = Math.Max(0, bestCoarseX - coarseStep);
            int maxX = Math.Min(fW - tW, bestCoarseX + coarseStep);
            int minY = Math.Max(0, bestCoarseY - coarseStep);
            int maxY = Math.Min(fH - tH, bestCoarseY + coarseStep);

            for (int y = minY; y <= maxY; y++)
            {
                for (int x = minX; x <= maxX; x++)
                {
                    double score = ComputeZncc(frameLuma, fW, x, y, tplLuma, tW, tH, tplMean, tplStd, sampleStride: 1);
                    if (score >= minConfidence && (best is null || score > best.Confidence))
                    {
                        var bounds = new Rectangle(region.X + x, region.Y + y, tW, tH);
                        var norm = new RectangleF(
                            bounds.X / (float)frame.Width,
                            bounds.Y / (float)frame.Height,
                            bounds.Width / (float)frame.Width,
                            bounds.Height / (float)frame.Height);
                        var center = new PointF(norm.X + norm.Width / 2f, norm.Y + norm.Height / 2f);
                        best = new ButtonMatchResult(
                            Label: label,
                            PixelBounds: bounds,
                            NormalizedBounds: norm,
                            NormalizedCenter: center,
                            Scale: scale,
                            Confidence: Math.Round(score, 4),
                            SearchDurationMs: Math.Round(sw.Elapsed.TotalMilliseconds, 3));
                    }
                }
            }
        }

        return best;
    }

    private static Bitmap ResizeBitmap(Bitmap source, int width, int height)
    {
        var dest = new Bitmap(width, height, PixelFormat.Format32bppArgb);
        using var g = Graphics.FromImage(dest);
        g.InterpolationMode = InterpolationMode.Bilinear;
        g.DrawImage(source, new Rectangle(0, 0, width, height), new Rectangle(0, 0, source.Width, source.Height), GraphicsUnit.Pixel);
        return dest;
    }

    private static float[] ExtractLuma(Bitmap bitmap, Rectangle region, out int width, out int height)
    {
        width = region.Width;
        height = region.Height;
        var data = bitmap.LockBits(region, ImageLockMode.ReadOnly, PixelFormat.Format32bppArgb);
        try
        {
            int stride = data.Stride;
            byte[] raw = new byte[Math.Abs(stride) * height];
            Marshal.Copy(data.Scan0, raw, 0, raw.Length);
            var luma = new float[width * height];
            for (int y = 0; y < height; y++)
            {
                int rowOffset = y * stride;
                int dstOffset = y * width;
                for (int x = 0; x < width; x++)
                {
                    int px = rowOffset + x * 4;
                    // BT.601 luma from BGRA
                    luma[dstOffset + x] = 0.114f * raw[px] + 0.587f * raw[px + 1] + 0.299f * raw[px + 2];
                }
            }
            return luma;
        }
        finally
        {
            bitmap.UnlockBits(data);
        }
    }

    private static bool ComputeTemplateStats(float[] tpl, out double mean, out double std)
    {
        double sum = 0;
        for (int i = 0; i < tpl.Length; i++) sum += tpl[i];
        mean = sum / tpl.Length;

        double sq = 0;
        for (int i = 0; i < tpl.Length; i++)
        {
            double d = tpl[i] - mean;
            sq += d * d;
        }
        std = Math.Sqrt(sq);
        return std > 0;
    }

    private static double ComputeZncc(
        float[] frame, int fW, int offsetX, int offsetY,
        float[] tpl, int tW, int tH, double tplMean, double tplStd, int sampleStride)
    {
        double fSum = 0;
        int count = 0;
        for (int ty = 0; ty < tH; ty += sampleStride)
        {
            int fRow = (offsetY + ty) * fW + offsetX;
            for (int tx = 0; tx < tW; tx += sampleStride)
            {
                fSum += frame[fRow + tx];
                count++;
            }
        }
        if (count == 0) return -1;
        double fMean = fSum / count;

        double num = 0, fSq = 0, tSq = 0;
        for (int ty = 0; ty < tH; ty += sampleStride)
        {
            int fRow = (offsetY + ty) * fW + offsetX;
            int tRow = ty * tW;
            for (int tx = 0; tx < tW; tx += sampleStride)
            {
                double fd = frame[fRow + tx] - fMean;
                double td = tpl[tRow + tx] - tplMean;
                num += fd * td;
                fSq += fd * fd;
                tSq += td * td;
            }
        }

        double denom = sampleStride == 1 ? Math.Sqrt(fSq) * tplStd : Math.Sqrt(fSq * tSq);
        return denom < 1e-6 ? -1 : num / denom;
    }
}
