using Emgu.CV;
using Emgu.CV.CvEnum;
using Emgu.CV.Structure;
using ProjectMaelstrom.Modules.ImageRecognition;
using System.Text.Json;

namespace ProjectMaelstrom.Utilities;

internal sealed record HandArtObservation(string VisualName, Rectangle Artwork, string Appearance,
    string HoverAppearance, double Similarity, bool? Playable = null);

internal static partial class MaelstromVision
{
    /// <summary>Read artwork in a saved planning frame. Card resources are normal-size reference crops.
    /// A match supplies appearance evidence only. Ownership, unique instance and legality require other observations.</summary>
    internal static IReadOnlyList<HandArtObservation> ReadHandArtwork(Mat color, string templateDirectory, Rectangle? within = null)
    {
        if (color.IsEmpty || color.NumberOfChannels != 3) throw new ArgumentException("Expected a BGR frame.");
        int width = color.Width, height = color.Height;
        var search = Rectangle.FromLTRB(width / 8, height / 3, width * 7 / 8, height * 7 / 10);
        if (within is { } region)
        {
            search = Rectangle.Intersect(search, region);
            if (search.Width <= 0 || search.Height <= 0) return [];
        }
        using var gray = new Mat();
        CvInvoke.CvtColor(color, gray, ColorConversion.Bgr2Gray);
        var peaks = new List<(string Name, TemplateMatchResult Match, double Scale)>();
        foreach (var path in Directory.GetFiles(templateDirectory, "*.png").Order(StringComparer.Ordinal))
        {
            var name = Path.GetFileNameWithoutExtension(path).Split('-')[0].Replace('_', ' ');
            using var original = new Mat(path, ImreadModes.Grayscale);
            foreach (var size in HandArtSearchSizes(original.Size, width))
            {
                using var scaled = new Mat();
                CvInvoke.Resize(original, scaled, size, interpolation: size.Width < original.Width ? Inter.Area : Inter.Cubic);
                foreach (var candidate in TemplateMatcher.FindDistinctMatches(gray, scaled, search, .78))
                {
                    var match = candidate.Score >= .82 ? candidate : RefineHandArt(gray, original, candidate, search);
                    if (match is not null) peaks.Add((name, match, (double)match.Location.Width / original.Width));
                }
            }
        }
        var ranked = peaks.OrderByDescending(p => p.Match.Score).ToArray();
        var deck = ranked.FirstOrDefault(p => p.Name == "Deck");
        var results = new List<HandArtObservation>();
        foreach (var p in ranked.Where(p => p.Name != "Deck"))
        {
            var box = p.Match.Location;
            if (results.Any(r => r.Artwork.Contains(p.Match.Center)) ||
                ranked.Any(q => q.Name != p.Name && q.Match.Location.Contains(p.Match.Center) &&
                    q.Match.Score >= p.Match.Score - .035)) continue;
            using var patch = new Mat(color, box);
            using var hsv = new Mat();
            using var colored = new Mat();
            CvInvoke.CvtColor(patch, hsv, ColorConversion.Bgr2Hsv);
            using var lower = new ScalarArray(new MCvScalar(0, 45, 35));
            using var upper = new ScalarArray(new MCvScalar(180, 255, 255));
            CvInvoke.InRange(hsv, lower, upper, colored);
            double fraction = (double)CvInvoke.CountNonZero(colored) / (box.Width * box.Height);
            var appearance = fraction < .10 ? "gray-looking" : fraction > .25 ? "colored" : "uncertain";
            var ratio = deck.Match is null ? double.NaN : p.Scale / deck.Scale;
            var hover = ratio >= 1.65 ? "enlarged" : ratio is >= .78 and <= 1.2 ? "resting-size" : "uncertain";
            results.Add(new(p.Name, box, appearance, hover, p.Match.Score));
        }
        // When the preview hides the deck, compare identified peers in the same hand.
        // All inner artwork crops have the same resting width in the calibrated pack.
        if (deck.Match is null && results.Count >= 2)
        {
            int smallest = results.Min(r => r.Artwork.Width);
            for (int i = 0; i < results.Count; i++)
                if (results[i].Artwork.Width >= 1.65 * smallest)
                    results[i] = results[i] with { HoverAppearance = "enlarged" };
        }
        return results.OrderBy(r => r.Artwork.Left).ToArray();
    }

    internal static IEnumerable<Size> HandArtSearchSizes(Size reference, int frameWidth)
    {
        Size previous = Size.Empty;
        for (int step = -11; step <= 13; step++)
        {
            double scale = frameWidth / 1282.0 * Math.Pow(1.085, step);
            var size = new Size((int)Math.Round(reference.Width * scale), (int)Math.Round(reference.Height * scale));
            if (size.Width < 12 || size.Height < 10 || size == previous) continue;
            // At thumbnail size a one-pixel change can erase a match. Cover the widths between scale steps.
            if (!previous.IsEmpty)
                for (int w = previous.Width + 1; w < size.Width && w <= 32; w++)
                    yield return new Size(w, (int)Math.Round((double)reference.Height * w / reference.Width));
            yield return size;
            previous = size;
        }
    }

