using System.Drawing.Drawing2D;
using System.Drawing.Imaging;
using ProjectMaelstrom.Utilities;
using Xunit;

namespace ProjectMaelstrom.Tests;

/// <summary>Special-stone recognition from installed game art. The decoder is checked on synthetic blocks; the
/// art checks run only where the game is installed (read-only) and skip silently elsewhere.</summary>
public sealed class SorceryStonesArtTests
{
    private static byte[] Header(int width, int height, string fourCc, int extra)
    {
        var bytes = new byte[128 + extra];
        "DDS "u8.CopyTo(bytes);
        BitConverter.GetBytes(height).CopyTo(bytes, 12);
        BitConverter.GetBytes(width).CopyTo(bytes, 16);
        BitConverter.GetBytes(4u).CopyTo(bytes, 80);   // FOURCC flag
        System.Text.Encoding.ASCII.GetBytes(fourCc).CopyTo(bytes, 84);
        return bytes;
    }

    [Fact]
    public void DecodesDxt1ColoursAndPunchThroughAlpha()
    {
        var dds = Header(4, 4, "DXT1", 8);
        BitConverter.GetBytes((ushort)0xF800).CopyTo(dds, 128);   // red
        BitConverter.GetBytes((ushort)0x001F).CopyTo(dds, 130);   // blue (c0 > c1: four-colour block)
        BitConverter.GetBytes(0b01u).CopyTo(dds, 132);            // pixel 0 → colour 1, the rest colour 0
        using var image = DdsDecoder.Decode(dds)!;
        Assert.Equal(Color.FromArgb(255, 0, 0, 255), image.GetPixel(0, 0));
        Assert.Equal(Color.FromArgb(255, 255, 0, 0), image.GetPixel(1, 0));

        var punch = Header(4, 4, "DXT1", 8);
        BitConverter.GetBytes((ushort)0x001F).CopyTo(punch, 128); // c0 <= c1: index 3 is transparent
        BitConverter.GetBytes((ushort)0xF800).CopyTo(punch, 130);
        BitConverter.GetBytes(0b11u).CopyTo(punch, 132);
        using var transparent = DdsDecoder.Decode(punch)!;
        Assert.Equal(0, transparent.GetPixel(0, 0).A);
    }

    [Fact]
    public void DecodesDxt5AlphaAndRejectsMalformedInput()
    {
        var dds = Header(4, 4, "DXT5", 16);
        dds[128] = 255;
        dds[129] = 0;                                              // alpha endpoints: index 0 → 255, index 1 → 0
        dds[130] = 0b001;                                          // pixel 0 → alpha index 1
        BitConverter.GetBytes((ushort)0x07E0).CopyTo(dds, 136);   // green
        using var image = DdsDecoder.Decode(dds)!;
        Assert.Equal(0, image.GetPixel(0, 0).A);
        Assert.Equal(255, image.GetPixel(1, 0).A);
        Assert.Equal(255, image.GetPixel(1, 0).G);
        Assert.Null(DdsDecoder.Decode(Header(4, 4, "DXT5", 4)));  // truncated
        Assert.Null(DdsDecoder.Decode(Header(4, 4, "ATI2", 16))); // unsupported
        Assert.Null(DdsDecoder.Decode([1, 2, 3]));
    }

    private static Dictionary<string, Bitmap>? InstalledMembers()
    {
        if (WadIndexService.DefaultGameDataDirectory() is not { } data) return null;
        var archive = Path.Combine(data, SorceryStonesArt.ArchiveName);
        if (!File.Exists(archive)) return null;
        using var reader = new WadArchiveReader(archive);
        var images = new Dictionary<string, Bitmap>(StringComparer.OrdinalIgnoreCase);
        foreach (var member in SorceryStonesArt.Members().Concat(["GUI/Soblocks/Reinforced.dds", "GUI/Soblocks/Clock.dds"]))
            if (reader.Entries.TryGetValue(member, out var entry) && DdsDecoder.Decode(reader.ExtractEntry(entry)) is { } image)
                images[member] = image;
        return images;
    }

