using System.Text.Json;
using ProjectMaelstrom.Data;
using ProjectMaelstrom.Routing;
using ProjectMaelstrom.Utilities;

namespace ProjectMaelstrom.Tests;

public sealed class W101SecondEncounterJournalTests
{
    private const string Rescue = "Rescue Firebrand Orb in Dragonsage Hall";
    private const string Charm = "Defeat Detolli the Destroyer and Collect Scorched Earth Charm in Forlorn Tayg";
    private const string Talk = "Talk To Penny in Unicorn Way";

    private static JobFacts Facts(string target, DateTime time, string? objective, bool duel, bool hand, bool planning)
    {
        var values = W101RecordedFacts.Read(JsonSerializer.SerializeToElement(new { stableQuestContext = new { objectiveText = objective } }));
        values["in_combat"] = JsonSerializer.SerializeToElement(duel);
        values["combat.hand_visible"] = JsonSerializer.SerializeToElement(hand);
        values["combat.planning_visible"] = JsonSerializer.SerializeToElement(planning);
        return new JobFacts("wizard101", target, time, values, "offline");
    }

    [Theory]
    [InlineData(Charm)]
    [InlineData(null)]
    public async Task SecondFightKeepsItsOwnJournalUntilNewCreditAppears(string? postVictoryObjective)
    {
        using var recording = JsonDocument.Parse(File.ReadAllBytes(Path.Combine(AppContext.BaseDirectory,
            "TestData", "Combat", "twoface-utility-hand.json")));
        var saved = recording.RootElement.GetProperty("hand");
        var temp = Directory.CreateTempSubdirectory("second-encounter-");
        try
        {
            var exe = Path.Combine(temp.FullName, "inert.exe");
            File.WriteAllText(exe, "offline test");
            var target = new WizwalkerTarget(1, 77, 100, "WizardGraphicalClient", exe, GameExperiments.Digest(exe));
            string binding = W101QuestStep.TargetBinding(target);
            using var hub = new MaelstromDataHub();
            var session = new W101ProgressionSessionState { LastTrackedObjective = W101QuestIntent.Parse(Rescue) };
            session.LastTrackedObjectiveUtcTicks = DateTime.UtcNow.AddSeconds(-2).Ticks;
            session.BattleEndedUtcTicks = DateTime.UtcNow.AddSeconds(-1).Ticks;
            session.ObjectiveAtBattleEnd = session.LastTrackedObjective;
            var steps = new List<string>();
            var waits = new List<int>();
            int frame = 0;
            DataBorrow Read()
            {
                string? objective = frame switch { 0 or 1 => Charm, 2 => postVictoryObjective, _ => Talk };
                return hub.PublishFacts(Facts(binding, DateTime.UtcNow, objective, duel: frame <= 1,
                    hand: frame == 1 && saved.GetProperty("handVisible").GetBoolean(),
                    planning: frame == 1 && saved.GetProperty("planningVisible").GetBoolean()));
            }
            var runtime = new W101ProgressionRuntime(_ => true, () => 1, (_, _) => true, Read,
                (_, decision, state, _) =>
                {
                    steps.Add(decision.ActionKind);
                    if (decision.ActionKind == "ExecuteCombatTurn")
                    {
                        Assert.Equal(1, frame);
                        state.ObjectiveAtBattleEnd = state.LastTrackedObjective;
                        state.BattleEndedUtcTicks = DateTime.UtcNow.Ticks;
                    }
                    frame++;
                    return Task.FromResult(OperationOutcome.Completed("offline child"));
                }, () => 1000 + 50 * frame, (_, _) =>
                {
                    waits.Add(frame++);
                    return Task.CompletedTask;
                }, Router: new MaelstromCapabilityRouter(hub));
            await using var scheduler = new OperationScheduler(temp.FullName, Path.Combine(temp.FullName, "locks"));
            var job = W101ProgressionConductorOperation.Prepare(target, true, runtime, session, new W101ProgressionLimits(MaximumCycles: 4));
            var receipt = await scheduler.Submit(job.Request, job.Execute).Completion;
            Assert.True(receipt.State == OperationState.Completed, receipt.Message);
            Assert.Equal(new[] { "ExecuteCombatTurn", "NavigateAndInteract" }, steps);
            Assert.Equal(new[] { 0, 2 }, waits);
            Assert.Equal(Charm, session.ObjectiveAtBattleEnd?.RawObjective);
            Assert.Equal(Talk, session.LastTrackedObjective?.RawObjective);
        }
        finally { temp.Delete(true); }
    }

    [Theory]
    [InlineData("older-hand", false, 2)]
    [InlineData("new-count", true, 3)]
    [InlineData("new-same-count", true, 2)]
    [InlineData("missing-journal", true, 2)]
    [InlineData("regressing-count", true, 2)]
    [InlineData("missing-count", true, 2)]
    [InlineData("changed-total", true, 2)]
    public void PlanningHandAndQuestCountAreEvaluatedIndependently(string scenario, bool admit, int expectedCount)
    {
        var now = DateTime.UtcNow;
        var last = now.AddMilliseconds(-10);
        var current = W101QuestIntent.Parse(Charm + " (2 of 4)");
        var session = new W101ProgressionSessionState
        {
            BattleEndedUtcTicks = last.AddMilliseconds(-10).Ticks,
            LastTrackedObjective = current,
            LastTrackedObjectiveUtcTicks = last.Ticks,
            ObjectiveAtBattleEnd = current,
        };
        var time = scenario == "older-hand" ? last.AddTicks(-1) : now;
        string? text = scenario switch
        {
            "missing-journal" => null,
            "regressing-count" => Charm + " (1 of 4)",
            "missing-count" => Charm,
            "changed-total" => Charm + " (2 of 5)",
            "new-count" => Charm + " (3 of 4)",
            _ => current.RawObjective,
        };
        var facts = Facts("recording", time, text, true, true, true);
        var borrow = new DataBorrow(1, 1, time.Ticks, 2000, false, true, null, ["combat"], null, facts, LatestFactsEpoch: 1);
        var waiting = W101ProgressionConductorOperation.CheckBattleCredit(session, borrow, "recording", "ExecuteCombatTurn", now.Ticks);
        Assert.Equal(admit, waiting is null);
        Assert.Equal(expectedCount, session.LastTrackedObjective?.CurrentCount);
        Assert.Equal(4, session.LastTrackedObjective?.RequiredCount);
        Assert.Equal(scenario is "new-count" or "new-same-count" ? now.Ticks : last.Ticks, session.LastTrackedObjectiveUtcTicks);
    }
}
