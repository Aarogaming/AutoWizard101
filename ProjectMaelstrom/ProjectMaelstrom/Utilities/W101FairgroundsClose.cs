using System.Drawing.Drawing2D;

namespace ProjectMaelstrom.Utilities;

/// <summary>Finds a single red disc with a contrasting diagonal X in a
/// scene-specific strip. Sizes are relative to the caller's visual anchor.</summary>
internal static class W101FairgroundsClose
{
    private const int RasterWidth = 128;
    private const int RasterHeight = 64;

    internal static RectangleF? Find(Bitmap image, RectangleF footer, bool shadedArtwork = false)
    {
        if (!ModuleRecognition.ValidBounds(footer, image.Size) || footer.Width < 20) return null;
        var rowY = footer.Top + footer.Height / 2f;
        var region = Rectangle.FromLTRB((int)Math.Floor(footer.Right + .48f * footer.Width),
            (int)Math.Floor(rowY - .21f * footer.Width), (int)Math.Ceiling(footer.Right + 1.27f * footer.Width),
            (int)Math.Ceiling(rowY + .21f * footer.Width));
        return FindInRegion(image, region, rowY, footer.Width, shadedArtwork);
    }

    internal static RectangleF? FindInRegion(Bitmap image, Rectangle region, float rowY, float referenceWidth,
        bool shadedArtwork = false)
    {
        if (!ModuleRecognition.ValidBounds(region, image.Size) || !float.IsFinite(rowY) ||
            !float.IsFinite(referenceWidth) || referenceWidth < 20) return null;
        using var reduced = new Bitmap(RasterWidth, RasterHeight);
        using (var graphics = Graphics.FromImage(reduced))
        {
            graphics.InterpolationMode = InterpolationMode.Bilinear;
            graphics.DrawImage(image, new Rectangle(Point.Empty, reduced.Size), region, GraphicsUnit.Pixel);
        }
        var red = new bool[RasterWidth * RasterHeight];
        var highlight = new bool[red.Length];
        for (var y = 0; y < RasterHeight; y++)
            for (var x = 0; x < RasterWidth; x++)
            {
                var c = reduced.GetPixel(x, y);
                var index = y * RasterWidth + x;
                red[index] = c.R >= 96 && c.R - c.G >= 28 && c.R - c.B >= 35 && c.R >= c.G * 1.4 &&
                    (!shadedArtwork || c.R - c.G >= 48 && c.R - c.B >= 40 && c.R >= c.G * 1.55);
                highlight[index] = red[index] && c.R >= 175 && c.G >= 30;
            }

        RectangleF? match = null;
        var toPixelsX = region.Width / (float)RasterWidth;
        var toPixelsY = region.Height / (float)RasterHeight;
        var queue = new int[red.Length];
        for (var index = 0; index < red.Length; index++)
        {
            if (!red[index]) continue;
            var component = TakeComponent(red, queue, index, out var area);
            var bounds = new RectangleF(region.Left + component.Left * toPixelsX, region.Top + component.Top * toPixelsY,
                component.Width * toPixelsX, component.Height * toPixelsY);
            if (bounds.Width < .13f * referenceWidth || bounds.Width > .3f * referenceWidth ||
                bounds.Width / bounds.Height is < .76f or > 1.3f || Math.Abs(bounds.Top + bounds.Height / 2 - rowY) > .095f * referenceWidth ||
                component.Left == 0 || component.Top == 0 || component.Right == RasterWidth || component.Bottom == RasterHeight ||
                area < .52 * component.Width * component.Height || area > .91 * component.Width * component.Height ||
                !HasX(highlight, component, shadedArtwork)) continue;
            if (match is not null) return null;
            match = bounds;
        }
        return match;
    }

    private static Rectangle TakeComponent(bool[] remaining, int[] queue, int start, out int area)
    {
        int left = RasterWidth, right = -1, top = RasterHeight, bottom = -1, count = 0;
        void Add(int x, int y)
        {
            if ((uint)x >= RasterWidth || (uint)y >= RasterHeight) return;
            var index = y * RasterWidth + x;
            if (!remaining[index]) return;
            remaining[index] = false;
            queue[count++] = index;
        }
        Add(start % RasterWidth, start / RasterWidth);
        for (var position = 0; position < count; position++)
        {
            var x = queue[position] % RasterWidth;
            var y = queue[position] / RasterWidth;
            left = Math.Min(left, x); right = Math.Max(right, x);
            top = Math.Min(top, y); bottom = Math.Max(bottom, y);
            Add(x - 1, y); Add(x + 1, y); Add(x, y - 1); Add(x, y + 1);
        }
        area = count;
        return Rectangle.FromLTRB(left, top, right + 1, bottom + 1);
    }

    private static bool HasX(bool[] bright, Rectangle box, bool shadedArtwork)
    {
        bool Lit(double x, double y)
        {
            var sampleX = box.Left + (int)(x * box.Width);
            var sampleY = box.Top + (int)(y * box.Height);
            return bright[sampleY * RasterWidth + sampleX];
        }
        bool cardinalStrokes = Lit(.5, .26) || Lit(.5, .74) || Lit(.26, .5) || Lit(.74, .5);
        if (cardinalStrokes) return false;
        if (shadedArtwork)
        {
            // The inset X on the instructions disc has directional highlights
            // and a dark center. Read small neighborhoods of the same glyph.
            bool Nearby(double x, double y)
            {
                for (int row = -2; row <= 2; row++)
                    for (int column = -2; column <= 2; column++)
                        if (Lit(x + column * .05, y + row * .05)) return true;
                return false;
            }
            return Nearby(.5, .5) && Nearby(.29, .29) && Nearby(.71, .29) && Nearby(.29, .71) && Nearby(.71, .71);
        }
        return Lit(.5, .5) &&
            (Lit(.29, .29) || Lit(.34, .34)) && (Lit(.71, .29) || Lit(.66, .34)) &&
            (Lit(.29, .71) || Lit(.34, .66)) && (Lit(.71, .71) || Lit(.66, .66));
    }
}
