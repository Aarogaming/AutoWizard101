using System.Text.Json;
using System.Drawing.Drawing2D;
using System.Drawing.Imaging;
using System.Runtime.InteropServices;
using Emgu.CV;
using Emgu.CV.CvEnum;
using ProjectMaelstrom.Modules.ImageRecognition;

namespace ProjectMaelstrom.Utilities;

/// <summary>Local recorded examples for the calibrated reduced Diego playfield.</summary>
internal sealed class W101DuelingDiegoSprites : IDisposable
{
    internal static readonly Rectangle Viewport = new(434, 194, 408, 344);
    internal static readonly Rectangle NativeViewport = Rectangle.FromLTRB(862, 385, 1674, 1070);
    internal sealed record Detection(string Label, Rectangle Bounds, bool LiftingSword = false, bool FromArrowOutline = false);
    private sealed record Example(string Label, string File);
    private sealed record Manifest(int Version, Example[] Examples);
    private readonly List<(string Label, Mat Sprite)> _sprites = [];
    private readonly byte[] _pixels = new byte[Viewport.Width * Viewport.Height * 4];
    private readonly bool[] _heartMask = new bool[Viewport.Width * Viewport.Height];
    private readonly Queue<int> _heartPixels = new();

    internal static string[] PackFiles(string manifestPath)
    {
        var dir = Path.GetDirectoryName(Path.GetFullPath(manifestPath))!;
        return [manifestPath, .. Entries(manifestPath).Select(example => Path.Combine(dir, example.File))];
    }

    private static Example[] Entries(string path)
    {
        var pack = JsonSerializer.Deserialize<Manifest>(GameExperiments.BoundedBytes(path, 16384), JobDeckRules.Json);
        if (pack is not { Version: 1, Examples.Length: > 0 and <= 26 } ||
            pack.Examples.Any(example => example is null || example.Label is not ("Bat" or "Barrel" or "Enemy" or "Captain" or
                "CaptainLift" or "ShieldHigh" or "ShieldLow" or "Arrow" or "DeckArcher") ||
                string.IsNullOrWhiteSpace(example.File) || example.File != Path.GetFileName(example.File) ||
                !example.File.EndsWith(".png", StringComparison.OrdinalIgnoreCase)) ||
            !pack.Examples.Any(example => example.Label == "Barrel"))
            throw new InvalidDataException("Choose a calibrated Diego pack with recorded barrel examples.");
        return pack.Examples;
    }

    internal W101DuelingDiegoSprites(string manifestPath)
    {
        var dir = Path.GetDirectoryName(Path.GetFullPath(manifestPath))!;
        try
        {
            foreach (var example in Entries(manifestPath))
            {
                var path = Path.Combine(dir, example.File);
                if (new FileInfo(path).Length > 100_000) throw new InvalidDataException("Diego example exceeds its image budget.");
                var sprite = new Mat(path, ImreadModes.Color);
                if (sprite.Width is < 10 or > 80 || sprite.Height is < 10 or > 85)
                {
                    sprite.Dispose();
                    throw new InvalidDataException("Diego examples must be small, calibrated sprite crops.");
                }
                _sprites.Add((example.Label, sprite));
            }
        }
        catch { Dispose(); throw; }
    }

    internal static Bitmap ReduceArena(Bitmap crop)
    {
        if (crop.Size != NativeViewport.Size) throw new ArgumentException("Diego arena crop size changed.", nameof(crop));
        var reduced = new Bitmap(Viewport.Width, Viewport.Height, PixelFormat.Format32bppArgb);
        try
        {
            using var graphics = Graphics.FromImage(reduced);
            graphics.InterpolationMode = InterpolationMode.HighQualityBilinear;
            graphics.DrawImage(crop, new Rectangle(Point.Empty, reduced.Size));
            return reduced;
        }
        catch { reduced.Dispose(); throw; }
    }

