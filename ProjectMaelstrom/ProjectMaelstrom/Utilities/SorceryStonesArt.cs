namespace ProjectMaelstrom.Utilities;

/// <summary>One reference frame of stone art, sampled at the reader's 25 cell points. Obstacle frames are whole
/// blocking tiles (Rock, Stone, IceCube) that the reader reports as Blocked.</summary>
internal sealed record SorceryStonesArtFrame(string Member, SorceryStoneKind Kind, string? ColorName, Color[] Samples,
    bool Obstacle = false);

/// <summary>Stone reference art from the installed game, read-only: ThePhantomZoneWorld-WorldData.wad holds
/// GUI/Soblocks/ with the ten plain stones (32×32), Pinwheel (32×32), jewel (16 colour-cycling 32×32 frames) and
/// Bomb_&lt;Colour&gt; (10 pulsing frames, 25.6 px each). Each frame is composited over the black board and sampled
/// where the reader samples a cell (5×5 points at ±0.14 of the cell), so the reader compares like with like.
/// Nothing is written to the game folder and no art is stored in the repository.
/// Plain-stone references were checked against an archived 1280×720 board (median error 14, limit 34); special
/// stones have no live capture yet, so their recognition is art-derived until one is seen.</summary>
internal sealed class SorceryStonesArt
{
    internal const string ArchiveName = "ThePhantomZoneWorld-WorldData.wad";
    internal static readonly string[] ColorNames = ["Red", "Orange", "Yellow", "Green", "Teal", "Blue", "Pink", "Brown", "White", "Black"];
    /// <summary>Whole obstacle tiles. Left out on purpose: Reinforced and Frozen are overlays drawn over a stone
    /// (what lies beneath is unknown), Clock has no documented meaning, Spark and Remove are clearing effects;
    /// cells showing them stay Unknown so the planner holds.</summary>
    internal static readonly string[] ObstacleNames = ["Rock", "Stone", "IceCube"];
    private const int BombFrames = 10, JewelFrames = 16;

    private static readonly Lazy<SorceryStonesArt?> InstalledArt = new(() => Load());

    /// <summary>Art from the default install, loaded once per process (null when unavailable).</summary>
    internal static SorceryStonesArt? Installed => InstalledArt.Value;

    internal IReadOnlyList<SorceryStonesArtFrame> Frames { get; }

    private SorceryStonesArt(IReadOnlyList<SorceryStonesArtFrame> frames) => Frames = frames;

    internal IEnumerable<SorceryStonesArtFrame> Plain => Frames.Where(frame => frame.Kind == SorceryStoneKind.Plain && !frame.Obstacle);
    internal IEnumerable<SorceryStonesArtFrame> Obstacles => Frames.Where(frame => frame.Obstacle);

    /// <summary>Member names this needs, relative to the archive.</summary>
    internal static IEnumerable<string> Members() =>
        ColorNames.Select(name => $"GUI/Soblocks/{name}.dds")
            .Concat(ColorNames.Select(name => $"GUI/Soblocks/Bomb_{name}.dds"))
            .Append("GUI/Soblocks/Pinwheel.dds").Append("GUI/Soblocks/jewel.dds")
            .Concat(ObstacleNames.Select(name => $"GUI/Soblocks/{name}.dds"));

    /// <summary>Loads from the default install (or <paramref name="gameData"/>); null when unavailable.</summary>
    internal static SorceryStonesArt? Load(string? gameData = null)
    {
        gameData ??= WadIndexService.DefaultGameDataDirectory();
        if (gameData is null) return null;
        var archive = Path.Combine(gameData, ArchiveName);
        if (!File.Exists(archive)) return null;
        var images = new Dictionary<string, Bitmap>(StringComparer.OrdinalIgnoreCase);
        try
        {
            using var reader = new WadArchiveReader(archive);
            foreach (var member in Members())
                if (reader.Entries.TryGetValue(member, out var entry) && entry.Size is > 0 and < 1 << 20 &&
                    DdsDecoder.Decode(reader.ExtractEntry(entry)) is { } image)
                    images[member] = image;
            return FromImages(images);
        }
        catch (Exception error) when (error is IOException or InvalidDataException or UnauthorizedAccessException)
        {
            return null;
        }
        finally
        {
            foreach (var image in images.Values) image.Dispose();
        }
    }

