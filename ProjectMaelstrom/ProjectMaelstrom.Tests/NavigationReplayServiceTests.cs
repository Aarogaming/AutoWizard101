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
}
