using Xunit;
using ProjectMaelstrom.Utilities;

namespace ProjectMaelstrom.Tests;

/// <summary>G10 write path: request admission is write-capable and target-bound, but the run
/// dispatch is gated on the single input owner. Tests inject the gate; no lease, window or
/// game process is touched and no gameplay outcome is claimed.</summary>
public class W101PackAdapterWriteTests
{
    private static GameTargetIdentity Target()
        => new(4242, 777, 639312185970514328, "WizardGraphicalClient",
            "C:/client/WizardGraphicalClient.exe",
            "818dbe66037bcb6913a87ab4c2b5f77b0c4fad8d2d10bed921c9fe36ef7d1114");

    private static OperationContext Ctx() => new(
        new OperationRequest("t", "t", "v1", 10, true, "pid-777-start-639312185970514328",
            new Dictionary<string, string>()),
        Path.Combine(Path.GetTempPath(), "pack-write-test"), null);

    private sealed class FakeIdentity : IGameIdentityProvider
    {
        public GameTargetIdentity Resolve(GameWindow window) => Target();
        public bool IsCurrent(GameTargetIdentity identity) => true;
    }

    private sealed class FakeKnowledge : IGameKnowledgeProvider
    {
        public IReadOnlyList<JobFactDefinition> Facts => [];
    }

    private sealed class FakePerception : IGamePerceptionProvider
    {
        public GameTargetIdentity Identity { get; } = Target();
        public Task<GamePerceptionResult> ReadAsync(OperationContext context, CancellationToken cancellation)
            => Task.FromResult(new GamePerceptionResult("fake.perception",
                new Dictionary<string, string> { ["health"] = "100" }));
    }

    private sealed class FakeActions(List<string> sent, bool canDispatch) : IGameActionProvider
    {
        public bool CanDispatch { get; } = canDispatch;
        public Task<ActionReceipt> DispatchKeyAsync(OperationContext context, string key, int holdMs, CancellationToken cancellation)
        {
            sent.Add($"{key}:{holdMs}");
            return Task.FromResult(new ActionReceipt(key, 1, "fake.dispatch", true));
        }
        public Task<ActionReceipt> DispatchClickAsync(OperationContext context, int x, int y, CancellationToken cancellation)
            => throw new NotSupportedException();
    }

    private sealed class FakeAdapter(List<string> sent, bool canDispatch) : IGameAdapter
    {
        public IGameIdentityProvider Identity { get; } = new FakeIdentity();
        public IGameKnowledgeProvider Knowledge { get; } = new FakeKnowledge();
        public IGamePerceptionProvider Perception { get; } = new FakePerception();
        public IGameActionProvider Actions { get; } = new FakeActions(sent, canDispatch);
    }

    [Fact]
    public void PrepareWrite_IsTargetBoundAndWriteCapable()
    {
        var request = W101PackAdapterOperation.PrepareWrite(Target(), 15);
        Assert.True(request.WritesGame);
        Assert.False(request.DelegatedInput);
        Assert.Equal("pid-777-start-639312185970514328", request.Target);
        Assert.Equal(15, request.TimeoutSeconds);
        Assert.Contains(".write", request.Operation);
    }

    [Fact]
    public void PrepareWrite_RejectsUnverifiedTarget()
    {
        Assert.Throws<InvalidDataException>(() => W101PackAdapterOperation.PrepareWrite(
            new GameTargetIdentity(1, 0, 0, "x", "x", new string('a', 64))));
    }

    [Fact]
    public async Task RunWrite_WithoutAdmittedOwner_FailsWithoutDispatch()
    {
        var sent = new List<string>();
        var adapter = new FakeAdapter(sent, canDispatch: false);
        var binder = new W101PackActionBinder(adapter.Actions);
        binder.Bind([("walk", "W", 50)]);
        var outcome = await W101PackAdapterOperation.RunWriteAsync(adapter, binder, Ctx(), default, gate: () => false);
        Assert.Equal(OperationState.Failed, outcome.State);
        Assert.Contains("write-capability-not-admitted", outcome.Message);
        Assert.Empty(sent);
    }

    [Fact]
    public async Task RunWrite_WithGate_ProducesDispatchReceipt()
    {
        var sent = new List<string>();
        var adapter = new FakeAdapter(sent, canDispatch: true);
        var binder = new W101PackActionBinder(adapter.Actions);
        binder.Bind([("walk", "W", 50)]);
        var outcome = await W101PackAdapterOperation.RunWriteAsync(adapter, binder, Ctx(), default, gate: () => true);
        Assert.Equal(OperationState.Completed, outcome.State);
        Assert.Contains("dispatched=True", outcome.Message);
        Assert.Contains("source=fake.dispatch", outcome.Message);
        Assert.Equal(["W:50"], sent);
    }

    [Fact]
    public async Task RunWrite_WithNoBoundAction_CompletesWithoutDispatch()
    {
        var sent = new List<string>();
        var adapter = new FakeAdapter(sent, canDispatch: true);
        var binder = new W101PackActionBinder(adapter.Actions);
        var outcome = await W101PackAdapterOperation.RunWriteAsync(adapter, binder, Ctx(), default, gate: () => true);
        Assert.Equal(OperationState.Completed, outcome.State);
        Assert.Contains("no-bound-action", outcome.Message);
        Assert.Empty(sent);
    }
}
