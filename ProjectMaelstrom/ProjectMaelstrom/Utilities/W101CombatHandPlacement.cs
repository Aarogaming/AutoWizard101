namespace ProjectMaelstrom.Utilities;

internal sealed record W101VisibleHandCard(int SlotFromRight, Rectangle Bounds);
internal sealed record W101VisibleHand(string State, int ExpectedCards, W101VisibleHandCard[] Cards, Rectangle? Pass = null,
    Rectangle? Flee = null, Rectangle? HoverPreview = null, int? HoverSlotFromRight = null, string? SelectionMode = null);

/// <summary>Visual calibration for the unselected hand. Observed card edges
/// stay in the source image's coordinate space and carry no action authority.</summary>
internal static class W101CombatHandPlacement
{
    internal static W101VisibleHand Read(Bitmap image, bool advisory = false, int? observedCount = null, bool readPrompt = false)
    {
        using var scaled = ReferenceFrame(image);
        if (scaled is null) return new("unsupported-capture-aspect", 0, []);
        var width = scaled.Width;
        var height = scaled.Height;
        var hand = Locate(scaled, W101CombatHandAnchors.Read(scaled, advisory), advisory, observedCount);
        Rectangle ToSource(Rectangle bounds) => Rectangle.FromLTRB(
            Scale(bounds.Left, image.Width, width), Scale(bounds.Top, image.Height, height),
            Scale(bounds.Right, image.Width, width), Scale(bounds.Bottom, image.Height, height));
        return hand with
        {
            SelectionMode = readPrompt ? W101CombatHandAnchors.ReadSelectionPrompt(scaled) : null,
            Cards = hand.Cards.Select(card => card with { Bounds = ToSource(card.Bounds) }).ToArray(),
            Pass = hand.Pass is { } pass ? ToSource(pass) : null,
            Flee = hand.Flee is { } flee ? ToSource(flee) : null,
            HoverPreview = hand.HoverPreview is { } preview ? ToSource(preview) : null
        };
    }

    /// <summary>Caller-owned center band at the coach's reference scale, covering the clock and instruction.</summary>
    internal static Bitmap? RecordingControlBand(Bitmap image) => ReferenceFrame(image, bandHeight: 200);

    private static Bitmap? ReferenceFrame(Bitmap image, int? bandHeight = null)
    {
        const int width = W101CombatHandAnchors.ReferenceWidth;
        int height = (int)Math.Round((double)image.Height * width / image.Width);
        if (height is < 540 or > 970) return null;
        var frame = new Bitmap(width, bandHeight ?? height);
        using var graphics = Graphics.FromImage(frame);
        graphics.InterpolationMode = System.Drawing.Drawing2D.InterpolationMode.HighQualityBicubic;
        graphics.DrawImage(image, new Rectangle(0, -(height - frame.Height) / 2, width, height));
        return frame;
    }

    private static int Scale(int position, int native, int measured) => (int)Math.Round((double)position * native / measured);

