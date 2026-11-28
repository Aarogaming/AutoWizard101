using System.Text.Json;
using ProjectMaelstrom.Utilities;

namespace ProjectMaelstrom.Tests;

public sealed class PassiveRoutineWaitTests
{
    private static readonly RoutineBinding Visit = new("client-A", "viewport-A", "quest-and-instance-A");
    private static RoutineGraph PartyWait() => RoutineGraphs.BuiltIn("w101-wait-for-quest-party");
    private static RoutineRunner Open() => new(PartyWait(), Visit, new HashSet<string>());
    private static RoutineObservation Frame(double ms, string scene) =>
        new(ms, scene, Visit, Fresh: true, TargetReady: true, ContextVerified: true, InputOwned: false);

    private sealed record WaitStep(RoutineObservation Frame, string Reason);

    [Fact]
    public void LongQueueCompletesOnlyOnFreshGroupLandingWithoutBorrowingInput()
    {
        var path = Path.Combine(AppContext.BaseDirectory, "TestData", "TeamUp", "passive-wait.json");
        var steps = JsonSerializer.Deserialize<WaitStep[]>(File.ReadAllText(path), RoutineGraphs.Json)!;
        var runner = Open();
        Assert.Equal(10, steps.Length);
        for (int i = 0; i < steps.Length; i++)
        {
            var step = steps[i];
            Assert.False(step.Frame.InputOwned);
            var decision = runner.Observe(step.Frame);
            Assert.Equal(step.Reason, decision.Reason);
            Assert.Equal(i == steps.Length - 1, decision.Completed);
            Assert.False(decision.Stopped || decision.IsProposal);
        }
        Assert.True(runner.Status.Completed);
    }

    [Theory]
    [InlineData("cancel")]
    [InlineData("takeover")]
    [InlineData("changed-context")]
    public void LaterLandingCannotReviveAnInterruptedWatch(string interruption)
    {
        var runner = Open();
        runner.Observe(Frame(0, "QueueWaiting"));
        var frame = Frame(1, "VerifiedPartyLanding");
        frame = interruption switch
        {
            "cancel" => frame with { Cancelled = true },
            "takeover" => frame with { UserActive = true },
            _ => frame with { Binding = Visit with { ContextId = "other-quest" } }
        };
        Assert.True(runner.Observe(frame).Stopped);
        Assert.True(runner.Observe(Frame(2, "VerifiedPartyLanding")).Stopped);
    }

    [Fact]
    public void UnboundedWaitCannotBeUsedInAnActionGraph()
    {
        var watch = PartyWait();
        var edge = new RoutineEdge("start", "QueueWaiting", "press-x", ["VerifiedPartyLanding"], watch.StartNode, 1000);
        var node = watch.Nodes[0] with { Edges = [edge] };
        Assert.Throws<InvalidDataException>(() => RoutineGraphs.Validate(watch with { Nodes = [node] }));
        Assert.Throws<InvalidDataException>(() => RoutineGraphs.Validate(watch with { MaxActions = 1 }));
        Assert.Throws<InvalidDataException>(() => RoutineGraphs.Validate(watch with { ObservationOnly = false }));
        var bounded = watch with { ObservationOnly = false, TimeoutMs = 300000, MaxActions = 1 };
        var runner = new RoutineRunner(bounded, Visit, new HashSet<string>());
        runner.Observe(Frame(0, "QueueWaiting") with { InputOwned = true });
        Assert.Equal("routine-deadline-exceeded",
            runner.Observe(Frame(300000, "VerifiedPartyLanding") with { InputOwned = true }).Reason);
    }
}
