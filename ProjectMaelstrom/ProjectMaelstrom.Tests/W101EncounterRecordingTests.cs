using ProjectMaelstrom.Utilities;

namespace ProjectMaelstrom.Tests;

public class W101EncounterRecordingTests
{
    [Theory]
    [InlineData(false)]
    [InlineData(true)]
    public async Task CompletedClipInvokesTheOfflineReviewAndRetainsItsOutcome(bool failure)
    {
        var folder = Directory.CreateTempSubdirectory();
        try
        {
            var trainingFolder = folder.CreateSubdirectory("training");
            File.WriteAllText(Path.Combine(trainingFolder.FullName, "encounter.json"), """{"observerWindows":[{}]}""");
            string expectedReport = Path.Combine(folder.FullName, "coach", "battle-coach-replay.json");
            await W101AutomaticCombatRecording.ReviewCompletedClipAsync(folder.FullName, (training, coach) =>
            {
                Assert.Equal(Path.Combine(folder.FullName, "training"), training);
                Assert.Equal(Path.Combine(folder.FullName, "coach"), coach);
                return failure ? Task.FromException<string>(new IOException("missing observer window")) : Task.FromResult(expectedReport);
            });
            using var receipt = System.Text.Json.JsonDocument.Parse(File.ReadAllBytes(Path.Combine(folder.FullName, "review.json")));
            Assert.Equal(failure ? null : expectedReport, receipt.RootElement.GetProperty("report").GetString());
            Assert.Equal(failure ? "missing observer window" : null, receipt.RootElement.GetProperty("error").GetString());
            Assert.Equal(0, receipt.RootElement.GetProperty("inputsSent").GetInt32());
        }
        finally { folder.Delete(true); }
    }

    [Fact]
    public async Task LongEncounterReviewsEveryWindowInOrderUnderTheDeckPinBudget()
    {
        var folder = Directory.CreateTempSubdirectory();
        try
        {
            var training = folder.CreateSubdirectory("training");
            var ids = Enumerable.Range(0, 16).Select(_ => Guid.NewGuid().ToString("N")).ToArray();
            GameExperiments.WriteAtomic(Path.Combine(training.FullName, "encounter.json"),
                new { observerWindows = ids.Select(id => new { Receipt = new { Request = new { Id = id } } }) });
            var reviewed = new List<string>();
            await W101AutomaticCombatRecording.ReviewCompletedClipAsync(folder.FullName, (window, destination) =>
            {
                reviewed.Add(Path.GetFileName(window));
                return Task.FromResult(Path.Combine(destination, "battle-coach-replay.json"));
            });
            Assert.Equal(ids, reviewed);
            Assert.True(File.Exists(Path.Combine(folder.FullName, "coach", "window-reports.json")));
        }
        finally { folder.Delete(true); }
    }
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
