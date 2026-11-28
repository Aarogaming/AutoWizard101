using System.Text.Json;
using ProjectMaelstrom.Data;
using ProjectMaelstrom.Utilities;

namespace ProjectMaelstrom.Tests;

public sealed class W101WalkthroughGroundingTests
{
    private static DataBorrow Borrow(string body, string? location = "COMMONS", string source = "test")
    {
        var values = JsonSerializer.Deserialize<Dictionary<string, JsonElement>>(body)!;
        var now = DateTime.UtcNow;
        var facts = new JobFacts("wizard101", "fixture-target", now, values, source);
        return new DataBorrow(1, 7, now.Ticks, 5000, false, true, location, [], null, facts);
    }

    private static void AssertSkipped(DataBorrow borrow, W101NavigationPose? pose = null)
    {
        var recorder = new W101WalkthroughRecorder();
        recorder.StartSession();
        Assert.False(recorder.ObserveBorrow(borrow, 1000, pose));
        Assert.False(recorder.RecordKeyEvent(borrow, 1100, "X", false, pose));
        Assert.Equal(0, recorder.SampleCount);
    }

    [Theory]
    [InlineData("""{"ui.prompt_text":"Talk to Zander","dialogue":true}""", "COMMONS")]
    [InlineData("""{"player.x":0,"player.z":0}""", "COMMONS")]
    [InlineData("""{"player.x":0,"pos.y":0,"pos.z":0}""", "COMMONS")]
    [InlineData("""{"player.x":0,"player.y":0,"player.z":0}""", null)]
    [InlineData("""{"player.x":0,"player.y":0,"player.z":0}""", "idle-world")]
    [InlineData("""{"zone":"RAVENWOOD","player.x":0,"player.y":0,"player.z":0}""", "COMMONS")]
    [InlineData("""{"player.poseQualified":false,"player.x":0,"player.y":0,"player.z":0}""", "COMMONS")]
    public void IncompleteOrUngroundedSampleCreatesNoTrainingEvidence(string body, string? location) =>
        AssertSkipped(Borrow(body, location));

    [Theory]
    [InlineData("true", "false")]
    [InlineData("false", "true")]
    [InlineData("null", "null")]
    public void CandidateProjectionRequiresIndependentPoseAndZoneEvidence(string poseQualified, string zoneQualified)
    {
        string facts = $$"""{"player.x":1,"player.y":2,"player.z":3,"player.poseQualified":{{poseQualified}},"zone.qualified":{{zoneQualified}}}""";
        AssertSkipped(Borrow(facts, source: W101FactsMapper.UiProducer));
        AssertSkipped(Borrow("""{"player.x":1,"player.y":2,"player.z":3}""", source: W101FactsMapper.UiProducer));
    }

    [Theory]
    [InlineData("""{"pos.x":0,"pos.y":0,"pos.z":0}""", "test")]
    [InlineData("""{"player.x":0,"player.y":0,"player.z":0,"player.poseQualified":true,"zone.qualified":true}""", W101FactsMapper.UiProducer)]
    public void ObservedOriginRemainsAValidTrainingPosition(string body, string source)
    {
        var recorder = new W101WalkthroughRecorder();
        recorder.StartSession();
        var borrow = Borrow(body, source: source);
        Assert.True(recorder.ObserveBorrow(borrow, 1000));
        Assert.True(recorder.RecordKeyEvent(borrow, 1100, "W", false));
        using var trace = JsonDocument.Parse(recorder.ExportDistillRequestJson());
        var samples = trace.RootElement.GetProperty("demonstration").GetProperty("samples");
        Assert.Equal(2, samples.GetArrayLength());
        foreach (var sample in samples.EnumerateArray())
        {
            Assert.Equal("COMMONS", sample.GetProperty("zone").GetString());
            Assert.Equal(0.0, sample.GetProperty("x").GetDouble());
            Assert.Equal(0.0, sample.GetProperty("y").GetDouble());
            Assert.Equal(0.0, sample.GetProperty("z").GetDouble());
        }
    }

    [Fact]
    public void OldFactsOrInvalidExplicitPoseCannotGroundAnObservation()
    {
        var borrow = Borrow("""{"player.x":0,"player.y":0,"player.z":0}""");
        var pose = new W101NavigationPose("COMMONS", 0, 0, 0, 0, borrow.TransitionEpoch, false);
        AssertSkipped(borrow with { LatestFacts = borrow.LatestFacts! with { ObservedUtc = DateTime.UtcNow.AddMinutes(-1) } });
        AssertSkipped(borrow with { Grounded = false }, pose);
        AssertSkipped(borrow, pose with { TransitionEpoch = borrow.TransitionEpoch - 1 });
        AssertSkipped(borrow, pose with { X = double.NaN });
    }
}
