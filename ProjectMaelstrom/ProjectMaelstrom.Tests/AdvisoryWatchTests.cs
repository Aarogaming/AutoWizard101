using System.Text.Json;
using ProjectMaelstrom.Utilities;

namespace ProjectMaelstrom.Tests;

public sealed class AdvisoryWatchTests
{
    [Theory]
    [InlineData(-1, false)]
    [InlineData(0, true)]
    [InlineData(150, true)]
    [InlineData(151, false)]
    public void PairUsesSourceFrameTime(int delayMs, bool expected)
    {
        var tree = DateTime.UtcNow.Ticks;
        Assert.Equal(expected, W101AdvisoryWatch.Paired(tree, tree + delayMs * TimeSpan.TicksPerMillisecond));
    }

    [Theory]
    [InlineData(false, "waiting-for-planning-hand")]
    [InlineData(true, "waiting-for-fresh-live-observation")]
    public async Task OnlyReviewedLiveTreesReachThePlanningGate(bool wrongSource, string state)
    {
        var now = DateTime.UtcNow.Ticks;
        var target = new WizwalkerTarget(42, 123, 100, "WizardGraphicalClient", "fixture", new string('a', 64));
        Dictionary<string, bool?> states = new() { ["interactionPrompt"] = false, ["dialogue"] = false, ["menu"] = false, ["nativeIdle"] = true };
        var read = new W101UiTreeResult(1, "fixture", W101UiTreeOperation.Version, wrongSource ? "offline" : WizwalkerOperation.SourceSha256,
            target, "observed", "fixture", false, states, now, now, 1000, true, true, 5, 2, 0, new(states));
        var report = JsonSerializer.SerializeToElement(await W101AdvisoryWatch.ReviewAsync(target, read, "", default));
        Assert.Equal(state, report.GetProperty("state").GetString());
    }
}