    internal Detection[] Read(Bitmap viewport, int right = 403)
    {
        if (viewport.Size != Viewport.Size || !ReadPixels(viewport)) return [];
        using var image = BitmapExtension.ToMat(viewport);
        using var color = new Mat();
        if (image.NumberOfChannels == 4) CvInvoke.CvtColor(image, color, ColorConversion.Bgra2Bgr);
        var source = image.NumberOfChannels == 4 ? color : image;
        var hits = new List<(Detection Detection, double Score)>();
        var shipDeck = IsShipDeck(viewport);
        foreach (var (label, sprite) in _sprites)
        {
            if (!shipDeck && label is ("Arrow" or "DeckArcher")) continue;
            var shieldOnly = label is ("ShieldHigh" or "ShieldLow") && sprite.Width <= 30 && sprite.Height <= 46;
            var band = label switch
            {
                "Barrel" => new Rectangle(90, 171, 308, 67),
                "Bat" => new Rectangle(98, 113, 305, 113),
                "Arrow" => new Rectangle(112, 188, 291, 24),
                "DeckArcher" => new Rectangle(115, 174, 288, 51),
                _ when shieldOnly => new Rectangle(109, 130, 289, 82),
                _ => new Rectangle(86, 105, 312, 127)
            };
            band.Width = Math.Min(band.Right, right) - band.Left;
            var confidence = label switch
            {
                "Barrel" => .86, "Bat" => .80, "CaptainLift" => .90,
                "Arrow" => .80, "DeckArcher" => .78, _ when shieldOnly => .79, _ => .83
            };
            foreach (var match in TemplateMatcher.FindDistinctMatches(source, sprite, band, confidence))
                if (label != "Bat" || HasBatHeart(viewport, match.Location))
                    hits.Add((label == "CaptainLift" ? new("Captain", match.Location, LiftingSword: true) :
                        new(shieldOnly ? match.Center.Y <= 172 ? "ShieldHigh" : "ShieldLow" : label, match.Location),
                        match.Score));
        }
        var kept = new List<Detection>(BatMarkers(right));
        foreach (var (detection, _) in hits.OrderByDescending(hit => hit.Detection.LiftingSword)
            .ThenByDescending(hit => hit.Detection.Label is "ShieldHigh" or "ShieldLow").ThenByDescending(hit => hit.Score))
        {
            if (detection.Label == "Bat" && kept.Any(other => other.Label == "Bat" &&
                Math.Abs(other.Bounds.Left - detection.Bounds.Left) <= 22)) continue;
            if (kept.Any(other => (other.Label == detection.Label ||
                    other.Label is not ("Bat" or "Barrel" or "Arrow") && detection.Label is not ("Bat" or "Barrel" or "Arrow")) &&
                Math.Abs(other.Bounds.Left + other.Bounds.Width / 2 - detection.Bounds.Left - detection.Bounds.Width / 2) <= 21))
                continue;
            kept.Add(detection);
        }
        if (shipDeck)
        {
            foreach (var arrow in ReadArrowOutlines(right))
                if (!kept.Any(known => known.Label == "Arrow" && Math.Abs(known.Bounds.Left - arrow.Bounds.Left) <= 12))
                    kept.Add(arrow);
            if (!kept.Any(known => known.Label == "DeckArcher") &&
                ReadArcher(155, Math.Min(right - 8, Viewport.Width - 8)) is { } archer &&
                !kept.Any(known => known.Label is ("ShieldHigh" or "ShieldLow") &&
                    known.Bounds.IntersectsWith(archer.Bounds)))
                kept.Add(archer);
        }
        foreach (var body in GreenOpponents(Math.Min(399, right)))
        {
            var overlap = kept.FindIndex(known => known.Label is not ("Barrel" or "Bat" or "Arrow") && known.Bounds.IntersectsWith(body));
            var fallen = IsFallenOpponent(body, shipDeck);
            if (overlap >= 0)
            {
                var match = kept[overlap];
                var bounds = match.Label is "ShieldHigh" or "ShieldLow" ? Rectangle.Union(match.Bounds, body) : body;
                kept[overlap] = match with { Bounds = bounds, Label = fallen && match.Label == "Enemy" ? "Fallen" : match.Label };
            }
            else if (!fallen) kept.Add(new("Enemy", body));
        }
        kept.RemoveAll(detection => detection.Label == "Fallen");
        return kept.OrderBy(detection => detection.Bounds.Left).ToArray();
    }

