namespace ProjectMaelstrom.Utilities;

/// <summary>One recognizer's reading of one fact. <see cref="Dependencies"/> names what the reading relies on
/// (for example a client layout profile or a build); two readings that share a dependency are not independent
/// corroboration of each other, because the same upstream mistake corrupts both.</summary>
internal sealed record RecognitionClaim(
    string Fact, string Value, string Channel, double Confidence, long ObservedAtMs,
    IReadOnlyCollection<string>? Dependencies = null);

/// <summary>A consequence a true value must also have. <c>Check</c> returns true (holds), false (the claim is
/// refuted) or null (cannot be checked right now, which is reported as untested, never as survived).</summary>
internal sealed record ImpliedCheck(string Name, Func<string, bool?> Check);

/// <summary>What would make a reading of this fact wrong, supplied as data by the game pack.</summary>
internal sealed record FactSpec(
    string Fact, long MaxAgeMs, long ReverifyAfterMs,
    Func<string, bool>? Plausible = null,
    Func<string, string, bool>? TransitionAllowed = null,
    IReadOnlyList<ImpliedCheck>? Implications = null);

internal enum RecognitionStatus { Unverified, Corroborated, Contested, Refuted }

internal sealed record RecognitionVerdict(
    string Fact, RecognitionStatus Status, string? Value, double Confidence,
    IReadOnlyList<string> Survived, IReadOnlyList<string> Failed, IReadOnlyList<string> Untested)
{
    /// <summary>A contested or refuted fact is evidence the world no longer matches the model; feed it to
    /// <see cref="W101FallbackController.RecordFault"/>.</summary>
    internal bool IsFault => Status is RecognitionStatus.Contested or RecognitionStatus.Refuted;
}

/// <summary>
/// Tries to prove each reading wrong before anything relies on it. Pure policy: it reads claims and returns a
/// verdict; it never reads the game, never acts and never raises a confidence above what the evidence earned.
///
/// Every evaluation re-runs every challenge from scratch (nothing is remembered as "already proven"):
///  - stale / future-dated readings are discarded and reported;
///  - implausible values are discarded and reported; all readings implausible means Refuted;
///  - any disagreement between fresh channels is Contested, and no value is picked;
///  - an illegal transition from the last corroborated value is Contested;
///  - a false implied consequence is Refuted; a consequence that cannot be checked is "untested", not passed;
///  - agreement counts only across channels with disjoint dependencies; fewer than two independent supporters
///    is Unverified, however many dependent channels agree;
///  - confidence is a capped noisy-OR over independent supporters, never 1.0;
///  - <see cref="TrustedValue"/> expires after <see cref="FactSpec.ReverifyAfterMs"/> without a fresh corroboration.
/// </summary>
internal sealed class W101RecognitionChallenger
{
    internal const double ConfidenceCeiling = 0.99;
    internal const long FutureToleranceMs = 2000;

    private readonly Dictionary<string, (string Value, long AtMs)> _lastCorroborated = new(StringComparer.Ordinal);

    internal string? TrustedValue(FactSpec spec, long nowMs)
    {
        ArgumentNullException.ThrowIfNull(spec);
        return _lastCorroborated.TryGetValue(spec.Fact, out var last) && nowMs - last.AtMs <= spec.ReverifyAfterMs &&
            nowMs >= last.AtMs ? last.Value : null;
    }

