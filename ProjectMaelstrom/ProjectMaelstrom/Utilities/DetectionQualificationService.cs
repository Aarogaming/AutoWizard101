using System.Text.Json;

namespace ProjectMaelstrom.Utilities;

/// <summary>One saved visual detection, promoted to a recognition claim. A candidate is never
/// action authority; `Dependencies` must name shared upstream inputs so dependent channels cannot
/// falsely corroborate each other.</summary>
internal sealed record DetectionCandidate(string Fact, string Value, string Channel,
    double Confidence, long ObservedAtMs, IReadOnlyList<string> Dependencies,
    string FrameId, string BuildSha256);

internal sealed record DetectionQualificationResult(string FrameId, string BuildSha256,
    RecognitionVerdict? Verdict, int Candidates, bool Qualified, string Reason);

/// <summary>Reads saved ORB/tracker JSON and tries to disprove each reading through the real
/// recognition challenger. No client, capture, process read or input — pure offline evidence.</summary>
internal static class DetectionQualificationService
{
    internal const int MaximumBytes = 8 * 1024 * 1024;

    internal static IReadOnlyList<DetectionCandidate> ReadSaved(string path, string expectedBuild, string fact)
    {
        if (string.IsNullOrWhiteSpace(fact))
            throw new InvalidDataException("a reviewed fact ID is required");
        if (!File.Exists(path) || new FileInfo(path).Length > MaximumBytes)
            throw new InvalidDataException("saved detection file unavailable or over budget");
        using var document = JsonDocument.Parse(File.ReadAllBytes(path));
        var root = document.RootElement;
        if (!root.TryGetProperty("detections", out var detections) || detections.ValueKind != JsonValueKind.Array)
            throw new InvalidDataException("saved detections must carry a detections array");
        var result = new List<DetectionCandidate>();
        foreach (var item in detections.EnumerateArray())
        {
            var label = item.TryGetProperty("label", out var l) ? l.GetString() : null;
            var frame = item.TryGetProperty("frameId", out var f) ? f.GetString() : null;
            var source = item.TryGetProperty("source", out var s) ? s.GetString() : null;
            var build = item.TryGetProperty("buildSha256", out var b)
                ? b.GetString() ?? expectedBuild : expectedBuild;
            var confidence = item.TryGetProperty("confidence", out var c) && c.ValueKind == JsonValueKind.Number
                ? c.GetDouble() : 0.0;
            var at = item.TryGetProperty("observedAtMs", out var t) && t.ValueKind == JsonValueKind.Number
                ? t.GetInt64() : 0;
            if (string.IsNullOrWhiteSpace(label) || string.IsNullOrWhiteSpace(frame) ||
                string.IsNullOrWhiteSpace(source) || !string.Equals(build, expectedBuild, StringComparison.OrdinalIgnoreCase) ||
                !double.IsFinite(confidence) || confidence is < 0 or > 1 || at < 0)
                throw new InvalidDataException("unqualified detection record");
            var dependencies = item.TryGetProperty("dependencies", out var dep) &&
                dep.ValueKind == JsonValueKind.Array
                    ? dep.EnumerateArray().Select(value => value.GetString() ?? "").Where(v => v.Length > 0).ToArray()
                    : new[] { source };
            if (dependencies.Length == 0)
                throw new InvalidDataException("detection dependencies are required");
            result.Add(new(fact, label, source, confidence, at, dependencies, frame, build));
        }
        return result;
    }

    internal static DetectionQualificationResult Qualify(IReadOnlyList<DetectionCandidate> candidates,
        FactSpec spec, long nowMs, W101RecognitionChallenger challenger, string frameId, string build)
    {
        ArgumentNullException.ThrowIfNull(candidates);
        ArgumentNullException.ThrowIfNull(spec);
        ArgumentNullException.ThrowIfNull(challenger);
        if (candidates.Count == 0)
            return new(frameId, build, null, 0, false, "no-detections");
        var foreign = candidates.FirstOrDefault(c => !string.Equals(c.BuildSha256, build, StringComparison.OrdinalIgnoreCase));
        if (foreign is not null)
            return new(frameId, build, null, candidates.Count, false, "detection-build-mismatch");
        var claims = candidates.Select(c => new RecognitionClaim(c.Fact, c.Value, c.Channel,
            c.Confidence, c.ObservedAtMs, c.Dependencies)).ToArray();
        var verdict = challenger.Evaluate(spec, claims, nowMs);
        return new(frameId, build, verdict, candidates.Count,
            verdict.Status == RecognitionStatus.Corroborated,
            verdict.IsFault ? "recognition-fault" : verdict.Status.ToString());
    }
}
