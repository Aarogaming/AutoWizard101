using ProjectMaelstrom.Utilities;
using Xunit;

namespace ProjectMaelstrom.Tests;

internal sealed class FakeIdentityProvider : IGameIdentityProvider
{
    private readonly string _hash;
    internal FakeIdentityProvider(string hash) => _hash = hash;
    public GameTargetIdentity Resolve(GameWindow window) =>
        new(window.Handle, window.ProcessId, window.StartedUtcTicks, window.ProcessName, "C:/fake.exe", _hash);
    public bool IsCurrent(GameTargetIdentity identity) => true;
}

public class W101CheckHashCommandTests
{
    private static GameWindow Window(int pid = 1) =>
        new(1000 + pid, pid, 1, "WizardGraphicalClient", "Wizard101");

    [Fact]
    public void NoWindowRunningThrows()
    {
        var error = Assert.Throws<InvalidOperationException>(() =>
            W101CheckHashCommand.RunOutbound(
                new FakeIdentityProvider("anything"), () => Array.Empty<GameWindow>()));
        Assert.Contains("No Wizard101 window", error.Message);
    }

    [Fact]
    public void MultipleWindowsRunningThrows()
    {
        var error = Assert.Throws<InvalidOperationException>(() =>
            W101CheckHashCommand.RunOutbound(
                new FakeIdentityProvider("anything"), () => [Window(1), Window(2)]));
        Assert.Contains("2 Wizard101 windows", error.Message);
    }

    [Fact]
    public void OneWindowWithAReviewedHashReportsReviewed()
    {
        var result = W101CheckHashCommand.RunOutbound(
            new FakeIdentityProvider("818dbe66037bcb6913a87ab4c2b5f77b0c4fad8d2d10bed921c9fe36ef7d1114"),
            () => [Window()]);
        Assert.True(result.Reviewed);
        Assert.Equal("r13-current", result.Profile);
    }

    [Fact]
    public void OneWindowWithAnUnreviewedHashFailsClosed()
    {
        var result = W101CheckHashCommand.RunOutbound(
            new FakeIdentityProvider("ff" + new string('0', 62)), () => [Window()]);
        Assert.False(result.Reviewed);
        Assert.Contains("Unreviewed build", result.Message);
    }

    [Fact]
    public void IgnoresWindowsFromOtherProcesses()
    {
        var other = new GameWindow(1, 1, 1, "notepad", "Untitled");
        var result = W101CheckHashCommand.RunOutbound(
            new FakeIdentityProvider("544ab726ef7b920a5ccb67aa3d06b245db7e0012317d2fe7856d58c17c31cf7e"),
            () => [other, Window()]);
        Assert.True(result.Reviewed);
    }
}
