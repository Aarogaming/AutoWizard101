namespace ProjectMaelstrom.Utilities;

/// <summary>Identifies the instructions panel and its observed artwork.
/// The observations supply no board state or actionable controls.</summary>
internal static class W101ConjurationInstructions
{
    internal const string Scene = "ConjurationInstructions";
    internal const string BoardScene = "ConjurationBoard";
    internal const string ScoresScene = "ConjurationScores";
    internal const string RewardsScene = "ConjurationRewards";
    internal const string VisibleFact = "wizard101.conjuration.instructions-visible";
    internal const string PlayAppearanceFact = "wizard101.conjuration.play-appearance-visible";
    internal const string FirstPageFact = "wizard101.conjuration.instructions-first-page-visible";
    internal const string LastPageFact = "wizard101.conjuration.instructions-last-page-visible";
    internal const string NextArrowAppearanceFact = "wizard101.conjuration.next-arrow-appearance-visible";
    internal const string CloseAppearanceFact = "wizard101.conjuration.close-appearance-visible";

    internal static (RectangleF Title, RectangleF Play, RectangleF PageLabel, string? PageFact)? ReadLabels(Size size, PetDanceMenuWord[] words)
    {
        var header = new RectangleF(size.Width * .24f, size.Height * .24f, size.Width * .52f, size.Height * .31f);
        if (PetDancePostGameClassifier.UniquePhrase(words, ["CONJURATION", "CONCENTRATION"], header) is not { } title ||
            title.Width < title.Height * 5 || title.Width > size.Width * .55f) return null;

        // Align to the panel's observed title so this check scales with the UI.
        var footer = new RectangleF(title.Left - title.Width * .22f, title.Bottom + title.Width * .53f,
            title.Width * 1.44f, title.Width * .5f);
        if (PetDancePostGameClassifier.UniquePhrase(words, ["SCORES"], footer) is not { } scores ||
            PetDancePostGameClassifier.UniquePhrase(words, ["PLAY"], footer) is not { } play ||
            PetDancePostGameClassifier.UniquePhrase(words, ["PAGE"], footer) is not { } page ||
            scores.Right >= play.Left || play.Right >= page.Left) return null;

        RectangleF[] row = [scores, play, page];
        if (row.Max(box => box.Top + box.Height / 2) - row.Min(box => box.Top + box.Height / 2) >
            row.Max(box => box.Height)) return null;

        // Qualify the known two-page indicator only on the same footer row.
        var indicator = new RectangleF(page.Left, page.Top - page.Height / 2, page.Width * 3.25f, page.Height * 2);
        bool first = PetDancePostGameClassifier.UniquePhrase(words, ["PAGE", "1", "OF", "2"], indicator) is not null;
        bool last = PetDancePostGameClassifier.UniquePhrase(words, ["PAGE", "2", "OF", "2"], indicator) is not null;
        return (title, play, page, first == last ? null : first ? FirstPageFact : LastPageFact);
    }

    internal static Rectangle PageCrop(Size size, RectangleF page) => Rectangle.Intersect(new(Point.Empty, size),
        Rectangle.Ceiling(new RectangleF(page.Left - page.Width * .6f, page.Top - page.Height * 1.2f,
            page.Width * 3.15f, page.Height * 3.25f)));

    internal static bool HasCloseAppearance(Bitmap image, RectangleF title, RectangleF play) =>
        FindClose(image, title, play) is not null;

    internal static RectangleF? FindClose(Bitmap image, RectangleF title, RectangleF play)
    {
        var rowY = play.Top + play.Height / 2;
        var region = Rectangle.FromLTRB((int)Math.Floor(title.Right + title.Width * .21f),
            (int)Math.Floor(rowY - title.Width * .095f), (int)Math.Ceiling(title.Right + title.Width * .41f),
            (int)Math.Ceiling(rowY + title.Width * .095f));
        return W101FairgroundsClose.FindInRegion(image, region, rowY, title.Width * .48f, shadedArtwork: true);
    }