    private static TemplateMatchResult? RefineHandArt(Mat frame, Mat original, TemplateMatchResult candidate, Rectangle search)
    {
        var region = Rectangle.Intersect(search, Rectangle.Inflate(candidate.Location, 3, 3));
        TemplateMatchResult? best = null;
        using var scaled = new Mat();
        for (int dx = -2; dx <= 2; dx++)
            for (int dy = -2; dy <= 2; dy++)
            {
                var size = new Size(candidate.Location.Width + dx, candidate.Location.Height + dy);
                CvInvoke.Resize(original, scaled, size, interpolation: size.Width < original.Width ? Inter.Area : Inter.Cubic);
                // Trying extra shapes increases accidental matches. Require stronger evidence on this path.
                var refined = TemplateMatcher.FindDistinctMatches(frame, scaled, region, .90).FirstOrDefault();
                if (refined is not null && (best is null || refined.Score > best.Score)) best = refined;
            }
        return best;
    }

    internal sealed record HandArtReview(string Source, Size SourceSize, int ReducedCount, IReadOnlyList<HandArtObservation> Cards);

    internal static HandArtReview ReviewFromCapture(Mat original, string pack, int width, int? expectedCount)
    {
        if (width <= 0 || expectedCount < 0) throw new ArgumentOutOfRangeException();
        if (original.Width <= width)
            return new("original", original.Size, 0, ReadHandArtwork(original, pack));
        using var reduced = new Mat();
        var height = Math.Max(1, (int)Math.Round((double)original.Height * width / original.Width));
        CvInvoke.Resize(original, reduced, new Size(width, height), interpolation: Inter.Area);
        var first = ReadHandArtwork(reduced, pack);
        if (first.Count == expectedCount && first.All(card => card.Appearance != "uncertain" && card.HoverAppearance != "uncertain"))
            return new("reduced", reduced.Size, first.Count, first);
        return new("original", original.Size, first.Count, ReadHandArtwork(original, pack));
    }

    internal sealed record CatalogHandCard(HandArtObservation Observation, IReadOnlyList<JsonElement> Candidates);
    internal sealed record CatalogHandReview(string JournalSha256, string Source, Size SourceSize, IReadOnlyList<CatalogHandCard> Cards);

    // A visual name can belong to several archive members. Preserve all candidates, including treasure variants.
    internal static CatalogHandReview CompareSpellCatalog(HandArtReview hand, Stream catalog)
    {
        using var document = JsonDocument.Parse(catalog);
        var root = document.RootElement;
        var journal = root.GetProperty("journal_sha256").GetString();
        if (journal?.Length != 64 || !journal.All(Uri.IsHexDigit)) throw new InvalidDataException("Invalid archive journal digest.");
        var byName = hand.Cards.Select(card => card.VisualName).Distinct(StringComparer.OrdinalIgnoreCase)
            .ToDictionary(name => name, _ => new List<JsonElement>(), StringComparer.OrdinalIgnoreCase);
        foreach (var row in root.GetProperty("records").EnumerateArray())
        {
            if (row.GetProperty("kind").GetString() is not ("spell" or "treasure")) continue;
            var name = row.TryGetProperty("display_name", out var label) ? label.GetString() : null;
            if (string.IsNullOrWhiteSpace(name) && row.TryGetProperty("internal_name", out var internalName))
                name = internalName.GetString();
            if (name is not null && byName.TryGetValue(name, out var candidates)) candidates.Add(row.Clone());
        }
        return new(journal, hand.Source, hand.SourceSize,
            hand.Cards.Select(card => new CatalogHandCard(card, byName[card.VisualName])).ToArray());
    }

    internal static void ReviewHandArtwork(string frame, string output, int? reducedWidth = null, int? expectedCount = null, string? catalogPath = null)
    {
        using var image = new Mat(frame, ImreadModes.Color);
        var pack = Path.Combine(AppContext.BaseDirectory, "Resources", "Templates", "CombatHandArt");
        var hand = ReviewFromCapture(image, pack, reducedWidth ?? image.Width, expectedCount);
        object matches = reducedWidth.HasValue ? hand : hand.Cards;
        if (catalogPath is not null)
        {
            using var catalog = File.OpenRead(catalogPath);
            matches = CompareSpellCatalog(hand, catalog);
        }
        using var file = new FileStream(output, FileMode.CreateNew, FileAccess.Write, FileShare.None);
        JsonSerializer.Serialize(file, matches);
    }
}
