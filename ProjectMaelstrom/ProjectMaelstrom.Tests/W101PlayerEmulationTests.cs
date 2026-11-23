using ProjectMaelstrom.Utilities;

namespace ProjectMaelstrom.Tests;

public sealed class W101PlayerEmulationTests
{
    private static W101ControlReadiness State(double time, long foreground = 10)
    {
        var size = new Size(1280, 720);
        return new(null, true, false, 10, foreground, size, size, true, false, false, false, 0, 0, time, time);
    }

    [Fact]
    public void AttemptsOneForegroundRequestOnlyAtAReleasedCheckpointAndAfterQuiet()
    {
        var focus = new W101PlayerEmulationFocus();
        Assert.False(focus.Observe(State(3000, 20), 0, true)); // No initial focus.
        Assert.False(focus.Observe(State(3100), 0));
        Assert.False(focus.Observe(State(3200, 20), 0, true));
        Assert.False(focus.Observe(State(8199, 20), 0, true));
        Assert.False(focus.Observe(State(8200, 20), 0)); // Could still be holding a movement key.
        Assert.True(focus.Observe(State(8200, 20), 0, true));
        Assert.False(focus.Observe(State(16000, 20), 0, true)); // Windows may refuse.
        Assert.False(focus.Observe(State(17000), 0));
        Assert.False(focus.Observe(State(17100, 30), 0, true));
        Assert.True(focus.Observe(State(22100, 30), 0, true));
    }

    [Theory]
    [InlineData("alt-tab")]
    [InlineData("clicked-other-window")]
    [InlineData("typing-in-other-window")]
    [InlineData("other-foreground")]
    [InlineData("explicit-pause")]
    [InlineData("explicit-stop")]
    [InlineData("window-replaced")]
    [InlineData("resized")]
    [InlineData("recovery-latch")]
    [InlineData("stalled-monitor")]
    public void HoldsWhenOperatorIntentOrOwnershipIsAmbiguous(string reason)
    {
        var focus = new W101PlayerEmulationFocus();
        Assert.False(focus.Observe(State(4000), 0));
        var lost = State(4100, 20);
        var duringPause = reason switch
        {
            "alt-tab" => State(10000, 20) with { SwitchModifierHeld = false },
            "other-foreground" => State(10000, 30),
            "explicit-pause" => State(10000, 20) with { OperatorPaused = true },
            "explicit-stop" => State(10000, 20) with { OperatorStopped = true },
            "window-replaced" => State(10000, 20) with { TargetCurrent = false },
            "resized" => State(10000, 20) with { ActualGeometry = new Size(1024, 768) },
            "recovery-latch" => State(10000, 20) with { AdmissionFailure = "input-owner-unavailable" },
            "stalled-monitor" => State(10000, 20) with { HeartbeatMs = 6000 },
            _ => State(10000, 20)
        };
        if (reason == "alt-tab") lost = lost with { SwitchModifierHeld = true };
        double contact = reason is "alt-tab" or "clicked-other-window" ? 4090 : 0;
        Assert.False(focus.Observe(lost, contact, true));
        Assert.False(focus.Observe(duringPause, reason == "typing-in-other-window" ? 4300 : contact, true));
        Assert.False(focus.Observe(State(25000, duringPause.ForegroundHandle), contact, true));
    }

    [Fact]
    public void ContactMatchesShellChordsAndButtonsAndIgnoresPointerDrift()
    {
        Assert.True(DesktopActivityMonitor.IsOperatorContact(true, 0x104));
        Assert.True(DesktopActivityMonitor.IsOperatorContact(false, 0x201));
        Assert.False(DesktopActivityMonitor.IsOperatorContact(true, 0x105));
        Assert.False(DesktopActivityMonitor.IsOperatorContact(false, 0x200));
        Assert.False(new AppPreferences().W101PlayerEmulation);
    }

    [Fact]
    public void ExplicitPauseRequiresPlayAndStopIsSticky()
    {
        var transport = new W101RoutineControl();
        transport.Pause();
        Assert.True(transport.Paused);
        transport.Resume();
        Assert.False(transport.Paused);
        transport.Stop();
        transport.Resume();
        transport.Pause();
        Assert.True(transport.Stopped);
    }

    [Fact]
    public void InterruptedPulseDoesNotTreatDisplacementAsAnActuationMeasurement()
    {
        var controller = new WaypointFeedback(new(0, -70, 0, 0, 3), 100);
        Assert.Equal("move", controller.Observe(new(0, 0, 0, 0, 1)).State);
        controller.DiscardInterruptedMeasurement();
        var next = controller.Observe(new(0, 12, 0, 0, 2));
        Assert.Equal("move", next.State);
        Assert.Equal(82, next.Distance);
    }
}
