using System.Globalization;
using System.Text.RegularExpressions;
using ProjectMaelstrom.Utilities.Contracts;

namespace ProjectMaelstrom.Utilities;

/// <summary>Read a visible main sheet and advanced page 1. School header matches determine the
/// individual cell boxes. An absent or ambiguous field invalidates the pair.</summary>
internal static class W101FullStatSheet
{
    internal sealed record SchoolStats(int DamagePercent, int ResistancePercent, int AccuracyBonusPercent,
        int CriticalRating, int BlockRating, int ArmorPiercingPercent);
    internal sealed record Profile(string Name, int Level, Dictionary<string, SchoolStats> Schools,
        int StunResistancePercent, int HealingInPercent, int HealingOutPercent);

    private static readonly string[] Schools = ["Fire", "Ice", "Storm", "Myth", "Life", "Death", "Balance", "Shadow"];
    private static readonly double[] Scales = [1, .875, 1.125, 1.25];
    private static readonly Rectangle MainAnchor = new(649, 190, 305, 62), AdvancedAnchor = new(650, 212, 297, 56);
    private sealed record Placement(RectangleF Bounds, double Scale, Rectangle Reference)
    {
        internal Rectangle Map(Rectangle region) => Rectangle.Round(new RectangleF(
            (float)(Bounds.X + (region.X - Reference.X) * Scale), (float)(Bounds.Y + (region.Y - Reference.Y) * Scale),
            (float)(region.Width * Scale), (float)(region.Height * Scale)));
    }

    private static Bitmap Template(string name)
    {
        using var stream = typeof(W101FullStatSheet).Assembly.GetManifestResourceStream($"Maelstrom.WizardSheet.{name}.png")
            ?? throw new InvalidDataException($"Missing wizard sheet reference {name}.");
        using var source = new Bitmap(stream);
        return new Bitmap(source);
    }

    private static async Task<FrameSearchMatch?> MatchAsync(Bitmap image, string name, Rectangle area,
        double[] scales, CancellationToken token)
    {
        if (!new Rectangle(Point.Empty, image.Size).Contains(area)) return null;
        using var template = Template(name);
        // Crop first so the shared search cannot expand beyond this independently verified page.
        using var crop = image.Clone(area, System.Drawing.Imaging.PixelFormat.Format32bppArgb);
        var found = await MaelstromVision.FindTemplateAsync(crop, template, null, new NormalizedRect(0, 0, 1, 1),
            scales, .90, token).ConfigureAwait(false);
        if (found.Matches is not [var match]) return null;
        var bounds = match.Pixels;
        bounds.Offset(area.X, area.Y);
        return match with { Pixels = bounds };
    }

    private static async Task<Placement?> PageAsync(Bitmap image, bool advanced, CancellationToken token)
    {
        var match = await MatchAsync(image, advanced ? "AdvancedAnchor" : "MainAnchor",
            new Rectangle(Point.Empty, image.Size), Scales, token).ConfigureAwait(false);
        return match is { Scale: double scale } ? new Placement(match.Pixels, scale, advanced ? AdvancedAnchor : MainAnchor) : null;
    }

    /// <summary>Returns the visually matched advanced-tab button on the requested page in capture pixels.</summary>
    internal static async Task<Rectangle?> LocateAsync(Bitmap image, bool advanced, CancellationToken token)
    {
        var page = await PageAsync(image, advanced, token).ConfigureAwait(false);
        if (page is null) return null;
        var button = await MatchAsync(image, "TabAnchor", page.Map(new(679, 95, 67, 61)), [page.Scale], token).ConfigureAwait(false);
        return button is null ? null : Rectangle.Round(button.Pixels);
    }

    internal static async Task<Rectangle?> FindBookCloseAsync(Bitmap image, CancellationToken token)
    {
        var area = Rectangle.FromLTRB(image.Width / 3, 0, image.Width * 3 / 4, image.Height / 3);
        var tab = await MatchAsync(image, "TabAnchor", area, Scales, token).ConfigureAwait(false);
        if (tab?.Scale is not double scale) return null;
        var layout = new Placement(tab.Pixels, scale, new(694, 108, 34, 34));
        var close = await MatchAsync(image, "CloseBook", layout.Map(new(1032, 668, 73, 63)), [scale], token).ConfigureAwait(false);
        return close is null ? null : Rectangle.Round(close.Pixels);
    }

