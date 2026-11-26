namespace ProjectMaelstrom.Utilities;

internal sealed record W101FairgroundsSelectionEvidence(RectangleF Footer, string[] VisibleGames,
    RectangleF? ConjurationLabel, RectangleF? PotionMotionLabel, IReadOnlyDictionary<string, RectangleF> Slots)
{
    internal RectangleF? LabelAtExpectedTile(string gameId) => Slots.TryGetValue(gameId, out var bounds) ? bounds : null;
}

/// <summary>Recognizes the fairgrounds menu from its footer and game labels.
/// OCR word rectangles identify the scene and are never click targets.</summary>
internal static class W101FairgroundsSelector
{
    internal const string Scene = "FairgroundsSelector";
    internal const string VisibleFact = "wizard101.fairgrounds.selector-visible";

    private static readonly (string Id, string[] Title)[] Games =
    [
        ("skull-riders", ["SKULL", "RIDERS"]), ("sorcery-stones", ["SORCERY", "STONES"]),
        ("doodle-doug", ["DOODLE", "DOUG"]), ("conjuration", ["CONJURATION"]),
        ("hot-shots", ["HOT", "SHOTS"]), ("choo-choo-zoo", ["CHOOCHOO", "ZOO"]),
        ("potion-motion", ["POTION", "MOTION"]), ("dueling-diego", ["DUELING", "DIEGO"])
    ];

    internal static string GameVisibleFact(string id) => $"wizard101.fairgrounds.game.{id}.visible";

    internal static W101FairgroundsSelectionEvidence? Recognize(Size size, PetDanceMenuWord[] words)
    {
        if (words.Length < 8) return null;
        var footerRegion = new RectangleF(size.Width * .25f, size.Height * .42f, size.Width * .5f, size.Height * .42f);
        if (ReadFooter(words, footerRegion) is not { } footer ||
            footer.Width < footer.Height * 5 || footer.Width > size.Width / 3f) return null;

        // Relative to the visible footer, so panel evidence scales independently
        // of the window size and does not rely on hardcoded tile positions.
        var center = footer.Left + footer.Width / 2;
        var tiles = new RectangleF(center - footer.Width * 1.55f, footer.Top - footer.Width * 1.25f,
            footer.Width * 3.1f, footer.Width * 1.2f);
        var rowBoundary = footer.Top - footer.Width * .53f;
        var upper = RectangleF.FromLTRB(tiles.Left, tiles.Top, tiles.Right, rowBoundary);
        var lower = RectangleF.FromLTRB(tiles.Left, rowBoundary, tiles.Right, tiles.Bottom);
        var labels = new List<(string Id, int Column, RectangleF Bounds)>();
        for (var index = 0; index < Games.Length; index++)
        {
            var game = Games[index];
            var row = index < 4 ? upper : lower;
            var label = PetDancePostGameClassifier.UniquePhrase(words, game.Title, row);
            if (game.Id == "choo-choo-zoo" && label is null)
                label = PetDancePostGameClassifier.UniquePhrase(words, ["CHOO", "CHOO", "ZOO"], row);
            if (label is null)
            {
                // The retained Tiny selector has two OCR glyph
                // substitutions. Require their full phrase in its own slot.
                string[]? observedAlias = game.Id switch
                {
                    "sorcery-stones" => ["SORCERY", "STOÆS"],
                    "dueling-diego" => ["DIÆLING", "DIEGO"],
                    _ => null
                };
                if (observedAlias is not null && PetDancePostGameClassifier.UniquePhrase(words, observedAlias, row) is { } aliased &&
                    ExpectedColumn((aliased.Left + aliased.Width / 2 - center) / footer.Width) == index % 4)
                    label = aliased;
            }
            if (label is { } bounds && bounds.Height <= footer.Height * 1.75f)
                labels.Add((game.Id, index % 4, bounds));
        }

        // A single matching title is also common in instructions and help.
        // Require a spread of distinct titles across both rows and columns.
        var verified = labels.Count >= 3 && labels.Any(label => label.Bounds.Top + label.Bounds.Height / 2 < rowBoundary) &&
            labels.Any(label => label.Bounds.Top + label.Bounds.Height / 2 >= rowBoundary) &&
            labels.Any(label => label.Bounds.Left + label.Bounds.Width / 2 < center) &&
            labels.Any(label => label.Bounds.Left + label.Bounds.Width / 2 > center);
        if (!verified) return null;
        var conjuration = labels.Where(label => label.Id == "conjuration" &&
            label.Bounds.Left + label.Bounds.Width / 2 > center + footer.Width * .65f)
            .Select(label => (RectangleF?)label.Bounds).SingleOrDefault();
        var potionMotion = labels.Where(label =>
        {
            var offset = label.Bounds.Left + label.Bounds.Width / 2 - center;
            return label.Id == "potion-motion" && offset >= footer.Width * .17f && offset <= footer.Width * .74f;
        })
            .Select(label => (RectangleF?)label.Bounds).SingleOrDefault();
        var slots = labels.Where(label => ExpectedColumn((label.Bounds.Left + label.Bounds.Width / 2 - center) / footer.Width)
            == label.Column).ToDictionary(label => label.Id, label => label.Bounds, StringComparer.Ordinal);
        return new(footer, labels.Select(label => label.Id).ToArray(), conjuration, potionMotion, slots);
    }

    // These intervals are measured against the footer caption rather than
    // the window. The caption center is slightly left of the grid center.
    private static int ExpectedColumn(float offset) => offset switch
    {
        >= -1.22f and < -.51f => 0,
        >= -.51f and < .17f => 1,
        >= .17f and <= .74f => 2,
        > .74f and <= 1.43f => 3,
        _ => -1
    };

    private static RectangleF? ReadFooter(PetDanceMenuWord[] words, RectangleF region)
    {
        var complete = PetDancePostGameClassifier.UniquePhrase(words, ["SELECT", "A", "GAME", "TO", "PLAY"], region);
        if (complete is not null) return complete;

        if (PetDancePostGameClassifier.UniquePhrase(words, ["SELECT", "A"], region) is not { } left ||
            PetDancePostGameClassifier.UniquePhrase(words, ["TO", "PLAY"], region) is not { } right)
            return null;

        static bool SameRow(RectangleF a, RectangleF b) =>
            Math.Abs(a.Top + a.Height / 2 - b.Top - b.Height / 2) <= Math.Min(a.Height, b.Height) / 2;
        var gap = right.Left - left.Right;
        var height = Math.Max(left.Height, right.Height);
        // The saved Tiny selector omits GAME. Keep the full-width anchor
        // only when an empty, word-sized gap separates the matching halves.
        return SameRow(left, right) && gap >= 2 * height && gap <= 5 * height &&
            !words.Any(word => word.Bounds.Left >= left.Right && word.Bounds.Right <= right.Left && SameRow(left, word.Bounds))
            ? RectangleF.Union(left, right) : null;
    }
}
