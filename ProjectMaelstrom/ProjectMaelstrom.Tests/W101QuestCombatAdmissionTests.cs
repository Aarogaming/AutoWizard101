using System.Text.Json;
using ProjectMaelstrom.Data;
using ProjectMaelstrom.Utilities;

namespace ProjectMaelstrom.Tests;

public class W101QuestCombatAdmissionTests
{
    [Theory]
    [InlineData("unknown-sigil", 0, "sigil-entry-binding-unavailable:Mount Olympus")]
    [InlineData("unrelated-prompt", 0, "sigil-entrance-prompt-unverified")]
    [InlineData("interrupted-approach", 0, "interrupted-by-combat-keys-released")]
    [InlineData("rejected-interaction", 1, "sigil-entrance-interaction-rejected")]
    [InlineData("wrong-landing", 1, "sigil-unexpected-landing:AQUILA_INTERIOR_ANNEX")]
    [InlineData("stale-landing", 1, "sigil-instance-entry-timeout:Mount Olympus")]
    [InlineData("unchanged-epoch", 1, "sigil-instance-entry-timeout:Mount Olympus")]
    [InlineData("verified-landing", 1, "entered-sigil-instance:Mount Olympus")]
    [InlineData("countdown-then-loading", 1, "entered-sigil-instance:Mount Olympus")]
    public async Task QuestRecordsSigilEntryOnlyAtItsVerifiedLanding(string scenario, int expectedPulses, string reason)
    {
        var directory = Directory.CreateTempSubdirectory("maelstrom-sigil-");
        try
        {
            var target = new WizwalkerTarget(1, 2, 3, "WizardGraphicalClient",
                Path.Combine(directory.FullName, "fixture.exe"), new string('a', 64));
            var pose = new W101NavigationPose("AQUILA", 200, 600, 35, 0, 10, Loading: false);
            int pulses = 0;
            int landingWaitMs = 0;
            bool approached = false;
            DataBorrow Observe() => new(1, pose.TransitionEpoch,
                (scenario == "stale-landing" && pulses > 0 ? DateTime.UtcNow.AddMinutes(-1) : DateTime.UtcNow).Ticks,
                2000, false, true, pose.Zone, [], null, null);
            var battle = new W101CombatTurnRuntime(_ => true, () => 0, (_, _) => true,
                (_, _, _, _) => throw new InvalidOperationException("Unexpected battle read"),
                (_, _) => throw new InvalidOperationException("Unexpected battle plan"),
                (_, _, _, _) => throw new InvalidOperationException("Unexpected battle action"),
                () => 0, () => DateTime.UtcNow.Ticks, (_, _) => Task.CompletedTask);
            var bindings = new W101ProgressionStepBindings(target, _ => true, () => 0, (_, _) => true, Observe, () => pose,
                (_, key, gate, _) =>
                {
                    Assert.True(gate());
                    Assert.Equal("X", key);
                    Assert.True(approached);
                    pulses++;
                    if (scenario != "countdown-then-loading") pose = pose with
                    {
                        Zone = scenario == "wrong-landing" ? "AQUILA_INTERIOR_ANNEX" : "AQUILA_INTERIOR",
                        TransitionEpoch = scenario == "unchanged-epoch" ? 10 : 11,
                        ActivePrompt = null
                    };
                    return Task.FromResult(new RoutineReceipt("fixture", key, 0, scenario != "rejected-interaction", true));
                },
                (_, _, _, _) => throw new InvalidOperationException("Unexpected click"),
                (_, _, _, _, _) =>
                {
                    if (scenario == "unknown-sigil") throw new InvalidOperationException("Moved toward an unbound sigil");
                    approached = true;
                    pose = pose with { ActivePrompt = scenario == "unrelated-prompt" ? "World Gate" : "Mount Olympus" };
                    return Task.FromResult(new W101WaypointStepResult(true, false, scenario == "interrupted-approach", true, pose));
                },
                () => 0, (ms, _) =>
                {
                    if (scenario == "countdown-then-loading" && pulses > 0)
                    {
                        landingWaitMs += ms;
                        if (landingWaitMs >= 12_000)
                            pose = pose with { Zone = "AQUILA_INTERIOR", TransitionEpoch = 11, Loading = false };
                        else if (landingWaitMs >= 10_000)
                            pose = pose with { Loading = true, ActivePrompt = null };
                    }
                    return Task.CompletedTask;
                }, CombatRuntime: battle,
                ResolveSigilEntry: (zone, name) => scenario != "unknown-sigil" && (zone, name) == ("AQUILA", "Mount Olympus")
                    ? ("AQUILA", "Mount Olympus", "AQUILA_INTERIOR") : null);
            var decision = new W101ProgressionDecisionView("quest", "EnterSigilInstance",
                JsonSerializer.SerializeToElement(new { zone = "AQUILA", target = "Mount Olympus" }), "fixture");
            var session = new W101ProgressionSessionState();
            await using var scheduler = new OperationScheduler(directory.FullName, Path.Combine(directory.FullName, "locks"));
            var request = new OperationRequest(Guid.NewGuid().ToString("N"), "quest", "1", 30, true,
                W101QuestStep.TargetBinding(target), new Dictionary<string, string>());
            var receipt = await scheduler.Submit(request, (ctx, token) =>
                W101ProgressionStepDispatcher.ExecuteStepAsync(ctx, decision, session, bindings, token)).Completion;

            Assert.Equal(reason, receipt.Message);
            Assert.Equal(expectedPulses, pulses);
            bool entered = scenario is "verified-landing" or "countdown-then-loading";
            Assert.Equal(entered, session.InDungeonInstance);
            Assert.Equal(entered ? "Mount Olympus" : null, session.ActiveDungeonName);
            if (scenario == "countdown-then-loading") Assert.Equal(12_000, landingWaitMs);
        }
        finally { directory.Delete(recursive: true); }
    }

    [Theory]
    [InlineData("EngageQuestMobs", false)]
    [InlineData("EnterSigilInstance", false)]
    [InlineData("EngageQuestMobs", true)]
    [InlineData("EnterSigilInstance", true)]
    public async Task QuestCannotApproachAFightWithoutItsBattleRunner(string action, bool inside)
    {
        using var hub = new MaelstromDataHub();
        var target = new WizwalkerTarget(1, 2, 3, "WizardGraphicalClient", "fixture", "fixture");
        var bindings = new W101ProgressionStepBindings(target, _ => true, () => 0, (_, _) => true,
            () => hub.Borrow(), () => throw new InvalidOperationException("Started navigation"),
            (_, _, _, _) => throw new InvalidOperationException("Sent a key"),
            (_, _, _, _) => throw new InvalidOperationException("Clicked"),
            (_, _, _, _, _) => throw new InvalidOperationException("Moved"),
            () => 0, (_, _) => Task.CompletedTask);
        var context = new OperationContext(new("test", "quest", "1", 60, true, "fixture", new Dictionary<string, string>()), "unused", null);
        var outcome = await W101ProgressionStepDispatcher.ExecuteStepAsync(context,
            new W101ProgressionDecisionView("quest", action, JsonSerializer.SerializeToElement(new { }), "fixture"),
            new W101ProgressionSessionState { InDungeonInstance = inside }, bindings, default);
        Assert.Equal(OperationState.Failed, outcome.State);
        Assert.Equal("combat-runtime-not-configured", outcome.Message);
    }
}
