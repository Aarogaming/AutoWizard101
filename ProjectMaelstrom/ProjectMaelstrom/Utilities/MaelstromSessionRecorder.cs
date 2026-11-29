using System.Text.Json;
using System.Text.Json.Serialization;

namespace ProjectMaelstrom.Utilities;

internal sealed record DecisionFeatureValueDto(
    [property: JsonPropertyName("state")] string State,
    [property: JsonPropertyName("value"), JsonIgnore(Condition = JsonIgnoreCondition.WhenWritingNull)] double? Value = null)
{
    internal static DecisionFeatureValueDto Known(double value) => new("known", value);
    internal static DecisionFeatureValueDto Unknown() => new("unknown", null);
}

internal sealed record DecisionCandidateDto(
    [property: JsonPropertyName("action_id")] string ActionId,
    [property: JsonPropertyName("target_id")] string? TargetId,
    [property: JsonPropertyName("eligible")] bool Eligible,
    [property: JsonPropertyName("ineligibility_reason")] string? IneligibilityReason,
    [property: JsonPropertyName("features")] IReadOnlyDictionary<string, DecisionFeatureValueDto> Features,
    [property: JsonPropertyName("predicted_score")] double PredictedScore);

internal sealed record DecisionOutcomeDto(
    [property: JsonPropertyName("action_id")] string ActionId,
    [property: JsonPropertyName("label")] string Label, // "predicted", "observed_verified", "observed_uncertain"
    [property: JsonPropertyName("succeeded")] bool? Succeeded,
    [property: JsonPropertyName("summary")] string Summary);

/// <summary>
/// C# mirror of Rust <c>maelstrom_core::decision_record::DecisionRecord</c> (schema_version = 1).
/// Serializes cleanly for FFI validation (<c>maelstrom_decision_record_validate_json</c>) and offline replay.
/// </summary>
internal sealed record MaelstromDecisionRecordDto(
    [property: JsonPropertyName("schema_version")] int SchemaVersion,
    [property: JsonPropertyName("decision_id")] string DecisionId,
    [property: JsonPropertyName("game_id")] string GameId,
    [property: JsonPropertyName("snapshot_revision")] ulong SnapshotRevision,
    [property: JsonPropertyName("pack_revision")] string PackRevision,
    [property: JsonPropertyName("candidates")] IReadOnlyList<DecisionCandidateDto> Candidates,
    [property: JsonPropertyName("weights")] IReadOnlyDictionary<string, double> Weights,
    [property: JsonPropertyName("recommended_action_id")] string? RecommendedActionId,
    [property: JsonPropertyName("actual_action_id")] string? ActualActionId,
    [property: JsonPropertyName("was_user_override")] bool WasUserOverride,
    [property: JsonPropertyName("outcome")] DecisionOutcomeDto? Outcome);

/// <summary>
/// Bounded, sanitized JSONL recorder for read-only live analysis and offline replay.
/// Uses <see cref="MaelstromOperationalHardening"/> for PII/token scrubbing and log rotation.
/// </summary>
internal sealed class MaelstromSessionRecorder
{
    private static readonly JsonSerializerOptions CompactJson = new()
    {
        WriteIndented = false,
    };

    private readonly object _writeGate = new();
    private readonly string _jsonlPath;
    private readonly long _maxBytes;
    private readonly int _maxArchives;
    private long _eventsWritten;
    private long _decisionsWritten;

    internal MaelstromSessionRecorder(string jsonlPath, long maxBytes = 8L * 1024 * 1024, int maxArchives = 5)
    {
        ArgumentException.ThrowIfNullOrWhiteSpace(jsonlPath);
        _jsonlPath = Path.GetFullPath(jsonlPath);
        _maxBytes = Math.Max(4096, maxBytes);
        _maxArchives = Math.Max(1, maxArchives);
    }

    internal string FilePath => _jsonlPath;
    internal long EventsWritten => Interlocked.Read(ref _eventsWritten);
    internal long DecisionsWritten => Interlocked.Read(ref _decisionsWritten);

    internal void WriteDomainEvent(string topicSummary, long sequence, long transitionEpoch, long observedUtcTicks, string? location, bool loading)
    {
        var envelope = new
        {
            kind = "domain_event",
            schema_version = 1,
            sequence,
            transition_epoch = transitionEpoch,
            observed_utc_ticks = observedUtcTicks,
            topics = topicSummary,
            location = location is null ? null : MaelstromOperationalHardening.SanitizeReportText(location),
            loading,
        };
        AppendSanitizedLine(JsonSerializer.Serialize(envelope, CompactJson));
        Interlocked.Increment(ref _eventsWritten);
    }

    internal bool WriteDecisionRecord(MaelstromDecisionRecordDto record, bool requireFfiValidation = false)
    {
        ArgumentNullException.ThrowIfNull(record);
        if (record.SchemaVersion != 1 || string.IsNullOrWhiteSpace(record.DecisionId))
            return false;

        string recordJson = JsonSerializer.Serialize(record, CompactJson);
        bool ffiValid = MaelstromRustBridge.ValidateDecisionRecordJson(recordJson);
        if (requireFfiValidation && !ffiValid)
            return false;

        using var parsedRecord = JsonDocument.Parse(recordJson);
        var envelope = new
        {
            kind = "decision_record",
            schema_version = 1,
            recorded_utc = DateTimeOffset.UtcNow,
            ffi_validated = ffiValid,
            record = parsedRecord.RootElement,
        };
        AppendSanitizedLine(JsonSerializer.Serialize(envelope, CompactJson));
        Interlocked.Increment(ref _decisionsWritten);
        return true;
    }

    private void AppendSanitizedLine(string line)
    {
        string sanitized = MaelstromOperationalHardening.SanitizeReportText(line);
        lock (_writeGate)
        {
            MaelstromOperationalHardening.AppendLogWithRotation(_jsonlPath, sanitized, _maxBytes, _maxArchives);
        }
    }
}