    internal static RectangleF? FindBoardClose(Bitmap image, PetDanceMenuWord[] words)
    {
        var header = new RectangleF(image.Width * .30f, image.Height * .19f, image.Width * .4f, image.Height * .15f);
        if (PetDancePostGameClassifier.UniquePhrase(words, ["CONJURATION", "CONCENTRATION"], header) is not { } title ||
            title.Width < title.Height * 5 || title.Width > image.Width * .5f) return null;

        var footer = new RectangleF(image.Width * .39f, image.Height * .71f, image.Width * .23f, image.Height * .095f);
        if (PetDancePostGameClassifier.UniquePhrase(words, ["SCORE"], footer) is not { } score ||
            PetDancePostGameClassifier.UniquePhrase(words, ["LEVEL"], footer) is not { } level ||
            level.Left <= score.Right || Math.Abs(score.Top - level.Top) > Math.Max(score.Height, level.Height)) return null;

        var rowY = (score.Top + score.Height / 2 + level.Top + level.Height / 2) / 2;
        var region = Rectangle.FromLTRB((int)(title.Right + title.Width * .4f),
            (int)(rowY - title.Width * .1f), (int)Math.Ceiling(title.Right + title.Width * .64f),
            (int)Math.Ceiling(rowY + title.Width * .1f));
        return W101FairgroundsClose.FindInRegion(image, region, rowY, title.Width * .62f, shadedArtwork: true);
    }

    internal static RectangleF? FindScoresClose(Bitmap image, PetDanceMenuWord[] words)
    {
        var header = new RectangleF(image.Width * .30f, image.Height * .33f, image.Width * .4f, image.Height * .16f);
        if (PetDancePostGameClassifier.UniquePhrase(words, ["CONJURATION", "CONCENTRATION"], header) is not { } title ||
            title.Width < title.Height * 5 || title.Width > image.Width * .55f) return null;
        var heading = new RectangleF(title.Left, title.Bottom, title.Width, title.Width * .4f);
        if (PetDancePostGameClassifier.UniquePhrase(words, ["HIGH", "SCORES"], heading) is null) return null;
        var footer = new RectangleF(title.Left - title.Width * .22f, title.Bottom + title.Width * .53f,
            title.Width * 1.44f, title.Width * .5f);
        if (PetDancePostGameClassifier.UniquePhrase(words, ["HELP"], footer) is not { } help ||
            PetDancePostGameClassifier.UniquePhrase(words, ["PLAY"], footer) is not { } play ||
            help.Right >= play.Left || Math.Abs(help.Top - play.Top) > Math.Max(help.Height, play.Height)) return null;
        return FindClose(image, title, play);
    }

    internal static Rectangle RewardsRegion(Size size) =>
        Rectangle.FromLTRB(size.Width * 39 / 100, size.Height * 2 / 100, size.Width * 61 / 100, size.Height * 36 / 100);

    internal static async Task<PetDanceMenuWord[]> ReadRewardsWordsAsync(PetDanceMenuOcr ocr, Bitmap image, CancellationToken token)
    {
        var title = Rectangle.FromLTRB(image.Width * 43 / 100, image.Height * 2 / 100,
            image.Width * 57 / 100, image.Height * 8 / 100);
        var label = Rectangle.FromLTRB(image.Width * 46 / 100, image.Height * 28 / 100,
            image.Width * 54 / 100, image.Height * 34 / 100);
        var heading = await ocr.ReadRegionAsync(image, title, 2, token, PetDanceTextContrast.DarkText).ConfigureAwait(false);
        var button = await ocr.ReadRegionAsync(image, label, 2, token, PetDanceTextContrast.YellowText).ConfigureAwait(false);
        return [.. heading, .. button];
    }