    [Fact]
    public void LoadsEveryStoneFrameFromTheInstalledArchive()
    {
        var art = SorceryStonesArt.Load();
        if (art is null) return;
        Assert.Equal(10, art.Plain.Count());
        Assert.Single(art.Frames, frame => frame.Kind == SorceryStoneKind.Pinwheel);
        Assert.Equal(16, art.Frames.Count(frame => frame.Kind == SorceryStoneKind.Jewel));
        Assert.Equal(100, art.Frames.Count(frame => frame.Kind == SorceryStoneKind.Bomb));
        Assert.Equal(SorceryStonesArt.ObstacleNames.Length, art.Obstacles.Count());
    }

    /// <summary>A synthetic board drawn from the real art at the live cell size (46.7 px): the reader, calibrated on
    /// plain cells only, must read every plain stone as itself and recognise the pinwheel, every jewel frame and
    /// every red bomb frame, with the bomb carrying red's calibrated colour index.</summary>
    [Fact]
    public void RecognisesSpecialStonesDrawnAtTheLiveCellSize()
    {
        var members = InstalledMembers();
        if (members is null) return;
        try
        {
            var art = SorceryStonesArt.FromImages(members)!;
            const int columns = 10, rows = 5;
            var grid = new SorceryStonesVisualGrid(new(600, 300), new(40, 40), new(46.7f, 46.7f), rows, columns);
            using var board = new Bitmap(600, 300, PixelFormat.Format32bppArgb);
            using (var g = Graphics.FromImage(board))
            {
                g.Clear(Color.Black);
                g.InterpolationMode = InterpolationMode.HighQualityBilinear;
                void Draw(string member, RectangleF source, int column, int row)
                {
                    var centre = grid.Center(column, row);
                    var destination = new RectangleF(centre.X - 23.35f, centre.Y - 23.35f, 46.7f, 46.7f);
                    g.DrawImage(members[member], destination, source, GraphicsUnit.Pixel);
                }
                for (int i = 0; i < 10; i++) Draw($"GUI/Soblocks/{SorceryStonesArt.ColorNames[i]}.dds", new(0, 0, 32, 32), i, 0);
                Draw("GUI/Soblocks/Pinwheel.dds", new(0, 0, 32, 32), 0, 1);
                for (int i = 0; i < 9; i++) Draw("GUI/Soblocks/jewel.dds", new(i * 32, 0, 32, 32), i + 1, 1);
                for (int i = 0; i < 7; i++) Draw("GUI/Soblocks/jewel.dds", new((i + 9) * 32, 0, 32, 32), i, 2);
                for (int i = 0; i < 10; i++) Draw("GUI/Soblocks/Bomb_Red.dds", new(i * 25.6f, 0, 25.6f, 32), i, 3);
                for (int i = 0; i < SorceryStonesArt.ObstacleNames.Length; i++)
                    Draw($"GUI/Soblocks/{SorceryStonesArt.ObstacleNames[i]}.dds", new(0, 0, 32, 32), i, 4);
                Draw("GUI/Soblocks/Reinforced.dds", new(0, 0, 32, 32), 5, 4);   // overlay, left out on purpose
                Draw("GUI/Soblocks/Clock.dds", new(0, 0, 32, 32), 6, 4);        // undocumented, left out on purpose
            }
            var plainCells = Enumerable.Range(0, 10).ToDictionary(i => new Point(i, 0), i => i + 1);
            var vision = SorceryStonesVision.Calibrate(board, grid, plainCells.Take(10).ToDictionary(item => item.Key, item => item.Value))!;
            Assert.NotNull(vision);
            var withSpecials = vision.WithSpecialStones(art);
            Assert.True(withSpecials.SpecialReferenceCount >= 17 + 10 + SorceryStonesArt.ObstacleNames.Length);
            var read = withSpecials.Read(board, grid)!;
            for (int i = 0; i < 10; i++)
                Assert.Equal(new SorceryStone(SorceryStoneState.Ordinary, i + 1), read[0][i]);
            Assert.Equal(SorceryStoneKind.Pinwheel, read[1][0].Kind);
            for (int i = 1; i < 10; i++) Assert.Equal(SorceryStoneKind.Jewel, read[1][i].Kind);
            for (int i = 0; i < 7; i++) Assert.Equal(SorceryStoneKind.Jewel, read[2][i].Kind);
            // Red is colour 1. The smallest pulse frame sits closest to brown/orange bombs: it may be refused
            // (Unknown), but no frame may ever be read as another colour or kind.
            var redBomb = new SorceryStone(SorceryStoneState.Ordinary, 1, SorceryStoneKind.Bomb);
            var misread = Enumerable.Range(0, 10).Where(i => read[3][i] != redBomb && read[3][i].State != SorceryStoneState.Unknown)
                .Select(i => $"{i}:{read[3][i]}").ToArray();
            Assert.True(misread.Length == 0, string.Join(", ", misread));
            Assert.True(read[3].Count(stone => stone == redBomb) >= 9);
            // Whole obstacle tiles read as Blocked; the left-out tiles are never read as a stone.
            for (int i = 0; i < SorceryStonesArt.ObstacleNames.Length; i++) Assert.Equal(SorceryStoneState.Blocked, read[4][i].State);
            Assert.NotEqual(SorceryStoneState.Ordinary, read[4][5].State);
            Assert.NotEqual(SorceryStoneState.Ordinary, read[4][6].State);
            Assert.NotEqual(SorceryStoneState.Blocked, read[4][6].State);
            // Without the art the same cells are never mistaken for ordinary stones of a wrong kind.
            var plainOnly = vision.Read(board, grid)!;
            Assert.All(plainOnly[1].Concat(plainOnly[2]).Concat(plainOnly[3]), stone => Assert.False(stone.IsSpecial));
        }
        finally
        {
            foreach (var image in members.Values) image.Dispose();
        }
    }

