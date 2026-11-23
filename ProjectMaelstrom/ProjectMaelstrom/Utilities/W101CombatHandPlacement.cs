namespace ProjectMaelstrom.Utilities;

internal sealed record W101VisibleHandCard(int SlotFromRight, Rectangle Bounds);
internal sealed record W101VisibleHand(string State, int ExpectedCards, W101VisibleHandCard[] Cards);

/// <summary>Visual calibration for the unselected hand. Observed card edges
/// stay in the source image's coordinate space and carry no action authority.</summary>
internal static class W101CombatHandPlacement
{
    internal static W101VisibleHand Read(Bitmap image)
    {
        var width = W101CombatHandAnchors.ReferenceWidth;
        var height = (int)Math.Round((double)image.Height * width / image.Width);
        if (height is < 540 or > 970) return new("unsupported-capture-aspect", 0, []);
        using var scaled = new Bitmap(width, height);
        using (var graphics = Graphics.FromImage(scaled))
        {
            graphics.InterpolationMode = System.Drawing.Drawing2D.InterpolationMode.HighQualityBicubic;
            graphics.DrawImage(image, new Rectangle(0, 0, width, height));
        }
        var hand = Locate(scaled, W101CombatHandAnchors.Read(scaled));
        return hand with
        {
            Cards = hand.Cards.Select(card => card with { Bounds = Rectangle.FromLTRB(
                Scale(card.Bounds.Left, image.Width, width), Scale(card.Bounds.Top, image.Height, height),
                Scale(card.Bounds.Right, image.Width, width), Scale(card.Bounds.Bottom, image.Height, height)) }).ToArray()
        };
    }

    private static int Scale(int position, int native, int measured) => (int)Math.Round((double)position * native / measured);

    internal static W101VisibleHand Locate(Bitmap image, IReadOnlyList<W101CombatHandAnchor> words)
    {
        RectangleF? Find(string text)
        {
            var matches = words.Where(w => string.Equals(w.Text.Trim(' ', ':', '.', ','), text, StringComparison.OrdinalIgnoreCase)).ToArray();
            return matches is [var one] && one.Bounds.Width > 0 && one.Bounds.Height > 0 ? one.Bounds : null;
        }

        if (Find("Pass") is not { } pass || Find("Flee") is not { } flee ||
            Find("Select") is not { } select || Find("Discard") is not { } discard || Find("Cards") is not { } deck)
            return new("planning-cues-missing", 0, []);

        var buttonGap = CenterX(flee) - CenterX(pass);
        var cueY = (CenterY(select) + CenterY(discard)) / 2;
        var rise = (CenterY(pass) + CenterY(flee)) / 2 - cueY;
        var midpoint = (CenterX(pass) + CenterX(flee)) / 2;
        if (!float.IsFinite(buttonGap) || !float.IsFinite(rise) || !float.IsFinite(midpoint) ||
            buttonGap < image.Width * .09f || buttonGap > image.Width * .4f || rise < 32 ||
            rise / buttonGap is < .34f or > .55f ||
            Math.Abs(CenterY(select) - CenterY(discard)) > rise * .12f ||
            Math.Abs(CenterY(pass) - CenterY(flee)) > rise * .12f ||
            CenterX(select) >= CenterX(discard) || CenterX(deck) >= midpoint || CenterX(deck) < 0)
            return new("planning-cues-disagree", 0, []);

        // The measured baseline uses the planning footer's 373 layout units
        // between Pass and Flee and the hand's repeat interval of 67 units.
        var pitch = buttonGap * 67 / 373;
        var rawCount = 2 * (midpoint - CenterX(deck)) / pitch;
        var count = (int)MathF.Round(rawCount);
        var top = cueY + rise * .19f;
        var bottom = cueY + rise * .74f;
        if (count is < 1 or > 12 || Math.Abs(rawCount - count) > .35f || CenterY(deck) < top || CenterY(deck) > bottom)
            return new("hand-spacing-disagrees", 0, []);

        var cards = new List<W101VisibleHandCard>(count);
        var tolerance = Math.Clamp((int)MathF.Round(pitch * .12f), 3, 18);
        for (int slot = 1; slot <= count; slot++)
        {
            var x = midpoint + (count / 2f - slot + 1) * pitch;
            var left = Edge(image, x - pitch * .45f, top + rise * .08f, bottom - rise * .08f, tolerance, true);
            var right = Edge(image, x + pitch * .45f, top + rise * .08f, bottom - rise * .08f, tolerance, true);
            var upper = Edge(image, top, x - pitch * .32f, x + pitch * .32f, tolerance, false);
            var lower = Edge(image, bottom, x - pitch * .32f, x + pitch * .32f, tolerance, false);
            if (left is not int l || right is not int r || upper is not int t || lower is not int b ||
                r - l < pitch * .72f || r - l > pitch * 1.06f || b - t < rise * .45f || b - t > rise * .65f)
                continue;
            var bounds = Rectangle.FromLTRB(l, t, r, b);
            if (cards.Any(c => Rectangle.Intersect(c.Bounds, bounds).Width > pitch * .14f)) continue;
            cards.Add(new(slot, bounds));
        }
        return new(cards.Count >= Math.Min(3, count) ? "aligned" : "card-edges-unconfirmed", count, cards.ToArray());
    }

    private static int? Edge(Bitmap image, float expected, float start, float end, int tolerance, bool vertical)
    {
        var axis = vertical ? image.Width : image.Height;
        var cross = vertical ? image.Height : image.Width;
        if (!float.IsFinite(expected) || !float.IsFinite(start) || !float.IsFinite(end) || start < 0 || end >= cross || end <= start)
            return null;
        int? best = null;
        double bestScore = 0;
        var center = (int)MathF.Round(expected);
        for (int at = Math.Max(1, center - tolerance); at <= Math.Min(axis - 1, center + tolerance); at++)
        {
            var support = 0;
            var sum = 0;
            for (int i = 0; i < 16; i++)
            {
                var sample = Math.Clamp((int)MathF.Round(start + (end - start) * (i + .5f) / 16), 0, cross - 1);
                var a = vertical ? image.GetPixel(at, sample) : image.GetPixel(sample, at);
                var b = vertical ? image.GetPixel(at - 1, sample) : image.GetPixel(sample, at - 1);
                var difference = Math.Max(Math.Abs(a.R - b.R), Math.Max(Math.Abs(a.G - b.G), Math.Abs(a.B - b.B)));
                if (difference >= 25) support++;
                sum += difference;
            }
            if (support < 9 || sum < 500) continue;
            var score = sum + 20 * support - 45 * Math.Abs(at - expected);
            if (score <= bestScore) continue;
            bestScore = score;
            best = at;
        }
        return best;
    }

    private static float CenterX(RectangleF bounds) => bounds.Left + bounds.Width / 2;
    private static float CenterY(RectangleF bounds) => bounds.Top + bounds.Height / 2;
}
