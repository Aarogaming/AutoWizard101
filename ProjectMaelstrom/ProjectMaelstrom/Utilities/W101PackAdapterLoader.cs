using System.Text.Json;
using System.Text.RegularExpressions;
namespace ProjectMaelstrom.Utilities;

/// <summary>G2/G3 slice: load a game pack (schema 2, tools/game_packs.py: id,
/// title, gameId, actions[{id,title,key,duration_ms}]) and bind it to the W101 adapter.
/// Reads the pack manifest offline; binds actions via W101PackActionBinder. No dispatch.
/// </summary>
internal sealed record W101AdapterBinding(IGameAdapter Adapter, W101PackActionBinder Binder, IReadOnlyList<PackBoundAction> Actions);

/// <summary>Validates the pack itself instead of trusting that a caller ran tools/game_packs.py <c>validate_pack</c> first.
/// The action rules below mirror <c>validate_pack</c> (tools/game_packs.py, schema 2 branch); anything that does not satisfy
/// them throws <see cref="InvalidDataException"/> rather than being skipped, so a malformed pack cannot quietly turn into a
/// smaller, valid-looking one. This is only the action table: other manifest fields (fixtures, provenance, rules) are not
/// checked here and remain the Python validator's job.</summary>
internal static class W101PackAdapterLoader
{
    internal const int MaximumPackBytes = 1_048_576;
    internal const int MaximumActions = 128;
    private static readonly Regex IdPattern = new("^[a-z0-9][a-z0-9._-]{0,63}$", RegexOptions.CultureInvariant);
    private static readonly Regex KeyPattern = new("^[A-Z0-9_]{1,32}$", RegexOptions.CultureInvariant);
    private static readonly string[] ActionFields = ["duration_ms", "id", "key", "title"];

    internal static W101AdapterBinding Bind(string packPath, W101Adapter adapter)
    {
        ArgumentNullException.ThrowIfNull(adapter);
        var actions = ParseActions(packPath);
        var binder = new W101PackActionBinder(adapter.Actions);
        return new W101AdapterBinding(adapter, binder, binder.Bind(actions.Select(a => (a.Id, a.Key, a.DurationMs))));
    }

    /// <summary>Reads and validates the pack's action table. A pack with no <c>actions</c> yields an empty list.</summary>
    internal static IReadOnlyList<PackBoundAction> ParseActions(string packPath)
    {
        ArgumentException.ThrowIfNullOrWhiteSpace(packPath);
        var full = Path.GetFullPath(packPath);
        if (new FileInfo(full).Length > MaximumPackBytes) throw new InvalidDataException("Pack file exceeds the size limit.");
        using var document = JsonDocument.Parse(File.ReadAllText(full));
        var pack = document.RootElement;
        if (pack.ValueKind != JsonValueKind.Object) throw new InvalidDataException("Pack must be a JSON object.");
        if (!pack.TryGetProperty("actions", out var array)) return [];
        if (!pack.TryGetProperty("schema_version", out var version) || version.ValueKind != JsonValueKind.Number ||
            !version.TryGetInt32(out var schema) || schema != 2)
            throw new InvalidDataException("Action registry requires pack schema_version 2.");
        if (array.ValueKind != JsonValueKind.Array || array.GetArrayLength() > MaximumActions)
            throw new InvalidDataException($"Actions must be an array of at most {MaximumActions} entries.");

        var actions = new List<PackBoundAction>();
        var seen = new HashSet<string>(StringComparer.Ordinal);
        foreach (var item in array.EnumerateArray())
        {
            if (item.ValueKind != JsonValueKind.Object ||
                !item.EnumerateObject().Select(p => p.Name).Order(StringComparer.Ordinal).SequenceEqual(ActionFields))
                throw new InvalidDataException("Each action requires exactly id, title, key and duration_ms.");
            var id = StringField(item, "id");
            if (!IdPattern.IsMatch(id) || !seen.Add(id)) throw new InvalidDataException("Action IDs must be valid and unique.");
            var title = StringField(item, "title");
            if (string.IsNullOrWhiteSpace(title) || title.Length > 120)
                throw new InvalidDataException("Action title must be 1 to 120 characters.");
            var key = StringField(item, "key");
            if (!KeyPattern.IsMatch(key)) throw new InvalidDataException("Action key must be an uppercase key name.");
            var duration = item.GetProperty("duration_ms");
            if (duration.ValueKind != JsonValueKind.Number || !duration.TryGetInt32(out var milliseconds) || milliseconds is < 1 or > 1000)
                throw new InvalidDataException("Action duration_ms must be an integer from 1 to 1000.");
            actions.Add(new PackBoundAction(id, key, milliseconds));
        }
        return actions;
    }

    private static string StringField(JsonElement item, string name)
    {
        var value = item.GetProperty(name);
        return value.ValueKind == JsonValueKind.String ? value.GetString()! : throw new InvalidDataException($"Action field '{name}' must be a string.");
    }
}
