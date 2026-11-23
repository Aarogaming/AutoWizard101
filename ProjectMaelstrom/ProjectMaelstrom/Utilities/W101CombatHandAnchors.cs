namespace ProjectMaelstrom.Utilities;

internal sealed record W101CombatHandAnchor(string Text, RectangleF Bounds);

/// <summary>Glyph masks from the reviewed Night Orb planning frame, normalized
/// to the capture width used for calibration. Search each mask independently.</summary>
internal static class W101CombatHandAnchors
{
    internal const int ReferenceWidth = 1280;
    private static readonly Glyph Pass = new(32, 11, false, "HwCAQP9g4Hj/YfB9x2FwPMfx8Dz/8fF4/7jj8T/8w+EH/MPxBxzneQYM53g=");
    private static readonly Glyph Flee = new(25, 11, false, "/wAg/B//ez3+d3ic4fM478fx3ofjvAfHOQ+e/x58/xt4/gc=");
    private static readonly Glyph Cue = new(151, 15, true, "EAAAAAAAAAAAAAAAAAAAAAAAAB4AAAAKIAAAAIADAAAAPAQAAAAPAAKAABgAAADAAQAIADIAAACQB8BjQODNIw8A4AAAjgOxOMY4zwGASMDTpAEAAGAAACKB0IaQlgQAQAQAPHoAAAAAAAARQGgiQAECACASgAYJAAAAAACACCA0FKIAPwAQDXySJCUAAPwAQCCQg1Ja0B8ACAEEAAwBAgB+AAAI+IAQArAPAAAAAAAAAACAPwAAAAAAAADABwAAAAIAAAAAgB8AAAAAAAAA4AcAAAAAAAAAAMAPAAAAAAAAAPADAAAAAAAAAADgBwAAAAAAAAD4AQAAAAAAAAAA4AcAAAAAAAAAOAAAAAAAAAAAAMABAAAAAAAAAAA=");
    private static readonly Glyph Deck = new(22, 6, false, "BAACYOce1KSEFcjOxzsgAAA=");

    internal static W101CombatHandAnchor[] Read(Bitmap image)
    {
        var y = (image.Height - 690) / 2;
        if (Find(image, Pass, new(482, 386 + y, 45, 41), .55) is not { } pass ||
            Find(image, Flee, new(727, 386 + y, 45, 41), .50) is not { } flee ||
            Find(image, Cue, new(533, 279 + y, 65, 41), .40) is not { } cue ||
            Find(image, Deck, new(340, 326 + y, 283, 41), .41) is not { } deck)
            return [];
        return [new("Pass", pass), new("Flee", flee), new("Cards", deck),
            new("Select", new RectangleF(cue.Left + 14, cue.Top, 30, 10)),
            new("Discard", new RectangleF(cue.Left + 107, cue.Top, 40, 10))];
    }

    private static Rectangle? Find(Bitmap image, Glyph glyph, Rectangle search, double minimum)
    {
        search.Intersect(new Rectangle(0, 0, image.Width - glyph.Width + 1, image.Height - glyph.Height + 1));
        if (search.Width <= 0 || search.Height <= 0) return null;
        var stride = search.Width + glyph.Width;
        var height = search.Height + glyph.Height;
        var mask = new int[stride * height];
        var integral = new int[mask.Length];
        // Leave the first row and column zero for the summed-area lookups.
        for (int y = 1; y < height; y++)
        {
            var sum = 0;
            for (int x = 1; x < stride; x++)
            {
                var color = image.GetPixel(search.Left + x - 1, search.Top + y - 1);
                var value = IsInk(color, glyph.White) ? 1 : 0;
                mask[y * stride + x] = value;
                sum += value;
                integral[y * stride + x] = sum + integral[(y - 1) * stride + x];
            }
        }

        Rectangle? best = null;
        double score = minimum;
        for (int y = 0; y < search.Height; y++)
            for (int x = 0; x < search.Width; x++)
            {
                var right = x + glyph.Width;
                var bottom = y + glyph.Height;
                var ink = integral[bottom * stride + right] - integral[bottom * stride + x] -
                    integral[y * stride + right] + integral[y * stride + x];
                if (ink < glyph.Ink.Length * minimum || ink * minimum > glyph.Ink.Length) continue;
                var shared = 0;
                foreach (var point in glyph.Ink) shared += mask[(y + point.Y + 1) * stride + x + point.X + 1];
                var overlap = (double)shared / (glyph.Ink.Length + ink - shared);
                if (overlap <= score) continue;
                score = overlap;
                best = new(search.Left + x, search.Top + y, glyph.Width, glyph.Height);
            }
        return best;
    }

    private static bool IsInk(Color color, bool white) => white
        ? Math.Min(color.R, Math.Min(color.G, color.B)) > 177 &&
          Math.Max(color.R, Math.Max(color.G, color.B)) - Math.Min(color.R, Math.Min(color.G, color.B)) < 53
        : color.R >= 165 && color.G >= 145 && color.B < 135 && color.G - color.B >= 38;

    private sealed class Glyph(int width, int height, bool white, string base64)
    {
        internal int Width { get; } = width;
        internal int Height { get; } = height;
        internal bool White { get; } = white;
        internal Point[] Ink { get; } = Decode(width, height, base64);

        private static Point[] Decode(int width, int height, string base64)
        {
            var data = Convert.FromBase64String(base64);
            return Enumerable.Range(0, width * height).Where(i => (data[i / 8] & 1 << (i % 8)) != 0)
                .Select(i => new Point(i % width, i / width)).ToArray();
        }
    }
}
