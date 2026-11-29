namespace ProjectMaelstrom.Utilities;

internal sealed record W101CombatHandAnchor(string Text, RectangleF Bounds);
internal enum W101RecordingInstruction { None, SelectionFragment, Recognized }

/// <summary>Glyph masks from the reviewed Night Orb planning frame, normalized
/// to the capture width used for calibration. Search each mask independently.</summary>
internal static class W101CombatHandAnchors
{
    internal const int ReferenceWidth = 1280;
    private const string PassMask = "HwCAQP9g4Hj/YfB9x2FwPMfx8Dz/8fF4/7jj8T/8w+EH/MPxBxzneQYM53g=";
    private static readonly Glyph Pass = new(32, 11, false, PassMask);
    private static readonly Glyph HoveredPass = new(32, 11, true, PassMask);
    private static readonly Glyph Flee = new(25, 11, false, "/wAg/B//ez3+d3ic4fM478fx3ofjvAfHOQ+e/x58/xt4/gc=");
    private static readonly Glyph Cue = new(151, 15, true, "EAAAAAAAAAAAAAAAAAAAAAAAAB4AAAAKIAAAAIADAAAAPAQAAAAPAAKAABgAAADAAQAIADIAAACQB8BjQODNIw8A4AAAjgOxOMY4zwGASMDTpAEAAGAAACKB0IaQlgQAQAQAPHoAAAAAAAARQGgiQAECACASgAYJAAAAAACACCA0FKIAPwAQDXySJCUAAPwAQCCQg1Ja0B8ACAEEAAwBAgB+AAAI+IAQArAPAAAAAAAAAACAPwAAAAAAAADABwAAAAIAAAAAgB8AAAAAAAAA4AcAAAAAAAAAAMAPAAAAAAAAAPADAAAAAAAAAADgBwAAAAAAAAD4AQAAAAAAAAAA4AcAAAAAAAAAOAAAAAAAAAAAAMABAAAAAAAAAAA=");
    private static readonly Glyph Deck = new(22, 6, false, "BAACYOce1KSEFcjOxzsgAAA=");
    private static readonly Glyph SmallWindowCue = new(181, 19, true, "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAPAAAAGIAAAAAAcAAAAAAEAAAAgAEA4AGAAAAAEAAQAAAPAAABgAIAAAAwAAA8ABAACACCIAMA4AEAIAAQAQAwAAYAgAcAQgEDTTRlAAA8AACGAkKTFOXZAABwAEBEAJJJEgwAgAcAgMhAaEKQJBkAAAAAiAiACjmCAQAAAACQEQiNCJMQAwAAAAARAVAgQTAAAAAAADIDoWFhEmIAwD8AIBKYySRLBgCAfwBAJCA2qMmCDAD4BwBAAAAAAAAQAPAPAAAAOAAEAAAIAP8AAAAAAAAAAAEA/gEAAAAAAAAAAADAPwAAAAAAAAAAAMA/AAAAAAAAAAAAAPgHAAAAAAAAAAAA+A8AAAAAAAAAAAAA/wAAAAAAAAAAAAD+AQAAAAAAAAAAAMAfAAAAAAAAAAAAgD8AAAAAAAAAAAAA8AMAAAAAAAAAAADgAwAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA==");

    private static readonly Glyph CueLeft = Cue.Slice(0, 75);
    private static readonly Glyph CueRight = Cue.Slice(75, 76);

    // The visible suffix survives a card covering the left side of the enchantment instruction.
    private static readonly Glyph Enchant = new(109, 13, true, "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAIAAAAAAAAAAAAABAAQAAAAgAAAAEAAAIAAAAIAAAY8BvznHHCe8xj3/jjnASKJkAQB2xqWZImSZBlAIgiRIeBJQYgkSXIkAAgEIUIEjCnIkSRJggQA0WBpi4AtLVGTJEmWAABEGMIAwCACEAAgIQAQAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA==");
    private static readonly Glyph CastEnchantment = Enchant.Slice(15, 94);
    // "non-grey spell" from the opposite side of the instruction, where an enlarged
    // right-hand card can cover the suffix. Used only for recording, never selecting.
    private static readonly Glyph EnchantPrefix = new(73, 14, true, "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAABAAgAAAAAAAACAhDEMYBgDgncYibEsYGlJBmNpEilLQBKKBUZaJFKWwAQEDrA0SKYkAQ1IDEBJkgAGAhzgGHCOAwEAACAAEAAEAAAAAGgAMAAIAAAAAAAAIAAAAAAAAAAAAAAAAAA=");
    private static readonly Glyph Target = new(192, 14, true, W101LiveBattleTargetVisuals.CueMask);
    private static readonly Glyph SelectWord = new(49, 8, true, "AAAeMAMACAAGeAAgeAYE/Dj2YBbwpknCQCQAK9IEgEgAEiQEAJFgJ0mSBMKAhxPnBA==");
    private static readonly Glyph DiscardWord = new(56, 8, true, "AAA/AQAAGAQAWwAAABweA7ExxigPjAahDWF5C0QEIQkhCUlEBCGhIAnJxIYxISEJmYTDHznnAc4=");
    private static readonly Glyph SmallSelect = SmallWindowCue.Slice(22, 60);
    private static readonly Glyph SmallDiscard = SmallWindowCue.Slice(116, 65);

