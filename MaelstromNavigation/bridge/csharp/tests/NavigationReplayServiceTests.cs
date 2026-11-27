using Xunit;
using ProjectMaelstrom.Utilities;

namespace ProjectMaelstrom.Tests;

/// <summary>Phase 4 offline replay: real PathFollower + NavigationArrivalGate driven by
/// synthetic samples. No lease, input, window or capture is touched.</summary>
public class NavigationReplayServiceTests
{
    private static NavigationReplayInput Input(string zone = "Commons", string target = "target-1")
    {
        var points = new[] { new PathPoint(0, 0, 0, 25), new PathPoint(100, 0, 0, 25) };
        var options = new PathFollowerOptions(zone, "ctx");
        var samples = new[]
        {
            new PathObservation(0, 0, 0, 0, 100, zone, "ctx"),
            new PathObservation(50, 0, 0, 0, 200, zone, "ctx"),
            new PathObservation(100, 0, 0, 0, 300, zone, "ctx"),
        };
        var contract = new NavigationArrivalContract(NavigationArrivalKind.Coordinate, target,
            zone, "epoch-a", zone, DestinationPoint: new NavigationPoint(100, 0, 0));
        var arrival = new[]
        {
            new NavigationArrivalObservation(400, target, zone, "epoch-a", false, true, true,
                Position: new NavigationPoint(100, 0, 0), InputReleasedMs: 50),
            new NavigationArrivalObservation(700, target, zone, "epoch-a", false, true, true,
                Position: new NavigationPoint(100, 0, 0), InputReleasedMs: 50),
        };
        return new(points, options, samples, contract, arrival, 0, 5000, 500);
    }

    [Fact]
    public void Replay_RunsFollowerAndVerifiesArrival()
    {
        var result = NavigationReplayService.Run(Input());
        Assert.Equal(3, result.Observations);
        Assert.Equal(NavigationArrivalState.Verified, result.Arrival.State);
        Assert.Contains("offline-replay-only", result.Receipt);
    }

    [Fact]
    public void ZoneMismatchRejected()
    {
        var input = Input() with { Options = new PathFollowerOptions("Other", "ctx") };
        Assert.Throws<InvalidDataException>(() => NavigationReplayService.Run(input));
    }

    [Fact]
    public void EmptyInputsRejected()
    {
        var input = Input() with { Samples = [] };
        Assert.Throws<InvalidDataException>(() => NavigationReplayService.Run(input));
    }

    [Fact]
    public void TargetLifetimeChangeFailsArrival()
    {
        var input = Input(target: "target-1") with
        {
            ArrivalSamples = [
                new(400, "replaced-target", "Commons", "epoch-a", false, true, true,
                    Position: new NavigationPoint(100, 0, 0), InputReleasedMs: 50)
            ]
        };
        var result = NavigationReplayService.Run(input);
        Assert.Equal(NavigationArrivalState.Failed, result.Arrival.State);
        Assert.Equal("target-lifetime-changed", result.Arrival.Reason);
    }

