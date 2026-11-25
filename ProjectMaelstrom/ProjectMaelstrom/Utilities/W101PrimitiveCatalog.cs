using System.Text.Json;
using System.Text.RegularExpressions;

namespace ProjectMaelstrom.Utilities;

/// <summary>One data-defined W101 primitive: a single addressed key pulse, the observed states that must hold before it,
/// and the observed states of which at least one must change after it.</summary>
internal sealed record W101Primitive(string Id, string Key, string Description,
    IReadOnlyDictionary<string, bool> Requires, IReadOnlyList<string> ExpectChanged);

/// <summary>Strict loader for <c>games/w101/primitives.json</c>. The catalog only selects among keys that
/// <see cref="W101ModuleInput.Send"/> already binds; it cannot introduce new input methods, durations or code.</summary>
internal static partial class W101PrimitiveCatalog
{
    internal const int MaxBytes = 65536;
    internal const int MaxPrimitives = 64;

    /// <summary>Keys with an addressed binding in <see cref="W101ModuleInput.Send"/>.</summary>
    internal static readonly IReadOnlySet<string> Keys = new HashSet<string>(StringComparer.Ordinal) { "C", "Q", "P", "N", "END", "HOME", "X", "ESCAPE" };

    /// <summary>Observation fields a primitive may require or expect to change (UI-tree states plus loading).</summary>
    internal static readonly IReadOnlySet<string> States = new HashSet<string>(StringComparer.Ordinal) { "nativeIdle", "menu", "dialogue", "interactionPrompt", "loading" };

    internal static string DefaultPath(string workspace) => Path.Combine(workspace, "games", "w101", "primitives.json");

    internal static IReadOnlyList<W101Primitive> Load(string path)
    {
        var info = new FileInfo(path);
        if (!info.Exists || info.Length > MaxBytes) throw new InvalidDataException("Primitive catalog is missing or too large.");
        return Parse(File.ReadAllText(path));
    }

    internal static W101Primitive Find(IReadOnlyList<W101Primitive> catalog, string id) =>
        catalog.SingleOrDefault(p => p.Id == id) ?? throw new InvalidDataException("Unknown primitive id.");

    internal static IReadOnlyList<W101Primitive> Parse(string json)
    {
        if (json.Length > MaxBytes) throw new InvalidDataException("Primitive catalog is too large.");
        using var document = JsonDocument.Parse(json, new JsonDocumentOptions { CommentHandling = JsonCommentHandling.Disallow });
        var root = document.RootElement;
        Properties(root, "schemaVersion", "gameId", "primitives");
        if (root.GetProperty("schemaVersion").ValueKind != JsonValueKind.Number || root.GetProperty("schemaVersion").GetInt32() != 1)
            throw new InvalidDataException("Primitive catalog schemaVersion must be 1.");
        if (root.GetProperty("gameId").ValueKind != JsonValueKind.String || root.GetProperty("gameId").GetString() != "wizard101")
            throw new InvalidDataException("Primitive catalog gameId must be wizard101.");
        var items = root.GetProperty("primitives");
        if (items.ValueKind != JsonValueKind.Array || items.GetArrayLength() is < 1 or > MaxPrimitives)
            throw new InvalidDataException("Primitive catalog needs 1 to 64 primitives.");
        var result = new List<W101Primitive>();
        var ids = new HashSet<string>(StringComparer.Ordinal);
        foreach (var item in items.EnumerateArray())
        {
            Properties(item, "id", "key", "description", "requires", "expectChanged");
            var id = Text(item, "id", 64);
            if (!IdPattern().IsMatch(id) || !ids.Add(id)) throw new InvalidDataException("Primitive ids must be unique lowercase dotted names.");
            var key = Text(item, "key", 16);
            if (!Keys.Contains(key)) throw new InvalidDataException("Primitive key has no addressed binding.");
            var description = Text(item, "description", 160);
            var requiresElement = item.GetProperty("requires");
            if (requiresElement.ValueKind != JsonValueKind.Object) throw new InvalidDataException("requires must be an object.");
            var requires = new Dictionary<string, bool>(StringComparer.Ordinal);
            foreach (var property in requiresElement.EnumerateObject())
            {
                if (!States.Contains(property.Name) || property.Value.ValueKind is not (JsonValueKind.True or JsonValueKind.False) ||
                    !requires.TryAdd(property.Name, property.Value.GetBoolean()))
                    throw new InvalidDataException("requires accepts each known state once, as true or false.");
            }
            var expectElement = item.GetProperty("expectChanged");
            if (expectElement.ValueKind != JsonValueKind.Array || expectElement.GetArrayLength() is < 1 or > 5)
                throw new InvalidDataException("expectChanged needs 1 to 5 states.");
            var expect = new List<string>();
            foreach (var state in expectElement.EnumerateArray())
            {
                var name = state.ValueKind == JsonValueKind.String ? state.GetString() : null;
                if (name is null || !States.Contains(name) || expect.Contains(name))
                    throw new InvalidDataException("expectChanged accepts each known state once.");
                expect.Add(name);
            }
            result.Add(new(id, key, description, requires, expect));
        }
        return result;
    }

    private static void Properties(JsonElement element, params string[] expected)
    {
        if (element.ValueKind != JsonValueKind.Object) throw new InvalidDataException("Expected a JSON object.");
        var seen = new HashSet<string>(StringComparer.Ordinal);
        foreach (var property in element.EnumerateObject())
            if (!expected.Contains(property.Name) || !seen.Add(property.Name))
                throw new InvalidDataException("Unknown or duplicate primitive catalog property.");
        if (seen.Count != expected.Length) throw new InvalidDataException("Missing primitive catalog property.");
    }

    private static string Text(JsonElement element, string name, int maximum)
    {
        var value = element.GetProperty(name);
        var text = value.ValueKind == JsonValueKind.String ? value.GetString() : null;
        if (string.IsNullOrWhiteSpace(text) || text.Length > maximum || text.Any(char.IsControl))
            throw new InvalidDataException($"Primitive {name} must be short, visible text.");
        return text;
    }

    [GeneratedRegex("^[a-z0-9][a-z0-9.-]{2,63}$")]
    private static partial Regex IdPattern();
}