    // A changing railing behind the projectile can weaken the template match.
    // The two dark shaft edges, pale tip and gold fletching travel together.
    private IEnumerable<Detection> ReadArrowOutlines(int right)
    {
        const int shaftRow = 198;
        int bestX = 0, bestScore = 0, previousX = 0;
        for (var x = 135; x < Math.Min(right, Viewport.Width) - 20; x++)
        {
            var shaft = 0;
            for (var column = x; column < x + 13; column++)
                if (Dark(shaftRow, column) && Dark(shaftRow + 2, column) && !Dark(shaftRow + 1, column))
                    shaft++;
            if (shaft < 9) continue;

            var tip = 0;
            for (var y = shaftRow - 1; y <= shaftRow + 1; y++)
            for (var column = x - 9; column <= x - 3; column++)
            {
                var (r, g, b) = Pixel(y * Viewport.Width + column);
                if (r > 152 && g > 145 && Math.Abs(r - b) < 39 && Math.Abs(r - g) < 35)
                    tip++;
            }
            if (tip < 3) continue;

            var tail = 0;
            for (var column = x + 13; column <= x + 19; column++)
            {
                if (Gold(shaftRow - 1, column)) tail++;
                if (Gold(shaftRow + 3, column)) tail++;
            }
            if (tail < 4) continue;

            if (bestScore > 0 && x - previousX > 8)
            {
                yield return Candidate(bestX);
                bestScore = 0;
            }
            previousX = x;
            var score = shaft * 3 + tip + tail;
            if (score > bestScore) (bestX, bestScore) = (x, score);
        }
        if (bestScore > 0) yield return Candidate(bestX);

        bool Dark(int y, int x)
        {
            var (r, g, b) = Pixel(y * Viewport.Width + x);
            return r < 95 && g < 90 && b < 83;
        }

        bool Gold(int y, int x)
        {
            var (r, g, b) = Pixel(y * Viewport.Width + x);
            return r >= 127 && g >= 104 && g < r && r - b >= 85 && g - b >= 53;
        }

        static Detection Candidate(int x) => new("Arrow", new(x, shaftRow - 5, 22, 12), FromArrowOutline: true);
    }

    // The outlined shot restricts this search to the archer behind the arrow.
    internal Detection? ReadArcherBehind(Detection arrow)
    {
        if (!arrow.FromArrowOutline || arrow.Bounds.Left is < 155 or > 205) return null;
        return ReadArcher(arrow.Bounds.Left + 19, Math.Min(Viewport.Width - 8, arrow.Bounds.Left + 100));
    }

    // Match the cap, face and tunic independently of the moving bow.
    private Detection? ReadArcher(int start, int end)
    {
        for (var x = start; x <= end; x++)
        {
            if (RedPixels(x, 185, 190) < 12 || RedPixels(x, 201, 210) < 35) continue;
            var face = 0;
            for (var y = 192; y <= 198; y++)
            for (var column = x - 5; column <= x + 5; column++)
            {
                var (r, g, b) = Pixel(y * Viewport.Width + column);
                if (r >= 145 && g >= 119 && g - b >= 55) face++;
            }
            if (face >= 8)
                return new("DeckArcher", new(x - 11, 181, 30, 39));
        }
        return null;

        int RedPixels(int center, int top, int bottom)
        {
            var red = 0;
            for (var y = top; y < bottom; y++)
            for (var column = center - 5; column <= center + 5; column++)
            {
                var (r, g, b) = Pixel(y * Viewport.Width + column);
                if (r >= 115 && r - g >= 67 && r - b >= 45) red++;
            }
            return red;
        }
    }

    internal static bool IsFallenOpponent(Rectangle body, bool shipDeck) =>
        body.Top >= 166 && (body.Width > body.Height + 5 ||
            shipDeck && body.Left <= 121 && body.Height <= 55);

    private bool ReadPixels(Bitmap viewport)
    {
        var data = viewport.LockBits(new(Point.Empty, viewport.Size), ImageLockMode.ReadOnly, PixelFormat.Format32bppArgb);
        try
        {
            if (data.Stride != Viewport.Width * 4) return false;
            Marshal.Copy(data.Scan0, _pixels, 0, _pixels.Length);
            return true;
        }
        finally { viewport.UnlockBits(data); }
    }

