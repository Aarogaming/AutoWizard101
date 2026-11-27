using Xunit;
using ProjectMaelstrom.Utilities;

namespace ProjectMaelstrom.Tests;

/// <summary>Offline connector qualification through the real atlas. Synthetic map/observations
/// derived from saved evidence shape; no client, capture, lease or input.</summary>
public class ConnectorQualificationServiceTests
{
    private static NavigationMap Map()
    {
        using var stream = new MemoryStream();
        using var writer = new BinaryWriter(stream);
        writer.Write((short)1); writer.Write((short)2); writer.Write((short)0);
        for (short index = 0; index < 2; index++)
        {
            writer.Write(index * 100f); writer.Write(0f); writer.Write(0f); writer.Write(index);
        }
        writer.Write(1); writer.Write((short)0); writer.Write((short)1);
        return NavigationMap.Parse(stream.ToArray());
    }

    private static NavigationIdentity Identity(NavigationMap map) => new(
        "zone", "instance", "variant", map.Sha256, "pose", "input", "profile");

    private static PathObservation[] Samples(NavigationPoint pose) => new[]
    {
        new PathObservation(pose.X - 1, pose.Y, pose.Z, 0, 100, "zone", "context"),
        new PathObservation(pose.X, pose.Y, pose.Z, 0, 200, "zone", "context"),
    };

    private static NavigationConnector End(NavigationIdentity identity)
        => new(new(100, 0, 0), 1, identity, 6, ["x" + new string('b', 63)], true);

    private static ConnectorEvidence Evidence(NavigationMap map, NavigationPoint pose, bool verified = true)
        => new("world.connector.test", pose, 0, ["a" + new string('b', 63)], verified, "saved-world-registry");

    [Fact]
    public void QualifiedConnector_YieldsCandidateRoute()
    {
        var map = Map(); var identity = Identity(map);
        var atlas = new NavigationAtlas([new NavigationDestination("test", "Test", [], identity, 1, null, PromptVerified: false, ArrivalKind: NavigationArrivalKind.Coordinate, DestinationZone: "zone", ArrivalVerified: true)]);
        var pose = new NavigationPoint(-20, 0, 0);
        var samples = Samples(pose);
        Assert.NotNull(NavigationSettledPose.Validate(samples[0], samples[1], "zone", "context",
            300, 0, 500, 50, 200, 1, 0.1));
        var direct = atlas.PlanDynamic("test", identity, map, pose,
            [new NavigationConnector(pose, 0, identity, 6, ["x" + new string('b', 63)], true)],
            new NavigationConnector(new(100, 0, 0), 1, identity, 6, ["x" + new string('b', 63)], true),
            [new NavigationCorridor(new(0, 1), identity, NavigationEvidenceGrade.Repeatable, 6,
                ["x" + new string('b', 63)])], 20, 0.1, true, [], [new(-40, -20, 120, 20, 0)], 5);
        Assert.NotNull(direct); // direct atlas call with same geometry
        var report = ConnectorQualificationService.Qualify(Evidence(map, pose), End(identity), "test", map, identity, atlas,
            samples[0], samples[1], "context", 300, 0, true,
            [], [new(-40, -20, 120, 20, 0)], 5, NavigationEvidenceGrade.Repeatable);
        Assert.True(report.Ready, report.Reason);
        Assert.True(report.Points >= 2);
        Assert.Contains("no clearance", report.Note);
    }

    [Fact]
    public void StalePoseOrUnverifiedConnector_WithholdsPlan()
    {
        var map = Map(); var identity = Identity(map);
        var atlas = new NavigationAtlas([new NavigationDestination("test", "Test", [], identity, 1, null, PromptVerified: false, ArrivalKind: NavigationArrivalKind.Coordinate, DestinationZone: "zone", ArrivalVerified: true)]);
        var pose = new NavigationPoint(-20, 0, 0);
        var samples = Samples(pose);
        var stale = ConnectorQualificationService.Qualify(Evidence(map, pose), End(identity), "test", map, identity, atlas,
            samples[0], samples[1], "context", 1000, 0, true,
            [], [new(-40, -20, 120, 20, 0)], 5);
        Assert.False(stale.Ready);
        Assert.StartsWith("connector-plan-withheld", stale.Reason);

        var unverified = ConnectorQualificationService.Qualify(Evidence(map, pose, verified: false),
            End(identity), "test", map, identity, atlas, samples[0], samples[1], "context", 300, 0, true,
            [], [new(-40, -20, 120, 20, 0)], 5);
        Assert.False(unverified.Ready);
    }

    [Fact]
    public void OutOfRangeVertexOrMissingEvidence_FailsClosed()
    {
        var map = Map(); var identity = Identity(map);
        var atlas = new NavigationAtlas([new NavigationDestination("test", "Test", [], identity, 1, null, PromptVerified: false, ArrivalKind: NavigationArrivalKind.Coordinate, DestinationZone: "zone", ArrivalVerified: true)]);
        var badVertex = Evidence(map, new(-20, 0, 0)) with { Vertex = 99 };
        var result = ConnectorQualificationService.Qualify(badVertex, End(identity), "test", map, identity, atlas,
            Samples(new(-20, 0, 0))[0], Samples(new(-20, 0, 0))[1], "context", 300, 0, true, [], [], 5);
        Assert.Equal("connector-vertex-out-of-range", result.Reason);
        var noEvidence = Evidence(map, new(-20, 0, 0)) with { EvidenceSha256 = [] };
        result = ConnectorQualificationService.Qualify(noEvidence, End(identity), "test", map, identity, atlas,
            Samples(new(-20, 0, 0))[0], Samples(new(-20, 0, 0))[1], "context", 300, 0, true, [], [], 5);
        Assert.Equal("connector-evidence-unqualified", result.Reason);
    }
}
