using System.Drawing.Imaging;
using System.Runtime.InteropServices;
using Emgu.CV;
using Emgu.CV.CvEnum;
using Emgu.CV.Structure;
using ProjectMaelstrom.Modules.ImageRecognition;
using ProjectMaelstrom.Utilities.Contracts;
using Windows.Globalization;
using Windows.Graphics.Imaging;
using Windows.Media.Ocr;
using Windows.Storage.Streams;

namespace ProjectMaelstrom.Utilities;

/// <summary>Read-only queries on an existing frame. The caller owns the image.
/// Game adapters supply appearance, labels and the evidence needed to act.</summary>
internal static partial class MaelstromVision
{
    private static readonly Lazy<OcrEngine?> SharedEnglishOcr = new(() =>
        OcrEngine.TryCreateFromLanguage(new Language("en-US")) ??
        OcrEngine.TryCreateFromUserProfileLanguages() ??
        (OcrEngine.AvailableRecognizerLanguages.FirstOrDefault() is { } lang ? OcrEngine.TryCreateFromLanguage(lang) : null));

    internal static bool IsOcrAvailable => SharedEnglishOcr.Value is not null;

    internal static async Task PrepareOcrAsync(CancellationToken token)
    {
        using var blank = new Bitmap(64, 64, PixelFormat.Format32bppArgb);
        using (var graphics = Graphics.FromImage(blank)) graphics.Clear(Color.White);
        _ = await ReadTextRegionAsync(blank, new(Point.Empty, blank.Size), 1, token).ConfigureAwait(false);
    }

    /// <summary>
    /// General-purpose Windows OCR reader over <paramref name="region"/> with optional upscaling,
    /// white border padding, and caller-supplied pixel preprocessing, mapping recognized word
    /// bounds back to <paramref name="image"/> pixel coordinates.
    /// </summary>
    internal static async Task<IReadOnlyList<PetDanceMenuWord>> ReadTextRegionAsync(
        Bitmap image,
        Rectangle region,
        int scale = 1,
        CancellationToken token = default,
        Action<byte[]>? preprocessPixels = null,
        int whitePadding = 0)
    {
        token.ThrowIfCancellationRequested();
        var raster = PetDanceOcrRaster.Create(region.Size, scale, (int)OcrEngine.MaxImageDimension, whitePadding);
        var width = raster.Size.Width + 2 * whitePadding;
        var height = raster.Size.Height + 2 * whitePadding;
        using var copy = new Bitmap(width, height, PixelFormat.Format32bppArgb);
        using (var graphics = Graphics.FromImage(copy))
        {
            if (whitePadding > 0) graphics.Clear(Color.White);
            graphics.InterpolationMode = System.Drawing.Drawing2D.InterpolationMode.HighQualityBicubic;
            graphics.DrawImage(image, new Rectangle(new Point(whitePadding, whitePadding), raster.Size), region, GraphicsUnit.Pixel);
        }
        var data = copy.LockBits(new Rectangle(Point.Empty, copy.Size), ImageLockMode.ReadOnly, PixelFormat.Format32bppArgb);
        var pixels = new byte[checked(copy.Width * copy.Height * 4)];
        try
        {
            for (var y = 0; y < copy.Height; y++)
                Marshal.Copy(data.Scan0 + y * data.Stride, pixels, y * copy.Width * 4, copy.Width * 4);
        }
        finally { copy.UnlockBits(data); }
        preprocessPixels?.Invoke(pixels);
        using var writer = new DataWriter();
        writer.WriteBytes(pixels);
        using var bitmap = SoftwareBitmap.CreateCopyFromBuffer(writer.DetachBuffer(), BitmapPixelFormat.Bgra8,
            copy.Width, copy.Height, BitmapAlphaMode.Ignore);
        var engine = SharedEnglishOcr.Value
            ?? throw new InvalidOperationException("English text recognition is unavailable in Windows. Native Idle needs manual confirmation.");
        var result = await engine.RecognizeAsync(bitmap).AsTask(token).ConfigureAwait(false);
        token.ThrowIfCancellationRequested();
        return result.Lines.SelectMany(line => line.Words).Select(word =>
        {
            var box = word.BoundingRect;
            return new PetDanceMenuWord(word.Text, new(region.X + (float)((box.X - whitePadding) / raster.ScaleX),
                region.Y + (float)((box.Y - whitePadding) / raster.ScaleY),
                (float)(box.Width / raster.ScaleX), (float)(box.Height / raster.ScaleY)));
        }).ToArray();
    }

