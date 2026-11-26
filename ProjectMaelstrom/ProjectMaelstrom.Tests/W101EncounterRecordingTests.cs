using ProjectMaelstrom.Utilities;

namespace ProjectMaelstrom.Tests;

public class W101EncounterRecordingTests
{
    [Theory]
    [InlineData(1, false)]
    [InlineData(600, true)]
    [InlineData(1200, true)]
    [InlineData(1800, true)]
    [InlineData(1801, false)]
    public void EncounterDurationCanCoverLongBossFights(int seconds, bool supported)
    {
        Assert.Equal(supported, W101EncounterRecording.SupportsDuration(seconds));
    }

    [Fact]
    public async Task ReplacesAnObserverOnlyAfterItsPriorWindowHasExited()
    {
        using var stop = new CancellationTokenSource();
        var first = new TaskCompletionSource<OperationReceipt>(TaskCreationOptions.RunContinuationsAsynchronously);
        var nextStarted = new TaskCompletionSource(TaskCreationOptions.RunContinuationsAsynchronously);
        var second = new TaskCompletionSource<OperationReceipt>(TaskCreationOptions.RunContinuationsAsynchronously);
        int calls = 0;
        var observations = W101EncounterRecording.ObserveInSequenceAsync(_ =>
        {
            if (Interlocked.Increment(ref calls) == 1) return first.Task;
            nextStarted.SetResult();
            return second.Task;
        }, stop.Token);

        Assert.Equal(1, calls);
        Assert.False(nextStarted.Task.IsCompleted);
        first.SetResult(Receipt(OperationState.Completed));
        await nextStarted.Task.WaitAsync(TimeSpan.FromSeconds(5));
        Assert.Equal(2, calls);
        stop.Cancel();
        Assert.False(observations.IsCompleted);
        var cancelled = Receipt(OperationState.Cancelled);
        second.SetResult(cancelled);
        Assert.Same(cancelled, await observations.WaitAsync(TimeSpan.FromSeconds(5)));
        Assert.Equal(2, calls);
    }

    [Fact]
    public async Task StopsRotationOnAReportedCleanupFailure()
    {
        int calls = 0;
        var result = await W101EncounterRecording.ObserveInSequenceAsync(_ =>
        {
            calls++;
            return Task.FromResult(Receipt(OperationState.CleanupFailed));
        }, CancellationToken.None);
        Assert.Equal(1, calls);
        Assert.Equal(OperationState.CleanupFailed, result!.State);
    }

    [Theory]
    [InlineData((int)OperationState.Completed, 0, true)]
    [InlineData((int)OperationState.Cancelled, 0, true)]
    [InlineData((int)OperationState.Failed, 0, false)]
    [InlineData((int)OperationState.CleanupFailed, 0, false)]
    [InlineData((int)OperationState.Cancelled, 1, false)]
    public void LoadingOnlyCancellationRequiresACleanWatchReceipt(int watchState, int dispatches, bool expected)
    {
        var directory = Directory.CreateTempSubdirectory("maelstrom-loading-watch-");
        try
        {
            var path = Path.Combine(directory.FullName, "loading-watch.json");
            GameExperiments.WriteNew(path, new { state = (OperationState)watchState, desktopDispatchCount = dispatches });
            var receipt = Receipt(OperationState.Cancelled) with { Artifacts = [path] };
            Assert.Equal(expected, W101EncounterRecording.HasVerifiedCleanup(receipt, W101EncounterMode.LoadingOnly));
            Assert.False(W101EncounterRecording.HasVerifiedCleanup(receipt, W101EncounterMode.Paired));
        }
        finally { directory.Delete(recursive: true); }
    }

    private static OperationReceipt Receipt(OperationState state) => new(
        new("test", "observe", "1", 60, false, "synthetic", new Dictionary<string, string>()),
        state, DateTime.UtcNow, string.Empty, []);
}
