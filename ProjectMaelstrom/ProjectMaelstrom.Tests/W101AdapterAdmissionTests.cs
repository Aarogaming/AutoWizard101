using Xunit;
using ProjectMaelstrom.Utilities;

namespace ProjectMaelstrom.Tests;

/// <summary>Admission tests for the W101 adapter seams (IGamePerceptionProvider/IGameActionProvider):
/// observe/dispatch reject a replaced/unverified target; the seam is read-only by default (no input).
/// </summary>
public class W101AdapterAdmissionTests
{
    private static GameTargetIdentity Identity(int pid = 65432)
        => new(12345, pid, TimeSpan.TicksPerSecond, "WizardGraphicalClient",
            "C:/client/WizardGraphicalClient.exe",
            "818dbe66037bcb6913a87ab4c2b5f77b0c4fad8d2d10bed921c9fe36ef7d1114");

    private static OperationContext Ctx() => new(
        new OperationRequest("t", "t", "v1", 5, true, "x", new Dictionary<string, string>()), "/tmp/data", null);

    [Fact]
    public async Task Perception_ReadRejectsReplacedTarget()
    {
        var provider = new W101PerceptionProvider(Identity(pid: 65432), workspace: "/tmp/ws", dataRoot: "/tmp/data");
        // Fake client: a different PID is not the provider's identity → not current → must throw.
        await Assert.ThrowsAsync<InvalidOperationException>(() => provider.ReadAsync(Ctx(), default));
    }

    [Fact]
    public void Action_CanDispatchIsFalseWithoutLease()
    {
        DesktopInputActuator.CreateSimulation(out var _events);
        var provider = new W101ActionProvider(Identity(), actuator: DesktopInputActuator.CreateSimulation(out var _e2));
        Assert.False(provider.CanDispatch);
    }

    [Fact]
    public void Action_DispatchKeyRejectedWithoutLease_SentFalse()
    {
        var actuator = DesktopInputActuator.CreateSimulation(out var events);
        var provider = new W101ActionProvider(Identity(), actuator);
        Assert.False(provider.CanDispatch);
        var receipt = provider.DispatchKeyAsync(Ctx(), "W", 50, default).GetAwaiter().GetResult();
        Assert.False(receipt.Sent);
        Assert.Empty(events);
    }

    [Fact]
    public async Task W101Adapter_AttachesAndReadsThroughProviders()
    {
        var adapter = new W101Adapter(workspace: "/tmp/ws", dataRoot: "/tmp/data");
        Assert.False(adapter.Actions.CanDispatch); // no attached target / no lease yet
        var window = new GameWindow(12345, 65432, TimeSpan.TicksPerSecond, "WizardGraphicalClient", "Wizard101");
        var identity = adapter.Attach(window);
        Assert.Equal("WizardGraphicalClient", identity.ProcessName);
        var outcome = await W101AdapterOperation.RunAsync(adapter, Ctx(), default).ConfigureAwait(false);
        Assert.Equal(OperationState.Completed, outcome.State);
        Assert.StartsWith("adapter-read:w101.ui-tree", outcome.Message);
    }
}