    internal static W101VisibleHand Locate(Bitmap image, IReadOnlyList<W101CombatHandAnchor> words, bool advisory = false,
        int? observedCount = null)
    {
        RectangleF? Find(string text)
        {
            var matches = words.Where(w => string.Equals(w.Text.Trim(' ', ':', '.', ','), text, StringComparison.OrdinalIgnoreCase)).ToArray();
            return matches is [var one] && one.Bounds.Width > 0 && one.Bounds.Height > 0 ? one.Bounds : null;
        }

        var deck = Find("Cards");
        if (Find("Pass") is not { } pass || deck is null && !(advisory && observedCount is >= 3 and <= 12))
            return new("planning-cues-missing", 0, []);

        var observedFlee = Find("Flee");
        var select = Find("Select");
        var discard = Find("Discard");
        var partial = advisory ? Find("Partial instruction") : null;
        var full = advisory ? Find("Full instruction") : null;
        var approximation = select is null || discard is null || observedFlee is null;
        RectangleF flee;
        float cueY;
        if (!approximation)
        {
            flee = observedFlee!.Value;
            var selectBounds = select!.Value;
            var discardBounds = discard!.Value;
            cueY = (CenterY(selectBounds) + CenterY(discardBounds)) / 2;
            if (Math.Abs(CenterY(selectBounds) - CenterY(discardBounds)) > ((CenterY(pass) + CenterY(flee)) / 2 - cueY) * .12f ||
                CenterX(selectBounds) >= CenterX(discardBounds))
                return new("planning-cues-disagree", 0, []);
        }
        else if (partial is { } surviving && observedFlee is { } footer)
        {
            flee = footer;
            cueY = CenterY(surviving);
        }
        else if (full is { } instruction)
        {
            var farFooter = 2 * CenterX(instruction) - CenterX(pass);
            flee = new RectangleF(farFooter - pass.Width / 2, pass.Y, pass.Width, pass.Height);
            cueY = instruction.Top + 5;
        }
        else return new("planning-cues-missing", 0, []);

        var buttonGap = CenterX(flee) - CenterX(pass);
        var rise = (CenterY(pass) + CenterY(flee)) / 2 - cueY;
        var midpoint = (CenterX(pass) + CenterX(flee)) / 2;
        if (!float.IsFinite(buttonGap) || !float.IsFinite(rise) || !float.IsFinite(midpoint) ||
            buttonGap < image.Width * .09f || buttonGap > image.Width * .4f || rise < 32 ||
            rise / buttonGap is < .34f or > .55f ||
            Math.Abs(CenterY(pass) - CenterY(flee)) > rise * .12f)
            return new("planning-cues-disagree", 0, []);

        // The measured baseline uses the planning footer's 373 layout units
        // between Pass and Flee and the hand's repeat interval of 67 units.
        var pitch = buttonGap * 67 / 373;
        var top = cueY + rise * .19f;
        var bottom = cueY + rise * .74f;
        var rawCount = deck is { } pile && CenterX(pile) >= 0 && CenterX(pile) < midpoint &&
            CenterY(pile) >= top && CenterY(pile) <= bottom ? 2 * (midpoint - CenterX(pile)) / pitch : float.NaN;
        var count = float.IsFinite(rawCount) ? (int)MathF.Round(rawCount) : 0;
        var restingCountFits = count is >= 1 and <= 12 && Math.Abs(rawCount - count) <= .35f;
        var verifiedFlee = observedFlee is { } verified ? Rectangle.Ceiling(verified) : (Rectangle?)null;
        W101VisibleHand Hand(int total, W101VisibleHandCard[] cards, Rectangle? hover = null, int? hoverSlot = null) =>
            new(cards.Length >= Math.Min(3, total) ? "aligned" : "card-edges-unconfirmed", total, cards,
                Rectangle.Ceiling(pass), verifiedFlee, hover, hoverSlot);

        var resting = !approximation && restingCountFits ? ReadSlots(count) : [];
        if (!advisory)
            return restingCountFits ? Hand(count, resting) : new("hand-spacing-disagrees", 0, []);
        if (restingCountFits && resting.Length == count && (observedCount is null || observedCount == count))
            return Hand(count, resting);

        var searchCount = observedCount is >= 3 and <= 12 ? observedCount.Value + 1 : count;
        var preview = searchCount is >= 1 and <= 14 ? FindHover(image, midpoint, cueY, pitch, rise, searchCount) : null;
        if (preview is not { } enlarged)
            return !approximation && restingCountFits ? Hand(count, resting) : new("hover-preview-unconfirmed", 0, []);

        // Expanding one card moves each side away from it by half of the added width.
        // The deck landmark moves with the left side, so remove that shift before counting.
        var addedWidth = enlarged.Width - pitch * .90f;
        var adjustedCount = rawCount - addedWidth / pitch;
        var hoverCount = observedCount is >= 3 and <= 12 ? observedCount.Value :
            float.IsFinite(adjustedCount) ? (int)MathF.Round(adjustedCount) : 0;
        var slotPosition = hoverCount / 2f + 1 - (CenterX(enlarged) - midpoint) / pitch;
        var hoverSlotFromRight = (int)MathF.Round(slotPosition);
        if (hoverCount is < 3 or > 12 || observedCount is null && Math.Abs(adjustedCount - hoverCount) > .45f ||
            hoverSlotFromRight < 1 || hoverSlotFromRight > hoverCount || Math.Abs(slotPosition - hoverSlotFromRight) > .34f)
            return new("hover-slot-unconfirmed", hoverCount, [], HoverPreview: enlarged);
        return Hand(hoverCount, ReadSlots(hoverCount, hoverSlotFromRight, addedWidth / 2, enlarged), enlarged, hoverSlotFromRight);

        W101VisibleHandCard[] ReadSlots(int total, int hoverSlot = 0, float shift = 0, Rectangle? enlarged = null)
        {
            var cards = new List<W101VisibleHandCard>(total);
            var tolerance = Math.Clamp((int)MathF.Round(pitch * (hoverSlot == 0 ? .12f : .18f)), 3, 18);
            for (int slot = 1; slot <= total; slot++)
            {
                if (slot == hoverSlot) continue;
                var x = midpoint + (total / 2f - slot + 1) * pitch + (slot < hoverSlot ? shift : -shift);
                var left = Edge(image, x - pitch * .45f, top + rise * .08f, bottom - rise * .08f, tolerance, true);
                var right = Edge(image, x + pitch * .45f, top + rise * .08f, bottom - rise * .08f, tolerance, true);
                var upper = Edge(image, top, x - pitch * .32f, x + pitch * .32f, tolerance, false);
                var lower = Edge(image, bottom, x - pitch * .32f, x + pitch * .32f, tolerance, false);
                if (left is not int l || right is not int r || upper is not int t || lower is not int b ||
                    r - l < pitch * .72f || r - l > pitch * 1.06f || b - t < rise * .45f || b - t > rise * .65f)
                    continue;
                var bounds = Rectangle.FromLTRB(l, t, r, b);
                if (enlarged is { } visible && Rectangle.Intersect(bounds, visible).Width > pitch * .14f ||
                    cards.Any(c => Rectangle.Intersect(c.Bounds, bounds).Width > pitch * .14f)) continue;
                cards.Add(new(slot, bounds));
            }
            return cards.ToArray();
        }
    }