    internal RecognitionVerdict Evaluate(FactSpec spec, IReadOnlyList<RecognitionClaim> claims, long nowMs)
    {
        ArgumentNullException.ThrowIfNull(spec);
        ArgumentNullException.ThrowIfNull(claims);
        var survived = new List<string>();
        var failed = new List<string>();
        var untested = new List<string>();
        RecognitionVerdict Done(RecognitionStatus status, string? reported, double confidence)
        {
            if (status == RecognitionStatus.Corroborated && reported is not null) _lastCorroborated[spec.Fact] = (reported, nowMs);
            return new(spec.Fact, status, status is RecognitionStatus.Contested or RecognitionStatus.Refuted ? null : reported,
                confidence, survived, failed, untested);
        }

        var live = new List<RecognitionClaim>();
        foreach (var claim in claims.Where(c => c.Fact == spec.Fact))
        {
            if (claim.ObservedAtMs > nowMs + FutureToleranceMs) failed.Add("future-timestamp:" + claim.Channel);
            else if (nowMs - claim.ObservedAtMs > spec.MaxAgeMs) failed.Add("stale:" + claim.Channel);
            else if (!double.IsFinite(claim.Confidence) || claim.Confidence is <= 0 or > 1) failed.Add("invalid-confidence:" + claim.Channel);
            else live.Add(claim);
        }
        if (live.Count == 0) return Done(RecognitionStatus.Unverified, null, 0);

        if (spec.Plausible is not null)
        {
            var plausible = new List<RecognitionClaim>();
            foreach (var claim in live)
            {
                if (spec.Plausible(claim.Value)) plausible.Add(claim);
                else failed.Add($"implausible:{claim.Channel}={claim.Value}");
            }
            if (plausible.Count == 0) return Done(RecognitionStatus.Refuted, null, 0);
            if (plausible.Count == live.Count) survived.Add("plausible");
            live = plausible;
        }

        var values = live.Select(c => c.Value).Distinct(StringComparer.Ordinal).ToList();
        if (values.Count > 1)
        {
            failed.Add("channel-disagreement:" + string.Join(",",
                live.OrderBy(c => c.Channel, StringComparer.Ordinal).Select(c => $"{c.Channel}={c.Value}")));
            return Done(RecognitionStatus.Contested, null, 0);
        }
        var value = values[0];
        if (live.Select(c => c.Channel).Distinct(StringComparer.Ordinal).Count() > 1) survived.Add("channels-agree");

        if (spec.TransitionAllowed is not null && _lastCorroborated.TryGetValue(spec.Fact, out var last) &&
            last.Value != value)
        {
            if (!spec.TransitionAllowed(last.Value, value))
            {
                failed.Add($"illegal-transition:{last.Value}->{value}");
                return Done(RecognitionStatus.Contested, null, 0);
            }
            survived.Add("transition-legal");
        }

        foreach (var implied in spec.Implications ?? [])
        {
            switch (implied.Check(value))
            {
                case false:
                    failed.Add("implication-false:" + implied.Name);
                    return Done(RecognitionStatus.Refuted, null, 0);
                case true: survived.Add("implication-holds:" + implied.Name); break;
                default: untested.Add("implication:" + implied.Name); break;
            }
        }

        var independent = IndependentSupporters(live);
        if (independent.Count < 2)
        {
            untested.Add("single-independent-source");
            return Done(RecognitionStatus.Unverified, value, Math.Min(0.5, live.Max(c => c.Confidence) / 2));
        }
        survived.Add("independent-corroboration:" + independent.Count);
        var doubt = independent.Aggregate(1.0, (acc, c) => acc * (1 - c.Confidence));
        return Done(RecognitionStatus.Corroborated, value, Math.Min(ConfidenceCeiling, 1 - doubt));
    }

    private static List<RecognitionClaim> IndependentSupporters(List<RecognitionClaim> claims)
    {
        var picked = new List<RecognitionClaim>();
        var used = new HashSet<string>(StringComparer.Ordinal);
        foreach (var claim in claims.OrderByDescending(c => c.Confidence).ThenBy(c => c.Channel, StringComparer.Ordinal))
        {
            // The channel itself is an implicit dependency, so one recognizer reporting twice is not corroboration.
            var needs = new HashSet<string>(claim.Dependencies ?? [], StringComparer.Ordinal) { "channel:" + claim.Channel };
            if (needs.Overlaps(used)) continue;
            picked.Add(claim);
            used.UnionWith(needs);
        }
        return picked;
    }
}