    internal static async Task<Profile> ReadAsync(Bitmap main, Bitmap advanced, PetDanceMenuOcr ocr, CancellationToken token)
    {
        var a = await PageAsync(main, false, token).ConfigureAwait(false) ?? throw new InvalidDataException("Main stats heading unavailable.");
        var b = await PageAsync(advanced, true, token).ConfigureAwait(false) ?? throw new InvalidDataException("Advanced stats heading unavailable.");
        var first = await IdentityAsync(main, a, ocr, token).ConfigureAwait(false);
        var second = await IdentityAsync(advanced, b, ocr, token).ConfigureAwait(false);
        if (first.Level != second.Level || !string.Equals(first.Name, second.Name, StringComparison.OrdinalIgnoreCase))
            throw new InvalidDataException("The names or levels on the two sheets disagree.");

        var numbers = new List<int[]>();
        using var atlas = Template("Digits");
        var glyphs = Enumerable.Range(0, 12).Select(index =>
            InkParts(atlas, new(index * 20, 0, 20, 22)).Single()).ToArray();
        foreach (var (image, placement, isAdvanced) in new[] { (main, a, false), (advanced, b, true) })
        {
            var rowYs = isAdvanced ? new[] { 273, 392, 509 } : [255, 447, 649];
            var xs = isAdvanced ? new[] { 679, 721, 762, 803, 845, 886, 926, 968 } : [665, 710, 755, 799, 843, 887, 931, 975];
            foreach (int y in rowYs)
            {
                var reference = isAdvanced ? new Rectangle(664, y, 319, 24) : new Rectangle(652, y, 334, 28);
                var match = await MatchAsync(image, isAdvanced ? "SchoolAdvanced" : "SchoolMain",
                    placement.Map(Rectangle.Inflate(reference, 10, 8)), [placement.Scale], token).ConfigureAwait(false);
                if (match is null) throw new InvalidDataException("School icons missing or out of order.");
                var row = new Placement(match.Pixels, placement.Scale, reference);
                var values = new List<int>();
                foreach (var x in xs)
                {
                    var box = row.Map(new Rectangle(x - 19, y + (isAdvanced ? 44 : 43) - 11, 39, 22));
                    var text = ReadNumber(image, box, glyphs, @"^[0-9]{1,3}$");
                    if (!Regex.IsMatch(text, @"^[0-9]{1,3}$")) throw new InvalidDataException($"School stat unavailable at {box}.");
                    values.Add(int.Parse(text, CultureInfo.InvariantCulture));
                }
                numbers.Add(values.ToArray());
            }
        }
        var stun = Regex.Match(ReadNumber(advanced, b.Map(new(694, 633, 88, 25)), glyphs, @"^\d{1,3}%$"), @"^(\d{1,3})%$");
        var healing = Regex.Match(ReadNumber(advanced, b.Map(new(846, 633, 126, 25)), glyphs, @"^\d{1,3}%/\d{1,3}%$"), @"^(\d{1,3})%/(\d{1,3})%$");
        if (!stun.Success || !healing.Success) throw new InvalidDataException("Stun resistance or healing fields unavailable.");
        var stats = Schools.Select((name, i) => new KeyValuePair<string, SchoolStats>(name, new(
            numbers[0][i], numbers[1][i], numbers[2][i], numbers[3][i], numbers[4][i], numbers[5][i]))).ToDictionary();
        return new(first.Name, first.Level, stats, int.Parse(stun.Groups[1].Value, CultureInfo.InvariantCulture),
            int.Parse(healing.Groups[1].Value, CultureInfo.InvariantCulture), int.Parse(healing.Groups[2].Value, CultureInfo.InvariantCulture));
    }

