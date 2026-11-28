using System.Text.Json;
using ProjectMaelstrom.Data;
using ProjectMaelstrom.Routing;
using ProjectMaelstrom.Utilities;

namespace ProjectMaelstrom.Tests;

public sealed class W101RescueObjectiveTests
{
    private const string Rescue = "Rescue Firebrand Orb in Dragonsage Hall";

    private static Dictionary<string, JsonElement> Journal(string? objective) =>
        W101RecordedFacts.Read(JsonSerializer.SerializeToElement(new { stableQuestContext = new { objectiveText = objective } }));

    [Theory]
    [InlineData(Rescue, "Firebrand Orb", "Dragonsage Hall")]
    [InlineData("Rescue Tower Warden in Unicorn Way", "Tower Warden", "Unicorn Way")]
    [InlineData("Survey Speaker and Tower in Firecat Alley", "", "")]
    public async Task DataServiceKeepsTheUnresolvedObjectiveAvailableForObservation(string objective, string target, string area)
    {
        var values = Journal(objective);
        if (target.Length > 0)
        {
            Assert.Equal("Rescue", values["quest.action"].GetString());
            var parsed = W101QuestIntent.Parse(objective);
            Assert.Null(parsed.ExecutionKey);
            Assert.Null(QuestExecutionEngine.ResolveQuestStep("BASTION", parsed).ImmediateAction);
        }
        using var hub = new MaelstromDataHub();
        var borrow = hub.PublishFacts(new JobFacts("wizard101", "recording", DateTime.UtcNow, values, "replay"));
        using var request = JsonDocument.Parse(W101ProgressionConductorOperation.BuildProgressionRequestFromBorrow(borrow));
        var quest = request.RootElement.GetProperty("context").GetProperty("active_quest");
        Assert.Equal(objective, quest.GetProperty("quest_title").GetString());
        Assert.Equal(target, quest.GetProperty("target_entity_or_landmark").GetString());
        Assert.Equal(area, quest.GetProperty("target_zone").GetString());
        var response = await new MaelstromCapabilityRouter(hub).DispatchAsync(new CapabilityRequest("progression.evaluate"));
        Assert.True(response.Executed, response.Reason);
        Assert.Equal("AwaitQuestEvidence", W101ProgressionConductorOperation.ParseDecisionJson(Assert.IsType<string>(response.Payload))?.ActionKind);
    }

    [Theory]
    [InlineData(false)]
    [InlineData(true)]
    public async Task SchedulerWaitsThroughMissingAndForeignJournalReadsAndResumesOnFreshObjective(bool freshObjective)
    {
        var temp = Directory.CreateTempSubdirectory("quest-rescue-");
        try
        {
            string exe = Path.Combine(temp.FullName, "inert.exe");
            File.WriteAllText(exe, "offline test");
            var target = new WizwalkerTarget(123, 77, 100, "WizardGraphicalClient", exe, GameExperiments.Digest(exe));
            string binding = W101QuestStep.TargetBinding(target);
            using var hub = new MaelstromDataHub();
            const string next = "Talk To Penny in Unicorn Way";
            int polls = 0;
            int dispatches = 0;
            DateTime rescueTime = DateTime.UtcNow;
            DataBorrow Read()
            {
                var text = polls == 0 ? Rescue : polls == 1 || dispatches > 0 ? null : next;
                var time = polls == 3 ? rescueTime.AddTicks(-1) : DateTime.UtcNow;
                string owner = polls == 2 ? "other-wizard" : binding;
                if (polls == 0) rescueTime = time;
                var facts = new JobFacts("wizard101", owner, time, Journal(text), "replay");
                return new DataBorrow(1, 1, time.Ticks, 2000, false, true, "Bastion", [], null, facts, LatestFactsEpoch: 1);
            }
            var runtime = new W101ProgressionRuntime(_ => true, () => 1, (_, _) => true, Read,
                (_, decision, _, _) =>
                {
                    Assert.True(freshObjective);
                    Assert.Equal(4, polls);
                    Assert.Equal("NavigateAndInteract", decision.ActionKind);
                    Assert.Equal("Penny", decision.ActionPayload.GetProperty("target").GetString());
                    dispatches++;
                    return Task.FromResult(OperationOutcome.Completed("offline-step"));
                },
                () => 1000 + polls * 50, (_, _) => { polls++; return Task.CompletedTask; }, Router: new MaelstromCapabilityRouter(hub));
            await using var scheduler = new OperationScheduler(temp.FullName, Path.Combine(temp.FullName, "locks"));
            var job = W101ProgressionConductorOperation.Prepare(target, true, runtime, limits: new W101ProgressionLimits(MaximumCycles: freshObjective ? 6 : 4));
            var receipt = await scheduler.Submit(job.Request, job.Execute).Completion;
            Assert.Equal(freshObjective ? OperationState.Completed : OperationState.Interrupted, receipt.State);
            Assert.Equal(freshObjective ? "progression-idle-await-quest" : "awaiting-quest-interaction-evidence", receipt.Message);
            Assert.Equal(freshObjective ? 1 : 0, dispatches);
        }
        finally
        {
            temp.Delete(true);
        }
    }
}
