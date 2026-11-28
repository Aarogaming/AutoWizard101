using System.Text.Json;
using ProjectMaelstrom.Data;
using ProjectMaelstrom.Routing;
using ProjectMaelstrom.Utilities;

namespace ProjectMaelstrom.Tests;

public sealed class W101ProgressionVitalsTests
{
    private const string Quest = "Defeat Detolli the Destroyer and Collect Scorched Earth Charm in Forlorn Tayg";

    private static DataBorrow Publish(MaelstromDataHub hub, string fields, string target = "saved-luke",
        W101WizardSubject? wizard = null, DateTime? time = null)
    {
        var facts = JsonSerializer.Deserialize<Dictionary<string, JsonElement>>(fields)!;
        facts["quest.objective"] = JsonSerializer.SerializeToElement(Quest);
        return hub.PublishFacts(new JobFacts("wizard101", target, time ?? DateTime.UtcNow, facts, "offline", wizard));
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

    [Theory]
    [InlineData("different-character-id")]
    [InlineData("different-profile")]
    [InlineData("different-generation")]
    [InlineData("different-client")]
    public async Task RecoveryReobservesResourcesAcrossOwnerBoundaries(string boundary)
    {
        using var hub = new MaelstromDataHub();
        var router = new MaelstromCapabilityRouter(hub);
        var start = DateTime.UtcNow.AddSeconds(-2);
        var fire = new W101WizardSubject(new string('a', 32), "Luke Skywalker", "Fire", 1, start.Ticks, new string('1', 64));
        var other = boundary switch
        {
            "different-character-id" => fire with { VerifiedCharacterId = new string('2', 64) },
            "different-profile" => fire with { ProfileId = new string('b', 32), School = "Life" },
            "different-generation" => fire with { Generation = 2 },
            _ => fire
        };
        string target = boundary == "different-client" ? "other-client" : "saved-luke";
        async Task<string> Action()
        {
            var decision = await router.DispatchAsync(new CapabilityRequest("progression.evaluate"));
            return W101ProgressionConductorOperation.ParseDecisionJson(Assert.IsType<string>(decision.Payload))!.ActionKind;
        }
        var formerGrounding = new GroundingSnapshot(1, 1, true, false, "Battle circle", "replay", ["combat"],
            start.Ticks, start.Ticks, false, false, null, 0, 0, 0);
        hub.PublishGrounding(formerGrounding);
        Publish(hub, """{"health.percent":1,"mana_ratio":1,"potions":3,"in_combat":true}""", wizard: fire, time: start);
        Publish(hub, "{}", time: start.AddMilliseconds(10));
        var switched = Publish(hub, "{}", target, other, start.AddMilliseconds(20));
        Assert.False(switched.ContextDomain!.InCombat);
        Assert.DoesNotContain("combat", switched.MetaTags);
        Assert.Equal(0, switched.ResourcesDomain!.Potions);
        Assert.False(hub.PublishGrounding(formerGrounding).ContextDomain!.InCombat);
        var destination = new W101ProgressionDecisionView("test", "EngageQuestMobs", JsonSerializer.SerializeToElement(new { }), "test");
        using var leg = JsonDocument.Parse(W101ProgressionConductorOperation.BuildNavigationLegRequestFromBorrow(switched, destination));
        Assert.False(leg.RootElement.GetProperty("request").GetProperty("vitals_safe").GetBoolean());
        Assert.Equal("AwaitResourceEvidence", await Action());
        // A delayed packet from the former owner and an unqualified HUD sample cannot release the wait.
        Publish(hub, """{"health_ratio":1,"mana_ratio":1,"potions":4}""", wizard: fire, time: start.AddMilliseconds(5));
        Publish(hub, """{"health_ratio":1,"mana_ratio":1,"potions":4}""", target, time: start.AddMilliseconds(25));
        Assert.Equal("AwaitResourceEvidence", await Action());
        Publish(hub, """{"health.percent":1,"mana_ratio":1}""", target, other, start.AddMilliseconds(30));
        Assert.Equal("AwaitResourceEvidence", await Action());
        Publish(hub, """{"potions":0.75}""", target, other, start.AddMilliseconds(40));
        Assert.Equal("DivertToCommonsRefill", await Action());
        hub.PublishResources(r => r with { HealthRatio = 1, Potions = 4 });
        Assert.Equal("DivertToCommonsRefill", await Action());
        Publish(hub, "{}", wizard: fire, time: start.AddMilliseconds(50));
        Assert.Equal("AwaitResourceEvidence", await Action());
        Publish(hub, """{"combat.hand_visible":true}""", wizard: fire, time: start.AddMilliseconds(60));
        Assert.Equal("ExecuteCombatTurn", await Action());
        Publish(hub, """{"in_combat":false,"health_ratio":1,"mana_ratio":1}""", wizard: fire, time: start.AddMilliseconds(70));
        Assert.Equal("EngageQuestMobs", await Action());
    }

    [Fact]
    public async Task ScheduledOwnerChangeReobservesBeforeRecoveryAndHonorsARecordedPlanningHand()
    {
        using var fixture = JsonDocument.Parse(File.ReadAllBytes(Path.Combine(AppContext.BaseDirectory,
            "TestData", "Combat", "twoface-utility-hand.json")));
        var hand = fixture.RootElement.GetProperty("hand");
        var temp = Directory.CreateTempSubdirectory("quest-owner-");
        try
        {
            var exe = Path.Combine(temp.FullName, "inert.exe");
            File.WriteAllText(exe, "offline");
            var target = new WizwalkerTarget(1, 77, 100, "WizardGraphicalClient", exe, GameExperiments.Digest(exe));
            var binding = W101QuestStep.TargetBinding(target);
            using var hub = new MaelstromDataHub();
            var when = DateTime.UtcNow.AddSeconds(-1);
            var fire = new W101WizardSubject(new string('a', 32), "Luke Skywalker", "Fire", 1, when.Ticks, new string('1', 64));
            var life = fire with { ProfileId = new string('b', 32), School = "Life", VerifiedCharacterId = new string('2', 64) };
            Publish(hub, """{"health_ratio":1,"mana_ratio":1,"potions":3}""", binding, fire, when);
            string planning = JsonSerializer.Serialize(new Dictionary<string, bool>
            {
                ["combat.hand_visible"] = hand.GetProperty("handVisible").GetBoolean(),
                ["combat.planning_visible"] = hand.GetProperty("planningVisible").GetBoolean()
            });
            var frames = new[] { "{}", planning, """{"in_combat":false,"health.percent":1}""",
                """{"mana_ratio":1}""", """{"potions":0.75}""" };
            int index = 0;
            var steps = new List<(int Frame, string Action)>();
            var waits = new List<int>();
            var runtime = new W101ProgressionRuntime(_ => true, () => 1, (_, _) => true,
                () => Publish(hub, frames[index], binding, life, when.AddMilliseconds(10 + index)),
                (_, decision, _, _) =>
                {
                    steps.Add((index++, decision.ActionKind));
                    return Task.FromResult(OperationOutcome.Completed("offline child"));
                }, () => 1000 + 10 * index, (_, _) =>
                {
                    waits.Add(index++);
                    return Task.CompletedTask;
                }, Router: new MaelstromCapabilityRouter(hub));
            await using var scheduler = new OperationScheduler(temp.FullName, Path.Combine(temp.FullName, "locks"));
            var job = W101ProgressionConductorOperation.Prepare(target, true, runtime, new W101ProgressionSessionState(),
                new W101ProgressionLimits(MaximumCycles: frames.Length));
            var receipt = await scheduler.Submit(job.Request, job.Execute).Completion;
            Assert.True(receipt.State == OperationState.Completed, receipt.Message);
            Assert.Equal(new[] { (1, "ExecuteCombatTurn"), (4, "DivertToCommonsRefill") }, steps);
            Assert.Equal(new[] { 0, 2, 3 }, waits);
        }
        finally { temp.Delete(true); }
    }
}
