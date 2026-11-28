using ProjectMaelstrom.Utilities;

namespace ProjectMaelstrom.Tests;

public sealed class PassiveRoutineWaitTests
{
    private static readonly RoutineBinding Visit = new("client-A", "viewport-A", "quest-and-instance-A");
    private static RoutineGraph PartyWait() => RoutineGraphs.BuiltIn("w101-wait-for-quest-party");
    private static RoutineRunner Open() => new(PartyWait(), Visit, new HashSet<string>());
    private static RoutineObservation Frame(double ms, string scene) =>
        new(ms, scene, Visit, Fresh: true, TargetReady: true, ContextVerified: true, InputOwned: false);

    [Fact]
    public void LongQueueCompletesOnlyOnFreshGroupLandingWithoutBorrowingInput()
    {
        var runner = Open();
        var observations = new[]
        {
            Frame(0, "QueueWaiting"), Frame(300000, "QueueWaiting"), Frame(3600000, "Loading"),
            Frame(3600001, "VerifiedPartyLanding") with { TargetReady = false },
            Frame(3600000, "VerifiedPartyLanding"),
            Frame(3600002, "VerifiedPartyLanding") with { ContextVerified = false },
            Frame(3600003, "VerifiedPartyLanding") with { Fresh = false },
            Frame(3600004, "SoloLanding"), Frame(3600005, "Unknown")
        };
        foreach (var observation in observations)
        {
            var status = runner.Observe(observation);
            Assert.False(status.Stopped || status.Completed || status.IsProposal);
        }
        var done = runner.Observe(Frame(3600006, "VerifiedPartyLanding"));
        Assert.True(done.Completed);
        Assert.False(done.IsProposal);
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
