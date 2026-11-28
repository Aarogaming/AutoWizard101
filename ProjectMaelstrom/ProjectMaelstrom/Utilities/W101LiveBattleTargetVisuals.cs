namespace ProjectMaelstrom.Utilities;

internal sealed record W101LiveBattleTargetEvidence(Rectangle SelectedCard, Point? SelfBody, Point? EnemyBody = null);

/// <summary>Reads independent target-mode pixels. The caller owns the spell and wizard bindings.</summary>
internal static class W101LiveBattleTargetVisuals
{
    private static readonly string[] TargetCue = ["HIGHLIGHTED", "PLAYERS", "TO", "SELECT", "TARGET"];
    private const int CueWidth = 192, CueHeight = 14;
    // White glyph strokes in the retained Mutation Chamber target-mode frame.
    // The independent Rentenius target frame also matches this complete phrase.
    internal const string CueMask = "AAAAAAAAAAAiAAAAAAAAAAAAABAAAAAAAAAAAAAAAIAAAAAAAAAAABAAAAAAAAAAAAAAAAAAABACAAAAAAAAAGAAAIAAAAAAAIGAEIBBANgAAwAAAAAAAGgAAEAAAAAAAAEAEIBBAFwAAQAAGDAAAGAAEEAbAAADAE+el7jvOR84cSLnPXoOOGePf/C857gHAFOSleRJJBlI2aYkBSAbDG2bEECkFSUCANORlKRJHBlIibQjHCARmGdPEECikB0AAFGZtKRJhBlIyZywEBARoGFDEECikAQBAFELlLRIbh9s+Zi8HxALpG3bEkC89CQCAAAOgDhIGgYYEQgCDgAEDCOMAQAIqBgAAAAIACAABAAIAAwAAAAAAAAAAAAAkAAAAAAPABwgAwAIAAQAGAQAAAAAAAAA9AAAAAAAAAB6AAAAAAAAAAAAAAAAAAAACAAA";
    private static readonly Point[] CueInk = DecodeCue();

    internal static async Task<W101LiveBattleTargetEvidence?> ReadAsync(Bitmap image, Rectangle client,
        Rectangle expectedCard, PetDanceMenuOcr ocr, CancellationToken token, IReadOnlyList<Rectangle>? otherCards = null)
    {
        if (!new Rectangle(Point.Empty, image.Size).Contains(client) || client.Width < 800 || client.Height < 450 ||
            !ValidCard(client, expectedCard) || otherCards is { Count: > 11 } ||
            otherCards?.Any(card => !ValidCard(client, card) || card.IntersectsWith(expectedCard)) == true)
            return null;

        var band = Relative(client, .385, .392, .615, .452);
        var words = await ocr.ReadRegionAsync(image, band, 3, token).ConfigureAwait(false);
        if (!HasTargetCue(words, band))
        {
            var tight = Relative(client, .418, .407, .585, .447);
            words = await ocr.ReadRegionAsync(image, tight, 4, token).ConfigureAwait(false);
            if (!HasTargetCue(words, tight) && !MatchesTargetCue(image, client, band)) return null;
        }

        var chroma = CardChroma(image, expectedCard);
        if (chroma < .19 || otherCards?.Any(card => CardChroma(image, card) >= Math.Min(.16, chroma * .65)) == true)
            return null;

        return new(expectedCard, SelfBody(image, client), EnemyBody(image, client));
    }

    internal static bool HasTargetCue(IReadOnlyList<PetDanceMenuWord> words, Rectangle band)
    {
        var normalized = words.Select(word => word with
        {
            Text = word.Text.Trim(' ', '.', ',', ':', '!').ToUpperInvariant()
        }).ToArray();
        return PetDancePostGameClassifier.UniquePhrase(normalized, TargetCue, band) is { } phrase &&
            phrase.Width >= band.Width * .45 && phrase.Height <= band.Height * .55;
    }

