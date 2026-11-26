namespace ProjectMaelstrom.Utilities;

/// <summary>Reads the visible battle result. The caller binds the frame to the active duel and verifies the exit separately.</summary>
internal static class W101LiveBattleResult
{
    internal static async Task<RectangleF?> FleeConfirmationAsync(Bitmap image, PetDanceMenuOcr ocr, CancellationToken token)
    {
        var body = Rectangle.FromLTRB(image.Width * 38 / 100, image.Height * 39 / 100,
            image.Width * 62 / 100, image.Height * 60 / 100);
        if (body.Width <= 0 || body.Height <= 0) return null;
        const int padding = 12;
        var maxDimension = Windows.Media.Ocr.OcrEngine.MaxImageDimension;
        var scale = 3;
        for (; scale > 0; scale--)
        {
            var width = body.Width * (long)scale + padding * 2;
            var height = body.Height * (long)scale + padding * 2;
            if (width <= maxDimension && height <= maxDimension && width * height <= PetDanceOcrRaster.MaximumPixels) break;
        }
        if (scale == 0) return null;
        var message = await ocr.ReadRegionAsync(image, body, scale, token, PetDanceTextContrast.BlackInk, padding).ConfigureAwait(false);
        string Canonical(string value) => string.Concat(value.Where(char.IsLetterOrDigit)).ToUpperInvariant();
        var text = Canonical(string.Join(' ', message.Select(word => word.Text)));
        if (!text.Contains("AREYOUSUREYOUWANTTOFLEE", StringComparison.Ordinal) ||
            !text.Contains("YOUWILLLOSEALLYOUR", StringComparison.Ordinal) ||
            !text.Contains("CREDITFORANYOPPONENTSDEFEATED", StringComparison.Ordinal)) return null;

        // The two smaller labels can be dropped by OCR. The exact message above
        // establishes this dialog, and the two measured button faces establish its controls.
        var accept = ConfirmationButton(image, 473, 535, 489, 520);
        var decline = ConfirmationButton(image, 547, 605, 562, 592);
        return accept is { } yes && decline is { } no && Math.Abs(yes.Top - no.Top) <= yes.Height / 3f && yes.Width > no.Width
            ? yes : null;
    }

    private static Rectangle? ConfirmationButton(Bitmap image, int left, int right, int glyphLeft, int glyphRight)
    {
        static bool IsButtonFace(Color c) => c.R >= 65 && c.R >= c.G * 1.55 && c.B >= c.G * 1.1;
        var band = Rectangle.FromLTRB(image.Width * left / 1000, image.Height * 637 / 1000,
            image.Width * right / 1000, image.Height * 672 / 1000);
        if (band.Width < 20 || band.Height < 10) return null;
        var faceRows = Enumerable.Range(band.Top, band.Height).Where(y => Enumerable.Range(band.Left, band.Width)
            .Count(x => IsButtonFace(image.GetPixel(x, y))) >= band.Width * .74).ToArray();
        // A scaled gold border can leave isolated dark rows outside the button face.
        var faces = faceRows.Select((row, index) => (Row: row, Run: row - index))
            .GroupBy(item => item.Run)
            .Where(run => run.Count() >= image.Height * .011)
            .ToArray();
        if (faces is not [var face] || face.Count() > image.Height * .026) return null;
        var glyph = Rectangle.Empty;
        foreach (var (y, _) in face)
            for (var x = image.Width * glyphLeft / 1000; x < image.Width * glyphRight / 1000; x++)
                if (PetDanceMenuOcrContrast.IsIdleGlyphInk(image.GetPixel(x, y)))
                    glyph = glyph.IsEmpty ? new(x, y, 1, 1) : Rectangle.Union(glyph, new(x, y, 1, 1));
        return glyph.Width >= image.Width * .007 && glyph.Height >= image.Height * .006 &&
            glyph.Height < image.Height * .016 ? glyph : null;
    }

    internal static async Task<W101CombatPhase?> ReadAsync(Bitmap image, PetDanceMenuOcr ocr, CancellationToken token)
    {
        var band = Rectangle.FromLTRB(image.Width * 39 / 100, image.Height * 10 / 100,
            image.Width * 61 / 100, image.Height * 22 / 100);
        if (band.Width <= 0 || band.Height <= 0) return null;
        var words = await ocr.ReadRegionAsync(image, band, 2, token).ConfigureAwait(false);
        return FromOcr(image.Size, words);
    }

    internal static W101CombatPhase? FromOcr(Size size, IReadOnlyList<PetDanceMenuWord> words)
    {
        if (size.Width <= 0 || size.Height <= 0) return null;
        var matches = words.Where(word => string.Equals(word.Text.Trim().TrimEnd('!'), "VICTORY", StringComparison.OrdinalIgnoreCase))
            .Where(word =>
            {
                var bounds = word.Bounds;
                var x = (bounds.Left + bounds.Width / 2) / size.Width;
                var y = (bounds.Top + bounds.Height / 2) / size.Height;
                return ModuleRecognition.ValidBounds(bounds, size) && x is >= .46f and <= .54f && y is >= .11f and <= .21f &&
                    bounds.Width >= size.Width * .035f && bounds.Height >= size.Height * .012f;
            }).ToArray();
        if (matches.Length != 1) return null;

        var banner = matches[0];
        var middle = banner.Bounds.Top + banner.Bounds.Height / 2;
        if (words.Any(word => word != banner && word.Text.Trim() != "!" &&
            Math.Abs(word.Bounds.Top + word.Bounds.Height / 2 - middle) <= banner.Bounds.Height / 2))
            return null;
        return W101CombatPhase.Victory;
    }
}