    // The carried heart stays visible through several wing poses that fail template matching.
    // The nearby outlined wing separates carried hearts from the older floating hearts.
    private IEnumerable<Detection> BatMarkers(int right)
    {
        const int left = 120, top = 145, bottom = 224;
        var width = Viewport.Width;
        Array.Clear(_heartMask);
        for (var y = top; y < bottom; y++)
        for (var x = left; x < right; x++)
        {
            var index = y * width + x;
            var (r, g, b) = Pixel(index);
            _heartMask[index] = r > 153 && g <= 85 && r * 100 >= g * 215 && r * 100 >= b * 220;
        }

        for (var y = top; y < bottom; y++)
        for (var x = left; x < right; x++)
        {
            var index = y * width + x;
            if (!_heartMask[index]) continue;
            Add(index);
            int pixels = 0, sumX = 0, sumY = 0, minX = x, maxX = x, minY = y, maxY = y;
            while (_heartPixels.TryDequeue(out var point))
            {
                var px = point % width;
                var py = point / width;
                pixels++;
                sumX += px;
                sumY += py;
                minX = Math.Min(minX, px); maxX = Math.Max(maxX, px);
                minY = Math.Min(minY, py); maxY = Math.Max(maxY, py);
                if (px > left) Add(point - 1);
                if (px + 1 < right) Add(point + 1);
                if (py > top) Add(point - width);
                if (py + 1 < bottom) Add(point + width);
            }
            if (pixels is < 15 or > 81 || maxX - minX is < 3 or > 12 || maxY - minY is < 3 or > 11) continue;
            var centerX = (sumX + pixels / 2) / pixels;
            var centerY = (sumY + pixels / 2) / pixels;
            if (HasOutlinedWing(centerX, centerY))
                yield return new("Bat", new(centerX - 9, centerY - 20, 36, 32));
        }

        void Add(int index)
        {
            if (!_heartMask[index]) return;
            _heartMask[index] = false;
            _heartPixels.Enqueue(index);
        }
    }

    private (int R, int G, int B) Pixel(int index) =>
        (_pixels[index * 4 + 2], _pixels[index * 4 + 1], _pixels[index * 4]);

    private bool HasOutlinedWing(int centerX, int centerY)
    {
        int dark = 0, wing = 0;
        for (var y = centerY - 24; y < centerY + 3; y++)
        for (var x = centerX - 5; x < Math.Min(Viewport.Width, centerX + 21); x++)
        {
            var (r, g, b) = Pixel(y * Viewport.Width + x);
            if (r <= 62 && g <= 63 && b <= 68) dark++;
            if (r is >= 68 and <= 190 && g >= 60 && b >= 56 && Math.Abs(r - g) < 40 && Math.Abs(g - b) < 35)
                wing++;
        }
        return dark >= 78 && wing >= 95;
    }

    internal static bool HasHitSpark(Bitmap viewport, Rectangle opponent)
    {
        int marked = 0;
        var search = Rectangle.Intersect(new(Point.Empty, viewport.Size), Rectangle.FromLTRB(
            Math.Max(147, opponent.Left - 26), opponent.Top + 10, opponent.Left + 27, Math.Min(210, opponent.Bottom)));
        for (var y = search.Top; y < search.Bottom; y += 2)
        for (var x = search.Left; x < search.Right; x += 2)
        {
            var pixel = viewport.GetPixel(x, y);
            if (pixel.R > 221 && pixel.G > 197 && pixel.B < 124 && ++marked >= 11) return true;
        }
        return false;
    }

    private static bool HasBatHeart(Bitmap viewport, Rectangle position)
    {
        var red = 0;
        for (var y = position.Top + position.Height / 3; y < position.Bottom - 1; y += 2)
        for (var x = position.Left; x < position.Left + position.Width * 2 / 3; x += 2)
        {
            var color = viewport.GetPixel(x, y);
            if (color.R > 120 && color.R > color.G * 2 && color.R > color.B * 2 && ++red >= 6)
                return true;
        }
        return false;
    }

