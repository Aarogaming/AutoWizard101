using System.Text.Json;
using ProjectMaelstrom.Data;
using ProjectMaelstrom.Routing;
using ProjectMaelstrom.Utilities;

namespace ProjectMaelstrom.Tests;

public sealed class W101HarborObjectJournalTests
{
    [Theory]
    [InlineData("Talk To Red Rosa in Walruskberg Harbor", "Talk", "TalkToNpc", "Red Rosa")]
    [InlineData("Dump Imported Tuna Crates in Walruskberg Harbor", "UseObject", "InteractGather", "Imported Tuna Crates")]
    [InlineData("Use Tower Lever in Walruskberg Harbor", "UseObject", "InteractGather", "Tower Lever")]
    public async Task StableTrackerSelectsTheNamedTargetAndArea(string text, string action, string archetype, string target)
    {
        var recorded = JsonSerializer.SerializeToElement(new { stableQuestContext = new { objectiveText = text } });
        var values = W101RecordedFacts.Read(recorded);
        Assert.Equal(action, values["quest.action"].GetString());
        var observed = DateTime.UtcNow;
        var facts = new JobFacts("wizard101", "replay", observed, values, "offline");
        var borrow = new DataBorrow(1, 1, observed.Ticks, 2000, false, true, "Bastion", [], null, facts);
        using var request = JsonDocument.Parse(W101ProgressionConductorOperation.BuildProgressionRequestFromBorrow(borrow));
        var quest = request.RootElement.GetProperty("context").GetProperty("active_quest");
        Assert.Equal(archetype, quest.GetProperty("archetype").GetString());
        Assert.Equal(target, quest.GetProperty("target_entity_or_landmark").GetString());
        Assert.Equal("Walruskberg Harbor", quest.GetProperty("target_zone").GetString());
        using var hub = new MaelstromDataHub();
        hub.PublishFacts(facts);
        var result = await new MaelstromCapabilityRouter(hub).DispatchAsync(new CapabilityRequest("progression.evaluate"));
        Assert.True(result.Executed, result.Reason);
        var decision = Assert.IsType<W101ProgressionDecisionView>(
            W101ProgressionConductorOperation.ParseDecisionJson(Assert.IsType<string>(result.Payload)));
        Assert.Equal("NavigateAndInteract", decision.ActionKind);
        Assert.Equal(archetype, decision.ActionPayload.GetProperty("archetype").GetString());
        using var navigation = JsonDocument.Parse(W101ProgressionConductorOperation.BuildNavigationLegRequestFromBorrow(borrow, decision));
        var leg = navigation.RootElement.GetProperty("request");
        Assert.Equal("Bastion", leg.GetProperty("current_zone").GetString());
        Assert.Equal("Walruskberg Harbor", leg.GetProperty("goal_zone").GetString());
        Assert.Equal(target, leg.GetProperty("goal_target").GetString());
        Assert.False(leg.GetProperty("seek_combat_mobs").GetBoolean());
    }

    [Fact]
    public void ObjectInteractionNeedsTheNamedObjectAndWaitsAtACompletedCount()
    {
        var intent = W101QuestIntent.Parse("Dump Crates in Unicorn Way (1 of 3)");
        Assert.Equal(W101QuestIntentAction.UseObject, intent.Action);
        Assert.Equal("interact", intent.ExecutionKey);
        Assert.False(intent.ArrivalOnly);
        Assert.Equal("InteractWithObject:Crates", QuestExecutionEngine.ResolveQuestStep("UNICORN_WAY", intent).ImmediateAction);
        var finished = W101QuestIntent.Parse("Dump Crates in Unicorn Way (3 of 3)");
        Assert.Null(QuestExecutionEngine.ResolveQuestStep("UNICORN_WAY", finished).ImmediateAction);
        Assert.False(W101QuestIntent.Parse("Dump Crates and Talk To Rosa in Unicorn Way").IsRecognized);
    }

    [Theory]
    [InlineData("Dump Crates and Talk To Rosa in Unicorn Way", null, null)]
    [InlineData("Dump Crates in Unicorn Way (4 of 3)", null, null)]
    [InlineData("Dump Crates", null, null)]
    [InlineData("Dump", null, null)]
    [InlineData("Use Lever", "UNICORN_WAY", "Lever")]
    public void TextOnlyObjectivesNeedAnUnambiguousObjectAndAnObservedArea(string objective, string? area, string? target)
    {
        var values = new Dictionary<string, JsonElement> { ["quest.objective"] = JsonSerializer.SerializeToElement(objective) };
        if (area is not null) values["quest.area"] = JsonSerializer.SerializeToElement(area);
        var stamp = DateTime.UtcNow;
        var facts = new JobFacts("wizard101", "replay", stamp, values, "offline");
        var borrow = new DataBorrow(1, 1, stamp.Ticks, 2000, false, true, "Bastion", [], null, facts);
        using var request = JsonDocument.Parse(W101ProgressionConductorOperation.BuildProgressionRequestFromBorrow(borrow));
        var quest = request.RootElement.GetProperty("context").GetProperty("active_quest");
        if (target is null) Assert.Equal(JsonValueKind.Null, quest.ValueKind);
        else
        {
            Assert.Equal(target, quest.GetProperty("target_entity_or_landmark").GetString());
            Assert.Equal(area, quest.GetProperty("target_zone").GetString());
        }
    }
}
