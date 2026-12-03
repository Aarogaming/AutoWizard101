using System.Text.Json;
using ProjectMaelstrom.Data;
using ProjectMaelstrom.Routing;
using ProjectMaelstrom.Utilities;

namespace ProjectMaelstrom.Tests;

public sealed class W101DefeatCollectJournalTests
{
    private const string Detolli = "Defeat Detolli the Destroyer and Collect Scorched Earth Charm in Forlorn Tayg";

    [Theory]
    [InlineData(Detolli, "Detolli the Destroyer", "Forlorn Tayg", null, 1)]
    [InlineData("Defeat Ash Golem and Collect Ember in Haunted Tower (2 of 5)", "Ash Golem", "HAUNTED_TOWER", "HAUNTED_TOWER", 3)]
    public async Task NavigationSeeksTheOpponentAndKeepsTheLootInTheJournal(
        string objective, string enemy, string expectedZone, string? suppliedZone, int remaining)
    {
        var observation = JsonSerializer.SerializeToElement(new { stableQuestContext = new { objectiveText = objective } });
        var values = W101RecordedFacts.Read(observation).ToDictionary();
        if (suppliedZone is not null) values["quest.area"] = JsonSerializer.SerializeToElement(suppliedZone);
        values["health_ratio"] = JsonSerializer.SerializeToElement(1.0);
        values["mana_ratio"] = JsonSerializer.SerializeToElement(1.0);
        var now = DateTime.UtcNow;
        var facts = new JobFacts("wizard101", "archive", now, values, "offline");
        var borrow = new DataBorrow(1, 1, now.Ticks, 2000, false, true, "Bastion", [], null, facts);
        using var projection = JsonDocument.Parse(W101ProgressionConductorOperation.BuildProgressionRequestFromBorrow(borrow));
        var quest = projection.RootElement.GetProperty("context").GetProperty("active_quest");
        Assert.Equal(objective, quest.GetProperty("quest_title").GetString());
        Assert.Equal(enemy, quest.GetProperty("target_entity_or_landmark").GetString());
        using var hub = new MaelstromDataHub();
        hub.PublishFacts(facts);
        var response = await new MaelstromCapabilityRouter(hub).DispatchAsync(new CapabilityRequest("progression.evaluate"));
        Assert.True(response.Executed, response.Reason);
        var decision = Assert.IsType<W101ProgressionDecisionView>(
            W101ProgressionConductorOperation.ParseDecisionJson(Assert.IsType<string>(response.Payload)));
        Assert.Equal("EngageQuestMobs", decision.ActionKind);
        Assert.Equal(remaining, decision.ActionPayload.GetProperty("remaining").GetInt32());
        using var navigation = JsonDocument.Parse(W101ProgressionConductorOperation.BuildNavigationLegRequestFromBorrow(borrow, decision));
        var leg = navigation.RootElement.GetProperty("request");
        Assert.Equal(expectedZone, leg.GetProperty("goal_zone").GetString());
        Assert.Equal(enemy, leg.GetProperty("goal_target").GetString());
        Assert.True(leg.GetProperty("seek_combat_mobs").GetBoolean());
    }

    [Fact]
    public void UncountedCharmObjectiveStaysPendingAfterBattleWhenJournalRepeatsOrDisappears()
    {
        long now = DateTime.UtcNow.Ticks;
        var session = new W101ProgressionSessionState();
        string? Check(string? objective, string action, int offset)
        {
            var values = new Dictionary<string, JsonElement>();
            if (objective is not null) values["quest.objective"] = JsonSerializer.SerializeToElement(objective);
            var facts = new JobFacts("wizard101", "archive", new DateTime(now + offset, DateTimeKind.Utc), values, "offline");
            var borrow = new DataBorrow(1, 1, now + 10, 2000, false, true, "Forlorn Tayg", [], null, facts, LatestFactsEpoch: 1);
            return W101ProgressionConductorOperation.CheckBattleCredit(session, borrow, "archive", action, now + 10);
        }

        Assert.Null(Check(Detolli, "EngageQuestMobs", -1));
        session.ObjectiveAtBattleEnd = session.LastTrackedObjective;
        session.BattleEndedUtcTicks = now;
        Assert.Equal("awaiting-observed-defeat-count", Check(Detolli, "EngageQuestMobs", 1));
        Assert.Equal("awaiting-post-battle-journal", Check(null, "IdleAwaitQuest", 2));
        Assert.Equal("awaiting-post-battle-journal", Check("", "IdleAwaitQuest", 3));
        Assert.Null(Check("Talk To Penny in Forlorn Tayg", "NavigateAndInteract", 4));
        Assert.Equal(W101QuestIntentAction.Talk, session.LastTrackedObjective!.Action);
    }
}
