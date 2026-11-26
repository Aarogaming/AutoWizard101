namespace ProjectMaelstrom.Utilities;

/// <summary>Recognizes the character-selection footer. The scene does not
/// establish which wizard is selected or authorize any of its controls.</summary>
internal static class W101CharacterSelectionVision
{
    internal const string Scene = "CharacterSelection";
    internal const string VisibleFact = "wizard101.character-selection-visible";

    internal static async Task<bool> ReadFooterAsync(Bitmap image, CancellationToken token)
    {
        var footer = Rectangle.Ceiling(Footer(image.Size));
        footer.Intersect(new Rectangle(Point.Empty, image.Size));
        var words = await new PetDanceMenuOcr().ReadRegionAsync(image, footer, 2, token);
        PetDancePostGameClassifier.Classify(new(image.Size, words), out var normalized);
        return IsVisible(image.Size, normalized);
    }

    internal static bool IsVisible(Size size, PetDanceMenuWord[] words)
    {
        var footer = Footer(size);
        if (PetDancePostGameClassifier.UniquePhrase(words, ["EXIT"], footer) is not { } exit ||
            PetDancePostGameClassifier.UniquePhrase(words, ["OPTIONS"], footer) is not { } options ||
            PetDancePostGameClassifier.UniquePhrase(words, ["PLAY"], footer) is not { } play ||
            exit.Right >= options.Left || options.Right >= play.Left) return false;

        static float CenterX(RectangleF box) => box.Left + box.Width / 2;
        static float CenterY(RectangleF box) => box.Top + box.Height / 2;
        if (CenterX(exit) / size.Width is < .21f or > .31f ||
            CenterX(options) / size.Width is < .32f or > .43f ||
            CenterX(play) / size.Width is < .45f or > .55f) return false;

        RectangleF[] row = [exit, options, play];
        return row.Max(CenterY) - row.Min(CenterY) <= row.Max(box => box.Height);
    }

    private static RectangleF Footer(Size size) =>
        new(size.Width * .2f, size.Height * .9f, size.Width * .4f, size.Height * .1f);
}