    internal static Task<FrameSearchResult> FindTextAsync(Bitmap image, string label,
        IReadOnlyList<int>? panes, NormalizedRect? region, PetDanceTextContrast contrast, CancellationToken token)
    {
        return FindTextAsync(image.Size, label, panes, region,
            (area, ct) => ReadTextRegionAsync(image, area, 2, ct, pixels => PetDanceMenuOcrContrast.Apply(pixels, contrast), whitePadding: 8), token);
    }

    // Locate connected button interiors throughout the image. Only their layout
    // proposes an OCR region; the title and ordered labels establish its meaning.
    internal static List<Rectangle[]> FindButtonRows(Bitmap image, int buttonCount, Func<Color, bool> matchesInterior, CancellationToken token)
    {
        ArgumentOutOfRangeException.ThrowIfLessThan(buttonCount, 2);
        ArgumentOutOfRangeException.ThrowIfGreaterThan(buttonCount, 16);
        int step = Math.Max(1, (image.Width + 959) / 960);
        int w = (image.Width + step - 1) / step, h = (image.Height + step - 1) / step;
        var mask = new bool[w * h];
        var locked = image.LockBits(new Rectangle(Point.Empty, image.Size), ImageLockMode.ReadOnly, PixelFormat.Format32bppArgb);
        try
        {
            int stride = locked.Stride;
            byte[] rowBytes = new byte[Math.Abs(stride)];
            for (int y = 0; y < h; y++)
            {
                token.ThrowIfCancellationRequested();
                Marshal.Copy(IntPtr.Add(locked.Scan0, y * step * stride), rowBytes, 0, rowBytes.Length);
                int rowOffset = y * w;
                for (int x = 0; x < w; x++)
                {
                    int px = x * step * 4;
                    var c = Color.FromArgb(rowBytes[px + 3], rowBytes[px + 2], rowBytes[px + 1], rowBytes[px]);
                    mask[rowOffset + x] = matchesInterior(c);
                }
            }
        }
        finally { image.UnlockBits(locked); }
        var boxes = new List<Rectangle>();
        var queue = new Queue<int>();
        for (int i = 0; i < mask.Length; i++)
        {
            if (!mask[i]) continue;
            int left = w, top = h, right = 0, bottom = 0, count = 0;
            void Visit(int n) { if (mask[n]) { mask[n] = false; queue.Enqueue(n); } }
            Visit(i);
            while (queue.TryDequeue(out int n))
            {
                int x = n % w, y = n / w;
                left = Math.Min(left, x); right = Math.Max(right, x);
                top = Math.Min(top, y); bottom = Math.Max(bottom, y); count++;
                if (x > 0) Visit(n - 1);
                if (x + 1 < w) Visit(n + 1);
                if (y > 0) Visit(n - w);
                if (y + 1 < h) Visit(n + w);
            }
            int width = right - left + 1, height = bottom - top + 1;
            if (height >= 3 && width >= 2 * height && width <= 9 * height && count >= width * height * .55)
                boxes.Add(Rectangle.FromLTRB(left * step, top * step, Math.Min(image.Width, (right + 1) * step), Math.Min(image.Height, (bottom + 1) * step)));
        }
        var rows = new List<Rectangle[]>();
        foreach (var first in boxes)
        {
            var row = boxes.Where(r => r.Left >= first.Left && r.Right <= first.Left + first.Width * (buttonCount + 1) &&
                Math.Abs(r.Top - first.Top) <= first.Height / 3 && Math.Abs(r.Width - first.Width) <= first.Width / 4 &&
                Math.Abs(r.Height - first.Height) <= first.Height / 3).OrderBy(r => r.Left).ToArray();
            if (row.Length == buttonCount && row.Zip(row.Skip(1)).All(pair => pair.Second.Left >= pair.First.Right &&
                pair.Second.Left - pair.First.Right < first.Width / 2)) rows.Add(row);
        }
        return rows;
    }