    [Fact]
    public void Replay_WithSplineDirectionFieldAndRealTelemetryCoordinates_QualifiesAbViaRust()
    {
        // Real WizardCity/WC_Hub anchor coordinates observed in saved movement-measurement fixtures
        const string zone = "WizardCity/WC_Hub";
        var basePoints = new[]
        {
            new PathPoint(-536.7, 438.1, -27.8, 30),
            new PathPoint(-476.7, 438.1, -27.8, 30),
            new PathPoint(-476.7, 498.1, -27.8, 30),
        };
        var contract = new NavigationArrivalContract(
            NavigationArrivalKind.Coordinate,
            "CommonsPortal",
            zone,
            "epoch-wc",
            zone,
            DestinationPoint: new NavigationPoint(-476.7, 498.1, -27.8));
        var arrival = new[]
        {
            new NavigationArrivalObservation(600, "CommonsPortal", zone, "epoch-wc", false, true, true,
                Position: new NavigationPoint(-476.7, 498.1, -27.8), InputReleasedMs: 40),
            new NavigationArrivalObservation(800, "CommonsPortal", zone, "epoch-wc", false, true, true,
                Position: new NavigationPoint(-476.7, 498.1, -27.8), InputReleasedMs: 40),
        };

        var baseSamples = new[]
        {
            new PathObservation(-536.7, 438.1, -27.8, 0.0, 100, zone, "ctx-base"),
            new PathObservation(-496.7, 444.1, -27.8, 0.3, 200, zone, "ctx-base"),
            new PathObservation(-476.7, 438.1, -27.8, 1.57, 300, zone, "ctx-base"),
            new PathObservation(-476.7, 468.1, -27.8, 1.57, 400, zone, "ctx-base"),
            // Temporary stall before reaching destination reduces baseline score vs tuned run
            new PathObservation(-476.7, 468.1, -27.8, 1.57, 450, zone, "ctx-base") { Stopped = true },
        };
        var baseRes = NavigationReplayService.Run(new NavigationReplayInput(
            basePoints,
            new PathFollowerOptions(zone, "ctx-base"),
            baseSamples,
            contract,
            arrival,
            0, 5000, 500));
        Assert.NotNull(baseRes.Episode);
        Assert.True(baseRes.EpisodeScore!.ReceiptVerified);

        var candSamples = new[]
        {
            new PathObservation(-536.7, 438.1, -27.8, 0.0, 100, zone, "ctx-cand"),
            new PathObservation(-496.7, 438.1, -27.8, 0.1, 200, zone, "ctx-cand"),
            // Enters corner arrival radius (<=25) and transitions cleanly onto segment 1
            new PathObservation(-476.7, 438.1, -27.8, 1.57, 300, zone, "ctx-cand"),
            new PathObservation(-476.7, 468.1, -27.8, 1.57, 400, zone, "ctx-cand"),
            new PathObservation(-476.7, 498.1, -27.8, 1.57, 500, zone, "ctx-cand"),
        };
        var candInfluences = new IReadOnlyList<DirectionInfluence>[]
        {
            [new DirectionInfluence("reagent_left", 0.25, 0.4, 1.0, "reagent_sensor")],
            [],
            [],
            [],
            [],
        };
        var candRes = NavigationReplayService.Run(new NavigationReplayInput(
            basePoints,
            new PathFollowerOptions(zone, "ctx-cand", UseSplineSpeedProfile: true, TurnHysteresisRatio: 0.5),
            candSamples,
            contract,
            arrival,
            0, 5000, 500,
            candInfluences));
        Assert.NotNull(candRes.Episode);
        Assert.True(candRes.EpisodeScore!.Composite > baseRes.EpisodeScore.Composite);

        string abJson = NavigationReplayService.QualifyReplayEpisodePairsWithRust(
            [baseRes.Episode!],
            [candRes.Episode!],
            candidateVersion: 2);
        Assert.Contains("\"qualified\":true", abJson);
    }

    [Fact]
    public void ShadowModeDualChannelVoterAndFlightRecorderDump_WorkEndToEnd()
    {
        const string zone = "WizardCity/WC_Hub";
        var route = new[]
        {
            new PathPoint(-536.7, 438.1, -27.8, 30),
            new PathPoint(-476.7, 438.1, -27.8, 30),
        };
        var humanSamples = new[]
        {
            new PathObservation(-536.7, 438.1, -27.8, 0.05, 100, zone, "ctx-shadow"),
            new PathObservation(-506.7, 438.1, -27.8, -0.02, 200, zone, "ctx-shadow"),
        };

        var shadow = MaelstromUnifiedHost.EvaluateShadowModeComparison(
            route, humanSamples, new PathFollowerOptions(zone, "ctx-shadow"));
        Assert.Equal(2, shadow.SampleCount);
        Assert.True(shadow.AlignedRatio > 0.99);
        Assert.True(shadow.MeanAngularErrorDeg < 5.0);

        var managedVote = MaelstromUnifiedHost.VoteSensorChannels("Combat", "Idle");
        Assert.False(managedVote.Agreed);
        Assert.True(managedVote.FallbackToVisual);
        string rustVote = MaelstromRustBridge.VoteSensorChannels("Combat", "Idle");
        Assert.Contains("\"agreed\":false", rustVote);

        using var bridge = new MaelstromRustBridge();
        Assert.True(bridge.TickAndIsClean(100.0));
        string walJson = bridge.DumpFlightRecorder("xunit-shadow");
        Assert.Contains("\"sequence\":1", walJson);
        Assert.Contains("xunit-shadow", walJson);
    }
}
