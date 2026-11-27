using System.Text.Json;
using ProjectMaelstrom.Utilities;
using Xunit;

namespace ProjectMaelstrom.Tests;

public sealed class LoopTimingTests
{
    [Fact]
    public void ReportsEachStageAsMedianP95AndWorst()
    {
        var timing = new LoopTiming();
        for (var i = 0; i < 100; i++)
        {
            double captured = i * 50, read = captured + 10 + i % 5, decided = read + 2;
            timing.Record(captured, read, decided, i % 2 == 0 ? decided + 30 : null);
        }
        Assert.Equal(100, timing.Frames);
        Assert.Equal(50, timing.Inputs);
        var json = JsonSerializer.SerializeToElement(timing.Summary());
        Assert.Equal(12, json.GetProperty("captureToReadMs").GetProperty("P50").GetDouble());
        Assert.Equal(14, json.GetProperty("captureToReadMs").GetProperty("Max").GetDouble());
        Assert.Equal(2, json.GetProperty("decideMs").GetProperty("P95").GetDouble());
        Assert.Equal(50, json.GetProperty("dispatchMs").GetProperty("N").GetInt32());
        Assert.Equal(30, json.GetProperty("dispatchMs").GetProperty("Max").GetDouble());
        Assert.InRange(json.GetProperty("captureToInputMs").GetProperty("P50").GetDouble(), 42, 46);
    }

    [Fact]
    public void IgnoresImpossibleOrderingAndReportsNothingWithoutSamples()
    {
        var timing = new LoopTiming();
        timing.Record(100, 90, 95);               // read before capture
        timing.Record(100, 110, 105);             // decided before read
        timing.Record(double.NaN, 110, 120);
        Assert.Equal(0, timing.Frames);
        var json = JsonSerializer.SerializeToElement(timing.Summary());
        Assert.Equal(JsonValueKind.Null, json.GetProperty("captureToInputMs").ValueKind);
    }

    [Fact]
    public void KeepsCountingButBoundsStoredSamples()
    {
        var timing = new LoopTiming();
        for (var i = 0; i < 25_000; i++) timing.Record(i, i + 1, i + 2, i + 3);
        Assert.Equal(25_000, timing.Frames);
        Assert.Equal(25_000, timing.Inputs);
        Assert.Equal(20_000, LoopTiming.Stats(Enumerable.Repeat(1.0, 20_000).ToArray())!.N);
        var json = JsonSerializer.SerializeToElement(timing.Summary());
        Assert.Equal(20_000, json.GetProperty("captureToInputMs").GetProperty("N").GetInt32());
    }
}
