using System.Text.Json;
using ProjectMaelstrom.Data;
using ProjectMaelstrom.Routing;
using ProjectMaelstrom.Utilities;

namespace ProjectMaelstrom.Tests;

public sealed class W101CombatDialogueHandoffTests
{
    private const string Hunt = "Defeat Detolli the Destroyer and Collect Scorched Earth Charm in Forlorn Tayg";
    private const string Talk = "Talk To Penny in Unicorn Way";

    private static DataBorrow Snapshot(string target, DateTime time, string? objective, bool dialogue, bool combat)
    {
        var values = W101RecordedFacts.Read(JsonSerializer.SerializeToElement(new { stableQuestContext = new { objectiveText = objective } }));
        values["dialogue_open"] = JsonSerializer.SerializeToElement(dialogue);
        values["combat.hand_visible"] = JsonSerializer.SerializeToElement(combat);
        var facts = new JobFacts("wizard101", target, time, values, "replay");
        return new DataBorrow(1, 1, time.Ticks, 2000, false, true, "Forlorn Tayg", combat ? ["combat"] : [], null, facts, LatestFactsEpoch: 1);
    }

    [Theory]
    [InlineData("pre-exit")]
    [InlineData("foreign")]
    [InlineData("old-zone")]
    [InlineData("older-than-journal")]
    [InlineData("already-advanced")]
    [InlineData("loading")]
    [InlineData("future")]
    [InlineData("missing")]
    [InlineData("closed")]
    [InlineData("combat-tag")]
    [InlineData("hand")]
    [InlineData("planning")]
    [InlineData("combat-flag")]
    [InlineData("combat-alias")]
    [InlineData("fresh")]
    public void PostBattleDialogueNeedsFreshEvidenceFromThisTarget(string scenario)
    {
        var now = DateTime.UtcNow;
        var time = scenario == "future" ? now.AddTicks(1) : now.AddTicks(-5);
        var session = new W101ProgressionSessionState
        {
            BattleEndedUtcTicks = scenario == "pre-exit" ? time.Ticks : now.Ticks - 10,
            LastTrackedObjectiveUtcTicks = scenario == "older-than-journal" ? now.Ticks : 0,
            LastAdvancedDialogueObservationTicks = scenario == "already-advanced" ? time.Ticks : 0,
        };
        var borrow = Snapshot(scenario == "foreign" ? "other" : "luke", time, Hunt, scenario != "closed", false);
        var values = new Dictionary<string, JsonElement>(borrow.LatestFacts!.Values);
        switch (scenario)
        {
            case "old-zone": borrow = borrow with { TransitionEpoch = 2 }; break;
            case "loading": borrow = borrow with { Loading = true }; break;
            case "missing": values.Remove("dialogue_open"); break;
            case "combat-tag": borrow = borrow with { MetaTags = ["combat"] }; break;
            case "hand": values["combat.hand_visible"] = JsonSerializer.SerializeToElement(true); break;
            case "planning": values["combat.planning_visible"] = JsonSerializer.SerializeToElement(true); break;
            case "combat-flag": values["in_combat"] = JsonSerializer.SerializeToElement(true); break;
            case "combat-alias": values["combat.in_combat"] = JsonSerializer.SerializeToElement(true); break;
        }
        borrow = borrow with { LatestFacts = borrow.LatestFacts with { Values = values } };
        Assert.Equal(scenario == "fresh" ? null : "awaiting-fresh-post-battle-dialogue",
            W101ProgressionConductorOperation.CheckBattleCredit(session, borrow, "luke", "AdvanceDialogue", now.Ticks));
        Assert.Null(session.LastTrackedObjective);
    }

