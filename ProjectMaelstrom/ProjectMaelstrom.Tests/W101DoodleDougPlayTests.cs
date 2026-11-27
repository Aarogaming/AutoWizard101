using System.Drawing;
using System.Drawing.Imaging;
using System.Runtime.InteropServices;
using ProjectMaelstrom.Utilities;
using Xunit;

namespace ProjectMaelstrom.Tests;

public sealed class W101DoodleDougPlayTests
{
    private static W101DoodleDougPlay.Board ReadGrid(Bitmap capture)
    {
        var grid = W101DoodleDougPlay.GridBounds(capture.Size);
        using var crop = capture.Clone(grid, PixelFormat.Format32bppArgb);
        var data = crop.LockBits(new(Point.Empty, crop.Size), ImageLockMode.ReadOnly, PixelFormat.Format32bppArgb);
        try
        {
            var bytes = new byte[data.Stride * crop.Height];
            Marshal.Copy(data.Scan0, bytes, 0, bytes.Length);
            return W101DoodleDougPlay.Read(bytes, crop.Width, crop.Height, data.Stride);
        }
        finally { crop.UnlockBits(data); }
    }

    private static W101DoodleDougPlay.Board Board(string rows)
    {
        // Rows of 15 chars: . dirt, _ tunnel, G gem, R rock, D Doug, E enemy.
        var lines = rows.Split('\n', StringSplitOptions.RemoveEmptyEntries | StringSplitOptions.TrimEntries);
        var cells = new DoodleCell[W101DoodleDougPlay.Columns, W101DoodleDougPlay.Rows];
        Point? doug = null;
        var enemies = new List<Point>();
        var gems = new List<Point>();
        for (var y = 0; y < lines.Length; y++)
            for (var x = 0; x < lines[y].Length; x++)
            {
                cells[x, y] = lines[y][x] switch
                {
                    '_' => DoodleCell.Tunnel,
                    'G' => DoodleCell.Gem,
                    'R' => DoodleCell.Rock,
                    'D' => DoodleCell.Doug,
                    'E' => DoodleCell.Enemy,
                    _ => DoodleCell.Dirt
                };
                if (lines[y][x] == 'D') doug = new(x, y);
                if (lines[y][x] == 'E') enemies.Add(new(x, y));
                if (lines[y][x] == 'G') gems.Add(new(x, y));
            }
        return new(cells, doug, enemies, gems, 0.8);
    }

    [Fact]
    public void HeadsForTheNearestGem()
    {
        var memory = new W101DoodleDougPlay.Memory();
        var step = W101DoodleDougPlay.Choose(Board("""
            ...............
            .....D...G.....
            ...............
            """), 0, memory);
        Assert.Equal("RIGHT", step?.Key);
    }

    [Fact]
    public void NeverDigsUnderABoulderAndRoutesAroundIt()
    {
        var memory = new W101DoodleDougPlay.Memory();
        // The direct way is under a boulder; it must go around instead of digging beneath it.
        var step = W101DoodleDougPlay.Choose(Board("""
            ......R........
            .....D.G.......
            ...............
            """), 0, memory);
        Assert.NotEqual("RIGHT", step?.Key);
        Assert.NotNull(step);
    }

    [Fact]
    public void BombsAnEnemyLinedUpCloseAndAvoidsItsCells()
    {
        var memory = new W101DoodleDougPlay.Memory();
        var board = Board("""
            ...............
            ....._D_E....G.
            ...............
            """);
        Assert.True(W101DoodleDougPlay.Choose(board, 1000, memory)?.Bomb);
        var next = W101DoodleDougPlay.Choose(board, 1100, memory); // bomb on cooldown: route around, not through
        Assert.NotEqual("RIGHT", next?.Key);
    }

