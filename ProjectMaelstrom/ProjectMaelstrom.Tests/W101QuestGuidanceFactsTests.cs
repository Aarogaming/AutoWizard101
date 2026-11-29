using System.Drawing;
using System.Text.Json;
using ProjectMaelstrom.Data;
using ProjectMaelstrom.Utilities;

namespace ProjectMaelstrom.Tests;

public class W101QuestGuidanceFactsTests
{
    private static W101UiTreeResult Reading(long ticks)
    {
        var objective = new W101QuestContext("Talk To Red Rosa in Walruskberg", null, null);
        return new(1, "quest-read", W101UiTreeOperation.Version, "test",
            new(1, 2, 3, "WizardGraphicalClient", "test", "test"), "observed", "ok", false,
            new(), ticks, ticks, 25, true, true, 2, 2, 0, new(), objective, objective,
            QuestGuideDistance: 208, QuestGuideObservedUtcTicks: ticks,
            QuestArrowVisual: new(ticks, 1.42, 999));
    }

    [Fact]
    public void NavigationBorrowsDisplayedDistanceAndRelativeAngleWithoutInventingAHeading()
    {
        using var hub = new MaelstromDataHub();
        var ticks = DateTime.UtcNow.Ticks;
        W101LiveProgressionBindings.IngestUiTreeIntoDataHub(Reading(ticks), hub, 1);
        var borrow = hub.Borrow();
        using var goal = JsonDocument.Parse("""{"target_npc":"Red Rosa","target_zone":"Walruskberg"}""");
        var decision = new W101ProgressionDecisionView("quest", "NavigateAndInteract", goal.RootElement, "Red Rosa");
        using var request = JsonDocument.Parse(W101ProgressionConductorOperation.BuildNavigationLegRequestFromBorrow(borrow, decision));
        var root = request.RootElement.GetProperty("request");
        Assert.Equal(208, root.GetProperty("quest_arrow_distance").GetInt32());
        Assert.Equal(1.42, root.GetProperty("quest_arrow_screen_rad").GetDouble());
        Assert.False(root.GetProperty("quest_arrow_active").GetBoolean());
        Assert.Equal(JsonValueKind.Null, root.GetProperty("quest_arrow_heading_rad").ValueKind);
        Assert.False(W101QuestGuidanceFacts.Fresh(borrow, ticks + TimeSpan.TicksPerMinute));
        hub.PublishLoadingTransition(true, ticks + 1);
        hub.PublishLoadingTransition(false, ticks + 2);
        Assert.False(W101QuestGuidanceFacts.Fresh(hub.Borrow(), ticks + 3));
    }

    [Fact]
    public void UsesPairedOcrOnlyWhenTheUiLabelIsMissing()
    {
        var reading = Reading(DateTime.UtcNow.Ticks) with { QuestGuideDistance = null };
        var facts = new Dictionary<string, JsonElement>();
        Assert.Equal(999, W101QuestGuidanceFacts.Publish(reading, facts));
        Assert.Equal("ocr", facts["quest.guide_arrow_distance_source"].GetString());
        Assert.Null(W101QuestGuidanceFacts.Publish(reading with { QuestGuideObservedUtcTicks = 0 }, new()));
        Assert.Null(W101QuestGuidanceFacts.Publish(reading with { QuestArrowVisual = new(1, 1, 2) }, new()));
    }

    [Fact]
    public async Task PixelReaderReturnsRightwardAngleAndAbstainsOnBlank()
    {
        using var frame = new Bitmap(1152, 621);
        using (var g = Graphics.FromImage(frame))
        {
            g.Clear(Color.Black);
            g.FillPolygon(Brushes.Yellow, new Point[] {
                new(600, 551), new(580, 540), new(578, 546), new(545, 545),
                new(544, 568), new(583, 562), new(585, 568) });
        }
        var arrow = await W101QuestArrowVisual.ReadAsync(frame, 42, false, default);
        Assert.NotNull(arrow);
        Assert.InRange(arrow.ScreenRadians, 1.1, 1.7);
        using var blank = new Bitmap(frame.Width, frame.Height);
        Assert.Null(await W101QuestArrowVisual.ReadAsync(blank, 42, false, default));
    }
}