    internal static RectangleF? FindRewardsContinue(Bitmap image, IEnumerable<PetDanceMenuWord> words, RectangleF? searchBounds = null)
    {
        var normalized = words.Select(word => word with { Text = word.Text.Trim().ToUpperInvariant() }).ToArray();
        var titleBand = new RectangleF(image.Width * .41f, image.Height * .02f, image.Width * .18f, image.Height * .085f);
        var controlBand = searchBounds ?? new RectangleF(image.Width * .41f, image.Height * .25f, image.Width * .18f, image.Height * .10f);
        if (PetDancePostGameClassifier.UniquePhrase(normalized, ["REWARDS"], titleBand) is not { } title ||
            PetDancePostGameClassifier.UniquePhrase(normalized, ["CONTINUE"], controlBand) is not { } button ||
            Math.Abs((title.Left + title.Right - button.Left - button.Right) * .5f) > image.Width * .025f)
            return null;
        return HasPlayAppearance(image, button) ? button : null;
    }

    internal static bool HasNextArrowAppearance(Bitmap image, RectangleF title)
    {
        // On the saved first page the two arrow faces straddle the same title.
        float middle = title.Left + title.Width / 2;
        float y = title.Top + title.Height / 2 + title.Width * .43f;
        float offset = title.Width * .8f;
        float radius = title.Width * .022f;
        if (radius < 3 || middle - offset - radius < 0 || middle + offset + radius >= image.Width ||
            y - radius < 0 || y + radius >= image.Height) return false;

        var back = SampleFace(middle - offset);
        var next = SampleFace(middle + offset);
        return back.Gray >= 68 && next.Red >= 36 && next.Gold >= 5;

        (int Gray, int Red, int Gold) SampleFace(float x)
        {
            int gray = 0, red = 0, gold = 0;
            for (int row = -4; row <= 4; row++)
                for (int column = -4; column <= 4; column++)
                {
                    var pixel = image.GetPixel((int)(x + column * radius / 4), (int)(y + row * radius / 4));
                    if (pixel.A < 250) continue;
                    int r = pixel.R, g = pixel.G, b = pixel.B;
                    if (Math.Max(r, Math.Max(g, b)) - Math.Min(r, Math.Min(g, b)) <= 28 && r is >= 45 and <= 190)
                        gray++;
                    if (r >= 95 && r - g >= 58 && r - b >= 45) red++;
                    if (r >= 132 && r - g >= 15 && g - b >= 65) gold++;
                }
            return (gray, red, gold);
        }
    }

    internal static bool HasPlayAppearance(Bitmap image, RectangleF play)
    {
        if (PetDancePlayButtonVision.Region(image.Size, play) is not { } region) return false;

        bool HasGoldRail(float start, float end)
        {
            for (int y = Math.Max(region.Top, (int)Math.Ceiling(start)); y < region.Bottom && y <= end; y++)
            {
                int gold = 0;
                for (int column = 0; column < 24; column++)
                {
                    var x = (int)(play.Left + play.Width * (-.18f + column * (1.36f / 23)));
                    var pixel = image.GetPixel(x, y);
                    if (pixel.A >= 250 && pixel.R >= 100 && pixel.G >= 55 &&
                        pixel.R - pixel.B > 45 && pixel.G - pixel.B > 28) gold++;
                }
                if (gold >= 19) return true;
            }
            return false;
        }

        bool HasMaroonSide(float side)
        {
            int hits = 0;
            for (int i = 0; i < 8; i++)
            {
                int x = (int)(side + play.Width * ((i % 2) * .08f));
                int y = (int)(play.Top + play.Height * (.2f + (i / 2) * .2f));
                var pixel = image.GetPixel(x, y);
                if (pixel.A >= 250 && pixel.R >= 90 && pixel.R >= pixel.G * 1.4 &&
                    pixel.R - pixel.B >= 20 && pixel.G <= pixel.R * .6) hits++;
            }
            return hits >= 6;
        }

        // The saved button has two nearly continuous gold rails around a
        // maroon fill. Sample the fill beside the lettering, not the glyphs.
        return HasMaroonSide(play.Left - play.Width * .18f) && HasMaroonSide(play.Right + play.Width * .04f) &&
            HasGoldRail(play.Top - play.Width * .15f, play.Top + play.Width * .06f) &&
            HasGoldRail(play.Bottom + play.Width * .02f, play.Top + play.Width * .43f);
    }
}
