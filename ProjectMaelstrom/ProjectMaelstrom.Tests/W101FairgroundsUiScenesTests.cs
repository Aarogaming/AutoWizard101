using ProjectMaelstrom.Utilities;
using Xunit;

namespace ProjectMaelstrom.Tests;

public sealed class W101FairgroundsUiScenesTests
{
    private static W101UiWindow[] Visible(params string[] names) => names.Select(n => new W101UiWindow(n, true)).ToArray();

    [Fact]
    public void EachScreenHasItsOwnBackendSignature()
    {
        Assert.Equal("Sigil", W101FairgroundsUiScenes.Classify(Visible("NPCRangeWin", "idleMessage"), "Mini Game Sigil").Scene);
        Assert.Equal("Selector", W101FairgroundsUiScenes.Classify(Visible("mainwindow", "exit", "instructionText", "game0", "game3"), null).Scene);
        var page = W101FairgroundsUiScenes.Classify(Visible("MinigameInterface", "mg_int_play", "mg_int_exit", "mg_int_high_scores"), null);
        Assert.Equal(("PlayPage", "high-scores"), (page.Scene, page.Variant));
        Assert.Contains("mg_int_play", page.Buttons);
        Assert.Equal("Board", W101FairgroundsUiScenes.Classify(Visible("MinigameWindow", "QuitButton"), null).Scene);
        Assert.Equal("Rewards", W101FairgroundsUiScenes.Classify(Visible("rewards_exit", "gameName", "slot1icon"), null).Scene);
    }

    [Fact]
    public void HiddenWindowsDoNotCountAndUnknownIsNeverGuessed()
    {
        Assert.Equal("Unknown", W101FairgroundsUiScenes.Classify([new("MinigameWindow", false), new("QuitButton", false)], null).Scene);
        Assert.Equal("Unknown", W101FairgroundsUiScenes.Classify(Visible("NPCRangeWin"), "Talk to Gamma").Scene);   // another NPC, not the sigil
        Assert.Equal("Unknown", W101FairgroundsUiScenes.Classify(Visible("MinigameWindow", "QuitButton", "rewards_exit", "gameName"), null).Scene);
    }

    /// <summary>Opt-in: MAELSTROM_UI_SURVEY points at a run's ui-survey folder (folders named NN-graph-Scene).
    /// Every saved tree must classify as the scene the routine observed by pixels at that moment.</summary>
    [Fact]
    public void RealSurveyTreesMatchTheObservedScreens()
    {
        var root = Environment.GetEnvironmentVariable("MAELSTROM_UI_SURVEY");
        if (string.IsNullOrEmpty(root) || !Directory.Exists(root)) return;
        var checkedCount = 0;
        foreach (var folder in Directory.GetDirectories(root))
        {
            var expected = Path.GetFileName(folder).Split('-')[^1];
            var file = Directory.GetFiles(folder, "ui-observations.jsonl", SearchOption.AllDirectories).FirstOrDefault();
            if (file is null || W101FairgroundsUiScenes.Load(file) is not { } tree) continue;
            var scene = W101FairgroundsUiScenes.Classify(tree.Windows, tree.Title);
            Assert.True(scene.Scene == expected, $"{Path.GetFileName(folder)}: UI tree says {scene.Scene} ({scene.Reason})");
            checkedCount++;
        }
        Assert.True(checkedCount >= 5, $"only {checkedCount} trees checked");
    }
}
