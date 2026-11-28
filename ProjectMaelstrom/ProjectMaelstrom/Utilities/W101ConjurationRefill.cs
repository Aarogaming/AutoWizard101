namespace ProjectMaelstrom.Utilities;

internal sealed record W101PotionSnapshot(WizwalkerTarget Target, long ObservedUtcTicks, double Charge, int? Capacity,
    string? WizardId = null, string Source = "qualified-resource-reader", string? ImageSha256 = null,
    bool Exact = true, string? VisitId = null, bool PartialChargeVisible = false)
{
    public int Usable => (int)Math.Floor(Charge);
}

internal static class W101ConjurationRefill
{
    internal const int StopLevel = 3;
    internal const int MaximumCloseLevel = 4;
    // A retained visit at this score showed a usable bottle gain. The HUD
    // still decides whether a new run actually awarded a bottle.
    internal const int LastVerifiedRefillScore = 2027;
    internal const string ReportName = "conjuration-quick-refill.json";
    internal static readonly Rectangle HudRegion = new(8, 1188, 369, 171);
    private static readonly int[] BottleCenters = [220, 262, 303, 345];
    internal readonly record struct TinyHudEvidence(int Usable, bool Exact, bool PartialChargeVisible = false);

    internal static W101PotionSnapshot? ReadSnapshot(W101UiTreeResult read, WizwalkerTarget target, long now)
    {
        if (read.Target != target || read.SchemaVersion != 1 || read.Operation != W101UiTreeOperation.Version ||
            read.SourceSha256 != WizwalkerOperation.SourceSha256 ||
            !W101UiTreeOperation.ValidResources(read, included: true, now) ||
            read.Resources is not { } resources || now - resources.ObservedUtcTicks > TimeSpan.FromSeconds(2).Ticks ||
            !resources.Values.TryGetValue("potions", out var potions) ||
            potions.Maximum != Math.Truncate(potions.Maximum))
            return null;

        var subject = W101WizardFacts.AddObserved(new(), read, now);
        return new(target, resources.ObservedUtcTicks, potions.Current, (int)potions.Maximum,
            subject?.VerifiedCharacterId);
    }

    private static bool Comparable(W101PotionSnapshot? before, W101PotionSnapshot? after) =>
        before is { Exact: true } && after is not null && before.Target == after.Target &&
        before.ObservedUtcTicks < after.ObservedUtcTicks && before.Source == after.Source &&
        (before.Capacity is null || after.Capacity is null || before.Capacity == after.Capacity) &&
        StringComparer.OrdinalIgnoreCase.Equals(before.WizardId, after.WizardId) &&
        (before.WizardId is not null || before.VisitId is not null && before.VisitId == after.VisitId);

    internal static bool HasNewUsablePotion(W101PotionSnapshot? before, W101PotionSnapshot? after) =>
        Comparable(before, after) && after!.Usable > before!.Usable;

    internal static int? ExactUsableDelta(W101PotionSnapshot? before, W101PotionSnapshot? after) =>
        after is { Exact: true } && Comparable(before, after) ? after.Usable - before!.Usable : null;

    internal static bool HasNewVisiblePartial(W101PotionSnapshot? before, W101PotionSnapshot? after) =>
        Comparable(before, after) && after is { Exact: true, PartialChargeVisible: true } &&
        before is { PartialChargeVisible: false } && after.Usable == before.Usable;

    // Calibrated from the retained 2544 × 1372 Tiny HUD. The gold cork and
    // purple neck and body distinguish a usable upright bottle from charge.
    internal static int? ReadUsableTinyHud(Bitmap image) => ReadTinyHud(image)?.Usable;

    internal static TinyHudEvidence? ReadTinyHud(Bitmap image)
    {
        if (image.Size != new Size(2544, 1372)) return null;
        int top = image.Height * 81 / 100;
        var health = image.GetPixel(50, top + 108);
        var mana = image.GetPixel(140, top + 155);
        if (health.R < 190 || health.R - health.G < 90 || health.R - health.B < 90 ||
            mana.B < 180 || mana.B - mana.R < 45 || mana.B - mana.G < 45)
            return null;

        bool Full(int x)
        {
            var cork = image.GetPixel(x, top + 171);
            if (cork.R is < 111 or > 177 || cork.G is < 82 or > 146 || cork.B is < 11 or > 77 ||
                cork.G - cork.B < 42) return false;
            foreach (var y in new[] { 180, 190, 200, 210, 218, 225 })
            {
                var ink = image.GetPixel(x, top + y);
                if (ink.R < 132 || ink.B < 170 || ink.R - ink.G < 20 || ink.B - ink.R < 22)
                    return false;
            }
            return true;
        }

        bool TiltedEmpty(int x)
        {
            var lip = image.GetPixel(x + 12, top + 173);
            var lipEdge = image.GetPixel(x + 6, top + 173);
            var body = image.GetPixel(x - 6, top + 200);
            var bodyEdge = image.GetPixel(x + 12, top + 200);
            var foot = image.GetPixel(x, top + 229);
            return Neutral(lip, 24) && Neutral(body, 16) && Neutral(foot, 32) &&
                lip.G >= 170 && lip.G - lipEdge.G >= 55 &&
                body.G >= 210 && body.G - bodyEdge.G >= 55 && foot.G is >= 55 and <= 165;
        }

        bool TiltedCharged(int x)
        {
            var lip = image.GetPixel(x + 12, top + 173);
            var lipEdge = image.GetPixel(x + 6, top + 173);
            var body = image.GetPixel(x - 6, top + 200);
            var bodyEdge = image.GetPixel(x + 12, top + 200);
            var foot = image.GetPixel(x, top + 229);
            static bool Purple(Color pixel) => pixel.B - pixel.R >= 16 && pixel.R - pixel.G >= 22;
            return Purple(lip) && Purple(body) && Purple(foot) && lip.B >= 170 && body.B >= 170 &&
                lip.G - lipEdge.G >= 35 && body.G - bodyEdge.G >= 55 && foot.B is >= 65 and <= 175;
        }

        static bool Neutral(Color pixel, int tolerance) =>
            Math.Max(pixel.R, Math.Max(pixel.G, pixel.B)) - Math.Min(pixel.R, Math.Min(pixel.G, pixel.B)) <= tolerance;

        var upright = BottleCenters.Select(Full).ToArray();
        var count = upright.TakeWhile(value => value).Count();
        if (upright.Skip(count).Any(value => value)) return null;
        // A trailing slot needs positive empty-bottle evidence for an exact count.
        var partial = count < BottleCenters.Length && TiltedCharged(BottleCenters[count]);
        var exact = BottleCenters.Skip(count + (partial ? 1 : 0)).All(TiltedEmpty);
        return count > 0 || exact || partial ? new(count, exact, partial) : null;
    }
}
