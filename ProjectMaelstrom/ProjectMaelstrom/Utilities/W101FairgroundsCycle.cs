using System.Text.Json;
using System.Text.Json.Serialization;

namespace ProjectMaelstrom.Utilities;

/// <summary>Screens of the shared Fairgrounds cycle, the same for every minigame.
/// Away means the window lost focus or the user is active (NORMAL mode pauses, then resumes).</summary>
internal enum FairgroundsScreen { Idle, Sigil, Selector, PlayPage, Board, Rewards, Loading, Unknown, Away }

/// <summary>One step toward the goal from a screen.</summary>
internal enum FairgroundsCycleAction { Open, SelectTile, Play, PlayRound, Close, Continue, CloseSelector, RestoreIdle, Wait, Resume, Done }

internal sealed record FairgroundsCycleRow(FairgroundsScreen Screen, bool RoundsLeft, FairgroundsCycleAction Action,
    FairgroundsScreen[] Expect);

/// <summary>SUPERSEDED by the routine graphs (Resources/Routines/fairgrounds-*.json, W101FairgroundsRoutineHost);
/// not used by the Fairgrounds runtime. Kept only because MaelstromUnifiedHost (another agent's untracked work)
/// still references it; remove once that is migrated. The data-driven Fairgrounds cycle (Resources/Fairgrounds/cycle.json): from whatever screen is
/// observed, the one action that moves toward "N rounds, then native Idle". Starting anywhere in the cycle
/// is valid, so a run dropped by a timeout, takeover or crash picks up where it left off.</summary>
internal sealed class W101FairgroundsCycle
{
    private static readonly JsonSerializerOptions Json = new()
    {
        PropertyNameCaseInsensitive = true,
        Converters = { new JsonStringEnumConverter() }
    };

    private readonly Dictionary<(FairgroundsScreen, bool), FairgroundsCycleRow> _rows;

    private W101FairgroundsCycle(IEnumerable<FairgroundsCycleRow> rows) =>
        _rows = rows.ToDictionary(row => (row.Screen, row.RoundsLeft));

    internal IReadOnlyCollection<FairgroundsCycleRow> Rows => _rows.Values;

    internal static string DefaultPath() => Path.Combine(AppContext.BaseDirectory, "Resources", "Fairgrounds", "cycle.json");

    private sealed record File(int Version, FairgroundsCycleRow[] Rows);

    /// <summary>Strict load: every screen needs exactly one row for "rounds left" and one for "done".</summary>
    internal static W101FairgroundsCycle Parse(string json)
    {
        var file = JsonSerializer.Deserialize<File>(json, Json) ?? throw new InvalidDataException("Empty Fairgrounds cycle.");
        if (file.Version != 1 || file.Rows is not { Length: > 0 } rows) throw new InvalidDataException("Unsupported Fairgrounds cycle.");
        foreach (var row in rows)
            if (!Enum.IsDefined(row.Screen) || !Enum.IsDefined(row.Action) || row.Expect is null || row.Expect.Any(screen => !Enum.IsDefined(screen)))
                throw new InvalidDataException("Fairgrounds cycle row has an unknown screen or action.");
        if (rows.GroupBy(row => (row.Screen, row.RoundsLeft)).Any(group => group.Count() > 1))
            throw new InvalidDataException("Fairgrounds cycle has a duplicate row.");
        foreach (var screen in Enum.GetValues<FairgroundsScreen>())
            foreach (var roundsLeft in new[] { true, false })
                if (!rows.Any(row => row.Screen == screen && row.RoundsLeft == roundsLeft))
                    throw new InvalidDataException($"Fairgrounds cycle has no row for {screen} (rounds left: {roundsLeft}).");
        return new(rows);
    }

    internal static W101FairgroundsCycle Load(string path) => Parse(System.IO.File.ReadAllText(path));

    internal FairgroundsCycleRow Decide(FairgroundsScreen screen, bool roundsLeft) => _rows[(screen, roundsLeft)];

    /// <summary>Maps a wrapper reading of the current game to a cycle screen.</summary>
    internal static FairgroundsScreen ScreenOf(ModuleVisualRecognition seen, W101FairgroundsGame game)
    {
        if (seen.Scene == game.Instructions || seen.Scene == game.Scores) return FairgroundsScreen.PlayPage;
        if (seen.Scene == game.Board) return FairgroundsScreen.Board;
        if (seen.Scene == game.Rewards) return FairgroundsScreen.Rewards;
        return seen.Scene switch
        {
            "NativeIdle" when seen.VisualFacts.Contains(W101FairgroundsSelector.VisibleFact) => FairgroundsScreen.Selector,
            W101FairgroundsSelector.Scene => FairgroundsScreen.Selector,
            "NativeIdle" => FairgroundsScreen.Idle,
            "OutsideCandidate" => FairgroundsScreen.Sigil,
            "Loading" => FairgroundsScreen.Loading,
            _ => FairgroundsScreen.Unknown
        };
    }
}