    private sealed record Candidate(RectangleF Pixels, string? Text = null, double? Score = null, double? Scale = null);

    internal static Task<FrameSearchResult> FindTextAsync(Size size, string text, IReadOnlyList<int>? panes,
        NormalizedRect? region, Func<Rectangle, CancellationToken, Task<IReadOnlyList<PetDanceMenuWord>>> read, CancellationToken token)
    {
        if (string.IsNullOrWhiteSpace(text) || text.Length > 96)
            throw new InvalidDataException("Use a text label of up to 96 characters.");
        var wanted = text.Split((char[]?)null, StringSplitOptions.RemoveEmptyEntries).Select(Normalize).Where(word => word.Length != 0).ToArray();
        if (wanted.Length is < 1 or > 8) throw new InvalidDataException("Use a label with one to eight words.");
        return FindAsync(size, panes, region, async (crop, ct) =>
        {
            var matches = new List<Candidate>();
            var words = (await read(crop, ct).ConfigureAwait(false))
                .Where(word => ModuleRecognition.ValidBounds(word.Bounds, size) && ((RectangleF)crop).Contains(word.Bounds))
                .Select(word => (Word: word, Token: Normalize(word.Text))).Where(word => word.Token.Length != 0).ToArray();
            for (var start = 0; start + wanted.Length <= words.Length; start++)
            {
                var box = words[start].Word.Bounds;
                var index = 0;
                for (; index < wanted.Length; index++)
                {
                    if (words[start + index].Token != wanted[index] || index > 0 &&
                        !OnSameLine(words[start + index - 1].Word.Bounds, words[start + index].Word.Bounds)) break;
                    box = RectangleF.Union(box, words[start + index].Word.Bounds);
                }
                if (index == wanted.Length)
                    matches.Add(new(box, string.Join(' ', words.Skip(start).Take(index).Select(word => word.Word.Text))));
            }
            return matches.ToArray();
        }, token);
    }

    internal static async Task<FrameSearchResult> FindTemplateAsync(Bitmap image, Bitmap template, IReadOnlyList<int>? panes,
        NormalizedRect? region, double[] scales, double threshold, CancellationToken token)
    {
        if (template.Width is < 4 or > 512 || template.Height is < 4 or > 512 || !double.IsFinite(threshold) || threshold is < .8 or > 1 ||
            scales.Length is < 1 or > 4 || scales.Any(scale => !double.IsFinite(scale) || scale is < .5 or > 2) ||
            scales.Distinct().Count() != scales.Length)
            throw new InvalidDataException("Use a 4–512 pixel template, a threshold from .8 to 1, and up to four distinct scales from .5 to 2.");
        using var input = image.ToImage<Bgr, byte>();
        using var pattern = template.ToImage<Bgr, byte>();
        return await FindAsync(image.Size, panes, region, (crop, ct) =>
        {
            var matches = new List<Candidate>();
            foreach (var scale in scales)
            {
                ct.ThrowIfCancellationRequested();
                var dimensions = new Size((int)Math.Round(template.Width * scale), (int)Math.Round(template.Height * scale));
                if (dimensions.Width > crop.Width || dimensions.Height > crop.Height) continue;
                using var resized = new Mat();
                CvInvoke.Resize(pattern, resized, dimensions, 0, 0, scale < 1 ? Inter.Area : Inter.Linear);
                matches.AddRange(TemplateMatcher.FindDistinctMatches(input.Mat, resized, crop, threshold)
                    .Select(match => new Candidate(match.Location, Score: match.Score, Scale: scale)));
            }
            return Task.FromResult(matches.ToArray());
        }, token).ConfigureAwait(false);
    }

