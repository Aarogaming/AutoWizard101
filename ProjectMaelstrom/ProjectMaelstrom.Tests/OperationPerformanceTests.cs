using System.Text.Json;
using ProjectMaelstrom.Utilities;

namespace ProjectMaelstrom.Tests;

public sealed class OperationPerformanceTests : IDisposable
{
    private readonly string _root = Path.Combine(Path.GetTempPath(), "maelstrom-operation-timing-" + Guid.NewGuid().ToString("N"));

    [Fact]
    public async Task ScheduledTimingAppearsWithItsOwnReceiptAndNeitherInheritsNorInventsStages()
    {
        await using var scheduler = new OperationScheduler(_root, _root);
        var first = scheduler.Submit(Request(), async (_, token) =>
        {
            await Task.Run(() => OperationPerformance.Observe(OperationTimingStage.CaptureToPixels, 100, 107), token);
            OperationPerformance.Observe(OperationTimingStage.InputRequestToPress, 120, 122);
            OperationPerformance.Observe(OperationTimingStage.InputReceiptToVerifiedOutcome, 130, 129);
            return OperationOutcome.Completed("synthetic evidence");
        });
        var plain = scheduler.Submit(Request(), (_, _) => Task.FromResult(OperationOutcome.Completed("no evidence")));

        var receipt = await first.Completion;
        using var report = JsonDocument.Parse(File.ReadAllText(Assert.Single(receipt.Artifacts)));
        Assert.Equal(OperationState.Completed, receipt.State);
        var stages = report.RootElement.GetProperty("measurements").EnumerateArray().ToArray();
        Assert.Equal(["CaptureToPixels", "InputRequestToPress"], stages.Select(item => item.GetProperty("Stage").GetString()));
        Assert.Equal(7d, stages[0].GetProperty("MaximumMs").GetDouble());
        Assert.Empty((await plain.Completion).Artifacts);
    }

    [Fact]
    public void KeepsRecentPercentilesAndTheWholeRunMaximumWithinABoundedSampleBudget()
    {
        Directory.CreateDirectory(_root);
        var performance = new OperationPerformance();
        using (performance.Enter())
        {
            OperationPerformance.Observe(OperationTimingStage.CaptureToPixels, 100, 550);
            for (var index = 0; index < OperationPerformance.MaximumSamplesPerStage; index++)
                OperationPerformance.Observe(OperationTimingStage.CaptureToPixels, 600 + index, 604 + index);
        }

        using var report = JsonDocument.Parse(File.ReadAllText(performance.Save(_root, OperationState.Completed)!));
        var stage = report.RootElement.GetProperty("measurements")[0];
        Assert.Equal(OperationPerformance.MaximumSamplesPerStage + 1, stage.GetProperty("Observations").GetInt64());
        Assert.Equal(450d, stage.GetProperty("MaximumMs").GetDouble());
        var retained = stage.GetProperty("Recent");
        Assert.Equal(OperationPerformance.MaximumSamplesPerStage, retained.GetProperty("Samples").GetInt32());
        Assert.Equal(4d, retained.GetProperty("P99Ms").GetDouble());
    }

    private static OperationRequest Request() => new(Guid.NewGuid().ToString("N"), "test.timing", "test-v1", 10,
        false, "offline", new Dictionary<string, string>());

    public void Dispose()
    {
        if (Directory.Exists(_root)) Directory.Delete(_root, true);
    }
}
