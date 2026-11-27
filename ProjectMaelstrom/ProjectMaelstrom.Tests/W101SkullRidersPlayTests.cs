using System.Drawing;
using System.Drawing.Imaging;
using System.Runtime.InteropServices;
using ProjectMaelstrom.Utilities;
using Xunit;

namespace ProjectMaelstrom.Tests;

public sealed class W101SkullRidersPlayTests
{
    private static (byte[] Data, int Stride) Pixels(Bitmap bitmap)
    {
        var data = bitmap.LockBits(new(Point.Empty, bitmap.Size), ImageLockMode.ReadOnly, PixelFormat.Format32bppArgb);
        try
        {
            var bytes = new byte[data.Stride * bitmap.Height];
            Marshal.Copy(data.Scan0, bytes, 0, bytes.Length);
            return (bytes, data.Stride);
        }
        finally { bitmap.UnlockBits(data); }
    }

    private static W101SkullRidersPlay.Read ReadSynthetic(Action<Graphics> draw)
    {
        using var bitmap = new Bitmap(769, 577, PixelFormat.Format32bppArgb);
        using (var g = Graphics.FromImage(bitmap))
        {
            g.Clear(Color.FromArgb(127, 173, 215)); // measured sky
            draw(g);
        }
        var (data, stride) = Pixels(bitmap);
        return W101SkullRidersPlay.ReadArena(data, bitmap.Width, bitmap.Height, stride);
    }

    [Fact]
    public void ReadsRiderAndEnemyColoursAndIgnoresFireballs()
    {
        var read = ReadSynthetic(g =>
        {
            g.FillRectangle(new SolidBrush(Color.FromArgb(200, 45, 50)), 300, 400, 50, 40);
            g.FillRectangle(new SolidBrush(Color.FromArgb(55, 75, 160)), 100, 100, 50, 40);
            g.FillRectangle(new SolidBrush(Color.FromArgb(250, 170, 40)), 500, 200, 30, 30);
        });
        Assert.NotNull(read.Player);
        Assert.InRange(read.Player!.CenterX, 300, 350);
        Assert.InRange(read.Player.CenterY, 400, 440);
        Assert.Single(read.Enemies);
        Assert.True(read.SkyFraction > 0.8);
    }

    [Fact]
    public void TracksTheRiderByContinuityNotTheBiggestRedSprite()
    {
        using var bitmap = new Bitmap(769, 577, PixelFormat.Format32bppArgb);
        using (var g = Graphics.FromImage(bitmap))
        {
            g.Clear(Color.FromArgb(127, 173, 215));
            g.FillRectangle(new SolidBrush(Color.FromArgb(200, 45, 50)), 100, 100, 40, 30);  // the rider
            g.FillRectangle(new SolidBrush(Color.FromArgb(200, 45, 50)), 500, 300, 70, 50);  // a larger red sprite
        }
        var (data, stride) = Pixels(bitmap);
        var fresh = W101SkullRidersPlay.ReadArena(data, bitmap.Width, bitmap.Height, stride);
        Assert.InRange(fresh.Player!.CenterX, 480, 600);   // no history: largest red blob
        var tracked = W101SkullRidersPlay.ReadArena(data, bitmap.Width, bitmap.Height, stride, new(96, 104, 40, 30, 100));
        Assert.InRange(tracked.Player!.CenterX, 90, 150);  // history: the blob nearest the last position
    }

    [Fact]
    public void EnemiesInThePitAreIgnored()
    {
        var read = ReadSynthetic(g => g.FillRectangle(new SolidBrush(Color.FromArgb(55, 75, 160)), 100, 540, 50, 30));
        Assert.Empty(read.Enemies);
    }

    [Fact]
    public void PolicyFlapsWhenLowAndFiresAtALevelEnemy()
    {
        var arena = new Size(769, 577);
        var policy = new W101SkullRidersPlay.Policy();
        var low = new W101SkullRidersPlay.Read(new(380, 500, 40, 30, 200), [], 0.9);
        Assert.Equal("UP", policy.Choose(low, arena, 1000)?.Key);
        Assert.Null(policy.Choose(low, arena, 1050)); // still inside the danger flap gap

        var level = new W101SkullRidersPlay.Read(new(380, 200, 40, 30, 200), [new(80, 200, 40, 30, 100)], 0.9);
        var fresh = new W101SkullRidersPlay.Policy();
        Assert.Equal("LEFT", fresh.Choose(level, arena, 5000)?.Key);
        Assert.Equal("SPACE", fresh.Choose(level, arena, 5100)?.Key);
    }

    [Fact]
    public void PolicyEscapesARiderClosingInInsteadOfChasingIt()
    {
        var arena = new Size(769, 577);
        var policy = new W101SkullRidersPlay.Policy();
        // Enemy level with and just left of the rider: touching it costs a heart.
        var close = new W101SkullRidersPlay.Read(new(380, 200, 40, 30, 200), [new(330, 205, 40, 30, 100)], 0.9);
        Assert.Equal("UP", policy.Choose(close, arena, 1000)?.Key);   // climb out of its line
        Assert.Equal("RIGHT", policy.Choose(close, arena, 1050)?.Key); // and move away from it, never toward it
        Assert.NotEqual("SPACE", policy.Choose(close, arena, 1100)?.Key);
    }

    [Fact]
    public void PolicyDoesNotPinItselfToTheCeiling()
    {
        var arena = new Size(769, 577);
        var policy = new W101SkullRidersPlay.Policy();
        // Rider at the top, a distant enemy much lower: let gravity bring it down to shoot level.
        var high = new W101SkullRidersPlay.Read(new(100, 10, 40, 30, 200), [new(560, 220, 40, 30, 100)], 0.9);
        for (var t = 0; t < 5000; t += 100)
            Assert.NotEqual("UP", policy.Choose(high, arena, t)?.Key);
    }

