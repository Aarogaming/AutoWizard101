using System.Text.Json;

namespace ProjectMaelstrom.Utilities;

/// <summary>One saved connector candidate: exact pose, graph vertex and evidence hashes. Supplied
/// by the host from the backend `world.connector.*` registry; never discovered at runtime.</summary>
internal sealed record ConnectorEvidence(string Id, NavigationPoint Pose, int Vertex,
    IReadOnlyList<string> EvidenceSha256, bool Verified, string Source);

internal sealed record ConnectorQualificationReport(string Id, bool Ready, string Reason,
    int Points, IReadOnlyList<string> Evidence, string Note);

/// <summary>Offline qualification of saved connector evidence through the real NavigationAtlas.
/// It does not attach to a client, hold a lease, capture or send input.</summary>
internal static class ConnectorQualificationService
{
    internal static ConnectorQualificationReport Qualify(
        ConnectorEvidence evidence, NavigationConnector end, string destinationName, NavigationMap map,
        NavigationIdentity identity, NavigationAtlas atlas,
        PathObservation before, PathObservation after, string context,
        double nowMs, double releasedMs, bool geometryComplete, IReadOnlyList<ConnectorBox> obstacles,
        IReadOnlyList<ConnectorFloor> floors, double footprintRadius,
        NavigationEvidenceGrade grade = NavigationEvidenceGrade.Candidate)
    {
        ArgumentNullException.ThrowIfNull(evidence);
        ArgumentNullException.ThrowIfNull(map);
        ArgumentNullException.ThrowIfNull(identity);
        ArgumentNullException.ThrowIfNull(atlas);
        if (evidence.Vertex < 0 || evidence.Vertex >= map.Points.Count)
            return new(evidence.Id, false, "connector-vertex-out-of-range", 0, evidence.EvidenceSha256,
                "offline connector qualification only");
        if (evidence.EvidenceSha256.Count == 0)
            return new(evidence.Id, false, "connector-evidence-unqualified", 0, evidence.EvidenceSha256,
                "offline connector qualification only");
        var connector = new NavigationConnector(evidence.Pose, evidence.Vertex, identity,
            footprintRadius + 1, evidence.EvidenceSha256, evidence.Verified);
        var corridors = new[]
        {
            new NavigationCorridor(new NavigationEdge(0, 1), identity,
                grade, footprintRadius + 1, evidence.EvidenceSha256)
        };
        var settled = NavigationSettledPose.Validate(before, after, identity.Zone, context,
            nowMs, releasedMs, 500, 50, 200, 1, 0.1);
        var route = atlas.PlanFromObservations(destinationName, identity, map, before, after, context,
            nowMs, releasedMs, maximumAgeMs: 500, minimumSpanMs: 50, maximumSpanMs: 200,
            positionNoise: 1, headingNoise: 0.1, [connector], end, corridors,
            height: 20, floorTolerance: 0.1, geometryComplete, obstacles, floors, footprintRadius);
        return route is { Ready: true }
            ? new(evidence.Id, true, "connector-plan-qualified", route.Points.Count,
                evidence.EvidenceSha256, "candidate route only; no clearance or live authority")
            : new(evidence.Id, false, "connector-plan-withheld: " + (route?.Reason ?? (settled is null ? "no-settled-pose" : "connector-geometry-unqualified")), 0, evidence.EvidenceSha256,
                "candidate route only; no clearance or live authority");
    }
}
