using System.Text.Json;
using ProjectMaelstrom.Utilities;

namespace ProjectMaelstrom.Tests;

public sealed class W101QuestTravelReplayTests
{
    [Fact]
    public void LukeUsesTheSameTravelCardWithVerbSpecificCompletion()
    {
        using var doc = JsonDocument.Parse(File.ReadAllText(Path.Combine(AppContext.BaseDirectory, "TestData", "QuestTravel", "luke.json")));
        var row = doc.RootElement;
        string Read(string key) => row.GetProperty(key).GetString()!;
        var wizard = Read("wizard");
        var talk = Read("objective");
        var adapter = new W101Adapter(AppContext.BaseDirectory, Path.GetTempPath());
        var sigil = new W101Adapter.QuestTravelFrame(row.GetProperty("time").GetDouble(), wizard,
            Read("zone"), Read("prompt"), talk);
        const string go = "Go To Mini Game Sigil in Bastion";
        var arrival = adapter.ReplayQuestTravel(go, wizard, null, [sigil]);
        Assert.True(arrival.Complete);
        Assert.False(adapter.ReplayQuestTravel(go, wizard, null, [sigil with { Prompt = null }]).Complete);
        Assert.False(adapter.ReplayQuestTravel(talk, wizard, null, [sigil]).Arrived);

        // Counterfactual frames. The source session records the objective in Bastion.
        const string successor = "Synthetic next objective";
        var npc = sigil with { TimeMs = 3000, Area = "Walruskberg Harbor", Prompt = "Red Rosa" };
        var dialogue = npc with { TimeMs = 4000, DialogueOpen = true };
        var closed = npc with { TimeMs = 5000, Prompt = null };
        var pending = adapter.ReplayQuestTravel(talk, wizard, successor, [sigil, npc]);
        Assert.Equal(W101TravelCard.Id, pending.Card.RoutineId);
        Assert.Equal(arrival.Card.RoutineId, pending.Card.RoutineId);
        Assert.True(W101TravelCard.Options(pending.Card).LocalWalk);
        Assert.True(pending.Arrived);
        Assert.False(pending.Complete);
        Assert.False(adapter.ReplayQuestTravel(talk, wizard, successor, [npc, dialogue, closed]).Complete);
        Assert.False(adapter.ReplayQuestTravel(talk, wizard, successor, [npc, dialogue, closed with { Journal = "Unrelated objective" }]).Complete);
        var advanced = closed with { Journal = successor };
        Assert.False(adapter.ReplayQuestTravel(talk, wizard, successor, [npc, advanced]).Complete);
        Assert.False(adapter.ReplayQuestTravel(talk, wizard, successor, [npc, dialogue, advanced with { Wizard = "other" }]).Complete);
        Assert.True(adapter.ReplayQuestTravel(talk, wizard, successor, [npc, dialogue, advanced]).Complete);
        Assert.Null(adapter.Target);
    }
}
