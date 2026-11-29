using ProjectMaelstrom.Utilities;

namespace ProjectMaelstrom.Tests;

public class CardTreeSnapshotTests
{
    [Fact]
    public void QuestAndBattleShareAvailableProviders()
    {
        var state = new JobDeckState(new("test", "wizard101",
            [new("a", "w101.questing", "Quest", true), new("b", "w101.battle", "Battle", true)]), 1, "Waiting", new());
        var restricted = CardScanDemand.Build(state);
        Assert.Contains("area", restricted.Unavailable);
        Assert.Contains("combat.hand_visible", restricted.Unavailable);
        var plan = CardScanDemand.Build(state, poseEnabled: true, combatEnabled: true, resourcesEnabled: true);
        Assert.True(plan.Pose && plan.Combat && plan.Quest && plan.Resources);
        Assert.Contains("ui.interactionTitle", plan.Fields);
        Assert.Contains("combat.planning_visible", plan.Fields);
        Assert.Equal(plan.Fields.Distinct().Count(), plan.Fields.Length);
        var battle = state.Deck.Cards[1] with { AfterCard = "a" };
        var chain = state with { Deck = state.Deck with { Cards = [state.Deck.Cards[0], battle] } };
        Assert.False(CardScanDemand.Build(chain, combatEnabled: true).Combat);
        chain.Progress["a"] = new(Completed: 1);
        Assert.True(CardScanDemand.Build(chain, combatEnabled: true).Combat);
    }

    [Fact]
    public void SnapshotReadsOnlyTheExactTreeInItsOperation()
    {
        var root = Directory.CreateTempSubdirectory();
        try
        {
            var id = Guid.NewGuid().ToString("N");
            var dir = root.CreateSubdirectory(Path.Combine("operations", id));
            File.WriteAllLines(Path.Combine(dir.FullName, "ui-observations.jsonl"),
                ["""{"kind":"tree","statesObservedUtcTicks":10,"nodes":[{"name":"old"}]}""",
                 """{"kind":"tree","statesObservedUtcTicks":20,"nodes":[{"name":"Root"},{"name":"Hud","parent":0,"childrenSkipped":true}]}"""]);
            var sample = new CardTreeSnapshot(id, 20);
            var nodes = sample.ReadNodes(root.FullName)!.Value;
            Assert.Equal(2, nodes.GetArrayLength());
            Assert.True(nodes[1].GetProperty("childrenSkipped").GetBoolean());
            Assert.Equal(0, nodes[1].GetProperty("parent").GetInt32());
            Assert.Null((sample with { SampleUtcTicks = 21 }).ReadNodes(root.FullName));
            Assert.Null((sample with { OperationId = ".." }).ReadNodes(root.FullName));
        }
        finally { root.Delete(true); }
    }
}
