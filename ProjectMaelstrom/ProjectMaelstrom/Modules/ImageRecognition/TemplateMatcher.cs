using Emgu.CV;
using Emgu.CV.CvEnum;
using Emgu.CV.Structure;
using System.Drawing;

namespace ProjectMaelstrom.Modules.ImageRecognition;

public record TemplateMatchResult(bool Found, double Score, Rectangle Location, Point Center);

internal static class TemplateMatcher
{
    /// <summary>
    /// Finds the best match for a template within a source image using normalized cross-correlation.
    /// Returns a TemplateMatchResult with score and bounding box. Threshold is inclusive.
    /// </summary>
    public static TemplateMatchResult FindBestMatch(string sourcePath, string templatePath, double threshold = 0.8, Rectangle? region = null)
    {
        if (!File.Exists(sourcePath) || !File.Exists(templatePath))
        {
            return new TemplateMatchResult(false, 0, Rectangle.Empty, Point.Empty);
        }

        using var src = new Mat(sourcePath, ImreadModes.Color);
        using var tpl = new Mat(templatePath, ImreadModes.Color);

        if (region.HasValue)
        {
            var r = region.Value;
            r.Intersect(new Rectangle(0, 0, src.Width, src.Height));
            if (r.Width > 0 && r.Height > 0)
            {
                using var roi = new Mat(src, r);
                return MatchInternal(roi, tpl, threshold, r.Location);
            }
        }

        return MatchInternal(src, tpl, threshold, Point.Empty);
    }

    /// <summary>Ranks distinct peaks inside one validated region. A broad response around one peak stays one candidate.</summary>
    internal static TemplateMatchResult[] FindDistinctMatches(Mat source, Mat template, Rectangle region, double threshold)
    {
        if (template.Width <= 0 || template.Height <= 0 || template.Width > region.Width || template.Height > region.Height ||
            !new Rectangle(Point.Empty, source.Size).Contains(region)) return [];
        MCvScalar mean = default, deviation = default;
        CvInvoke.MeanStdDev(template, ref mean, ref deviation, null);
        if (Math.Max(deviation.V0, Math.Max(deviation.V1, deviation.V2)) < 1) return [];
        using var crop = new Mat(source, region);
        using var scores = new Mat();
        CvInvoke.MatchTemplate(crop, template, scores, TemplateMatchingType.CcoeffNormed);
        var matches = new List<TemplateMatchResult>();
        for (var index = 0; index < 16; index++)
        {
            double min = 0, best = 0;
            Point minLocation = default, peak = default;
            CvInvoke.MinMaxLoc(scores, ref min, ref best, ref minLocation, ref peak);
            if (!double.IsFinite(best) || best < threshold) break;
            var position = new Rectangle(peak.X + region.X, peak.Y + region.Y, template.Width, template.Height);
            matches.Add(new(true, best, position, new(position.X + position.Width / 2, position.Y + position.Height / 2)));
            var left = Math.Max(0, peak.X - template.Width / 2);
            var top = Math.Max(0, peak.Y - template.Height / 2);
            var right = Math.Min(scores.Width, peak.X + template.Width / 2 + 1);
            var bottom = Math.Min(scores.Height, peak.Y + template.Height / 2 + 1);
            using var exclusion = new Mat(scores, Rectangle.FromLTRB(left, top, right, bottom));
            exclusion.SetTo(new MCvScalar(-1));
        }
        return matches.ToArray();
    }

    private static TemplateMatchResult MatchInternal(Mat source, Mat template, double threshold, Point offset)
    {
        using var result = new Mat();
        CvInvoke.MatchTemplate(source, template, result, TemplateMatchingType.CcoeffNormed);
        double minVal = 0, maxVal = 0;
        Point minLoc = Point.Empty, maxLoc = Point.Empty;
        CvInvoke.MinMaxLoc(result, ref minVal, ref maxVal, ref minLoc, ref maxLoc);

        if (maxVal >= threshold)
        {
            var topLeft = new Point(maxLoc.X + offset.X, maxLoc.Y + offset.Y);
            var rect = new Rectangle(topLeft, template.Size);
            var center = new Point(rect.X + rect.Width / 2, rect.Y + rect.Height / 2);
            return new TemplateMatchResult(true, maxVal, rect, center);
        }

        return new TemplateMatchResult(false, maxVal, Rectangle.Empty, Point.Empty);
    }
}