    [Fact]
    public void BombBudgetStopsSpaceAtZeroAndCountsEveryBombSent()
    {
        var memory = new W101DoodleDougPlay.Memory();
        var board = Board("""
            ...............
            ....._D_E....G.
            ...............
            """);
        var sent = 0;
        for (var t = 0; t < 10; t++)   // each fuse ends before the next try, so only the budget limits bombs
            if (W101DoodleDougPlay.Choose(board, 1000 + t * (W101DoodleDougPlay.BombFuseMs + 1), memory)?.Bomb == true) sent++;
        Assert.Equal(W101DoodleDougPlay.BombsPerLevel, sent);
        Assert.Equal(0, memory.BombsLeft);
        var after = W101DoodleDougPlay.Choose(board, 100_000, memory);
        Assert.NotEqual("SPACE", after?.Key);   // out of bombs: it runs instead
    }

    [Fact]
    public void BombsRefillOnlyWhenARisenGemCountHolds()
    {
        var memory = new W101DoodleDougPlay.Memory { BombsLeft = 0 };
        for (var t = 0; t <= 1500; t += 50) memory.ObserveGems(t, 3);          // level ending: 3 gems left
        memory.ObserveGems(1550, 12);                                            // one-frame misread spike
        for (var t = 1600; t <= 2400; t += 50) memory.ObserveGems(t, 3);
        Assert.Equal(0, memory.Refills);
        for (var t = 2500; t <= 3800; t += 50) memory.ObserveGems(t, 10);       // new level: 10 gems, held
        Assert.Equal(1, memory.Refills);
        Assert.Equal(W101DoodleDougPlay.BombsPerLevel, memory.BombsLeft);
    }

    [Fact]
    public void CollectingGemsNeverRefillsBombs()
    {
        var memory = new W101DoodleDougPlay.Memory { BombsLeft = 2 };
        var gems = 10;
        for (var t = 0; t <= 20_000; t += 50)
        {
            if (t % 2000 == 0 && gems > 0) gems--;
            memory.ObserveGems(t, gems + (t / 50 % 2));   // ±1 reader flicker
        }
        Assert.Equal(0, memory.Refills);
        Assert.Equal(2, memory.BombsLeft);
    }

    /// <summary>Opt-in: MAELSTROM_DOODLE_DOUG_LOGS lists doodle-doug-play.json files (';'-separated). No saved round
    /// ever finished a level, so replaying their gem counts (misreads included) must never refill the budget.</summary>
    [Fact]
    public void SavedRoundsNeverRefillFromMisreads()
    {
        var list = Environment.GetEnvironmentVariable("MAELSTROM_DOODLE_DOUG_LOGS");
        if (string.IsNullOrEmpty(list)) return;
        foreach (var path in list.Split(';', StringSplitOptions.RemoveEmptyEntries))
        {
            using var log = System.Text.Json.JsonDocument.Parse(File.ReadAllText(path));
            var memory = new W101DoodleDougPlay.Memory();
            var fed = 0;
            foreach (var sample in log.RootElement.GetProperty("samples").EnumerateArray())
            {
                memory.ObserveGems(sample.GetProperty("t").GetDouble(), sample.GetProperty("g").GetInt32());
                fed++;
            }
            Assert.True(fed > 1000, $"{path}: only {fed} samples");
            Assert.True(memory.Refills == 0, $"{path}: {memory.Refills} refills");
        }
    }

    [Fact]
    public void KeepsAwayFromAnEnemyWhoseTunnelRouteIsShort()
    {
        var memory = new W101DoodleDougPlay.Memory { LastBombMs = 900, BombCell = new(14, 9) }; // a live bomb far away
        var board = Board("""
            ...............
            ..G___D___E....
            ...............
            """);
        var step = W101DoodleDougPlay.Choose(board, 1000, memory);
        Assert.NotNull(step);
        Assert.NotEqual("RIGHT", step!.Key);   // never toward the enemy along the tunnel
        Assert.False(step.Bomb);
    }

