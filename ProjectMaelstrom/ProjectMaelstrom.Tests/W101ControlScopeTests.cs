using ProjectMaelstrom.Utilities;

namespace ProjectMaelstrom.Tests;

public sealed class W101ControlScopeTests
{
    [Fact]
    public void FocusOnlyWaitNeverClearsTakeoverOrOtherFaults()
    {
        Assert.True(W101ControlScope.FocusWaitAllowed(Valid() with { ForegroundHandle = 99 }));
        Assert.True(W101ControlScope.FocusWaitAllowed(Valid() with { OperatorPaused = true }));
        Assert.False(W101ControlScope.FocusWaitAllowed(Valid() with { OperatorStopped = true, OperatorPaused = true }));
        Assert.False(W101ControlScope.FocusWaitAllowed(Valid() with { OperatorPaused = true, ActivityRevision = 8 }));
        Assert.False(W101ControlScope.FocusWaitAllowed(Valid() with { ForegroundHandle = 99, ActivityRevision = 8 }));
        Assert.False(W101ControlScope.FocusWaitAllowed(Valid() with { Cancelled = true }));
        Assert.False(W101ControlScope.FocusWaitAllowed(Valid() with { EscapeRequested = true }));
        Assert.True(DesktopActivityMonitor.TargetActivityAllowed(42, 42));
        Assert.False(DesktopActivityMonitor.TargetActivityAllowed(42, 99));
        Assert.True(DesktopActivityMonitor.TargetActivityAllowed(0, 99));
    }

    [Fact]
    public void KeyboardOnlyPolicyIgnoresMouseButRetainsKeyboardAndEscape()
    {
        Assert.False(DesktopActivityMonitor.CountsActivity(false, true));
        Assert.True(DesktopActivityMonitor.CountsActivity(false, false));
        Assert.True(DesktopActivityMonitor.CountsActivity(true, true));
        Assert.False(DesktopActivityMonitor.IncludesHeldKey(1, true));
        Assert.True(DesktopActivityMonitor.IncludesHeldKey(0x1B, true));
        Assert.Equal("target-not-foreground", (Valid() with { ForegroundHandle = 99 }).Code);
        Assert.Equal("escape-takeover", (Valid() with { EscapeRequested = true }).Code);
    }

    [Theory]
    [InlineData(false)]
    [InlineData(true)]
    public void LayoutRecoveryWaitsAtLeastFifteenSecondsAndEmulationHasNoDeadline(bool emulation)
    {
        var wait = new W101LayoutRecovery(emulation);
        var moved = Valid() with { ActualGeometry = new(1920, 1080) };
        Assert.False(moved.Ready);
        Assert.True(wait.CanWait(moved, captureSizeMatches: false, allowMinimized: false));
        var withinBudget = moved with { NowMs = 15999, HeartbeatMs = 15999 };
        Assert.True(wait.CanWait(withinBudget, captureSizeMatches: false, allowMinimized: false));
        var expired = withinBudget with { NowMs = withinBudget.NowMs + 1 };
        Assert.Equal(emulation, wait.CanWait(expired, captureSizeMatches: false, allowMinimized: false));
        Assert.Equal(emulation, wait.CanWait(expired with { NowMs = 600000, HeartbeatMs = 600000 }, false, false));
        Assert.False(wait.CanWait(expired with { OperatorStopped = true }, false, false));
    }

    [Fact]
    public void LayoutRecoveryWaitsForTheOriginalClientAndCaptureAndRejectsTakeover()
    {
        var wait = new W101LayoutRecovery(playerEmulation: false);
        var moved = Valid() with { ActualGeometry = new(1920, 1080) };
        Assert.True(wait.CanWait(moved, captureSizeMatches: false, allowMinimized: false));
        Assert.False(wait.CanWait(moved with { ActivityRevision = 8 }, captureSizeMatches: false, allowMinimized: false));
        Assert.False(wait.CanWait(moved with { OperatorStopped = true }, captureSizeMatches: false, allowMinimized: false));
        Assert.False(wait.CanWait(moved with { TargetCurrent = false }, captureSizeMatches: false, allowMinimized: false));
        Assert.False(wait.CanWait(moved with { ForegroundHandle = 99, HeartbeatMs = -1000 }, false, false));
        var restored = Valid() with { NowMs = 4000, HeartbeatMs = 4000 };
        Assert.True(wait.CanWait(restored, captureSizeMatches: false, allowMinimized: false));
        Assert.True(wait.CanWait(restored, captureSizeMatches: true, allowMinimized: false));
        Assert.True(restored.Ready);
    }

    private static W101ControlReadiness Valid() => new(null, true, false, 42, 42,
        new(1280, 720), new(1280, 720), true, false, false, false, 7, 7, 1000, 900);

    [Fact]
    public void SameSizeWindowStyleChangePausesDispatchUntilRestored()
    {
        var wait = new W101LayoutRecovery(playerEmulation: false);
        var changed = Valid() with { LayoutStyleMatches = false };
        Assert.Equal(changed.ExpectedGeometry, changed.ActualGeometry);
        Assert.Equal("client-window-style-changed", changed.Code);
        Assert.False(changed.Ready);
        Assert.True(wait.CanWait(changed, captureSizeMatches: true, allowMinimized: false));
        Assert.False(wait.CanWait(changed with { OperatorStopped = true }, true, false));
        Assert.False(wait.CanWait(changed with { ActivityRevision = 8 }, true, false));
        Assert.False(wait.CanWait(changed with { NowMs = 16000, HeartbeatMs = 16000 }, true, false));
        var restored = changed with { LayoutStyleMatches = true, NowMs = 16001, HeartbeatMs = 16001 };
        Assert.True(wait.CanWait(restored, captureSizeMatches: true, allowMinimized: false));
        Assert.True(restored.Ready);
    }

