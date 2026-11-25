using Xunit;
using ProjectMaelstrom.Utilities;

namespace ProjectMaelstrom.Tests;

/// <summary>G10 scheduler-binding tests: W101PackAdapterOperation.Submit runs an adapter
/// (observe → bound pack dispatch) through a shared OperationScheduler with durable receipts.
/// Offline: a stub perception provider + the real W101 action guard (no lease → Sent=false).
/// </summary>
public class W101PackAdapterOperationTests
{
    private static GameTargetIdentity Identity()
        => new(12345, 65432, TimeSpan.TicksPerSecond, "WizardGraphicalClient",
            "C:/client/WizardGraphicalClient.exe",
            "818dbe66037bcb6913a87ab4c2b5f77b0c4fad8d2d10bed921c9fe36ef7d1114");

    private sealed class StubPerception : IGamePerceptionProvider
    {
        public GameTargetIdentity Identity { get; } = Identity();
        public Task<GamePerceptionResult> ReadAsync(OperationContext context, CancellationToken cancellation)
            => Task.FromResult(new GamePerceptionResult("stub",
                new Dictionary<string, string> { ["health"] = "100", ["mana"] = "50" }));
    }

    private sealed class StubAdapter : IGameAdapter
    {
        public IGameIdentityProvider Identity { get; } = new W101IdentityProvider();
        public IGameKnowledgeProvider Knowledge { get; } = new W101KnowledgeProvider();
        public IGamePerceptionProvider Perception { get; } = new StubPerception();
        public IGameActionProvider Actions { get; } =
            new W101ActionProvider(Identity(), DesktopInputActuator.CreateSimulation(out var _events));
    }

    private static W101PackActionBinder Binder(StubAdapter adapter)
    {
        var binder = new W101PackActionBinder(adapter.Actions);
        binder.Bind([("walk", "W", 50)]);
        return binder;
    }

    [Fact]
    public async Task Submit_CompletesThroughSharedScheduler_WithReceiptAndHistory()
    {
        var root = Path.Combine(Path.GetTempPath(), "maelstrom-pack-adapter-" + Guid.NewGuid().ToString("N"));
        try
        {
            var adapter = new StubAdapter();
            await using var scheduler = new OperationScheduler(root);
            var ticket = W101PackAdapterOperation.Submit(scheduler, adapter, Binder(adapter));
            var receipt = await ticket.Completion;
            Assert.Equal(OperationState.Completed, receipt.State);
            Assert.Equal(W101PackAdapterOperation.Id, receipt.Request.Operation);
            Assert.Contains("adapter-read:stub facts=2", receipt.Message);
            Assert.Contains("dispatched=False", receipt.Message); // no lease admitted offline
            Assert.Contains(OperationScheduler.History(root), r => r.Request.Id == ticket.Request.Id);
        }
        finally { Directory.Delete(root, true); }
    }

    [Fact]
    public async Task Submit_QueuedRunCancelledBeforeStart_ReportsCancelled()
    {
        var root = Path.Combine(Path.GetTempPath(), "maelstrom-pack-adapter-" + Guid.NewGuid().ToString("N"));
        try
        {
            await using var scheduler = new OperationScheduler(root);
            var started = new TaskCompletionSource(TaskCreationOptions.RunContinuationsAsynchronously);
            var gate = new TaskCompletionSource(TaskCreationOptions.RunContinuationsAsynchronously);
            var blocking = scheduler.Submit(
                new OperationRequest(Guid.NewGuid().ToString("N"), "test.block", "v1", 30, false, "t", new Dictionary<string, string>()),
                async (_, token) =>
                {
                    started.TrySetResult();
                    await gate.Task.WaitAsync(token);
                    return OperationOutcome.Completed("blocking job finished");
                });
            await started.Task;
            var adapter = new StubAdapter();
            var ticket = W101PackAdapterOperation.Submit(scheduler, adapter, Binder(adapter));
            Assert.True(scheduler.Cancel(ticket.Request.Id));
            var receipt = await ticket.Completion;
            Assert.Equal(OperationState.Cancelled, receipt.State);
            gate.TrySetResult();
            Assert.Equal(OperationState.Completed, (await blocking.Completion).State);
        }
        finally { Directory.Delete(root, true); }
    }

    [Fact]
    public async Task Submit_EmptyBinder_ObservesWithoutDispatch()
    {
        var root = Path.Combine(Path.GetTempPath(), "maelstrom-pack-adapter-" + Guid.NewGuid().ToString("N"));
        try
        {
            var adapter = new StubAdapter();
            await using var scheduler = new OperationScheduler(root);
            var ticket = W101PackAdapterOperation.Submit(scheduler, adapter, new W101PackActionBinder(adapter.Actions));
            var receipt = await ticket.Completion;
            Assert.Equal(OperationState.Completed, receipt.State);
            Assert.Contains("adapter-read:stub facts=2", receipt.Message);
            Assert.EndsWith("dispatched=", receipt.Message);
        }
        finally { Directory.Delete(root, true); }
    }

    [Fact]
    public void Bind_PopulatesBoundForTheSchedulerOperation()
    {
        var binder = new W101PackActionBinder(new W101ActionProvider(Identity(), DesktopInputActuator.CreateSimulation(out var _events)));
        var bound = binder.Bind([("walk", "W", 50), ("turn", "A", 100)]);
        Assert.Equal(2, binder.Bound.Count);
        Assert.Equal(bound, binder.Bound);
    }

    [Fact]
    public async Task RunOnceAsync_CompletesOffline_WithOwnScheduler()
    {
        var root = Path.Combine(Path.GetTempPath(), "maelstrom-pack-adapter-" + Guid.NewGuid().ToString("N"));
        try
        {
            var adapter = new W101Adapter(workspace: root, dataRoot: root);
            var binder = new W101PackActionBinder(new W101ActionProvider(Identity(), DesktopInputActuator.CreateSimulation(out var _events)));
            binder.Bind([("walk", "W", 50)]);
            // No attached target offline: perception refuses, the scheduler records a terminal Failed receipt.
            var receipt = await W101PackAdapterOperation.RunOnceAsync(adapter, binder, root, default);
            Assert.Equal(OperationState.Failed, receipt.State);
            Assert.Contains("no attached target", receipt.Message);
        }
        finally { Directory.Delete(root, true); }
    }
}