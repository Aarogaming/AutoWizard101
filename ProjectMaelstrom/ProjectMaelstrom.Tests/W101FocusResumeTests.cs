using ProjectMaelstrom.Utilities;

namespace ProjectMaelstrom.Tests;

public sealed class W101FocusResumeTests : IDisposable
{
    [Fact]
    public void AltTabCanPauseWithoutMaskingOrdinaryTabOrHardStop()
    {
        var switching = false;
        Assert.True(DesktopActivityMonitor.WindowSwitchEvent(0xA4, 0, ref switching));
        Assert.True(DesktopActivityMonitor.WindowSwitchEvent(0x09, 0x20, ref switching));
        Assert.False(DesktopActivityMonitor.WindowSwitchEvent(0x1B, 0x20, ref switching));
        Assert.True(DesktopActivityMonitor.WindowSwitchEvent(0xA4, 0x80, ref switching));
        Assert.True(DesktopActivityMonitor.WindowSwitchEvent(0x09, 0x80, ref switching));
        Assert.False(DesktopActivityMonitor.WindowSwitchEvent(0x09, 0, ref switching));
        var size = new Size(1280, 720);
        var readiness = new W101ControlReadiness(null, true, false, 20, 20, size, size, true,
            false, false, false, 1, 1, 300, 295, SwitchModifierHeld: true);
        Assert.False(readiness.Ready);
        Assert.True(W101ControlScope.FocusWaitAllowed(readiness));
        Assert.False(W101ControlScope.FocusWaitAllowed(readiness with { EscapeRequested = true }));
        Assert.True((readiness with { SwitchModifierHeld = false }).Ready);
    }

    private readonly string _root = Path.Combine(Path.GetTempPath(), "focus-resume-" + Guid.NewGuid().ToString("N"));

    [Theory]
    [InlineData("focus", true, 1)]
    [InlineData("keyboard", false, 1)]
    [InlineData("recovery", false, 0)]
    [InlineData("cleanup-failed", false, 0)]
    [InlineData("cancelled", false, 0)]
    [InlineData("timed-out", false, 0)]
    [InlineData("already-ready", false, 0)]
    public async Task PartialPulseCanOnlyResumeToObservationWithConfirmedOwnership(string scenario, bool expected, int expectedWaits)
    {
        using var lease = GameInputLease.Acquire("test", _root);
        using var owner = GameInputLease.EnterScope(lease);
        var context = new OperationContext(new("run", "route", "v1", 60, true, "pid-123-start-456", new Dictionary<string, string>()), _root, lease);
        var ready = scenario == "already-ready";
        var waits = 0;
        if (scenario == "recovery") lease.RequireRecovery("synthetic unconfirmed key-up");
        var state = scenario switch
        {
            "cleanup-failed" => OperationState.CleanupFailed,
            "cancelled" => OperationState.Cancelled,
            "timed-out" => OperationState.TimedOut,
            _ => OperationState.Failed
        };
        var result = await W101FeedbackVisit.ResumeReleasedAsync(context, new(state, "synthetic released outcome", []), () => ready,
            _ => { waits++; ready = scenario == "focus"; return Task.FromResult(ready); }, default);
        Assert.Equal(expected, result);
        Assert.Equal(expectedWaits, waits);
    }

    [Fact]
    public async Task FocusReturnCannotBypassNewCleanupLatch()
    {
        using var lease = GameInputLease.Acquire("test", _root);
        using var owner = GameInputLease.EnterScope(lease);
        var context = new OperationContext(new("run", "route", "v1", 60, true, "pid-123-start-456", new Dictionary<string, string>()), _root, lease);
        var result = await W101FeedbackVisit.ResumeReleasedAsync(context, new(OperationState.Failed, "released", []), () => false,
            _ => { lease.RequireRecovery("new uncertainty"); return Task.FromResult(true); }, default);
        Assert.False(result);
    }

    public void Dispose() { if (Directory.Exists(_root)) Directory.Delete(_root, true); }
}
