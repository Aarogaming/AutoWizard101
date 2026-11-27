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
    public void RustPredictionBindsOnlyToExactObservationAndSpellInstance()
    {
        const long ticks = 40000003;
        var forecast = System.Text.Json.JsonSerializer.SerializeToElement(new
        {
            support = "base-model-advisory",
            basis = new { duelId = "duel", wizard = "wizard", round = 2, observedUtcTicks = "40000003" },
            coach = new
            {
                context = new { encounter_id = "duel", wizard_id = "wizard", snapshot_id = "duel-40000003", round = 2, observed_ms = 4000 },
                actorSubjectId = "wizard",
                cardSubjectId = "spell:7"
            },
            proposal = new { instanceId = 7, target = new { kind = "self", subject = "wizard" } }
        });
        var advice = Assert.IsType<W101CoachResult>(W101CombatPrediction.Decode(forecast, Context, ticks));
        var frame = Frame with { ActorSubjectId = "wizard", Cards = [Card with { SubjectId = "spell:7" }] };
        Assert.NotNull(W101CombatShimmer.Resolve(advice, frame));
        Assert.Null(W101CombatShimmer.Resolve(advice, frame with { Cards = [Card] }));
        Assert.Null(W101CombatPrediction.Decode(forecast, Context, ticks + 1));
        Assert.Null(W101CombatPrediction.Decode(forecast, Context with { Round = 3 }, ticks));
        Assert.Null(W101CombatPrediction.Decode(forecast, Context with { WizardId = "ally" }, ticks));
    }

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
    public void GoldArrowPointsDownAtTheCardAndStaysOutsideItsArtwork()
    {
        using var image = new Bitmap(240, 180);
        var card = new RectangleF(30, 65, 75, 90);
        var arrow = W101CombatShimmer.ArrowBounds(card, image.Size);
        Assert.Equal((int)MathF.Round(card.X + card.Width / 2), arrow.X + arrow.Width / 2);
        Assert.True(arrow.Bottom < card.Top);
        using (var graphics = Graphics.FromImage(image))
        {
            graphics.Clear(Color.Black);
            W101CombatShimmer.Draw(graphics, arrow);
        }
        var shaft = image.GetPixel(arrow.X + arrow.Width / 2, arrow.Y + arrow.Height / 3);
        Assert.True(shaft.R > 180 && shaft.G > shaft.B);
        for (var y = (int)card.Top; y < card.Bottom; y++)
            for (var x = 0; x < image.Width; x++)
                Assert.Equal(Color.Black.ToArgb(), image.GetPixel(x, y).ToArgb());
    }

    [Fact]
    public void ArrowKeepsItsSizeWhenTheCardGrowsAroundItsSlot()
    {
        var client = new Size(1280, 720);
        var normal = W101CombatShimmer.ArrowBounds(new(480, 290, 80, 120), client);
        var hovered = W101CombatShimmer.ArrowBounds(new(455, 245, 130, 190), client);
        Assert.Equal(normal.Size, hovered.Size);
        Assert.Equal(normal.X, hovered.X);
        Assert.Equal(45, normal.Y - hovered.Y);
        var largerClient = W101CombatShimmer.ArrowBounds(new(960, 580, 160, 240), new(2560, 1440));
        Assert.Equal(normal.Width * 2, largerClient.Width);
    }

    [Fact]
    public void WithholdsAnArrowThatWouldBeClippedByTheClient()
    {
        Assert.Equal(Rectangle.Empty, W101CombatShimmer.ArrowBounds(new(40, 5, 80, 120), new(1280, 720)));
    }
}