    [Fact]
    public void EnemiesOnlyTravelThroughTunnels()
    {
        var board = Board("""
            ...............
            .D.....E.......
            ...............
            """);
        var steps = W101DoodleDougPlay.EnemySteps(board);
        Assert.Equal(int.MaxValue, steps[1, 1]);   // only dirt between them: no enemy route yet
        var dug = Board("""
            ...............
            .D_____E.......
            ...............
            """);
        Assert.Equal(6, W101DoodleDougPlay.EnemySteps(dug)[1, 1]);
    }

    [Fact]
    public void NeverStaysInItsOwnBombBlast()
    {
        var memory = new W101DoodleDougPlay.Memory();
        var board = Board("""
            ...............
            ....._D__E.....
            ...............
            """);
        Assert.True(W101DoodleDougPlay.Choose(board, 1000, memory)?.Bomb);
        Assert.Equal(new Point(6, 1), memory.BombCell);
        var next = W101DoodleDougPlay.Choose(board, 1100, memory);   // still on the bomb: must leave its blast
        Assert.NotNull(next);
        Assert.False(next!.Bomb);
        Assert.NotEqual("RIGHT", next.Key);                          // not toward the enemy either
    }

    private static ModuleVisualFrame PlanFrame(double capturedMs) =>
        new(new string('a', 64), capturedMs, new(2544, 1372), new("pid-1-start-2", "capture-2544x1372", "doodle-test"), "selected-window-capture");

    [Fact]
    public void ThePlannerRoutesToAGemWhenNoEnemyIsNear()
    {
        var memory = new W101DoodleDougPlay.Memory();
        var board = Board("""
            ...............
            .....D...G.....
            ...............
            """);
        Assert.Equal("RIGHT", W101DoodleDougPlay.Choose(board, 1000, memory, PlanFrame(1000))?.Key);
    }

    [Fact]
    public void ThePlannerRefusesGemsInsideEnemyReachAndNeverDigsUnderABoulder()
    {
        var memory = new W101DoodleDougPlay.Memory();
        // The gem is right next to an enemy: its reach covers the gem before Doug can get there.
        var risky = Board("""
            ...............
            D............GE
            ...............
            """);
        Assert.NotEqual("RIGHT", W101DoodleDougPlay.MazeGemStep(risky, new(0, 1), PlanFrame(1000), 1000, memory)?.Key);
        // A boulder directly above the only direct step: the planner must not dig under it.
        var boulder = Board("""
            ......R........
            .....D.G.......
            ...............
            """);
        Assert.NotEqual("RIGHT", W101DoodleDougPlay.MazeGemStep(boulder, new(5, 1), PlanFrame(1000), 1000, memory)?.Key);
    }

    [Fact]
    public void NoInputWithoutDoug()
    {
        var memory = new W101DoodleDougPlay.Memory();
        Assert.Null(W101DoodleDougPlay.Choose(Board("""
            ...............
            .........G.....
            """), 0, memory));
    }

    /// <summary>Opt-in: MAELSTROM_DOODLE_GRID is a live full-resolution grid snapshot (775×517) with Doug at
    /// (7, 2), one miner at (7, 0) in his tunnel, and boulders that must not read as tunnel.</summary>
    [Fact]
    public void ReadsALiveGridSnapshot()
    {
        var path = Environment.GetEnvironmentVariable("MAELSTROM_DOODLE_GRID");
        if (string.IsNullOrEmpty(path)) return;
        using var image = new Bitmap(path);
        using var crop = image.Clone(new Rectangle(Point.Empty, image.Size), PixelFormat.Format32bppArgb);
        var data = crop.LockBits(new(Point.Empty, crop.Size), ImageLockMode.ReadOnly, PixelFormat.Format32bppArgb);
        W101DoodleDougPlay.Board board;
        try
        {
            var bytes = new byte[data.Stride * crop.Height];
            Marshal.Copy(data.Scan0, bytes, 0, bytes.Length);
            board = W101DoodleDougPlay.Read(bytes, crop.Width, crop.Height, data.Stride);
        }
        finally { crop.UnlockBits(data); }
        Assert.Equal(new Point(7, 2), board.Doug);
        Assert.Equal([new Point(7, 0)], board.Enemies);
        Assert.InRange(board.Gems.Count, 10, 14);
        Assert.Equal(DoodleCell.Rock, board.Cells[9, 6]);
        Assert.Equal(DoodleCell.Tunnel, board.Cells[7, 1]);
    }

