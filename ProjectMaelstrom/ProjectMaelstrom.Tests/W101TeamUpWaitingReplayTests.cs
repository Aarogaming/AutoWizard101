using System.Drawing;
using ProjectMaelstrom.Utilities;

namespace ProjectMaelstrom.Tests;

public sealed class W101TeamUpWaitingReplayTests
{
    [Theory]
    [InlineData("before-queue.png", 1.0, false)]
    [InlineData("in-queue.png", 1.0, true)]
    [InlineData("in-queue.png", 0.75, true)]
    [InlineData("in-queue.png", 1.25, true)]
    public async Task SectorSearchDistinguishesQueueStatusFromTheAdjacentSocialButtons(
        string fixture, double scale, bool waiting)
    {
        var root = AppContext.BaseDirectory;
        using var template = new Bitmap(Path.Combine(root, "Resources", "Templates", "TeamUp", "queue-waiting.png"));
        using var crop = new Bitmap(Path.Combine(root, "TestData", "TeamUp", fixture));
        using var frame = new Bitmap(1200, 720);
        var offset = new Point(823, 31);
        using (var graphics = Graphics.FromImage(frame))
        {
            graphics.DrawImage(crop, offset.X, offset.Y, (int)Math.Round(crop.Width * scale), (int)Math.Round(crop.Height * scale));
        }

        var result = await SavedFrameSearch.FindTemplateAsync(frame, template, [3], null,
            [0.75, 1.0, 1.25], 0.90, CancellationToken.None);

        Assert.Equal(waiting ? "found" : "missing", result.Status);
        if (waiting)
        {
            var match = Assert.Single(result.Matches);
            Assert.Equal(scale, match.Scale);
            // Badge starts at (110,14) in the independently saved HUD crop.
            Assert.InRange(Math.Abs(match.Pixels.X - (offset.X + 110 * scale)), 0, 2);
            Assert.InRange(Math.Abs(match.Pixels.Y - (offset.Y + 14 * scale)), 0, 2);
        }
        else
        {
            Assert.Empty(result.Matches);
        }
    }
}
