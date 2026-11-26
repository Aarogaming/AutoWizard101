using System.Text.Json;
using Emgu.CV;
using Emgu.CV.CvEnum;
using Emgu.CV.Structure;
using ProjectMaelstrom.Modules.ImageRecognition;
using ProjectMaelstrom.Utilities.Contracts;

namespace ProjectMaelstrom.Utilities;

internal sealed record SavedFrameSearchRequest(string Frame, string? Text = null, int[]? Panes = null, NormalizedRect? Region = null,
    string? Template = null, double[]? Scales = null, double? Threshold = null, string? Contrast = null);
internal sealed record FrameSearchMatch(string? Text, RectangleF Pixels, NormalizedRect Normalized, double? Score = null, double? Scale = null);
internal sealed record FrameSearchPass(string Kind, Rectangle[] Areas);
internal sealed record FrameSearchResult(string Status, FrameSearchMatch[] Matches, FrameSearchPass[] Passes);

/// <summary>Bounded text and template location in capture pixels. Results are evidence only.</summary>
internal static class SavedFrameSearch
{
    internal const string Shortcut = "--find-in-frame";
    private sealed record Candidate(RectangleF Pixels, string? Text = null, double? Score = null, double? Scale = null);

    internal static async Task<int> RunAsync(string[] args)
    {
        if (args.Length != 3) throw new ArgumentException($"Use {Shortcut} <request.json> <new-report.json>.");
        var requestPath = Path.GetFullPath(args[1]);
        var reportPath = Path.GetFullPath(args[2]);
        if (File.Exists(reportPath)) throw new IOException("Choose a new image search report.");
        var request = JsonSerializer.Deserialize<SavedFrameSearchRequest>(GameExperiments.BoundedBytes(requestPath, 8192), JobDeckRules.Json)
            ?? throw new InvalidDataException("Image search needs a saved frame and a target.");
        if (string.IsNullOrWhiteSpace(request.Frame)) throw new InvalidDataException("Choose a saved PNG frame.");
        var hasText = !string.IsNullOrWhiteSpace(request.Text);
        var hasTemplate = !string.IsNullOrWhiteSpace(request.Template);
        if (hasText == hasTemplate ||
            !hasTemplate && (request.Scales is not null || request.Threshold is not null) ||
            hasTemplate && request.Contrast is not null)
            throw new InvalidDataException("Choose exactly one text label or PNG template. Contrast applies to text. Scales and threshold apply to templates.");
        var contrast = request.Contrast switch
        {
            null or "color" => PetDanceTextContrast.Color,
            "dark-text" => PetDanceTextContrast.DarkText,
            "yellow-text" => PetDanceTextContrast.YellowText,
            "black-ink" => PetDanceTextContrast.BlackInk,
            _ => throw new InvalidDataException("Choose color, dark-text, yellow-text or black-ink for OCR contrast.")
        };
        var root = Path.GetDirectoryName(requestPath)!;
        var path = Path.GetFullPath(request.Frame, root);
        var bytes = GameExperiments.BoundedBytes(path, 8 * 1024 * 1024);
        using var image = PetDanceEntryImageReview.Decode(bytes);
        using var budget = new CancellationTokenSource(TimeSpan.FromSeconds(10));
        FrameSearchResult result;
        object? templateDetails = null;
        var detector = "windows-ocr-exact-text";
        if (hasTemplate)
        {
            detector = "opencv-template-correlation";
            var templateBytes = GameExperiments.BoundedBytes(Path.GetFullPath(request.Template!, root), 8 * 1024 * 1024);
            using var template = PetDanceEntryImageReview.Decode(templateBytes);
            var scales = request.Scales ?? [1];
            var threshold = request.Threshold ?? .9;
            result = await FindTemplateAsync(image, template, request.Panes, request.Region, scales, threshold, budget.Token).ConfigureAwait(false);
            templateDetails = new { sha256 = RoutineReplay.Digest(templateBytes), geometry = template.Size, scales, threshold };
        }
        else
        {
            var scanner = new PetDanceMenuOcr();
            result = await FindTextAsync(image.Size, request.Text!, request.Panes, request.Region,
                (area, token) => scanner.ReadRegionAsync(image, area, 2, token, contrast, whitePadding: 8), budget.Token).ConfigureAwait(false);
        }
        GameExperiments.WriteNew(reportPath, new
        {
            schemaVersion = 1,
            frameSha256 = RoutineReplay.Digest(bytes),
            geometry = image.Size,
            detector,
            contrast = hasText ? request.Contrast ?? "color" : null,
            target = request.Text,
            template = templateDetails,
            result.Status,
            result.Matches,
            result.Passes,
            inputsSent = 0
        });
        return result.Status == "found" ? 0 : 2;
    }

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
