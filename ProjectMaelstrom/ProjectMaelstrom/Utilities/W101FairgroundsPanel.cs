using Emgu.CV;
using Emgu.CV.CvEnum;
using ProjectMaelstrom.Modules.ImageRecognition;

namespace ProjectMaelstrom.Utilities;

/// <summary>Shared Fairgrounds panel buttons. Every minigame panel draws the same PLAY! button
/// and close X at the same place on the 2544×1372 window capture (verified pixel-identical on
/// the Conjuration, Potion Motion, Dueling Diego, Doodle Doug and Skull Riders instructions
/// pages, 2026-11-25). Templates are matched only inside small fixed regions, so a read takes
/// milliseconds and needs no OCR.</summary>
internal sealed class W101FairgroundsPanel : IDisposable
{
    internal const double Threshold = 0.9;
    internal static readonly Size Geometry = new(2544, 1372);
    // Template positions on the calibrated capture; the search allows a small drift.
    internal static readonly Rectangle PlayAt = Rectangle.FromLTRB(1197, 1027, 1348, 1059);
    // The High Scores page draws its own PLAY! button 4 px left (scores 0.58 against the instructions one).
    internal static readonly Rectangle ScoresPlayAt = Rectangle.FromLTRB(1193, 1027, 1344, 1059);
    internal static readonly Rectangle CloseAt = Rectangle.FromLTRB(1704, 1024, 1761, 1078);
    // Multi-page instructions: the red next-page arrow (1.00 on every multi-page game, 0.04 on single-page ones).
    internal static readonly Rectangle NextAt = Rectangle.FromLTRB(1710, 790, 1756, 836);
    private const int Drift = 12;

    internal sealed record Buttons(RectangleF? Play, RectangleF? Close, double PlayScore, double CloseScore, RectangleF? Next = null);

    private readonly Mat _play;
    private readonly Mat? _scoresPlay;
    private readonly Mat _close;
    private readonly Mat? _next;

    internal W101FairgroundsPanel(string directory)
    {
        _play = Load(Path.Combine(directory, "play.png"), PlayAt.Size);
        var scores = Path.Combine(directory, "play-scores.png");
        _scoresPlay = File.Exists(scores) ? Load(scores, ScoresPlayAt.Size) : null;
        _close = Load(Path.Combine(directory, "close.png"), CloseAt.Size);
        var next = Path.Combine(directory, "next.png");
        _next = File.Exists(next) ? Load(next, NextAt.Size) : null;
    }

    /// <summary>Templates ship with the app under Resources/Templates/Fairgrounds.</summary>
    internal static string DefaultDirectory() => Path.Combine(AppContext.BaseDirectory, "Resources", "Templates", "Fairgrounds");

    /// <summary>Loads the shipped templates, or null when they are missing (callers fall back to OCR).</summary>
    internal static W101FairgroundsPanel? TryLoadDefault()
    {
        try { return new W101FairgroundsPanel(DefaultDirectory()); }
        catch (InvalidDataException) { return null; }
    }

    private static Mat Load(string path, Size expected)
    {
        if (!File.Exists(path) || new FileInfo(path).Length > 100_000) throw new InvalidDataException($"Missing or oversized panel template: {path}");
        var mat = new Mat(path, ImreadModes.Color);
        if (mat.Size != expected)
        {
            mat.Dispose();
            throw new InvalidDataException($"Panel template {Path.GetFileName(path)} has an unexpected size.");
        }
        return mat;
    }

    /// <summary>Returns the buttons present on this capture, or null for an uncalibrated geometry.</summary>
    internal Buttons? Read(Bitmap capture)
    {
        if (capture.Size != Geometry) return null;
        // Saved evidence loads as 24-bit; normalize so the Mat conversion is always BGRA.
        using var normalized = capture.PixelFormat == System.Drawing.Imaging.PixelFormat.Format32bppArgb ? null :
            capture.Clone(new Rectangle(Point.Empty, capture.Size), System.Drawing.Imaging.PixelFormat.Format32bppArgb);
        using var image = BitmapExtension.ToMat(normalized ?? capture);
        using var color = new Mat();
        if (image.NumberOfChannels == 4) CvInvoke.CvtColor(image, color, ColorConversion.Bgra2Bgr);
        var source = image.NumberOfChannels == 4 ? color : image;
        var (play, playScore) = Best(source, _play, PlayAt);
        if (play is null && _scoresPlay is not null) (play, playScore) = Best(source, _scoresPlay, ScoresPlayAt);
        var (close, closeScore) = Best(source, _close, CloseAt);
        var nextPage = _next is null ? null : Best(source, _next, NextAt).Bounds;
        return new(play, close, playScore, closeScore, nextPage);
    }

    private static (RectangleF? Bounds, double Score) Best(Mat source, Mat template, Rectangle at)
    {
        var region = Rectangle.Inflate(at, Drift, Drift);
        var matches = TemplateMatcher.FindDistinctMatches(source, template, region, Threshold);
        // One clear peak only; two peaks inside a few pixels would be ambiguous.
        return matches.Length == 1 ? (matches[0].Location, matches[0].Score) : (null, matches.Length > 1 ? -1 : 0);
    }

    public void Dispose()
    {
        _play.Dispose();
        _scoresPlay?.Dispose();
        _close.Dispose();
        _next?.Dispose();
    }
}
