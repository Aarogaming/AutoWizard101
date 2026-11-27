using System.Text.Json;

namespace ProjectMaelstrom.Utilities;

/// <summary>One visible/hidden window from a client UI-tree read.</summary>
internal sealed record W101UiWindow(string Name, bool Visible, string? Text = null);

/// <summary>A Fairgrounds screen read from the client's own UI tree (backend), with the buttons the client
/// reports as present. Pixels remain the in-game detail source and an independent cross-check.</summary>
internal sealed record W101FairgroundsUiScene(string Scene, IReadOnlySet<string> Buttons, string? Variant, string Reason);

/// <summary>Maps UI-tree windows to the shared routine-graph screens (Sigil, Selector, PlayPage, Board, Rewards).
/// Signatures measured on a live Potion Motion cycle (build 12fe6958, 2026-11-26): each screen has windows that
/// are visible only there. An unmatched or ambiguous tree is Unknown (never guessed).</summary>
internal static class W101FairgroundsUiScenes
{
    private static readonly (string Scene, string[] Required, string[] Buttons)[] Signatures =
    [
        ("Rewards", ["rewards_exit", "gameName"], ["rewards_exit"]),
        ("Board", ["MinigameWindow", "QuitButton"], ["QuitButton"]),
        ("PlayPage", ["MinigameInterface", "mg_int_play", "mg_int_exit"], ["mg_int_play", "mg_int_exit", "mg_int_pg_right", "mg_int_pg_left", "mg_int_high_scores"]),
        ("Selector", ["mainwindow", "exit", "instructionText", "game0"], ["exit", "game0", "game1", "game2", "game3", "game4", "game5", "game6", "game7", "game8"]),
        ("Sigil", ["NPCRangeWin"], [])
    ];

    internal static W101FairgroundsUiScene Classify(IEnumerable<W101UiWindow> windows, string? interactionTitle)
    {
        var visible = windows.Where(w => w.Visible).Select(w => w.Name).ToHashSet(StringComparer.Ordinal);
        var matches = Signatures.Where(s => s.Required.All(visible.Contains)).ToArray();
        if (matches.Length != 1)
            return new("Unknown", new HashSet<string>(), null, matches.Length == 0 ? "no-signature" : "ambiguous:" + string.Join(",", matches.Select(m => m.Scene)));
        var match = matches[0];
        if (match.Scene == "Sigil" && interactionTitle != "Mini Game Sigil")
            return new("Unknown", new HashSet<string>(), null, "npc-range-not-minigame-sigil");
        var buttons = match.Buttons.Where(visible.Contains).ToHashSet(StringComparer.Ordinal);
        string? variant = match.Scene switch
        {
            "PlayPage" when visible.Contains("mg_int_high_scores") => "high-scores",
            "PlayPage" when visible.Contains("mg_int_instructions") => "instructions",
            "Sigil" when visible.Contains("idleMessage") => "idle",
            _ => null
        };
        return new(match.Scene, buttons, variant, "ui-tree-signature");
    }

    /// <summary>Reads the last tree sample from a UI-tree read's <c>ui-observations.jsonl</c>.</summary>
    internal static (IReadOnlyList<W101UiWindow> Windows, string? Title)? Load(string observationsPath)
    {
        if (!File.Exists(observationsPath)) return null;
        var last = File.ReadLines(observationsPath).LastOrDefault(line => !string.IsNullOrWhiteSpace(line));
        if (last is null) return null;
        using var document = JsonDocument.Parse(last);
        var root = document.RootElement;
        if (!root.TryGetProperty("nodes", out var nodes) || nodes.ValueKind != JsonValueKind.Array) return null;
        var windows = new List<W101UiWindow>();
        foreach (var node in nodes.EnumerateArray())
        {
            var name = node.TryGetProperty("name", out var n) && n.ValueKind == JsonValueKind.String ? n.GetString() : null;
            if (string.IsNullOrEmpty(name)) continue;
            var visible = node.TryGetProperty("visible", out var v) && v.ValueKind == JsonValueKind.True;
            var text = node.TryGetProperty("text", out var t) && t.ValueKind == JsonValueKind.String ? t.GetString() : null;
            windows.Add(new(name, visible, text));
        }
        var title = root.TryGetProperty("interactionTitle", out var it) && it.ValueKind == JsonValueKind.String ? it.GetString() : null;
        return (windows, title);
    }
}
