using System.Text.Json;
namespace ProjectMaelstrom.Utilities;

/// <summary>G2/G3 slice: load a validated game pack (schema 2, tools/game_packs.py: id,
/// title, gameId, actions[{id,title,key,duration_ms}]) and bind it to the W101 adapter.
/// Reads the pack manifest offline; binds actions via W101PackActionBinder. No dispatch.
/// </summary>
internal sealed record W101AdapterBinding(IGameAdapter Adapter, W101PackActionBinder Binder, IReadOnlyList<PackBoundAction> Actions);

internal static class W101PackAdapterLoader
{
    internal static W101AdapterBinding Bind(string packPath, W101Adapter adapter)
    {
        var pack = JsonDocument.Parse(File.ReadAllText(Path.GetFullPath(packPath))).RootElement;
        var actions = new List<PackBoundAction>();
        if (pack.TryGetProperty("actions", out var arr) && arr.ValueKind == JsonValueKind.Array)
        {
            foreach (var a in arr.EnumerateArray())
            {
                if (a.TryGetProperty("id", out var id) && a.TryGetProperty("key", out var key)
                    && a.TryGetProperty("duration_ms", out var dur))
                    actions.Add(new PackBoundAction(id.GetString() ?? "", key.GetString() ?? "", (int)dur.GetInt32()));
            }
        }
        var binder = new W101PackActionBinder(adapter.Actions);
        return new W101AdapterBinding(adapter, binder, binder.Bind(actions.Select(a => (a.Id, a.Key, a.DurationMs))));
    }
}
