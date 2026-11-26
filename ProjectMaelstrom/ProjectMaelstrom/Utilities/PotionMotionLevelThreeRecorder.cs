using System.Drawing.Imaging;
using System.Runtime.InteropServices;

namespace ProjectMaelstrom.Utilities;

/// <summary>Collects one paired level-three observation from existing captures.
/// It cannot return a playable board or extend the owned capture window.</summary>
internal sealed class PotionMotionLevelThreeRecorder(string directory) : IDisposable
{
    internal const string ReportName = "potion-motion-level-3-pair.json";
    private const int ResultSampleLimit = 8;
    private static readonly Rectangle Crop = new(958, 455, 617, 630);
    private Sample? _previous;
    private int _resultSamples;
    private sealed record Sample(Bitmap Image, int Sequence, double Stamp, int Score, string[][] Rows);

    internal string Status { get; private set; } = "not-observed";

    internal bool TryReserveResultSample()
    {
        if (Status != "not-observed" || _resultSamples >= ResultSampleLimit) return false;
        _resultSamples++;
        return true;
    }

    internal void Observe(Bitmap image, int sequence, double stamp, int score)
    {
        if (Status is "recorded" or "storage-unavailable") return;
        var rows = image.Size == W101PotionMotionVision.QualifiedCaptureSize && double.IsFinite(stamp) && stamp >= 0 && score >= 0
            ? W101PotionMotionVision.InspectReplayPalette(image, W101PotionMotionVision.BastionOpeningGrid)
            : null;
        if (rows is null || rows.Any(row => row.Contains("unknown")) || new PotionMotionBoard(rows).FindMatches().Count != 0)
        {
            Reset();
            return;
        }

        Bitmap? current = null;
        try
        {
            current = image.Clone(Crop, PixelFormat.Format24bppRgb);
            var prior = _previous;
            if (prior is not null && sequence - prior.Sequence == 1 && stamp - prior.Stamp is >= 60 and <= ModuleRecognition.MaximumAgeMs &&
                score == prior.Score && rows.Zip(prior.Rows).All(pair => pair.First.AsSpan().SequenceEqual(pair.Second)) &&
                !SamePixels(prior.Image, current))
            {
                var firstName = "potion-motion-level-3-pair-1.bmp";
                var secondName = "potion-motion-level-3-pair-2.bmp";
                var firstPath = Path.Combine(directory, firstName);
                var secondPath = Path.Combine(directory, secondName);
                prior.Image.Save(firstPath, ImageFormat.Bmp);
                current.Save(secondPath, ImageFormat.Bmp);
                GameExperiments.WriteAtomic(Path.Combine(directory, ReportName), new
                {
                    observedLevel = 3,
                    score,
                    geometry = image.Size,
                    crop = Crop,
                    rows,
                    frames = new[]
                    {
                        new { file = firstName, captureMs = prior.Stamp, sha256 = GameExperiments.Digest(firstPath) },
                        new { file = secondName, captureMs = stamp, sha256 = GameExperiments.Digest(secondPath) }
                    }
                });
                Status = "recorded";
                Reset();
                return;
            }

            Reset();
            _previous = new(current, sequence, stamp, score, rows);
            current = null;
        }
        catch (Exception ex) when (ex is IOException or UnauthorizedAccessException or ExternalException)
        {
            Status = "storage-unavailable";
            Reset();
        }
        finally { current?.Dispose(); }
    }

    private static unsafe bool SamePixels(Bitmap earlier, Bitmap later)
    {
        var bounds = new Rectangle(Point.Empty, earlier.Size);
        var left = earlier.LockBits(bounds, ImageLockMode.ReadOnly, PixelFormat.Format24bppRgb);
        try
        {
            var right = later.LockBits(bounds, ImageLockMode.ReadOnly, PixelFormat.Format24bppRgb);
            try
            {
                var rowBytes = bounds.Width * 3;
                for (int y = 0; y < bounds.Height; y++)
                {
                    var firstRow = new ReadOnlySpan<byte>((byte*)left.Scan0 + y * left.Stride, rowBytes);
                    var secondRow = new ReadOnlySpan<byte>((byte*)right.Scan0 + y * right.Stride, rowBytes);
                    if (!firstRow.SequenceEqual(secondRow)) return false;
                }
                return true;
            }
            finally { later.UnlockBits(right); }
        }
        finally { earlier.UnlockBits(left); }
    }

    private void Reset()
    {
        _previous?.Image.Dispose();
        _previous = null;
    }

    public void Dispose() => Reset();
}