    internal static bool IsArena(Bitmap viewport)
    {
        if (viewport.Size != Viewport.Size) return false;
        int redTop = 0, redBottom = 0;
        foreach (var x in new[] { 25, 52, 77, 104, 126, 145, 215, 266, 313, 370, 389 })
        {
            if (RedBorder(viewport.GetPixel(x, 9))) redTop++;
            if (RedBorder(viewport.GetPixel(x, 308)) || RedBorder(viewport.GetPixel(x, 310))) redBottom++;
        }
        return redTop >= 8 && redBottom >= 6;

        static bool RedBorder(Color color) => color.R > 75 && color.G < 105 &&
            color.R > 1.55 * color.G && color.R > 1.5 * color.B;
    }

    // Called only for an arena frame. An obscured slot or noncontiguous hearts
    // leave the count unknown until the footer can be read again.
    internal static int? ReadArenaHearts(Bitmap viewport)
    {
        if (viewport.Size != Viewport.Size || !Paper(viewport.GetPixel(101, 326)) ||
            !Paper(viewport.GetPixel(163, 329)))
            return null;
        var hearts = 0;
        for (var slot = 0; slot < 3; slot++)
        {
            var left = 104 + slot * 20;
            var red = 0;
            for (var y = 323; y < 339; y += 2)
            for (var x = left; x < left + 16; x += 2)
            {
                var color = viewport.GetPixel(x, y);
                if (color.R > 115 && color.R > 1.75 * color.G && color.R > 2.1 * color.B)
                    red++;
            }
            if (red <= 4) continue;
            if (red < 20 || slot != hearts) return null;
            hearts++;
        }
        return hearts;

        static bool Paper(Color color) => color.R >= 175 && color.G >= 150 &&
            color.R - color.G is >= 12 and <= 58 && color.G - color.B is >= 20 and <= 85;
    }

    internal static bool IsShipDeck(Bitmap viewport)
    {
        if (viewport.Size != Viewport.Size) return false;
        int sky = 0, deck = 0;
        foreach (var x in new[] { 38, 95, 154, 215, 278, 329, 384 })
        {
            var upper = viewport.GetPixel(x, 62);
            if (upper.B >= 150 && upper.B - upper.R >= 34 && upper.G >= 110) sky++;
            var lower = viewport.GetPixel(x, 253);
            if (lower.R >= 135 && lower.G >= 110 && lower.R - lower.B >= 31) deck++;
        }
        return sky >= 4 && deck >= 5;
    }

    // Green opponents span several changing silhouettes. Look for a coherent
    // body in the combat lane, even when its current pose has no template.
    private List<Rectangle> GreenOpponents(int right)
    {
        const int left = 105, top = 135, bottom = 225;
        var hits = new List<Rectangle>();
        Span<int> mass = stackalloc int[Viewport.Width];
        Span<int> firstRow = stackalloc int[Viewport.Width];
        Span<int> lastRow = stackalloc int[Viewport.Width];
        mass.Clear();
        firstRow.Fill(bottom);
        lastRow.Clear();
        for (var y = top; y < bottom; y++)
        {
            var row = _pixels.AsSpan(y * Viewport.Width * 4, Viewport.Width * 4);
            for (var x = left; x < right; x++)
            {
                var pixel = x * 4;
                int blue = row[pixel], green = row[pixel + 1], red = row[pixel + 2];
                if (green < 70 || green - red < 25 || green - blue < 39) continue;
                mass[x]++;
                firstRow[x] = Math.Min(firstRow[x], y);
                lastRow[x] = y;
            }
        }

        for (var x = left; x < right;)
        {
            if (mass[x] < 3) { x++; continue; }
            var start = x;
            var end = x;
            int total = 0, minY = bottom, maxY = top;
            while (x < right && x - end <= 5)
            {
                if (mass[x] >= 3)
                {
                    total += mass[x];
                    minY = Math.Min(minY, firstRow[x]);
                    maxY = Math.Max(maxY, lastRow[x]);
                    end = x;
                }
                x++;
            }
            if (end - start is >= 9 and <= 75 && maxY - minY >= 24 && total >= 125)
                hits.Add(Rectangle.FromLTRB(start, minY, end + 1, maxY + 1));
        }
        return hits;
    }

    public void Dispose()
    {
        foreach (var (_, sprite) in _sprites) sprite.Dispose();
        _sprites.Clear();
    }
}
