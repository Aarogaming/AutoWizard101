using Xunit;
using ProjectMaelstrom.Utilities;

namespace ProjectMaelstrom.Tests;

/// <summary>Joined current location: zone + settled pose + localization epoch, all synthetic.
/// No process, window, capture or movement — unknown stays unknown, never invented.</summary>
public class CurrentLocationServiceTests
{
    private const string NavSha = "abc123def456abc123def456abc123def456abc123def456abc123def456abc1";

    private static NavigationIdentity Identity(string zone = "Commons")
        => new(zone, "instance-7", "variant-a", NavSha, "pose-adapter", "input-adapter", "walk");

    private static PathObservation Observe(double x, double timeMs, string zone = "Commons")
        => new(x, 100, 0, 0, timeMs, zone, "context-1");

    private static LocationSnapshot Snapshot(
        string zone = "Commons", NavigationIdentity? identity = null,
        PathObservation? before = null, PathObservation? after = null, bool supplyPose = true, bool supplyIdentity = true)
        => new(zone, before ?? (supplyPose ? Observe(10, 500) : null),
            after ?? (supplyPose ? Observe(10, 600) : null),
            identity ?? (supplyIdentity ? Identity() : null), "context-1", 1000, 0, 500, 50, 200, 1.0, 0.1,
            "saved-observation", 1_000_000);

    [Fact]
    public void ValidJoin_ReturnsCandidateWithPoseAndEpoch()
    {
        var result = CurrentLocationService.Join(Snapshot());
        Assert.Equal(CurrentLocationService.Candidate, result.Qualification);
        Assert.NotNull(result.Pose);
        Assert.Equal(10, result.Pose!.Value.X);
        Assert.Contains(NavSha, result.Epoch);
        Assert.Contains("instance-7", result.Epoch);
    }

    [Fact]
    public void ZoneMismatchOrMissingIdentity_FailsClosed()
    {
        Assert.Equal("zone-or-identity-not-qualified", CurrentLocationService.Join(Snapshot(zone: "Other")).Reason);
        Assert.Equal("zone-or-identity-not-qualified", CurrentLocationService.Join(Snapshot(identity: null, supplyIdentity: false)).Reason);
    }

    [Fact]
    public void MissingOrUnsettledPose_FailsClosed()
    {
        Assert.Equal("no-settled-pose-pair", CurrentLocationService.Join(Snapshot(after: null, supplyPose: false)).Reason);
        var moved = CurrentLocationService.Join(Snapshot(after: Observe(100, 600)));
        Assert.Equal("pose-not-settled", moved.Reason);
        Assert.Null(moved.Pose);
    }

    [Fact]
    public void StaleObservation_FailsClosed()
    {
        var stale = CurrentLocationService.Join(Snapshot(before: Observe(10, 100), after: Observe(10, 200)));
        Assert.Equal("pose-not-settled", stale.Reason);
    }

    [Fact]
    public void Confidence_IsTheWeakestQualifiedFactor()
    {
        var snapshot = Snapshot() with { ZoneConfidence = 0.6, PoseConfidence = 0.9, EpochConfidence = 1.0 };
        var result = CurrentLocationService.Join(snapshot);
        Assert.Equal(CurrentLocationService.Candidate, result.Qualification);
        Assert.Equal(0.6, result.Confidence, 4);
    }

    [Fact]
    public void ZeroOrInvalidConfidence_FailsClosed()
    {
        Assert.Equal("location-confidence-unqualified",
            CurrentLocationService.Join(Snapshot() with { PoseConfidence = 0 }).Reason);
        Assert.Equal("location-confidence-unqualified",
            CurrentLocationService.Join(Snapshot() with { EpochConfidence = double.NaN }).Reason);
    }
}
