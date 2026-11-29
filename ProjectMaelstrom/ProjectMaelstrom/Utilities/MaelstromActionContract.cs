using System.Text.Json;

namespace ProjectMaelstrom.Utilities;

/// <summary>
/// Canonical, schema-versioned Rust (<c>snake_case</c>) -> C# (<c>camelCase</c>) actuation proposal
/// translated at the boundary so C# <see cref="OperationScheduler"/> and <see cref="GameInputLease"/>
/// remain the sole live input authority.
/// </summary>
internal sealed record MaelstromActuationProposal(
    int SchemaVersion,
    string ProposalId,
    string ActionId,
    string? TargetSubjectId,
    double Confidence,
    bool RequiresOutcomeBinding,
    IReadOnlyList<string> ExpectedScenes,
    string Rationale);

internal static class MaelstromActionContract
{
    internal const int SupportedSchemaVersion = 1;

    internal static MaelstromActuationProposal ParseDecisionJson(string rustDecisionJson)
    {
        if (string.IsNullOrWhiteSpace(rustDecisionJson))
            throw new InvalidDataException("Rust decision payload cannot be empty.");

        using var doc = JsonDocument.Parse(rustDecisionJson);
        var root = doc.RootElement;
        if (root.ValueKind != JsonValueKind.Object)
            throw new InvalidDataException("Rust decision payload must be a JSON object.");

        int schema = root.TryGetProperty("schema_version", out var sv) && sv.ValueKind == JsonValueKind.Number
            ? sv.GetInt32()
            : SupportedSchemaVersion;
        if (schema != SupportedSchemaVersion)
            throw new InvalidDataException($"Unsupported decision contract schema_version: {schema}.");

        string proposalId = root.TryGetProperty("proposal_id", out var pid) && pid.ValueKind == JsonValueKind.String
            ? pid.GetString() ?? string.Empty
            : string.Empty;
        string actionId = root.TryGetProperty("action_id", out var aid) && aid.ValueKind == JsonValueKind.String
            ? aid.GetString() ?? string.Empty
            : string.Empty;

        if (string.IsNullOrWhiteSpace(proposalId) || string.IsNullOrWhiteSpace(actionId))
            throw new InvalidDataException("Decision proposal must include non-empty proposal_id and action_id.");

        string? targetSubject = root.TryGetProperty("target_subject_id", out var tid) && tid.ValueKind == JsonValueKind.String
            ? tid.GetString()
            : null;
        double confidence = root.TryGetProperty("confidence", out var conf) && conf.ValueKind == JsonValueKind.Number
            ? conf.GetDouble()
            : 1.0;
        if (!double.IsFinite(confidence) || confidence < 0.0 || confidence > 1.0)
            throw new InvalidDataException("Decision confidence must be finite in [0, 1].");

        bool requiresOutcome = root.TryGetProperty("requires_outcome_binding", out var rob) && rob.ValueKind == JsonValueKind.True;
        var expectedScenes = new List<string>();
        if (root.TryGetProperty("expected_scenes", out var expEl) && expEl.ValueKind == JsonValueKind.Array)
        {
            foreach (var item in expEl.EnumerateArray())
            {
                if (item.ValueKind == JsonValueKind.String && !string.IsNullOrWhiteSpace(item.GetString()))
                    expectedScenes.Add(item.GetString()!);
            }
        }

        string rationale = root.TryGetProperty("rationale", out var rat) && rat.ValueKind == JsonValueKind.String
            ? rat.GetString() ?? string.Empty
            : string.Empty;

        return new MaelstromActuationProposal(
            SchemaVersion: schema,
            ProposalId: proposalId,
            ActionId: actionId,
            TargetSubjectId: targetSubject,
            Confidence: confidence,
            RequiresOutcomeBinding: requiresOutcome,
            ExpectedScenes: expectedScenes,
            Rationale: rationale);
    }
}
