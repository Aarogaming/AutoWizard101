using System.Text.Json;
using ProjectMaelstrom.Data;
using ProjectMaelstrom.Routing;
using ProjectMaelstrom.Utilities;

namespace ProjectMaelstrom.Tests;

public sealed class W101ProgressionVitalsTests
{
    private const string Quest = "Defeat Detolli the Destroyer and Collect Scorched Earth Charm in Forlorn Tayg";

    private static DataBorrow Publish(MaelstromDataHub hub, string fields, string target = "saved-luke")
    {
        var facts = JsonSerializer.Deserialize<Dictionary<string, JsonElement>>(fields)!;
        facts["quest.objective"] = JsonSerializer.SerializeToElement(Quest);
        return hub.PublishFacts(new JobFacts("wizard101", target, DateTime.UtcNow, facts, "offline"));
    }

    [Theory]
    [InlineData("{\"health.percent\":1}", .01, 1, false)]
    [InlineData("{\"mana.percent\":0.5}", 1, .005, false)]
    [InlineData("{\"health.percent\":\"0.25\",\"mana_ratio\":\"1\"}", .0025, 1, false)]
    [InlineData("{\"health_ratio\":1,\"health.percent\":1,\"mana_ratio\":0.5,\"mana.percent\":1}", 1, .5, true)]
    [InlineData("{\"health\":3,\"health.max\":4,\"health_ratio\":0.01,\"health.percent\":1,\"mana.percent\":100}", .75, 1, true)]
    public void QuestNavigationAndDataServiceUseTheUnitsDeclaredByTheFact(string fields, double hp, double mana, bool safe)
    {
        using var hub = new MaelstromDataHub();
        var borrow = Publish(hub, fields);
        using var plan = JsonDocument.Parse(W101ProgressionConductorOperation.BuildProgressionRequestFromBorrow(borrow));
        var ctx = plan.RootElement.GetProperty("context");
        Assert.Equal(hp, ctx.GetProperty("health_ratio").GetDouble(), 8);
        Assert.Equal(mana, ctx.GetProperty("mana_ratio").GetDouble(), 8);
        Assert.Equal(hp, borrow.ResourcesDomain!.HealthRatio, 8);
        Assert.Equal(mana, borrow.ResourcesDomain.ManaRatio, 8);
        var decision = new W101ProgressionDecisionView("test", "EngageQuestMobs", JsonSerializer.SerializeToElement(new { }), "test");
        using var nav = JsonDocument.Parse(W101ProgressionConductorOperation.BuildNavigationLegRequestFromBorrow(borrow, decision));
        Assert.Equal(safe, nav.RootElement.GetProperty("request").GetProperty("vitals_safe").GetBoolean());
    }

    [Theory]
    [InlineData(0.75, 0, "DivertToCommonsRefill")]
    [InlineData(1.99, 1, "ConsumePotion")]
    [InlineData(2.0, 2, "ConsumePotion")]
    public async Task SubsequentJournalObservationKeepsOnlyUsableBottles(double charge, int usable, string expected)
    {
        using var hub = new MaelstromDataHub();
        Publish(hub, JsonSerializer.Serialize(new { potions = charge }));
        var borrow = Publish(hub, "{\"health.percent\":1}");
        Assert.Equal(usable, borrow.ResourcesDomain!.Potions);
        var router = new MaelstromCapabilityRouter(hub);
        var choice = await router.DispatchAsync(new CapabilityRequest("progression.evaluate"));
        Assert.True(choice.Executed);
        Assert.Equal(expected, W101ProgressionConductorOperation.ParseDecisionJson(Assert.IsType<string>(choice.Payload))!.ActionKind);
        Publish(hub, "{\"health.percent\":1,\"in_combat\":true}");
        choice = await router.DispatchAsync(new CapabilityRequest("progression.evaluate"));
        Assert.Equal("ExecuteCombatTurn", W101ProgressionConductorOperation.ParseDecisionJson(Assert.IsType<string>(choice.Payload))!.ActionKind);
    }

    [Fact]
    public async Task ScheduledDuelHandoffRequestsRefillAfterExitAtOnePercent()
    {
        var temp = Directory.CreateTempSubdirectory("quest-vitals-");
        try
        {
            var exe = Path.Combine(temp.FullName, "inert.exe");
            File.WriteAllText(exe, "offline");
            var target = new WizwalkerTarget(1, 77, 100, "WizardGraphicalClient", exe, GameExperiments.Digest(exe));
            var binding = W101QuestStep.TargetBinding(target);
            using var hub = new MaelstromDataHub();
            var steps = new List<string>();
            DataBorrow Read() => Publish(hub, steps.Count == 0
                ? """{"in_combat":true,"combat.hand_visible":true,"combat.planning_visible":true,"health.percent":1,"potions":0.75}"""
                : """{"in_combat":false,"health.percent":1}""", binding);
            var runtime = new W101ProgressionRuntime(_ => true, () => 1, (_, _) => true, Read,
                (_, decision, _, _) =>
                {
                    steps.Add(decision.ActionKind);
                    return Task.FromResult(OperationOutcome.Completed("offline child"));
                }, () => 1000 + 50 * steps.Count, (_, _) => Task.CompletedTask, Router: new MaelstromCapabilityRouter(hub));
            await using var scheduler = new OperationScheduler(temp.FullName, Path.Combine(temp.FullName, "locks"));
            var job = W101ProgressionConductorOperation.Prepare(target, true, runtime, new W101ProgressionSessionState(),
                new W101ProgressionLimits(MaximumCycles: 2));
            var receipt = await scheduler.Submit(job.Request, job.Execute).Completion;
            Assert.True(receipt.State == OperationState.Completed, receipt.Message);
            Assert.Equal(new[] { "ExecuteCombatTurn", "DivertToCommonsRefill" }, steps);
        }
        finally { temp.Delete(true); }
    }
}
