using System.Text.Json;
using ProjectMaelstrom.Data;
using ProjectMaelstrom.Utilities;

namespace ProjectMaelstrom.Tests;

public class W101QuestServiceSemanticsTests
{
    [Fact]
    public void SavedBastionPromptAndQuestDestinationStayIndependent()
    {
        using var fixture = JsonDocument.Parse(File.ReadAllText(Path.Combine(
            AppContext.BaseDirectory, "TestData", "QuestTravel", "luke.json")));
        string Field(string key) => fixture.RootElement.GetProperty(key).GetString()!;
        var now = DateTime.UtcNow.Ticks;
        var quest = new W101QuestContext(Field("objective"), null, null);
        var reading = new W101UiTreeResult(1, "replay", "tree", "test", new(1, 2, 3, "game", "game", "test"),
            "observed", "ok", false, new() { ["interactionPrompt"] = true }, now, now, 1, true, true,
            1, 2, 0, new() { ["interactionPrompt"] = true }, quest, quest,
            InteractionTitle: Field("prompt"), StableInteractionTitle: Field("prompt"),
            PoseCandidate: new("test", "observed", false, false, null, null, now, 0, 0,
                JsonSerializer.SerializeToElement(new { zoneName = Field("zone") })));
        using var hub = new MaelstromDataHub();
        W101LiveProgressionBindings.IngestUiTreeIntoDataHub(reading, hub, 1);
        var facts = hub.Borrow().LatestFacts!.Values;
        Assert.Equal(Field("zone"), facts["area"].GetString());
        Assert.Equal("Walruskberg Harbor", facts["quest.area"].GetString(), ignoreCase: true);
        Assert.Equal("Red Rosa", facts["quest.target"].GetString(), ignoreCase: true);
        Assert.Equal("Mini Game Sigil", facts["ui.interactionTitle"].GetString());
        Assert.False(facts.ContainsKey("quest.turn_in_ready"));
        var next = new Dictionary<string, JsonElement>();
        W101QuestGuidanceFacts.AddContext(reading with { PoseCandidate = null, InteractionTitle = "Pearl" }, next);
        Assert.False(next.ContainsKey("area"));
        Assert.False(next.ContainsKey("ui.interactionTitle"));
        Assert.True(next.ContainsKey("quest.area"));
    }

    [Fact]
    public void BroadcastRetainsExactPromptForSubscribers()
    {
        var facts = MaelstromUnifiedHost.SnapshotToJobFacts(
            """{"derived_facts":{"ui_tree_prompt":"Red Rosa"}}""", "wizard101", "replay", DateTime.UtcNow);
        Assert.Equal("Red Rosa", facts.Values["ui.interactionTitle"].GetString());
        Assert.True(facts.Values["interactionPrompt"].GetBoolean());
    }
}
