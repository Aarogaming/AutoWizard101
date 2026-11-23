using System.Drawing.Drawing2D;

namespace ProjectMaelstrom.Utilities;

/// <summary>Locates the HUD potion-flask control by color and shape alone, in the
/// fixed screen-space corner established by W101-STATS-54 (the btnPotions/PotionButton
/// memory layout). This never reads or claims a flask count; callers combine it with
/// the separately memory-decoded "potions" telemetry fact before deciding to click.
/// Live click behavior (whether this control actually consumes a flask) is unqualified.</summary>
internal static class W101PotionsButtonVision
{
    private const int RasterWidth = 256;
    private const int RasterHeight = 64;

    internal static RectangleF? Find(Bitmap image)
    {
        var width = image.Width;
        var height = image.Height;
        // Fixed HUD corner immediately right of the resource globes and pet badge,
        // measured against a real captured Tiny UI frame (2544x1372): the bottle
        // row sits at roughly x in [0.078, 0.147], y in [0.929, 0.992] of the window.
        // The search window is kept wider than that measurement to tolerate other
        // window sizes and partial flask counts (fewer bottles narrows the cluster).
        var region = Rectangle.FromLTRB((int)(width * .060f), (int)(height * .90f), (int)(width * .20f), height);
        if (!ModuleRecognition.ValidBounds(region, image.Size) || region.Width < 20 || region.Height < 8) return null;

        using var reduced = new Bitmap(RasterWidth, RasterHeight);
        using (var graphics = Graphics.FromImage(reduced))
        {
            graphics.InterpolationMode = InterpolationMode.Bilinear;
            graphics.DrawImage(image, new Rectangle(Point.Empty, reduced.Size), region, GraphicsUnit.Pixel);
        }
        var purple = new bool[RasterWidth * RasterHeight];
        for (var y = 0; y < RasterHeight; y++)
            for (var x = 0; x < RasterWidth; x++)
            {
                var c = reduced.GetPixel(x, y);
                var index = y * RasterWidth + x;
                // Lavender/violet bottle glass: blue is the dominant channel, green the
                // weakest, with enough saturation to exclude the neutral background.
                purple[index] = c.B >= 140 && c.B >= c.R && c.R - c.G >= 15 && c.B - c.G >= 45;
            }

        RectangleF? match = null;
        var toPixelsX = region.Width / (float)RasterWidth;
        var toPixelsY = region.Height / (float)RasterHeight;
        var queue = new int[purple.Length];
        var components = new List<Rectangle>();
        for (var index = 0; index < purple.Length; index++)
        {
            if (!purple[index]) continue;
            var component = TakeComponent(purple, queue, index, out var area);
            if (component.Width < 4 || component.Height < 4 || area < .3f * component.Width * component.Height ||
                component.Width / (float)component.Height is < .5f or > 1.7f ||
                component.Left == 0 || component.Top == 0 || component.Right == RasterWidth || component.Bottom == RasterHeight)
                continue;
            components.Add(component);
        }
        // One to five similarly sized, row-aligned bottles are plausible; anything
        // else (noise, an unrelated purple element, zero flasks) is rejected.
        if (components.Count is 0 or > 5) return null;
        var referenceHeight = components.Max(c => c.Height);
        if (components.Any(c => c.Height < referenceHeight * .55f || c.Height > referenceHeight * 1.5f)) return null;
        var rowY = components.Average(c => c.Top + c.Height / 2f);
        if (components.Any(c => Math.Abs(c.Top + c.Height / 2f - rowY) > referenceHeight * .7f)) return null;

        var left = components.Min(c => c.Left);
        var top = components.Min(c => c.Top);
        var right = components.Max(c => c.Right);
        var bottom = components.Max(c => c.Bottom);
        match = new RectangleF(region.Left + left * toPixelsX, region.Top + top * toPixelsY,
            (right - left) * toPixelsX, (bottom - top) * toPixelsY);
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
}
