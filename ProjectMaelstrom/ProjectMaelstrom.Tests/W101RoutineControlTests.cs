using ProjectMaelstrom.Utilities;
namespace ProjectMaelstrom.Tests;

public class W101RoutineControlTests
{
    [Fact]
    public void RetryRequestsARefreshWithoutClearingPauseOrStop()
    {
        var signals = new W101RoutineControl();
        signals.Pause();
        signals.RequestRetry();
        Assert.True(signals.Paused);
        Assert.Equal(1, signals.RetryVersion);
        signals.Stop();
        signals.RequestRetry();
        Assert.True(signals.Stopped);
        Assert.Equal(1, signals.RetryVersion);
    }

    [Fact]
    public void PauseResumesButStopCannotBeCleared()
    {
        var signals = new W101RoutineControl();
        Assert.False(signals.Paused); Assert.False(signals.Stopped);
        signals.Pause(); Assert.True(signals.Paused);
        signals.Resume(); Assert.False(signals.Paused);
        signals.Stop(); signals.Resume(); signals.Pause();
        Assert.True(signals.Stopped); Assert.False(signals.Paused);
    }
}