    [Theory]
    [InlineData("owner", "input-owner-scope-mismatch")]
    [InlineData("target", "target-instance-changed")]
    [InlineData("minimized", "target-minimized")]
    [InlineData("foreground", "target-not-foreground")]
    [InlineData("geometry", "client-geometry-changed")]
    [InlineData("monitor", "activity-monitor-unavailable")]
    [InlineData("activity", "desktop-activity-takeover")]
    [InlineData("cancel", "cancelled")]
    [InlineData("stop", "scope-stopping")]
    [InlineData("escape", "escape-takeover")]
    [InlineData("heartbeat", "message-loop-stalled")]
    [InlineData("future", "future-heartbeat")]
    [InlineData("clock", "invalid-heartbeat-clock")]
    [InlineData("inspection", "target-inspection-failed")]
    public void ReadinessExplainsTheActualFailedBoundary(string fault, string expected)
    {
        var original = Valid();
        var snapshot = fault switch
        {
            "owner" => original with { AdmissionFailure = "input-owner-scope-mismatch" },
            "target" => original with { TargetCurrent = false },
            "minimized" => original with { Minimized = true },
            "foreground" => original with { ForegroundHandle = 99 },
            "geometry" => original with { ActualGeometry = new(1920, 1080) },
            "monitor" => original with { MonitorInstalled = false },
            "activity" => original with { ActivityRevision = 8 },
            "cancel" => original with { Cancelled = true },
            "stop" => original with { Stopping = true },
            "escape" => original with { EscapeRequested = true },
            "heartbeat" => original with { NowMs = 2401 },
            "future" => original with { HeartbeatMs = 1001 },
            "clock" => original with { HeartbeatMs = double.NaN },
            "inspection" => original with { InspectionFailure = "InvalidOperationException" },
            _ => throw new InvalidOperationException("Invalid fixture")
        };
        Assert.False(snapshot.Ready);
        Assert.Equal(expected, snapshot.Code);
        Assert.StartsWith(expected + ";", snapshot.Describe());
    }

    [Fact]
    public void DiagnosticIncludesHandlesGeometryBaselineAndHeartbeatWithoutCollapsingThem()
    {
        var snapshot = Valid() with { ForegroundHandle = 99, ActualGeometry = new(1920, 1080) };
        var detail = snapshot.Describe();
        Assert.Contains("target=42", detail);
        Assert.Contains("foreground=99", detail);
        Assert.Contains("expected=1280x720", detail);
        Assert.Contains("actual=1920x1080", detail);
        Assert.Contains("revision=7; baseline=7", detail);
        Assert.Contains("heartbeatAgeMs=100.000", detail);
        Assert.True(detail.Length < 512);
        Assert.True(Valid().Ready);
    }

    [Theory]
    [InlineData(false, false, true, false, 7, 7, true, 1000, 1000, true)]
    [InlineData(false, false, true, false, 7, 7, true, 2500, 1000, true)]
    [InlineData(false, false, true, false, 7, 7, true, 2501, 1000, false)]
    [InlineData(false, false, true, false, 8, 7, true, 1000, 1000, false)]
    [InlineData(false, false, true, false, 6, 7, true, 1000, 1000, false)]
    [InlineData(true, false, true, false, 7, 7, true, 1000, 1000, false)]
    [InlineData(false, true, true, false, 7, 7, true, 1000, 1000, false)]
    [InlineData(false, false, false, false, 7, 7, true, 1000, 1000, false)]
    [InlineData(false, false, true, true, 7, 7, true, 1000, 1000, false)]
    [InlineData(false, false, true, false, 7, 7, false, 1000, 1000, false)]
    [InlineData(false, false, true, false, 7, 7, true, 999, 1000, false)]
    public void ScopeRequiresOriginalActivityTargetAndServicedHooks(bool cancelled, bool stopping,
        bool installed, bool escape, long revision, long baseline, bool targetReady, double now, double heartbeat, bool expected)
    {
        Assert.Equal(expected, W101ControlScope.Allows(cancelled, stopping, installed, escape, revision,
            baseline, targetReady, now, heartbeat));
    }

    [Fact]
    public void InvalidClocksDoNotAuthorizeInput()
    {
        Assert.False(W101ControlScope.Allows(false, false, true, false, 0, 0, true, double.NaN, 10));
        Assert.False(W101ControlScope.Allows(false, false, true, false, 0, 0, true, 10, double.PositiveInfinity));
    }

    [Fact]
    public void OwnTaggedInputDoesNotCountAsTakeoverButOtherInjectedInputDoes()
    {
        Assert.False(DesktopActivityMonitor.IsTakeover(true, 123, 123));
        Assert.True(DesktopActivityMonitor.IsTakeover(true, 124, 123));
        Assert.True(DesktopActivityMonitor.IsTakeover(false, 123, 123));
    }

    [Fact]
    public async Task MissingOwnerIsRejectedBeforeAnyHookThreadStarts()
    {
        var context = new OperationContext(new("test", "test", "v1", 10, true,
            "pid-123-start-456", new Dictionary<string, string>()), "unused", null);
        var target = new GameWindow(42, 123, 456, "WizardGraphicalClient", "test");
        await Assert.ThrowsAsync<InvalidOperationException>(() => W101ControlScope.CreateAsync(context,
            target, new(1280, 720), default));
    }
}
