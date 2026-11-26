namespace ProjectMaelstrom.Utilities;

internal sealed record W101DuelingDiegoHudReading(ModuleVisualFrame Frame, RectangleF Playfield, int? Score,
    bool PlayfieldReadable);

/// <summary>Reads the saved Diego HUD without emitting controls or treating
/// a visible score as evidence that the arena can be read.</summary>
internal static class W101DuelingDiegoHud
{
    internal static async Task<W101DuelingDiegoHudReading?> ReadAsync(Bitmap image, ModuleVisualFrame frame,
        PetDanceMenuOcr ocr, CancellationToken token)
    {
        ModuleRecognition.ValidateFrame(frame);
        if (image.Size != frame.Geometry) throw new InvalidDataException("Diego capture geometry changed.");
        var region = Rectangle.FromLTRB(image.Width * 27 / 100, image.Height * 23 / 100,
            image.Width * 73 / 100, image.Height * 81 / 100);
        if (!ModuleRecognition.ValidBounds(region, image.Size)) return null;
        var text = await ocr.ReadRegionAsync(image, region, 2, token).ConfigureAwait(false);
        _ = PetDancePostGameClassifier.Classify(new(image.Size, text), out var words);
        return Recognize(image, frame with { TextOrigin = "local-windows-ocr" }, words);
    }

    internal static W101DuelingDiegoHudReading? Recognize(Bitmap image, ModuleVisualFrame frame, PetDanceMenuWord[] words)
    {
        if (image.Size != frame.Geometry || !ModuleRecognition.ValidGeometry(image.Size)) return null;
        int w = image.Width, h = image.Height;
        var header = RectangleF.FromLTRB(w * .37f, h * .2f, w * .63f, h * .34f);
        var footer = RectangleF.FromLTRB(w * .32f, h * .68f, w * .68f, h * .81f);
        if (PetDancePostGameClassifier.UniquePhrase(words, ["DUELING", "DIEGO"], header) is not { } title ||
            PetDancePostGameClassifier.UniquePhrase(words, ["HEALTH"], footer) is not { } health ||
            PetDancePostGameClassifier.UniquePhrase(words, ["SCORE"], footer) is not { } scoreLabel) return null;
        var span = scoreLabel.Left - health.Left;
        var height = scoreLabel.Top - title.Bottom;
        if (span < title.Width || height < span || Math.Abs(MidY(health) - MidY(scoreLabel)) > scoreLabel.Height ||
            health.Right >= title.Left + title.Width / 2 || scoreLabel.Left <= title.Left + title.Width / 2) return null;

        var playfield = RectangleF.FromLTRB(health.Left - span * .15f, title.Bottom + height * .04f,
            scoreLabel.Left + span * .68f, scoreLabel.Top - height * .065f);
        if (!ModuleRecognition.ValidBounds(playfield, image.Size)) return null;
        var scoreStrip = RectangleF.FromLTRB(scoreLabel.Right, scoreLabel.Top - scoreLabel.Height / 2,
            footer.Right, scoreLabel.Bottom + scoreLabel.Height / 2);
        var values = words.Where(word => word.Bounds.Left >= scoreLabel.Right &&
            word.Bounds.Right <= footer.Right && Math.Abs(MidY(word.Bounds) - MidY(scoreLabel)) <= scoreLabel.Height / 2)
            .ToArray();
        int? score = null;
        if (values.Length > 0 && values.Min(word => word.Bounds.Left) - scoreLabel.Right <= scoreLabel.Height * 2)
        {
            if (values is [var zero] && zero.Text == "O") values[0] = zero with { Text = "0" };
            score = ParseScoreRow(scoreStrip, values);
        }
        return new(frame, playfield, score, IsReadable(image, playfield));
    }

    private static float MidY(RectangleF bounds) => bounds.Top + bounds.Height / 2;

    internal static int? ParseScoreRow(RectangleF strip, IReadOnlyList<PetDanceMenuWord> words)
    {
        const int maximumDigits = 7;
        if (words.Count is < 1 or > maximumDigits) return null;
        var row = words.OrderBy(word => word.Bounds.Left).ToArray();
        var paddedStrip = RectangleF.Inflate(strip, 0, strip.Height * .1f);
        RectangleF? previous = null;
        var firstCenterY = MidY(row[0].Bounds);
        foreach (var word in row)
        {
            var box = word.Bounds;
            var center = new PointF(box.Left + box.Width / 2, MidY(box));
            if (box.Width <= 0 || box.Height <= 0 || !paddedStrip.Contains(box) || !strip.Contains(center) ||
                Math.Abs(center.Y - firstCenterY) > strip.Height * .2f ||
                word.Text.Length is < 1 or > maximumDigits || !word.Text.All(char.IsAsciiDigit)) return null;
            if (previous is { } left)
            {
                var gap = box.Left - left.Right;
                if (gap < 0 || gap > Math.Min(left.Height, box.Height) / 2) return null;
            }
            previous = box;
        }

        var digits = string.Concat(row.Select(word => word.Text));
        return digits.Length <= maximumDigits && int.TryParse(digits, out var score) ? score : null;
    }

    private static bool IsReadable(Bitmap image, RectangleF playfield)
    {
        const int columns = 16, rows = 10;
        var bright = 0;
        for (int row = 0; row < rows; row++)
            for (int column = 0; column < columns; column++)
            {
                var x = (int)(playfield.Left + (column + .5f) * playfield.Width / columns);
                var y = (int)(playfield.Top + (row + .5f) * playfield.Height / rows);
                var pixel = image.GetPixel(x, y);
                if (pixel.R + pixel.G + pixel.B > 240) bright++;
            }
        return bright >= columns * rows / 4;
    }
}