    internal static string? ReadSelectionPrompt(Bitmap image)
    {
        var y = (image.Height - 690) / 2;
        // Both phrases must survive hover. Neither mouse icon is required.
        bool choosing = Pair(SelectWord, DiscardWord, new(557, 281 + y, 53, 47), 82) ||
            Pair(SmallSelect, SmallDiscard, new(557, 292 + y, 27, 26), 94);
        bool enchanting = Find(image, Enchant, new(608, 277 + y, 59, 55), .53) is not null;
        bool targeting = Find(image, Target, new(525, 277 + y, 53, 55), .54) is not null;
        return (choosing, enchanting, targeting) switch
        {
            (true, false, false) => W101CombatSelectionPrompt.Choose,
            (false, true, false) => W101CombatSelectionPrompt.Enchant,
            (false, false, true) => W101CombatSelectionPrompt.Target,
            _ => null
        };

        bool Pair(Glyph left, Glyph right, Rectangle search, int distance) =>
            Find(image, left, search, .55) is { } first &&
            Find(image, right, new(first.X + distance - 2, first.Y - 1, 5, 3), .55) is not null;
    }

    internal static W101RecordingInstruction ReadRecordingInstruction(Bitmap image)
    {
        int y = (image.Height - 690) / 2;
        if (ReadSelectionPrompt(image) is not null ||
            Find(image, EnchantPrefix, new(550, 290 + y, 18, 22), .60) is not null ||
            Find(image, CastEnchantment, new(640, 290 + y, 21, 22), .55) is not null)
            return W101RecordingInstruction.Recognized;
        return FindSelectHalf(image, y) is not null || FindDiscardHalf(image, y) is not null
            ? W101RecordingInstruction.SelectionFragment : W101RecordingInstruction.None;
    }

    private static Rectangle? FindSelectHalf(Bitmap image, int y) => Find(image, CueLeft, new(533, 279 + y, 65, 41), .45);
    private static Rectangle? FindDiscardHalf(Bitmap image, int y) => Find(image, CueRight, new(608, 279 + y, 65, 41), .37);

    internal static W101CombatHandAnchor[] Read(Bitmap image, bool advisory = false)
    {
        var y = (image.Height - 690) / 2;
        var passSearch = new Rectangle(482, 386 + y, 45, 41);
        if ((Find(image, Pass, passSearch, .55) ?? Find(image, HoveredPass, passSearch, .55)) is not { } pass)
            return [];
        var deck = Find(image, Deck, new(340, 326 + y, 283, 41), .41);
        if (deck is null && !advisory) return [];
        var known = new List<W101CombatHandAnchor> { new("Pass", pass) };
        if (deck is { } deckLabel) known.Add(new("Cards", deckLabel));
        var flee = Find(image, Flee, new(727, 386 + y, 45, 41), .50);
        var cue = Find(image, Cue, new(533, 279 + y, 65, 41), .40) ??
            Find(image, SmallWindowCue, new(535, 292 + y, 27, 26), .53);
        if (flee is { } button && cue is { } instruction)
            return [.. known, new("Flee", button),
                new("Select", new RectangleF(instruction.Left + 14, instruction.Top, 30, 10)),
                new("Discard", new RectangleF(instruction.Left + 107, instruction.Top, 40, 10))];
        if (!advisory) return [];

        // A preview can cover a word or a footer button. Use the full
        // instruction when available, otherwise rely on both footer labels.
        if (cue is { } full)
            return [.. known, new("Full instruction", full)];
        if (flee is not { } visibleFlee) return [];
        var left = FindSelectHalf(image, y);
        var right = FindDiscardHalf(image, y);
        var gap = visibleFlee.Left + visibleFlee.Width / 2f - (pass.Left + pass.Width / 2f);
        var cueTop = (pass.Top + visibleFlee.Top) / 2f - gap * .44f;
        var cueLeft = (pass.Left + pass.Width / 2f + visibleFlee.Left + visibleFlee.Width / 2f) / 2 - 75;
        bool Fits(Rectangle candidate, int offset) => Math.Abs(candidate.X - offset - cueLeft) <= 8 &&
            Math.Abs(candidate.Y - cueTop) <= 6;
        if (left is { } l && Fits(l, 0)) cueTop = l.Y;
        else if (right is { } r && Fits(r, 75)) cueTop = r.Y;
        // The footer estimates the row only. The advisory caller still has to
        // find a tall preview and enough resting slots before accepting it.
        return [.. known, new("Flee", visibleFlee),
            new("Partial instruction", new RectangleF(cueLeft, cueTop, 151, 10))];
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

    private sealed class Glyph(int width, int height, bool white, Point[] ink)
    {
        internal Glyph(int width, int height, bool white, string base64) : this(width, height, white, Decode(width, height, base64)) { }
        internal int Width { get; } = width;
        internal int Height { get; } = height;
        internal bool White { get; } = white;
        internal Point[] Ink { get; } = ink;
        internal Glyph Slice(int start, int length) => new(length, Height, White,
            Ink.Where(point => point.X >= start && point.X < start + length)
                .Select(point => new Point(point.X - start, point.Y)).ToArray());

        private static Point[] Decode(int width, int height, string base64)
        {
            var data = Convert.FromBase64String(base64);
            return Enumerable.Range(0, width * height).Where(i => (data[i / 8] & 1 << (i % 8)) != 0)
                .Select(i => new Point(i % width, i / width)).ToArray();
        }
    }
}
