using System.Drawing;
using ProjectMaelstrom.Utilities;
using Xunit;

namespace ProjectMaelstrom.Tests;

/// <summary>Conformance tests every Fairgrounds game inherits: the shared cycle table must reach native
/// Idle from any screen, survive focus loss, handle the rewards outro and the end page, and repeat rounds.</summary>
public sealed class W101FairgroundsCycleTests
{
    private static string Source(params string[] parts)
    {
        for (var dir = new DirectoryInfo(AppContext.BaseDirectory); dir is not null; dir = dir.Parent)
        {
            var candidate = Path.Combine([dir.FullName, "ProjectMaelstrom", "ProjectMaelstrom", .. parts]);
            if (File.Exists(candidate) || Directory.Exists(candidate)) return candidate;
        }
        throw new FileNotFoundException(string.Join('/', parts));
    }

    private static W101FairgroundsCycle Cycle() => W101FairgroundsCycle.Load(Source("Resources", "Fairgrounds", "cycle.json"));

    /// <summary>Simulates the game: each action leads to the next screen (first expected), with
    /// optional disturbances injected. Returns the actions taken until Done.</summary>
    private static List<FairgroundsCycleAction> Run(W101FairgroundsCycle cycle, FairgroundsScreen start, int rounds,
        Func<int, FairgroundsScreen?>? disturb = null, bool rewardsAfterRound = true)
    {
        var actions = new List<FairgroundsCycleAction>();
        var screen = start;
        var played = 0;
        for (var step = 0; step < 80; step++)
        {
            if (disturb?.Invoke(step) is { } injected) screen = injected;
            var row = cycle.Decide(screen, played < rounds);
            actions.Add(row.Action);
            screen = row.Action switch
            {
                FairgroundsCycleAction.Done => FairgroundsScreen.Idle,
                FairgroundsCycleAction.Open => FairgroundsScreen.Selector,
                FairgroundsCycleAction.SelectTile => FairgroundsScreen.PlayPage,
                FairgroundsCycleAction.Play => FairgroundsScreen.Board,
                FairgroundsCycleAction.PlayRound => (++played, rewardsAfterRound).Item2 ? FairgroundsScreen.Rewards : FairgroundsScreen.PlayPage,
                FairgroundsCycleAction.Continue => FairgroundsScreen.PlayPage,
                FairgroundsCycleAction.Close or FairgroundsCycleAction.CloseSelector => FairgroundsScreen.Sigil,
                FairgroundsCycleAction.RestoreIdle => FairgroundsScreen.Idle,
                FairgroundsCycleAction.Wait or FairgroundsCycleAction.Resume => screen == FairgroundsScreen.Away ||
                    screen == FairgroundsScreen.Unknown || screen == FairgroundsScreen.Loading ? FairgroundsScreen.PlayPage : screen,
                _ => screen
            };
            if (row.Action == FairgroundsCycleAction.Done) return actions;
        }
        throw new Xunit.Sdk.XunitException("cycle did not reach Done: " + string.Join(",", actions));
    }

    [Fact]
    public void TableCoversEveryScreenAndLoadsStrictly()
    {
        var cycle = Cycle();
        Assert.Equal(Enum.GetValues<FairgroundsScreen>().Length * 2, cycle.Rows.Count);
        Assert.Throws<InvalidDataException>(() => W101FairgroundsCycle.Parse("""{"version":1,"rows":[{"screen":"Idle","roundsLeft":true,"action":"Open","expect":[]}]}"""));
    }

    [Theory]
    [InlineData("Idle")]
    [InlineData("Sigil")]
    [InlineData("Selector")]
    [InlineData("PlayPage")]
    [InlineData("Board")]
    [InlineData("Rewards")]
    [InlineData("Loading")]
    [InlineData("Unknown")]
    [InlineData("Away")]
    public void PicksUpFromAnyScreenAndEndsAtIdle(string startName)
    {
        var start = Enum.Parse<FairgroundsScreen>(startName);
        var actions = Run(Cycle(), start, rounds: 2);
        Assert.Equal(FairgroundsCycleAction.Done, actions[^1]);
        Assert.Equal(2, actions.Count(action => action == FairgroundsCycleAction.PlayRound));
    }

