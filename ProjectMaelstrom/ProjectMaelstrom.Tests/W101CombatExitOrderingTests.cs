using System.Text.Json;
using ProjectMaelstrom.Data;
using ProjectMaelstrom.Routing;
using ProjectMaelstrom.Utilities;

namespace ProjectMaelstrom.Tests;

public sealed class W101CombatExitOrderingTests
{
    private const string Quest = "Defeat Detolli the Destroyer and Collect Scorched Earth Charm in Forlorn Tayg";

    private static DataBorrow Ground(MaelstromDataHub hub, DateTime stamp, params string[] tags) =>
        hub.PublishGrounding(new GroundingSnapshot(1, 1, true, false, "Forlorn Tayg", "offline", tags,
            stamp.Ticks, stamp.Ticks, false, false, null, 0, 0, 0));

    private static DataBorrow Facts(MaelstromDataHub hub, DateTime stamp, string fields, string target = "replay")
    {
        var values = JsonSerializer.Deserialize<Dictionary<string, JsonElement>>(fields)!;
        values["quest.objective"] = JsonSerializer.SerializeToElement(Quest);
        values.TryAdd("health_ratio", JsonSerializer.SerializeToElement(1.0));
        values.TryAdd("mana_ratio", JsonSerializer.SerializeToElement(1.0));
        return hub.PublishFacts(new JobFacts("wizard101", target, stamp, values, "offline"));
    }

    private static async Task AssertCombat(MaelstromDataHub hub, bool expected)
    {
        var borrow = hub.Borrow();
        Assert.Equal(expected, borrow.ContextDomain!.InCombat);
        Assert.Equal(expected, W101LiveProgressionBindings.ProjectNavigationPose(null, borrow).InCombat);
        var router = new MaelstromCapabilityRouter(hub);
        var proposal = await router.DispatchAsync(new CapabilityRequest("progression.evaluate"));
        var decision = W101ProgressionConductorOperation.ParseDecisionJson(Assert.IsType<string>(proposal.Payload));
        Assert.Equal(expected ? "ExecuteCombatTurn" : "EngageQuestMobs", decision!.ActionKind);
    }

    [Theory]
    [InlineData("combat")]
    [InlineData("IN_COMBAT")]
    public async Task ConfirmedExitSupersedesTagsAndDelayedHands(string tag)
    {
        using var hub = new MaelstromDataHub(seedDefaultW101Packs: false);
        var time = DateTime.UtcNow.AddSeconds(-1);
        Ground(hub, time, tag, "dungeon");
        Facts(hub, time, """{"combat.hand_visible":true}""");
        Facts(hub, time.AddMilliseconds(5), """{"in_combat":false}""");
        Assert.Contains("dungeon", hub.Borrow().MetaTags);
        Assert.DoesNotContain(tag, hub.Borrow().MetaTags);
        await AssertCombat(hub, false);
        foreach (int delta in new[] { 3, 5 })
        {
            Ground(hub, time.AddMilliseconds(delta), tag, "dungeon");
            Facts(hub, time.AddMilliseconds(delta), """{"combat.planning_visible":true}""");
            await AssertCombat(hub, false);
        }
        Facts(hub, time.AddMilliseconds(6), "{}");
        await AssertCombat(hub, false);
        Facts(hub, time.AddMilliseconds(7), """{"combat.planning_visible":true}""");
        Facts(hub, time.AddMilliseconds(5), """{"combat.in_combat":false}""");
        await AssertCombat(hub, true);
    }

    [Fact]
    public async Task UntaggedGroundingAndHiddenPanelsPreserveAnObservedDuel()
    {
        using var hub = new MaelstromDataHub(seedDefaultW101Packs: false);
        var time = DateTime.UtcNow.AddSeconds(-1);
        Facts(hub, time, """{"combat.planning_visible":true}""");
        Ground(hub, time.AddMilliseconds(1), "location:Forlorn Tayg");
        Facts(hub, time.AddMilliseconds(2), """{"combat.hand_visible":false,"combat.planning_visible":false}""");
        await AssertCombat(hub, true);
        Facts(hub, time.AddMilliseconds(3), """{"combat.in_combat":false}""");
        await AssertCombat(hub, false);
    }