    internal static async Task<Point?> ReadHealthLabelAsync(Bitmap image, Rectangle client, RectangleF seat,
        int health, int maximum, PetDanceMenuOcr ocr, CancellationToken token)
    {
        if (health <= 0 || maximum < health || !new Rectangle(Point.Empty, image.Size).Contains(client)) return null;
        var panel = Rectangle.Round(new RectangleF(client.X + client.Width * seat.X, client.Y + client.Height * seat.Y,
            client.Width * seat.Width, client.Height * seat.Height));
        if (!client.Contains(panel) || panel.Width is < 30 or > 550 || panel.Height is < 20 or > 300) return null;
        var row = Relative(panel, .27, .31, .95, .51);
        using var ink = new Bitmap(row.Width, row.Height);
        var columns = new bool[row.Width];
        var redCount = 0;
        var redBounds = Rectangle.Empty;
        for (var y = 0; y < row.Height; y++)
            for (var x = 0; x < row.Width; x++)
            {
                var pixel = image.GetPixel(row.Left + x, row.Top + y);
                bool red = pixel.R >= 145 && pixel.R - pixel.G >= 50 && pixel.R - pixel.B >= 45;
                ink.SetPixel(x, y, red ? Color.Black : Color.White);
                if (!red) continue;
                redCount++;
                columns[x] = true;
                var pixelBounds = new Rectangle(x, y, 1, 1);
                redBounds = redBounds.IsEmpty ? pixelBounds : Rectangle.Union(redBounds, pixelBounds);
            }
        var expected = FormattableString.Invariant($"{health}/{maximum}");
        foreach (var scale in new[] { 3, 2 })
        {
            var words = await ocr.ReadRegionAsync(ink, new(Point.Empty, ink.Size), scale, token, whitePadding: 10).ConfigureAwait(false);
            var text = string.Concat(words.SelectMany(word => word.Text.Where(ch => char.IsAsciiDigit(ch) || ch == '/')));
            if (text != expected) continue;
            var textBounds = words.Select(word => word.Bounds).Aggregate(RectangleF.Union);
            var center = new Point(row.X + (int)(textBounds.X + textBounds.Width / 2), row.Y + (int)(textBounds.Y + textBounds.Height / 2));
            if (row.Contains(center)) return center;
        }
        // A reviewed Health child already supplies the exact value. Its mapped
        // red digit row can still establish the click point when OCR drops digits.
        var runs = columns.Where((visible, index) => visible && (index == 0 || !columns[index - 1])).Count();
        var digitCount = expected.Count(char.IsAsciiDigit);
        if (redBounds.Width < row.Width * .52 || redBounds.Height < row.Height * .25 || redBounds.Height > row.Height * .8 ||
            runs < digitCount - 3 || runs > digitCount + 5 || redCount < redBounds.Width * redBounds.Height * .12 ||
            redCount > redBounds.Width * redBounds.Height * .73) return null;
        return new Point(row.X + redBounds.X + redBounds.Width / 2, row.Y + redBounds.Y + redBounds.Height / 2);
    }

    private static bool MatchesTargetCue(Bitmap image, Rectangle client, Rectangle band)
    {
        const int referenceWidth = W101CombatHandAnchors.ReferenceWidth;
        var factor = referenceWidth / (double)client.Width;
        var width = (int)Math.Round(band.Width * factor);
        var height = (int)Math.Round(band.Height * factor);
        if (width <= CueWidth || height <= CueHeight) return false;
        using var normalized = new Bitmap(width, height);
        using (var graphics = Graphics.FromImage(normalized))
        {
            graphics.InterpolationMode = System.Drawing.Drawing2D.InterpolationMode.HighQualityBicubic;
            graphics.DrawImage(image, new Rectangle(0, 0, width, height), band, GraphicsUnit.Pixel);
        }
        var rowSums = new int[height, width + 1];
        var ink = new bool[height, width];
        for (var y = 0; y < height; y++)
            for (var x = 0; x < width; x++)
            {
                var color = normalized.GetPixel(x, y);
                var min = Math.Min(color.R, Math.Min(color.G, color.B));
                var max = Math.Max(color.R, Math.Max(color.G, color.B));
                ink[y, x] = min > 165 && max - min < 57;
                rowSums[y, x + 1] = rowSums[y, x] + (ink[y, x] ? 1 : 0);
            }
        for (var y = 0; y <= height - CueHeight; y++)
            for (var x = 0; x <= width - CueWidth; x++)
            {
                var present = 0;
                for (var row = y; row < y + CueHeight; row++)
                    present += rowSums[row, x + CueWidth] - rowSums[row, x];
                if (present < CueInk.Length * .54 || present * .54 > CueInk.Length) continue;
                var shared = CueInk.Count(point => ink[y + point.Y, x + point.X]);
                if (shared >= (present + CueInk.Length - shared) * .54) return true;
            }
        return false;
    }

