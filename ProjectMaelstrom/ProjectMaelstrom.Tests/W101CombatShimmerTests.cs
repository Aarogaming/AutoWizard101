using ProjectMaelstrom.Utilities;
using System.Drawing;

namespace ProjectMaelstrom.Tests;

public sealed class W101CombatShimmerTests
{
    private static readonly W101CoachContext Context = new("frame-19", "wizard", "duel", 2, 4000);
    private static readonly W101CoachResult Result = new(1, new(Context, "self", "card-7"));
    private static readonly W101CoachCardRect Card = new("card-7", true, new(.5f, .25f, .125f, .125f));
    private static W101CoachFrame Frame => new(1, Context, 4100, "self", true, false, 1280, 720, "", [Card]);

    [Fact]
    public void ResolvesTheSameStableCardAtDifferentResolutions()
    {
        Assert.Equal(new RectangleF(640, 180, 160, 90), W101CombatShimmer.Resolve(Result, Frame));
        Assert.Equal(new RectangleF(1280, 360, 320, 180),
            W101CombatShimmer.Resolve(Result, Frame with { ClientWidth = 2560, ClientHeight = 1440 }));
    }

    [Fact]
    public void ClearsOnStaleOrChangedPlanningContext()
    {
        Assert.Null(W101CombatShimmer.Resolve(Result, Frame with { NowMs = 5501 }));
        Assert.Null(W101CombatShimmer.Resolve(Result, Frame with { Context = Context with { Round = 3 } }));
        Assert.Null(W101CombatShimmer.Resolve(Result, Frame with { CardSelected = true }));
        Assert.Null(W101CombatShimmer.Resolve(Result, Frame with { ActorSubjectId = "ally" }));
    }

    [Fact]
    public void LeavesUnknownDuplicateAndRawLayoutCardsUnmarked()
    {
        Assert.Null(W101CombatShimmer.Resolve(new(1, null), Frame));
        Assert.Null(W101CombatShimmer.Resolve(Result, Frame with { Cards = [Card, Card with { Enabled = false }] }));
        Assert.Null(W101CombatShimmer.Resolve(Result, Frame with { Cards = [Card with { ClientFraction = new(150, 100, 20, 50) }] }));
    }

    [Fact]
    public void GoldShimmerLeavesTheCardCenterAndOtherCardsUntouched()
    {
        using var image = new Bitmap(240, 160);
        using (var graphics = Graphics.FromImage(image))
        {
            graphics.Clear(Color.Black);
            W101CombatShimmer.Draw(graphics, new(30, 30, 75, 90), .52f);
        }
        var edge = image.GetPixel(30, 65);
        Assert.True(edge.R > 180 && edge.G > edge.B);
        Assert.Equal(Color.Black.ToArgb(), image.GetPixel(65, 65).ToArgb());
        Assert.Equal(Color.Black.ToArgb(), image.GetPixel(180, 65).ToArgb());
    }
}