    [Fact]
    public void FirstBoundObservationCannotCarryOverToADifferentClient()
    {
        using var hub = new MaelstromDataHub(seedDefaultW101Packs: false);
        var first = new WizwalkerTarget(1, 1, 100, "WizardGraphicalClient", "unused", "offline");
        var second = first with { ProcessId = 2 };
        var time = DateTime.UtcNow.AddSeconds(-1);
        Assert.True(hub.PublishCombatObservation(first, time.Ticks, true).InCombat);
        Assert.True(Facts(hub, time.AddTicks(-1), "{}", W101QuestStep.TargetBinding(second)).InCombat);
        Assert.True(hub.PublishCombatObservation(second, time.AddTicks(1).Ticks, false).InCombat);
        Assert.False(Facts(hub, time.AddTicks(2), "{}", W101QuestStep.TargetBinding(second)).InCombat);
        Assert.False(hub.PublishCombatObservation(first, time.AddTicks(3).Ticks, true).InCombat);
    }

    [Fact]
    public async Task ScheduledQuestWaitsForJournalAfterExitEvenIfTheOldHandArrivesLate()
    {
        var directory = Directory.CreateTempSubdirectory();
        try
        {
            var exe = Path.Combine(directory.FullName, "inert.exe");
            File.WriteAllText(exe, "offline");
            var target = new WizwalkerTarget(1, 77, 100, "WizardGraphicalClient", exe, GameExperiments.Digest(exe));
            string binding = W101QuestStep.TargetBinding(target);
            var time = DateTime.UtcNow.AddMilliseconds(-500);
            using var hub = new MaelstromDataHub();
            var session = new W101ProgressionSessionState();
            var steps = new List<string>();
            var waits = new List<int>();
            int frame = 0;
            const string talk = "Talk To Penny in Unicorn Way";
            DataBorrow Read()
            {
                if (frame == 0)
                    return Facts(hub, time, """{"combat.planning_visible":true,"combat.hand_visible":true}""", binding);
                if (frame == 1)
                {
                    Ground(hub, time, "combat", "dungeon");
                    return Facts(hub, time, """{"combat.planning_visible":true,"combat.hand_visible":true}""", binding);
                }
                var objective = frame == 2 ? Quest : talk;
                return hub.PublishFacts(new JobFacts("wizard101", binding, time.AddMilliseconds(frame),
                    new Dictionary<string, JsonElement> { ["quest.objective"] = JsonSerializer.SerializeToElement(objective) }, "offline"));
            }
            var runtime = new W101ProgressionRuntime(_ => true, () => 1, (_, _) => true, Read,
                (_, decision, state, _) =>
                {
                    steps.Add(decision.ActionKind);
                    if (decision.ActionKind == "ExecuteCombatTurn")
                    {
                        Assert.Equal(0, frame);
                        state.ObjectiveAtBattleEnd = state.LastTrackedObjective;
                        state.BattleEndedUtcTicks = time.AddMilliseconds(1).Ticks;
                        hub.PublishCombatObservation(target, state.BattleEndedUtcTicks, false);
                    }
                    frame++;
                    return Task.FromResult(OperationOutcome.Completed("offline child"));
                }, () => 1000 + 50 * frame, (_, _) =>
                {
                    waits.Add(frame++);
                    return Task.CompletedTask;
                }, Router: new MaelstromCapabilityRouter(hub));
            await using var scheduler = new OperationScheduler(directory.FullName, Path.Combine(directory.FullName, "locks"));
            var job = W101ProgressionConductorOperation.Prepare(target, true, runtime, session, new W101ProgressionLimits(MaximumCycles: 4));
            var receipt = await scheduler.Submit(job.Request, job.Execute).Completion;
            Assert.True(receipt.State == OperationState.Completed, receipt.Message);
            Assert.Equal(new[] { "ExecuteCombatTurn", "NavigateAndInteract" }, steps);
            Assert.Equal(new[] { 1, 2 }, waits);
            Assert.Equal(talk, session.LastTrackedObjective?.RawObjective);
        }
        finally { directory.Delete(true); }
    }
}