    /// <summary>Opt-in with MAELSTROM_SORCERY_STONES_REPLAY: on the archived 480×360 board (no special stones in
    /// it), enabling special recognition must not invent any and must keep almost every ordinary read.</summary>
    [Fact]
    public void AddsNoSpecialStonesToAnArchivedOrdinaryBoard()
    {
        var folder = Environment.GetEnvironmentVariable("MAELSTROM_SORCERY_STONES_REPLAY");
        var art = SorceryStonesArt.Load();
        if (string.IsNullOrEmpty(folder) || art is null) return;
        using var image = new Bitmap(Path.Combine(folder, "hq2.jpg"));
        var grid = new SorceryStonesVisualGrid(image.Size, new(174, 45), new(21.85f, 21.85f), 14, 7);
        var vision = SorceryStonesVision.Calibrate(image, grid, new Dictionary<Point, int>
        {
            [new(6, 3)] = 1,
            [new(0, 4)] = 2,
            [new(5, 4)] = 3,
            [new(6, 4)] = 4,
            [new(1, 5)] = 5,
            [new(3, 5)] = 6,
            [new(2, 9)] = 7
        })!;
        var plain = vision.Read(image, grid)!.SelectMany(row => row).ToArray();
        var withSpecials = vision.WithSpecialStones(art).Read(image, grid)!.SelectMany(row => row).ToArray();
        Assert.DoesNotContain(withSpecials, stone => stone.IsSpecial || stone.State == SorceryStoneState.Blocked);
        var kept = plain.Zip(withSpecials).Count(pair => pair.First.State == SorceryStoneState.Ordinary && pair.First == pair.Second);
        var ordinary = plain.Count(stone => stone.State == SorceryStoneState.Ordinary);
        Assert.True(kept >= ordinary * 0.9, $"kept {kept} of {ordinary} ordinary reads");
    }
}
