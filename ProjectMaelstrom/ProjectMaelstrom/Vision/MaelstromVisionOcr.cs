using System.Diagnostics;
using ProjectMaelstrom.Utilities;
using Windows.Media.Ocr;

namespace ProjectMaelstrom.Vision;

internal sealed record OcrWordBox(string Text, Rectangle PixelBounds);

internal sealed record OcrReadResult(
    string Text,
    IReadOnlyList<OcrWordBox> Words,
    double DurationMs,
    string Engine);

internal interface IOcrBackend
{
    string Name { get; }
    bool IsAvailable { get; }
    Task<OcrReadResult> RecognizeAsync(Bitmap frame, Rectangle? roi = null, CancellationToken token = default);
}

/// <summary>
/// Zero-dependency Windows Runtime OCR backend delegating region OCR and pixel-bound
/// mapping to <see cref="Utilities.MaelstromVision"/>.
/// </summary>
internal sealed class WindowsOcrBackend : IOcrBackend
{
    private readonly Lazy<bool> _available = new(() =>
        OcrEngine.TryCreateFromUserProfileLanguages() is not null ||
        OcrEngine.AvailableRecognizerLanguages.Any());

    public string Name => "windows-media-ocr";
    public bool IsAvailable => _available.Value;

    public async Task<OcrReadResult> RecognizeAsync(Bitmap frame, Rectangle? roi = null, CancellationToken token = default)
    {
        ArgumentNullException.ThrowIfNull(frame);
        var sw = Stopwatch.StartNew();
        if (!IsAvailable)
            return new OcrReadResult(string.Empty, Array.Empty<OcrWordBox>(), 0, Name);

        var region = roi is { } r
            ? Rectangle.Intersect(r, new Rectangle(0, 0, frame.Width, frame.Height))
            : new Rectangle(0, 0, frame.Width, frame.Height);
        if (region.Width < 2 || region.Height < 2)
            return new OcrReadResult(string.Empty, Array.Empty<OcrWordBox>(), Math.Round(sw.Elapsed.TotalMilliseconds, 3), Name);

        var rawWords = await Utilities.MaelstromVision.ReadTextRegionAsync(frame, region, scale: 2, token: token, whitePadding: 8).ConfigureAwait(false);
        var words = rawWords.Select(w => new OcrWordBox(
            w.Text,
            new Rectangle((int)Math.Floor(w.Bounds.X), (int)Math.Floor(w.Bounds.Y),
                Math.Max(1, (int)Math.Ceiling(w.Bounds.Width)), Math.Max(1, (int)Math.Ceiling(w.Bounds.Height))))).ToList();

        return new OcrReadResult(
            Text: string.Join(' ', words.Select(w => w.Text)).Trim(),
            Words: words,
            DurationMs: Math.Round(sw.Elapsed.TotalMilliseconds, 3),
            Engine: Name);
    }
}