    [Theory]
    [InlineData(false)]
    [InlineData(true)]
    public async Task SchedulerRunsBattleThenReobservesBeforeEachDialogueKey(bool combatAppearsBeforeKey)
    {
        var temp = Directory.CreateTempSubdirectory("battle-dialogue-");
        try
        {
            var exe = Path.Combine(temp.FullName, "inert.exe");
            File.WriteAllText(exe, "offline test");
            var target = new WizwalkerTarget(1, 77, 100, "WizardGraphicalClient", exe, GameExperiments.Digest(exe));
            var binding = W101QuestStep.TargetBinding(target);
            using var hub = new MaelstromDataHub();
            var session = new W101ProgressionSessionState();
            var actions = new List<string>();
            int step = 0, pulses = 0;
            DateTime pageTime = default;
            bool inDialogueChild = false;
            DataBorrow Read()
            {
                var time = step switch
                {
                    1 => new DateTime(session.BattleEndedUtcTicks, DateTimeKind.Utc),
                    3 => pageTime,
                    _ => DateTime.UtcNow,
                };
                return Snapshot(step == 2 ? "other" : binding, time, step < 5 ? Hunt : Talk, step < 4,
                    step == 0 || step == 4 || (step == 3 && inDialogueChild && combatAppearsBeforeKey));
            }
            var bindings = new W101ProgressionStepBindings(target, _ => true, () => 1, (_, _) => true, Read,
                () => throw new InvalidOperationException(), (_, key, ready, _) =>
                {
                    Assert.True(ready());
                    Assert.Equal("SPACE", key);
                    Assert.Equal(3, step);
                    pulses++;
                    return Task.FromResult(new RoutineReceipt("replay", key, 1000, true, true));
                }, (_, _, _, _) => throw new InvalidOperationException(), (_, _, _, _, _) => throw new InvalidOperationException(),
                () => 1000, (_, _) => Task.CompletedTask);
            var runtime = W101ProgressionStepDispatcher.CreateRuntime(bindings) with
            {
                Router = new MaelstromCapabilityRouter(hub),
                ExecuteStep = async (context, decision, state, token) =>
                {
                    actions.Add(decision.ActionKind);
                    switch (decision.ActionKind)
                    {
                        case "ExecuteCombatTurn":
                            Assert.True(step == 0 || (step == 4 && combatAppearsBeforeKey));
                            state.ObjectiveAtBattleEnd = state.LastTrackedObjective;
                            state.BattleEndedUtcTicks = DateTime.UtcNow.Ticks;
                            step = step == 0 ? 1 : 5;
                            break;
                        case "AdvanceDialogue":
                            Assert.Equal(3, step);
                            inDialogueChild = true;
                            var result = await W101ProgressionStepDispatcher.ExecuteStepAsync(context, decision, state, bindings, token);
                            Assert.Equal(OperationState.Completed, result.State);
                            Assert.Equal($"dialogue-yielded-after-{pulses}-pulses", result.Message);
                            step = combatAppearsBeforeKey ? 4 : 5;
                            break;
                        case "NavigateAndInteract":
                            Assert.Equal(5, step);
                            Assert.Equal("Penny", decision.ActionPayload.GetProperty("target").GetString());
                            break;
                        default: throw new InvalidOperationException(decision.ActionKind);
                    }
                    return OperationOutcome.Completed("offline child");
                },
                Delay = (_, _) =>
                {
                    Assert.InRange(step, 1, 2);
                    step++;
                    if (step == 3) pageTime = DateTime.UtcNow;
                    return Task.CompletedTask;
                },
            };
            await using var scheduler = new OperationScheduler(temp.FullName, Path.Combine(temp.FullName, "locks"));
            var job = W101ProgressionConductorOperation.Prepare(target, true, runtime, session,
                new W101ProgressionLimits(MaximumCycles: combatAppearsBeforeKey ? 6 : 5));
            var receipt = await scheduler.Submit(job.Request, job.Execute).Completion;
            Assert.True(receipt.State == OperationState.Completed, receipt.Message);
            var expected = new List<string> { "ExecuteCombatTurn", "AdvanceDialogue" };
            if (combatAppearsBeforeKey) expected.Add("ExecuteCombatTurn");
            expected.Add("NavigateAndInteract");
            Assert.Equal(expected, actions);
            Assert.Equal(combatAppearsBeforeKey ? 0 : 1, pulses);
            Assert.Equal(W101QuestIntentAction.Talk, session.LastTrackedObjective!.Action);
        }
        finally
        {
            temp.Delete(true);
        }
    }
}
