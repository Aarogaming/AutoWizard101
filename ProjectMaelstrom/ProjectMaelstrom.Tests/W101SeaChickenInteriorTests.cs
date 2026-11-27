using System.Text.Json;
using ProjectMaelstrom.Utilities;

namespace ProjectMaelstrom.Tests;

public sealed class W101SeaChickenInteriorTests
{
    private static readonly WizwalkerTarget Target = new(1234, 44, 100, "WizardGraphicalClient", "game.exe", new string('a', 64));

    [Theory]
    [InlineData(4470.89746, 4180.7627, 410.682, 4.7756, true)]
    [InlineData(4550, 4176, 410, 4.7756, true)]
    [InlineData(4470, 4220, 410, 4.7756, false)]
    [InlineData(4470, 4180, 410, 3, false)]
    [InlineData(5300, 4180, 410, 4.7756, false)]
    [InlineData(4470, 4180, 430, 4.7756, false)]
    [InlineData(double.NaN, 4180, 410, 4.7756, false)]
    public void PulseRequiresObservedDeckLaneAndDirection(double x, double y, double z, double yaw, bool allowed)
    {
        Assert.Equal(allowed, W101SeaChickenInterior.ForwardMilliseconds(new(x, y, z), yaw) > 0);
    }

    [Fact]
    public void MissingAndUnreadablePlanningEvidenceCannotQualifyApproach()
    {
        Assert.False(W101SeaChickenInterior.PlanningEvidence(null, Target, W101SeaChickenInterior.LukeOwner, out _));
        var path = Path.GetTempFileName();
        try
        {
            File.WriteAllText(path, "{");
            Assert.False(W101SeaChickenInterior.PlanningEvidence(path, Target, W101SeaChickenInterior.LukeOwner, out var reason));
            Assert.Equal("planning-evidence-unreadable", reason);
        }
        finally { File.Delete(path); }
    }

    [Theory]
    [InlineData(false, false, true)]
    [InlineData(true, false, false)]
    [InlineData(false, true, false)]
    public void OnlySameBuildAndOpposingTeamQualifyPairedHand(bool changedBuild, bool sameTeam, bool accepted)
    {
        var folder = Path.Combine(Path.GetTempPath(), "maelstrom-ship-" + Guid.NewGuid().ToString("N"));
        var worker = Directory.CreateDirectory(Path.Combine(folder, "live-combat-read-001")).FullName;
        try
        {
            long ticks = DateTime.UtcNow.Ticks;
            string wizard = W101SeaChickenInterior.LukeOwner;
            string[] owners = [wizard, "42"];
            const string layout = "deimos-development-df2283f";
            var pips = "generic power balance death fire ice life myth storm shadow".Split().ToDictionary(key => key, _ => 0);
            var fields = new W101CombatFieldCandidates(1, layout, "source-layout-only", false, null, null, null,
                [new(1, 10, 22, "Fireblade", "Charm", 1, 100, 0, false, false, true, null, null, [])],
                [new(2, wizard, "1", 0, true, 1, 400, 400, false, pips, true, null),
                 new(3, "42", "2", sameTeam ? 0 : 1, false, 1, 100, 100, false, pips, true, null)], [], 1, 1);
            var context = new W101CombatUiContext(1, "source-layout-only", "raw", false, false, true, true,
                [new(1, null, "card", "hand-descendant", null, true, true),
                 new(2, null, "wizard", "combatant-container", null, true, true),
                 new(3, null, "enemy", "combatant-container", null, true, true)], fields,
                new(1, layout, "source-layout-only", false, "matched", null, "1234", "planning", 2, 1, owners, null, null, 12, 1));
            var snapshot = new W101CombatSnapshot("turn", Target, "1234", 1, "geometry", ticks, W101CombatPhase.Planning,
                [new("one", "spell:22", W101CombatControlRole.Card, default, true), new("enemy", "42", W101CombatControlRole.Enemy, default, false)],
                CleanupConfirmed: true, PlannerInput: JsonSerializer.SerializeToElement(new { }), PlayerSubjectId: wizard);
            var read = new W101UiTreeResult(1, "run", "read", "", Target, "observed", "", false, new(), ticks, ticks,
                200, true, true, 2, 2, 0, new(), CombatContext: context);
            var path = Path.Combine(folder, "combat-observation-001.json");
            GameExperiments.WriteAtomic(path, snapshot);
            GameExperiments.WriteAtomic(Path.Combine(worker, "ui-result.json"), read);
            File.WriteAllText(Path.Combine(worker, "ui-observations.jsonl"), JsonSerializer.Serialize(new { statesObservedUtcTicks = ticks, combatContext = context }));
            var target = changedBuild ? Target with { ImageSha256 = new string('b', 64) } : Target;
            Assert.Equal(accepted, W101SeaChickenInterior.PlanningEvidence(path, target, wizard, out _));
        }
        finally { Directory.Delete(folder, true); }
    }

    [Fact]
    public void RecoveryRequiresIndependentCurrentWizardZoneAndNoCombat()
    {
        long now = DateTime.UtcNow.Ticks;
        var zone = JsonSerializer.SerializeToElement(new
        {
            zoneName = "Housing/CardPromo/GS_Fantasy_Castle",
            ownerBinding = "registry-owner-endpoints-matched",
            wizardOwnership = new { ownerMatched = true, characterKey = W101SeaChickenInterior.LukeSubject }
        });
        var pose = new W101PoseCandidate("archived-wizwalker-actor-body", "candidate", false, false, new(0, 0, 0), 0, now, 6, 72, zone);
        Dictionary<string, bool?> states = new() { ["menu"] = false, ["dialogue"] = false };
        var context = new W101CombatUiContext(1, "candidate", "raw", false, false, false, false, []);
        var read = new W101UiTreeResult(1, "visit", "read", "", Target, "observed", "", false, states,
            now, now, 200, true, true, 2, 2, 0, states, CombatContext: context, PoseCandidate: pose);
        Assert.True(W101SeaChickenInterior.IsRecoveryLanding(read, W101SeaChickenInterior.LukeOwner));
        Assert.False(W101SeaChickenInterior.IsRecoveryLanding(read, "another-owner"));
        Assert.False(W101SeaChickenInterior.IsRecoveryLanding(read with { Loading = true }, W101SeaChickenInterior.LukeOwner));
        Assert.False(W101SeaChickenInterior.IsRecoveryLanding(read with { StatesObservedUtcTicks = now - TimeSpan.FromSeconds(9).Ticks }, W101SeaChickenInterior.LukeOwner));
        Assert.False(W101SeaChickenInterior.IsRecoveryLanding(read with { CombatContext = context with { HandVisible = true } }, W101SeaChickenInterior.LukeOwner));
        Assert.False(W101SeaChickenInterior.IsRecoveryLanding(read with { PoseCandidate = pose with { ZoneCandidate = null } }, W101SeaChickenInterior.LukeOwner));
    }
}