    /// <summary>Builds references from decoded member images (keys as in <see cref="Members"/>). Requires every
    /// plain stone plus the pinwheel and jewel; bombs are optional per colour.</summary>
    internal static SorceryStonesArt? FromImages(IReadOnlyDictionary<string, Bitmap> images)
    {
        var frames = new List<SorceryStonesArtFrame>();
        foreach (var name in ColorNames)
        {
            if (!images.TryGetValue($"GUI/Soblocks/{name}.dds", out var plain) || plain.Width != 32 || plain.Height != 32) return null;
            frames.Add(new($"{name}.dds", SorceryStoneKind.Plain, name, SampleFrame(plain, new(0, 0, 32, 32))));
        }
        if (!images.TryGetValue("GUI/Soblocks/Pinwheel.dds", out var pinwheel) || pinwheel.Width != 32 || pinwheel.Height != 32 ||
            !images.TryGetValue("GUI/Soblocks/jewel.dds", out var jewel) || jewel.Width != 32 * JewelFrames || jewel.Height != 32)
            return null;
        frames.Add(new("Pinwheel.dds", SorceryStoneKind.Pinwheel, null, SampleFrame(pinwheel, new(0, 0, 32, 32))));
        for (int i = 0; i < JewelFrames; i++)
            frames.Add(new($"jewel.dds#{i}", SorceryStoneKind.Jewel, null, SampleFrame(jewel, new(i * 32, 0, 32, 32))));
        foreach (var name in ObstacleNames)
            if (images.TryGetValue($"GUI/Soblocks/{name}.dds", out var obstacle) && obstacle.Width == 32 && obstacle.Height == 32)
                frames.Add(new($"{name}.dds", SorceryStoneKind.Plain, null, SampleFrame(obstacle, new(0, 0, 32, 32)), Obstacle: true));
        foreach (var name in ColorNames)
        {
            if (!images.TryGetValue($"GUI/Soblocks/Bomb_{name}.dds", out var bomb) || bomb.Height != 32 || bomb.Width < BombFrames) continue;
            var width = bomb.Width / (float)BombFrames;
            for (int i = 0; i < BombFrames; i++)
                frames.Add(new($"Bomb_{name}.dds#{i}", SorceryStoneKind.Bomb, name, SampleFrame(bomb, new(i * width, 0, width, 32))));
        }
        return new(frames);
    }

    /// <summary>The reader's 25 cell samples taken from one art frame (bilinear, alpha over black).</summary>
    internal static Color[] SampleFrame(Bitmap art, RectangleF frame)
    {
        var samples = new Color[25];
        int index = 0;
        float cx = frame.Left + frame.Width / 2 - .5f, cy = frame.Top + frame.Height / 2 - .5f;
        for (int dy = -2; dy <= 2; dy++)
            for (int dx = -2; dx <= 2; dx++)
                samples[index++] = Bilinear(art, cx + dx * .14f * frame.Width, cy + dy * .14f * frame.Height);
        return samples;
    }

    private static Color Bilinear(Bitmap art, float x, float y)
    {
        int x0 = (int)Math.Floor(x), y0 = (int)Math.Floor(y);
        float ax = x - x0, ay = y - y0, r = 0, g = 0, b = 0;
        foreach (var (px, py, weight) in new[] { (x0, y0, (1 - ax) * (1 - ay)), (x0 + 1, y0, ax * (1 - ay)),
            (x0, y0 + 1, (1 - ax) * ay), (x0 + 1, y0 + 1, ax * ay) })
        {
            var pixel = art.GetPixel(Math.Clamp(px, 0, art.Width - 1), Math.Clamp(py, 0, art.Height - 1));
            var alpha = pixel.A / 255f * weight;
            r += pixel.R * alpha;
            g += pixel.G * alpha;
            b += pixel.B * alpha;
        }
        return Color.FromArgb((int)Math.Round(r), (int)Math.Round(g), (int)Math.Round(b));
    }
}
