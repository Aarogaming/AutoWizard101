using System.Text.Json;

namespace ProjectMaelstrom.Utilities;

/// <summary>
/// Turns real channel outputs into <see cref="RecognitionClaim"/>s for <see cref="W101RecognitionChallenger"/>.
/// Two channels currently observe the shared fact <c>client.loading</c>: the UI tree (here) and the GameClient
/// lifecycle memory read (tools/w101_memory_claims.py, handed over as JSON). Neither adapter reads the game.
///
/// No claim means "no opinion", never "not loading". Both channels refuse to speak unless their own preconditions
/// hold, mirroring <see cref="W101FactsMapper"/>.
/// </summary>
internal static class W101ChannelClaims
{
    internal const string LoadingFact = "client.loading";
    internal const string UiChannel = "ui-tree";
    internal const int MaximumJsonBytes = 65536;
    internal const int MaximumClaims = 64;
    /// <summary>Uncalibrated placeholder prior (same as the memory channel); no measurement backs it.</summary>
    internal const double PriorConfidence = 0.8;

    /// <summary>A reading older than two observation cycles is stale; trust lapses after three. Derived from the
    /// facts-cycle cadence, not measured.</summary>
    internal static readonly FactSpec LoadingSpec = new(LoadingFact,
        MaxAgeMs: 2L * W101FactsCycle.CycleSeconds * 1000, ReverifyAfterMs: 3L * W101FactsCycle.CycleSeconds * 1000,
        Plausible: v => v is "true" or "false");

    internal static long ToUnixMs(long utcTicks) => (utcTicks - DateTime.UnixEpoch.Ticks) / TimeSpan.TicksPerMillisecond;

    internal static long NowMs() => DateTimeOffset.UtcNow.ToUnixTimeMilliseconds();

    internal static RecognitionClaim? FromUiTree(W101UiTreeResult result)
    {
        ArgumentNullException.ThrowIfNull(result);
        if (result.Status != "observed" || !result.CleanupConfirmed || !result.HookRestored || result.Loading is null)
            return null;
        return new RecognitionClaim(LoadingFact, result.Loading.Value ? "true" : "false", UiChannel,
            Confidence: PriorConfidence, ObservedAtMs: ToUnixMs(result.ObservedUtcTicks), Dependencies: ["ui-tree.root-signature"]);
    }

    /// <summary>Parses the wire format written by <c>w101_memory_claims.claims_json</c>. Anything malformed throws:
    /// a half-understood claim list must not silently become a smaller, friendlier one.</summary>
    internal static IReadOnlyList<RecognitionClaim> FromJson(string json)
    {
        ArgumentNullException.ThrowIfNull(json);
        if (System.Text.Encoding.UTF8.GetByteCount(json) > MaximumJsonBytes)
            throw new InvalidDataException("Claim list exceeds the size limit.");
        using var document = JsonDocument.Parse(json);
        if (document.RootElement.ValueKind != JsonValueKind.Array)
            throw new InvalidDataException("Claim list must be a JSON array.");
        if (document.RootElement.GetArrayLength() > MaximumClaims)
            throw new InvalidDataException("Claim list has too many entries.");
        var claims = new List<RecognitionClaim>();
        foreach (var item in document.RootElement.EnumerateArray())
        {
            if (item.ValueKind != JsonValueKind.Object) throw new InvalidDataException("Each claim must be an object.");
            var dependencies = new List<string>();
            if (item.TryGetProperty("dependencies", out var deps))
            {
                if (deps.ValueKind != JsonValueKind.Array) throw new InvalidDataException("dependencies must be an array.");
                foreach (var dep in deps.EnumerateArray())
                    dependencies.Add(dep.ValueKind == JsonValueKind.String && !string.IsNullOrWhiteSpace(dep.GetString())
                        ? dep.GetString()! : throw new InvalidDataException("dependencies must be non-empty strings."));
            }
            claims.Add(new RecognitionClaim(
                RequiredString(item, "fact"), RequiredString(item, "value"), RequiredString(item, "channel"),
                RequiredNumber(item, "confidence"), RequiredLong(item, "observedAtMs"), dependencies));
        }
        return claims;
    }

    private static string RequiredString(JsonElement item, string name) =>
        item.TryGetProperty(name, out var v) && v.ValueKind == JsonValueKind.String && !string.IsNullOrWhiteSpace(v.GetString())
            ? v.GetString()! : throw new InvalidDataException($"Claim field '{name}' must be a non-empty string.");

    private static double RequiredNumber(JsonElement item, string name) =>
        item.TryGetProperty(name, out var v) && v.ValueKind == JsonValueKind.Number && v.TryGetDouble(out var d)
            ? d : throw new InvalidDataException($"Claim field '{name}' must be a number.");

    private static long RequiredLong(JsonElement item, string name) =>
        item.TryGetProperty(name, out var v) && v.ValueKind == JsonValueKind.Number && v.TryGetInt64(out var l)
            ? l : throw new InvalidDataException($"Claim field '{name}' must be an integer.");
}