    [Fact]
    public void AltTabMidCycleResumesInsteadOfAbandoning()
    {
        var actions = Run(Cycle(), FairgroundsScreen.Board, rounds: 2, step => step is 1 or 4 ? FairgroundsScreen.Away : null);
        Assert.Contains(FairgroundsCycleAction.Resume, actions);
        Assert.Equal(FairgroundsCycleAction.Done, actions[^1]);
    }

    [Fact]
    public void EndPageWithoutRewardsAlsoRepeatsThenCloses()
    {
        var actions = Run(Cycle(), FairgroundsScreen.PlayPage, rounds: 3, rewardsAfterRound: false);
        Assert.Equal(3, actions.Count(action => action == FairgroundsCycleAction.PlayRound));
        Assert.Contains(FairgroundsCycleAction.Close, actions);
    }

    [Fact]
    public void RewardsOutroAlwaysContinuesNeverStalls()
    {
        var cycle = Cycle();
        Assert.Equal(FairgroundsCycleAction.Continue, cycle.Decide(FairgroundsScreen.Rewards, true).Action);
        Assert.Equal(FairgroundsCycleAction.Continue, cycle.Decide(FairgroundsScreen.Rewards, false).Action);
    }

    [Fact]
    public void WrapperReadingsMapToCycleScreensForAnyGame()
    {
        var frame = new ModuleVisualFrame("a", 1, new(2544, 1372), new("t", "g", "f"), "selected-window-capture");
        foreach (var game in new[] { W101FairgroundsGame.SkullRiders, W101FairgroundsGame.DoodleDoug, W101FairgroundsGame.HotShots })
        {
            Assert.Equal(FairgroundsScreen.PlayPage, W101FairgroundsCycle.ScreenOf(new(frame, game.Instructions, [], [], "x"), game));
            Assert.Equal(FairgroundsScreen.Board, W101FairgroundsCycle.ScreenOf(new(frame, game.Board, [], [], "x"), game));
            Assert.Equal(FairgroundsScreen.Rewards, W101FairgroundsCycle.ScreenOf(new(frame, game.Rewards, [], [], "x"), game));
        }
        Assert.Equal(FairgroundsScreen.Sigil, W101FairgroundsCycle.ScreenOf(new(frame, "OutsideCandidate", [], [], "x"), W101FairgroundsGame.SkullRiders));
        Assert.Equal(FairgroundsScreen.Unknown, W101FairgroundsCycle.ScreenOf(new(frame, "Unknown", [], [], "x"), W101FairgroundsGame.SkullRiders));
    }

    /// <summary>Opt-in: real captures listed in MAELSTROM_CYCLE_PLAYPAGES (';'-separated) must classify as
    /// PlayPage through the shared panel templates; MAELSTROM_CYCLE_BOARDS (full-window Skull Riders frames)
    /// must classify as an active board (close X, no PLAY!).</summary>
    [Fact]
    public void RealScreensClassifyThroughTheSharedPanel()
    {
        var pages = Environment.GetEnvironmentVariable("MAELSTROM_CYCLE_PLAYPAGES");
        var boards = Environment.GetEnvironmentVariable("MAELSTROM_CYCLE_BOARDS");
        if (string.IsNullOrEmpty(pages) && string.IsNullOrEmpty(boards)) return;
        using var panel = new W101FairgroundsPanel(Source("Resources", "Templates", "Fairgrounds"));
        foreach (var path in (pages ?? "").Split(';', StringSplitOptions.RemoveEmptyEntries))
        {
            using var image = new Bitmap(path);
            Assert.True(panel.Read(image) is { Play: not null, Close: not null }, $"not a PlayPage: {path}");
        }
        var boardHits = 0;
        var boardFrames = 0;
        foreach (var path in (boards ?? "").Split(';', StringSplitOptions.RemoveEmptyEntries))
        {
            using var image = new Bitmap(path);
            boardFrames++;
            if (panel.Read(image) is { Play: null, Close: not null }) boardHits++;
        }
        Assert.True(boardFrames == 0 || boardHits >= boardFrames * 0.9, $"board close found on {boardHits}/{boardFrames}");
    }
}