    private static Point[] DecodeCue()
    {
        var bytes = Convert.FromBase64String(CueMask);
        return Enumerable.Range(0, CueWidth * CueHeight)
            .Where(index => (bytes[index / 8] & (1 << (index % 8))) != 0)
            .Select(index => new Point(index % CueWidth, index / CueWidth)).ToArray();
    }

    private static bool ValidCard(Rectangle client, Rectangle card) => client.Contains(card) &&
        card.Width >= client.Width * .018 && card.Width <= client.Width * .068 &&
        card.Height >= client.Height * .055 && card.Height <= client.Height * .16 &&
        Relative(client, .26, .43, .74, .66).Contains(card);

    private static double CardChroma(Bitmap image, Rectangle card)
    {
        // Targeting grays the other portraits. Sample the interior artwork, leaving
        // out the frame, cost gems and footer shared by muted and active cards.
        int colored = 0;
        for (var y = 0; y < 14; y++)
            for (var x = 0; x < 12; x++)
            {
                var color = image.GetPixel(card.Left + (int)(card.Width * (.19 + x * .055)),
                    card.Top + (int)(card.Height * (.19 + y * .042)));
                var peak = Math.Max(color.R, Math.Max(color.G, color.B));
                if (peak >= 130 && peak - Math.Min(color.R, Math.Min(color.G, color.B)) >= 80) colored++;
            }
        return colored / 168d;
    }

    private static Point? SelfBody(Bitmap image, Rectangle client)
    {
        // The solo planning camera places the wizard on the right. A target
        // highlight fills the upper part of that seat's volume. Ordinary aura
        // and pips near the circle do not span these rows.
        if (PrismCenter(image, client, Relative(client, .72, .51, .875, .675), .044, .09,
                color => color.G >= 96 && color.G - color.R >= 25 && color.G - color.B >= 20) is not { } center)
            return null;
        var point = new Point(center - (int)(client.Width * .01), client.Top + (int)(client.Height * .625));
        return Relative(client, .75, .60, .85, .66).Contains(point) ? point : null;
    }

    private static Point? EnemyBody(Bitmap image, Rectangle client)
    {
        // The reviewed single-enemy recording highlights the left combatant
        // with a magenta prism above the seat ring. The caller still requires
        // one living hostile in the freshly paired roster before using it.
        if (PrismCenter(image, client, Relative(client, .26, .24, .39, .35), .027, .052,
                color => color.R >= 64 && color.B >= 65 && color.R - color.G >= 26 && color.B - color.G >= 23)
                is not { } center)
            return null;
        var point = new Point(center, client.Top + (int)(client.Height * .286));
        return Relative(client, .28, .26, .36, .32).Contains(point) ? point : null;
    }

    private static int? PrismCenter(Bitmap image, Rectangle client, Rectangle region, double minimumInk,
        double minimumSpan, Func<Color, bool> isInk)
    {
        var stride = Math.Max(1, client.Width / 1280);
        var runs = new List<List<int>>();
        List<int>? contiguous = null;
        for (var row = 0; row < 18; row++)
        {
            var y = region.Top + (row * region.Height) / 18;
            int count = 0, first = -1, last = -1;
            for (var x = region.Left; x < region.Right; x += stride)
            {
                if (!isInk(image.GetPixel(x, y))) continue;
                if (count++ == 0) first = x;
                last = x;
            }
            if (count * stride < client.Width * minimumInk || last - first < client.Width * minimumSpan)
            {
                contiguous = null;
                continue;
            }
            if (contiguous is null)
            {
                contiguous = [];
                runs.Add(contiguous);
            }
            contiguous.Add((first + last) / 2);
        }
        if (runs.Where(run => run.Count >= 8).ToArray() is not [var prism]) return null;
        prism.Sort();
        return prism[prism.Count / 2];
    }

    private static Rectangle Relative(Rectangle client, double left, double top, double right, double bottom) =>
        Rectangle.FromLTRB(client.Left + (int)(client.Width * left), client.Top + (int)(client.Height * top),
            client.Left + (int)(client.Width * right), client.Top + (int)(client.Height * bottom));
}
