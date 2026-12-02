using ProjectMaelstrom.Utilities;

namespace ProjectMaelstrom.Tests;

[Collection("Windows OCR")]
public sealed class W101OptionsRecoveryTests
{
    [Fact]
    public async Task FocusedReadRecognizesTheRecordedNativeOptionsButtonAt1440P()
    {
        var path = Environment.GetEnvironmentVariable("MAELSTROM_W101_OPTIONS_RECOVERY_REPLAY");
        if (string.IsNullOrEmpty(path)) return;
        using var image = new Bitmap(path);
        var result = await ReadAsync(image);
        Assert.True(result.Scene == "MenuObserved", result.Reason);
        var idle = Assert.Single(result.Controls);
        Assert.Equal("game-menu.idle", idle.ControlId);
        Assert.InRange(idle.Bounds.Left, 1125, 1170);
        Assert.InRange(idle.Bounds.Top, 1000, 1045);
    }

    [Fact]
    public async Task FocusedReadDoesNotTurnTheRecordedFrozenIdleBannerIntoAButton()
    {
        var path = Environment.GetEnvironmentVariable("MAELSTROM_W101_OPTIONS_NEGATIVE_REPLAY");
        if (string.IsNullOrEmpty(path)) return;
        using var image = new Bitmap(path);
        var result = await ReadAsync(image);
        Assert.Equal("Unknown", result.Scene);
        Assert.Empty(result.Controls);
    }

    [Fact]
    public async Task HugeGraphicsMenuLocatesIdleOnMovedFooterRow()
    {
        var path = Environment.GetEnvironmentVariable("MAELSTROM_HUGE_OPTIONS_FRAME");
        if (string.IsNullOrEmpty(path)) return;
        using var image = new Bitmap(path);
        var result = await ReadAsync(image);
        Assert.True(result.Scene == "MenuObserved", result.Reason);
        var idle = Assert.Single(result.Controls);
        Assert.Equal("game-menu.idle", idle.ControlId);
        Assert.InRange(idle.Bounds.Left / (double)image.Width, .39, .44);
        Assert.InRange(idle.Bounds.Top / (double)image.Height, .83, .90);
        using var moved = new Bitmap(image.Width + 480, image.Height + 240);
        using (var paint = Graphics.FromImage(moved))
            paint.DrawImage(image, new Rectangle(390, 180, image.Width * 3 / 4, image.Height * 3 / 4));
        var shifted = await ReadAsync(moved);
        Assert.Equal("MenuObserved", shifted.Scene);
        var movedIdle = Assert.Single(shifted.Controls);
        Assert.InRange(movedIdle.Bounds.Left, 390 + idle.Bounds.Left * .75f - 4, 390 + idle.Bounds.Left * .75f + 4);
        Assert.InRange(movedIdle.Bounds.Top, 180 + idle.Bounds.Top * .75f - 4, 180 + idle.Bounds.Top * .75f + 4);
        using (var paint = Graphics.FromImage(moved))
            paint.FillRectangle(Brushes.Black, RectangleF.Inflate(movedIdle.Bounds, 4, 4));
        Assert.Empty((await ReadAsync(moved)).Controls);

        using var duplicate = new Bitmap(image.Width, image.Height * 2);
        using (var paint = Graphics.FromImage(duplicate))
        {
            paint.DrawImageUnscaled(image, 0, 0);
            paint.DrawImageUnscaled(image, 0, image.Height);
        }
        Assert.Empty((await ReadAsync(duplicate)).Controls);
    }

    private static async Task<ModuleVisualRecognition> ReadAsync(Bitmap image)
    {
        using var cancel = new CancellationTokenSource(TimeSpan.FromSeconds(15));
        return await W101MenuRecognition.ReadOptionsIdleAsync(image,
            new(new string('a', 64), 100, image.Size, new("wizard", "capture", "options-replay"), "local-windows-ocr"), cancel.Token);
    }
}