    private static async Task<FrameSearchResult> FindAsync(Size size, IReadOnlyList<int>? panes, NormalizedRect? region,
        Func<Rectangle, CancellationToken, Task<Candidate[]>> detect, CancellationToken token)
    {
        if (!ModuleRecognition.ValidGeometry(size) || panes is not null && region is not null)
            throw new InvalidDataException("Use valid image geometry and either panes or a normalized region.");
        Rectangle[] areas = region is { } selected ? [ProjectRegion(selected, size)] : ScreenSearchGrid.Regions(size, panes).ToArray();
        var passes = new List<FrameSearchPass>(2);
        async Task<Candidate[]> SearchAsync(string kind, Rectangle[] crops)
        {
            passes.Add(new(kind, crops));
            var candidates = new List<Candidate>();
            foreach (var crop in crops.Where(area => area.Width > 0 && area.Height > 0))
            {
                token.ThrowIfCancellationRequested();
                candidates.AddRange(await detect(crop, token).ConfigureAwait(false));
            }
            return candidates.OrderByDescending(candidate => candidate.Score).ToArray();
        }

        var found = await SearchAsync("requested", areas).ConfigureAwait(false);
        if (found.Length == 0)
        {
            var expanded = areas.Select(area => Expand(area, size)).Distinct().ToArray();
            if (!expanded.SequenceEqual(areas)) found = await SearchAsync("expanded", expanded).ConfigureAwait(false);
        }
        var matches = new List<FrameSearchMatch>();
        foreach (var candidate in found)
        {
            var box = candidate.Pixels;
            if (matches.Any(match => SameBox(match.Pixels, box))) continue;
            matches.Add(new(candidate.Text, box, new(box.X / (double)size.Width, box.Y / (double)size.Height,
                box.Width / (double)size.Width, box.Height / (double)size.Height), candidate.Score, candidate.Scale));
            if (matches.Count == 16) break;
        }
        return new(matches.Count switch { 0 => "missing", 1 => "found", _ => "ambiguous" }, matches.ToArray(), passes.ToArray());
    }

    internal static Rectangle ProjectRegion(NormalizedRect rect, Size size)
    {
        var right = rect.X + rect.W;
        var bottom = rect.Y + rect.H;
        if (!double.IsFinite(right) || !double.IsFinite(bottom) || rect.X < 0 || rect.Y < 0 || rect.W <= 0 || rect.H <= 0 || right > 1 || bottom > 1)
            throw new InvalidDataException("Keep normalized search coordinates within the frame.");
        return Rectangle.FromLTRB((int)Math.Floor(rect.X * size.Width), (int)Math.Floor(rect.Y * size.Height),
            (int)Math.Ceiling(right * size.Width), (int)Math.Ceiling(bottom * size.Height));
    }

    private static Rectangle Expand(Rectangle box, Size size)
    {
        box.Inflate(Math.Max(1, box.Width / 8), Math.Max(1, box.Height / 8));
        return Rectangle.Intersect(box, new Rectangle(Point.Empty, size));
    }

    private static bool OnSameLine(RectangleF left, RectangleF right) => right.Left >= left.Right &&
        right.Left - left.Right <= 2 * Math.Max(left.Height, right.Height) &&
        Math.Min(left.Bottom, right.Bottom) - Math.Max(left.Top, right.Top) >= .5 * Math.Min(left.Height, right.Height);

    private static bool SameBox(RectangleF left, RectangleF right)
    {
        var overlap = RectangleF.Intersect(left, right);
        return overlap.Width * overlap.Height >= .6 * Math.Max(left.Width * left.Height, right.Width * right.Height);
    }

    private static string Normalize(string text) => new(text.Where(char.IsLetterOrDigit).Select(char.ToUpperInvariant).ToArray());
}