    /// <summary>Use adjacent resting slots to bound a fresh four-edge measurement at native resolution.</summary>
    internal static W101VisibleHandCard? FindInteriorGap(Bitmap image, W101VisibleHand hand)
    {
        if (hand.State != "aligned" || hand.HoverPreview.HasValue || hand.ExpectedCards is < 4 or > 12 ||
            hand.Cards.Length != hand.ExpectedCards - 1) return null;
        var missing = Enumerable.Range(1, hand.ExpectedCards).Except(hand.Cards.Select(c => c.SlotFromRight)).ToArray();
        if (missing is not [var slot] || slot == 1 || slot == hand.ExpectedCards) return null;
        var left = hand.Cards.Single(c => c.SlotFromRight == slot + 1).Bounds;
        var right = hand.Cards.Single(c => c.SlotFromRight == slot - 1).Bounds;
        var width = (left.Width + right.Width) / 2f;
        var height = (left.Height + right.Height) / 2f;
        var x = (CenterX(left) + CenterX(right)) / 2;
        var y = (CenterY(left) + CenterY(right)) / 2;
        var dx = Math.Clamp((int)MathF.Round(width * .14f), 2, 24);
        var dy = Math.Clamp((int)MathF.Round(height * .13f), 2, 24);
        if (Edge(image, x - width / 2, y - height * .35f, y + height * .35f, dx, true) is not int l ||
            Edge(image, x + width / 2, y - height * .35f, y + height * .35f, dx, true) is not int r ||
            Edge(image, y - height / 2, x - width * .32f, x + width * .32f, dy, false) is not int t ||
            Edge(image, y + height / 2, x - width * .32f, x + width * .32f, dy, false) is not int b ||
            l < left.Right || r > right.Left || r <= l || b <= t) return null;
        return new(slot, Rectangle.FromLTRB(l, t, r, b));
    }

    private static Rectangle? FindHover(Bitmap image, float midpoint, float cueY, float pitch, float rise, int count)
    {
        // The samples show roughly twice the resting width and height.
        // Scan over the row because the enlarged preview can shift laterally.
        var top = cueY - rise * .10f;
        var bottom = cueY + rise * 1.08f;
        var half = pitch * .93f;
        var tolerance = Math.Clamp((int)MathF.Round(pitch * .23f), 4, 18);
        var candidates = new List<(Rectangle Bounds, float Score)>();
        for (var center = midpoint - (count / 2f + .2f) * pitch; center <= midpoint + (count / 2f + .8f) * pitch; center += pitch / 4)
        {
            var left = Edge(image, center - half, top + rise * .17f, bottom - rise * .16f, tolerance, true);
            var right = Edge(image, center + half, top + rise * .17f, bottom - rise * .16f, tolerance, true);
            if (left is not int l || right is not int r || r - l < pitch * 1.65f || r - l > pitch * 2.16f) continue;
            var margin = (r - l) * .12f;
            var upper = Edge(image, top, l + margin, r - margin, tolerance, false);
            var lower = Edge(image, bottom, l + margin, r - margin, tolerance, false);
            if (upper is not int t || lower is not int b || (b - t) / rise is < 1.02f or > 1.34f) continue;
            var strength = new[] { BorderStrength(image, l, t, b, true), BorderStrength(image, r, t, b, true),
                BorderStrength(image, t, l, r, false), BorderStrength(image, b, l, r, false) };
            if (strength.Min() < 45 || strength.Sum() < 260) continue;
            candidates.Add((Rectangle.FromLTRB(l, t, r, b), strength.Sum() - 2 * (Math.Abs(t - top) + Math.Abs(b - bottom))));
        }
        if (candidates.Count == 0) return null;
        var best = candidates.MaxBy(candidate => candidate.Score);
        return candidates.Any(candidate => candidate.Score >= best.Score * .82f &&
            Math.Abs(CenterX(candidate.Bounds) - CenterX(best.Bounds)) > pitch * .35f) ? null : best.Bounds;
    }

    private static int BorderStrength(Bitmap image, int at, int start, int end, bool vertical)
    {
        Span<int> strengths = stackalloc int[16];
        for (int i = 0; i < strengths.Length; i++)
        {
            var cross = (int)MathF.Round(start + (end - start) * (.15f + i * .7f / (strengths.Length - 1)));
            var a = vertical ? image.GetPixel(at, cross) : image.GetPixel(cross, at);
            var b = vertical ? image.GetPixel(at - 1, cross) : image.GetPixel(cross, at - 1);
            strengths[i] = PixelDifference(a, b);
        }
        strengths.Sort();
        return strengths[strengths.Length / 2];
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
                var difference = PixelDifference(a, b);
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

    private static int PixelDifference(Color a, Color b) =>
        Math.Max(Math.Abs(a.R - b.R), Math.Max(Math.Abs(a.G - b.G), Math.Abs(a.B - b.B)));

    private static float CenterX(RectangleF bounds) => bounds.Left + bounds.Width / 2;
    private static float CenterY(RectangleF bounds) => bounds.Top + bounds.Height / 2;
}