    /// <summary>Opt-in: MAELSTROM_SKULL_RIDERS_END_ARENAS lists arena snapshots of end panels (High Scores);
    /// each must read as a covered arena so the round ends and no gameplay input is sent.</summary>
    [Fact]
    public void EndPanelArenaSnapshotsReadAsCovered()
    {
        var list = Environment.GetEnvironmentVariable("MAELSTROM_SKULL_RIDERS_END_ARENAS");
        if (string.IsNullOrEmpty(list)) return;
        foreach (var path in list.Split(';', StringSplitOptions.RemoveEmptyEntries))
        {
            using var image = new Bitmap(path);
            using var arena = image.Clone(new Rectangle(Point.Empty, image.Size), PixelFormat.Format32bppArgb);
            Assert.True(W101SkullRidersPlay.SkyFraction(arena) < 0.35, $"arena not covered: {path}");
        }
    }

    private static ModuleVisualFrame ArenaFrame(double capturedMs) =>
        new(new string('0', 64), capturedMs, new(769, 577), new("pid-1-start-2", "arena-2544x1372", "skull-test"), "selected-window-capture");

    [Fact]
    public void FlightPlannerHoldsInOpenSkyAndFlapsAboveThePit()
    {
        var arena = new Size(769, 577);
        var open = new W101SkullRidersPlay.Read(new(360, 200, 40, 30, 200), [], 0.9);
        var (planned, step) = W101SkullRidersPlay.FlightPlan(open, arena, ArenaFrame(1000), 1000, new W101SkullRidersPlay.Policy());
        Assert.True(planned, "open-sky case not planned");
        Assert.Null(step);   // holding is safest with nothing around
        var low = new W101SkullRidersPlay.Read(new(360, 420, 40, 30, 200), [], 0.9);
        var (lowPlanned, lowStep) = W101SkullRidersPlay.FlightPlan(low, arena, ArenaFrame(1000), 1000, new W101SkullRidersPlay.Policy());
        Assert.True(lowPlanned, "pit-edge case not planned");
        Assert.Equal("UP", lowStep?.Key);   // the hold sweep reaches the bone pit
    }

    [Fact]
    public void FlightPlannerNeverMovesTowardACloseEnemy()
    {
        var arena = new Size(769, 577);
        var read = new W101SkullRidersPlay.Read(new(360, 200, 40, 30, 200), [new(450, 195, 40, 30, 100)], 0.9);
        var (_, step) = W101SkullRidersPlay.FlightPlan(read, arena, ArenaFrame(1000), 1000, new W101SkullRidersPlay.Policy());
        Assert.NotEqual("RIGHT", step?.Key);
    }

    [Fact]
    public void PolicyWithholdsInputWithoutARider()
    {
        Assert.Null(new W101SkullRidersPlay.Policy().Choose(new(null, [], 0.9), new(769, 577), 0));
    }

    [Fact]
    public void SelectorPixelRefreshRequiresUnchangedControlRegions()
    {
        using var a = new Bitmap(200, 100, PixelFormat.Format32bppArgb);
        using var b = new Bitmap(200, 100, PixelFormat.Format32bppArgb);
        using (var g = Graphics.FromImage(a)) g.Clear(Color.Peru);
        using (var g = Graphics.FromImage(b))
        {
            g.Clear(Color.Peru);
            g.FillRectangle(Brushes.Black, 150, 0, 50, 100); // change outside the control
        }
        var tile = new RectangleF(10, 10, 40, 40);
        Assert.True(W101FairgroundsRuntime.ControlPixelsUnchanged(a, b, [tile]));
        Assert.False(W101FairgroundsRuntime.ControlPixelsUnchanged(a, b, [new RectangleF(140, 10, 40, 40)]));
        Assert.False(W101FairgroundsRuntime.ControlPixelsUnchanged(a, b, []));
    }

    [Fact]
    public void OnlyTheCalibratedWindowHasAnArena()
    {
        Assert.NotNull(W101SkullRidersPlay.CalibratedArena(new(2544, 1372)));
        Assert.Null(W101SkullRidersPlay.CalibratedArena(new(1920, 1080)));
    }

    /// <summary>Opt-in replay over frames extracted from a recorded round (2544×1372 PNGs).</summary>
    [Fact]
    public void RecordedRoundFindsTheRiderInMostPlayFrames()
    {
        var folder = Environment.GetEnvironmentVariable("MAELSTROM_SKULL_RIDERS_FRAMES");
        if (string.IsNullOrEmpty(folder) || !Directory.Exists(folder)) return;
        int frames = 0, riders = 0;
        foreach (var path in Directory.GetFiles(folder, "sr-*.png").Order())
        {
            using var image = new Bitmap(path);
            if (W101SkullRidersPlay.CalibratedArena(image.Size) is not { } arena) continue;
            using var crop = image.Clone(arena, PixelFormat.Format32bppArgb);
            var (data, stride) = Pixels(crop);
            var read = W101SkullRidersPlay.ReadArena(data, crop.Width, crop.Height, stride);
            if (read.SkyFraction < 0.5) continue;
            frames++;
            if (read.Player is not null) riders++;
        }
        Assert.True(frames > 50, $"only {frames} play frames");
        Assert.True(riders >= frames * 0.85, $"rider found in {riders}/{frames}");
    }
}