    private static double StripShare(string path)
    {
        using var image = new Bitmap(path);
        using var crop = image.Clone(W101DoodleDougPlay.SkyStripBounds(image.Size), PixelFormat.Format32bppArgb);
        var data = crop.LockBits(new(Point.Empty, crop.Size), ImageLockMode.ReadOnly, PixelFormat.Format32bppArgb);
        try
        {
            var bytes = new byte[data.Stride * crop.Height];
            Marshal.Copy(data.Scan0, bytes, 0, bytes.Length);
            return W101DoodleDougPlay.SkyStripFraction(bytes, crop.Width, crop.Height, data.Stride);
        }
        finally { crop.UnlockBits(data); }
    }

    [Fact]
    public void SyntheticSkyStripIsBoardEvidenceAndParchmentIsNot()
    {
        using var sky = new Bitmap(1280, 690);
        using (var g = Graphics.FromImage(sky)) g.Clear(Color.FromArgb(120, 180, 230));
        using var parchment = new Bitmap(1280, 690);
        using (var g = Graphics.FromImage(parchment)) g.Clear(Color.FromArgb(214, 180, 120));
        var dir = Path.Combine(Path.GetTempPath(), "doodle-strip-" + Guid.NewGuid().ToString("N"));
        Directory.CreateDirectory(dir);
        try
        {
            sky.Save(Path.Combine(dir, "sky.png"));
            parchment.Save(Path.Combine(dir, "parchment.png"));
            Assert.True(StripShare(Path.Combine(dir, "sky.png")) >= W101DoodleDougPlay.BoardSkyMinimum);
            Assert.True(StripShare(Path.Combine(dir, "parchment.png")) < 0.1);
        }
        finally { Directory.Delete(dir, true); }
    }

    /// <summary>Opt-in: MAELSTROM_DOODLE_BOARDS and MAELSTROM_DOODLE_NOT_BOARDS (';'-separated full captures).
    /// Every board frame must show positive board evidence; every other screen (instructions/High Scores
    /// scroll, sigil, selector) must not, so no input could be sent to it.</summary>
    [Fact]
    public void PositiveBoardEvidenceSeparatesRealCaptures()
    {
        var boards = Environment.GetEnvironmentVariable("MAELSTROM_DOODLE_BOARDS");
        var others = Environment.GetEnvironmentVariable("MAELSTROM_DOODLE_NOT_BOARDS");
        if (string.IsNullOrEmpty(boards) && string.IsNullOrEmpty(others)) return;
        foreach (var path in (boards ?? "").Split(';', StringSplitOptions.RemoveEmptyEntries))
            Assert.True(StripShare(path) >= W101DoodleDougPlay.BoardSkyMinimum, $"board not recognized: {path}");
        foreach (var path in (others ?? "").Split(';', StringSplitOptions.RemoveEmptyEntries))
            Assert.True(StripShare(path) < W101DoodleDougPlay.BoardSkyMinimum, $"non-board read as board: {path}");
    }

    /// <summary>Opt-in: MAELSTROM_DOODLE_FRAME is a saved board capture (any resolution of the 2544×1372
    /// layout) with Doug at column 7, row 2 and about a dozen gems visible.</summary>
    [Fact]
    public void ReadsARealBoardCapture()
    {
        var path = Environment.GetEnvironmentVariable("MAELSTROM_DOODLE_FRAME");
        if (string.IsNullOrEmpty(path)) return;
        using var image = new Bitmap(path);
        var board = ReadGrid(image);
        Assert.Equal(new Point(7, 2), board.Doug);
        Assert.InRange(board.Gems.Count, 9, 16);
        Assert.True(board.DirtFraction > 0.4, $"dirt {board.DirtFraction}");
    }
}
