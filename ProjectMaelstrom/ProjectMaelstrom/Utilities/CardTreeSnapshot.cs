using System.Text.Json;

namespace ProjectMaelstrom.Utilities;

/// <summary>References one observation in the existing capture. Node indices and parents are local to this sample.</summary>
internal sealed record CardTreeSnapshot(string OperationId, long SampleUtcTicks)
{
    internal JsonElement? ReadNodes(string dataRoot)
    {
        if (!Guid.TryParseExact(OperationId, "N", out _) || SampleUtcTicks <= 0) return null;
        var path = Path.Combine(dataRoot, "operations", OperationId, "ui-observations.jsonl");
        try
        {
            using var stream = File.OpenRead(path);
            if (stream.Length > 4 * 1024 * 1024) return null;
            using var reader = new StreamReader(stream);
            while (reader.ReadLine() is { } line)
            {
                using var doc = JsonDocument.Parse(line);
                var row = doc.RootElement;
                if (row.ValueKind == JsonValueKind.Object && row.TryGetProperty("kind", out var kind) &&
                    kind.ValueKind == JsonValueKind.String && kind.GetString() == "tree" &&
                    row.TryGetProperty("statesObservedUtcTicks", out var stamp) && stamp.ValueKind == JsonValueKind.Number &&
                    stamp.TryGetInt64(out var ticks) && ticks == SampleUtcTicks &&
                    row.TryGetProperty("nodes", out var nodes) && nodes.ValueKind == JsonValueKind.Array &&
                    nodes.GetArrayLength() is > 0 and <= 384)
                    return nodes.Clone();
            }
        }
        catch (Exception e) when (e is IOException or UnauthorizedAccessException or JsonException) { }
        return null;
    }
}