    private static async Task<(string Name, int Level)> IdentityAsync(Bitmap image, Placement p, PetDanceMenuOcr ocr, CancellationToken token)
    {
        async Task<string> Text(Rectangle region, PetDanceTextContrast contrast)
        {
            var box = p.Map(region);
            if (!new Rectangle(Point.Empty, image.Size).Contains(box)) throw new InvalidDataException("Wizard identity outside capture.");
            var words = await ocr.ReadRegionAsync(image, box, 3, token, contrast, 10).ConfigureAwait(false);
            return string.Join(' ', words.OrderBy(w => w.Bounds.X).Select(w => w.Text)).Trim();
        }
        var name = await Text(new(433, 51, 407, 34), PetDanceTextContrast.BlackInk);
        var levelText = await Text(new(312, 113, 280, 42), PetDanceTextContrast.YellowText);
        var level = Regex.Match(levelText, @"\bLEVEL\s*([1-9]\d{0,2})\b", RegexOptions.IgnoreCase);
        if (!Regex.IsMatch(name, @"^[A-Za-z][A-Za-z'\-]{1,24}(?: [A-Za-z][A-Za-z'\-]{1,24}){0,3}$") || !level.Success)
            throw new InvalidDataException("Wizard name or level unavailable on the stats page.");
        return (name, int.Parse(level.Groups[1].Value, CultureInfo.InvariantCulture));
    }

    private sealed record Glyph(double Aspect, bool[] Ink);
    private static IEnumerable<Glyph> InkParts(Bitmap image, Rectangle area, int cutoff = 85)
    {
        if (!new Rectangle(Point.Empty, image.Size).Contains(area)) yield break;
        var mask = new bool[area.Width, area.Height];
        for (var y = 0; y < area.Height; y++)
            for (var x = 0; x < area.Width; x++)
            {
                var c = image.GetPixel(area.X + x, area.Y + y);
                mask[x, y] = (299 * c.R + 587 * c.G + 114 * c.B) < cutoff * 1000 - 500;
            }
        var components = new List<(int X, Glyph Glyph)>();
        for (var x = 0; x < area.Width; x++)
            for (var y = 0; y < area.Height; y++)
            {
                if (!mask[x, y]) continue;
                var points = new HashSet<Point> { new(x, y) };
                var queue = new Queue<Point>(points);
                mask[x, y] = false;
                while (queue.TryDequeue(out var point))
                    for (int dx = -1; dx <= 1; dx++)
                        for (int dy = -1; dy <= 1; dy++)
                        {
                            var next = new Point(point.X + dx, point.Y + dy);
                            if ((uint)next.X >= area.Width || (uint)next.Y >= area.Height || !mask[next.X, next.Y]) continue;
                            mask[next.X, next.Y] = false;
                            queue.Enqueue(next);
                            points.Add(next);
                        }
                var left = points.Min(t => t.X); var top = points.Min(t => t.Y);
                var w = points.Max(t => t.X) - left + 1; var h = points.Max(t => t.Y) - top + 1;
                if (h < area.Height * .3) continue;
                var ink = new bool[16 * 20];
                for (var j = 0; j < 20; j++)
                    for (var i = 0; i < 16; i++)
                        ink[j * 16 + i] = points.Contains(new(left + (int)((i + .5) * w / 16), top + (int)((j + .5) * h / 20)));
                components.Add((left, new((double)w / h, ink)));
            }
        foreach (var component in components.OrderBy(c => c.X)) yield return component.Glyph;
    }

    private static string ReadNumber(Bitmap image, Rectangle box, Glyph[] glyphs, string pattern)
    {
        var standard = Digits(image, box, glyphs);
        if (Regex.IsMatch(standard, pattern)) return standard;
        // Resampling softens the edges of small characters. Agreement across ink thresholds
        // can recover the original digits without relaxing the per-glyph confidence margin.
        var alternatives = new[] { 60, 70, 95, 105 }.Select(cutoff => Digits(image, box, glyphs, cutoff))
            .Where(value => Regex.IsMatch(value, pattern)).ToArray();
        return alternatives.Length >= 2 && alternatives.All(value => value == alternatives[0]) ? alternatives[0] : "";
    }

    private static string Digits(Bitmap image, Rectangle area, Glyph[] alphabet, int cutoff = 85)
    {
        const string symbols = "0123456789%/";
        var text = new System.Text.StringBuilder();
        foreach (var glyph in InkParts(image, area, cutoff))
        {
            var scores = alphabet.Select((g, i) => (i, distance: .25 * Math.Abs(g.Aspect - glyph.Aspect) +
                (double)g.Ink.Where((v, k) => v != glyph.Ink[k]).Count() / glyph.Ink.Length)).OrderBy(pair => pair.distance).ToArray();
            if (scores[0].distance > .27 || scores[1].distance - scores[0].distance < .012) return "";
            text.Append(symbols[scores[0].i]);
        }
        return text.ToString();
    }
}
