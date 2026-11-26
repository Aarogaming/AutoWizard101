namespace ProjectMaelstrom.Utilities;

/// <summary>One qualified answer to "where am I now?". Zone and pose are candidate facts,
/// the epoch binds the observation to one localization instance. Never action authority.</summary>
internal sealed record CurrentLocation(string Zone, NavigationPoint? Pose, string Epoch,
    string Qualification, string Source, long ObservedUtcTicks, string? Reason = null,
    double Confidence = 0.0);

/// <summary>All inputs to a location join. Every value is supplied by the owning host; the
/// service opens no process, window or capture and keeps no state between joins.</summary>
internal sealed record LocationSnapshot(
    string? ZoneFact,
    PathObservation? Before,
    PathObservation? After,
    NavigationIdentity? Identity,
    string Context,
    double NowMs,
    double ReleasedMs,
    double MaximumAgeMs,
    double MinimumSpanMs,
    double MaximumSpanMs,
    double PositionNoise,
    double HeadingNoise,
    string Source,
    long ObservedUtcTicks,
    double ZoneConfidence = 1.0,
    double PoseConfidence = 1.0,
    double EpochConfidence = 1.0);

internal static class CurrentLocationService
{
    internal const string Candidate = "candidate";
    internal const string Unknown = "unknown";

    internal static CurrentLocation Join(LocationSnapshot snapshot)
    {
        ArgumentNullException.ThrowIfNull(snapshot);
        var zone = snapshot.ZoneFact?.Trim();
        if (string.IsNullOrEmpty(zone) || snapshot.Identity is null ||
            !string.Equals(zone, snapshot.Identity.Zone, StringComparison.OrdinalIgnoreCase))
            return UnknownLocation(snapshot, "zone-or-identity-not-qualified");
        if (snapshot.Before is null || snapshot.After is null)
            return UnknownLocation(snapshot, "no-settled-pose-pair");
        var pose = NavigationSettledPose.Validate(snapshot.Before, snapshot.After, zone,
            snapshot.Context, snapshot.NowMs, snapshot.ReleasedMs, snapshot.MaximumAgeMs,
            snapshot.MinimumSpanMs, snapshot.MaximumSpanMs, snapshot.PositionNoise,
            snapshot.HeadingNoise);
        if (pose is null)
            return UnknownLocation(snapshot, "pose-not-settled");
        var factors = new[] { snapshot.ZoneConfidence, snapshot.PoseConfidence, snapshot.EpochConfidence };
        if (factors.Any(value => !double.IsFinite(value) || value is < 0 or > 1 || value <= 0))
            return UnknownLocation(snapshot, "location-confidence-unqualified");
        var identity = snapshot.Identity;
        var epoch = identity.Instance + "/" + identity.NavSha256 + "/" + identity.PoseAdapter;
        return new(zone, pose, epoch, Candidate, snapshot.Source, snapshot.ObservedUtcTicks,
            null, factors.Min());
    }

    private static CurrentLocation UnknownLocation(LocationSnapshot snapshot, string reason)
        => new(snapshot.ZoneFact?.Trim() ?? "", null, "", Unknown, snapshot.Source,
            snapshot.ObservedUtcTicks, reason);
}
