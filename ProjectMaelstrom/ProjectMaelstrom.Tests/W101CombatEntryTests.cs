using System.Drawing;
using ProjectMaelstrom.Utilities;

namespace ProjectMaelstrom.Tests;

public sealed class W101CombatEntryTests
{
    [Theory]
    [InlineData(null, "123")]
    [InlineData("456", null)]
    public async Task CastPilotWithoutAnExactExistingDuelRejectsBeforeOpeningTheGame(string? wizard, string? duel)
    {
        var unused = new GameWindow(0, 0, 0, "", "");
        var error = await Assert.ThrowsAsync<InvalidOperationException>(() =>
            W101CombatEntry.RunSoloPilotAsync(unused, "", "", wizard, duel));
        Assert.Equal(W101CombatEntry.StandaloneEntryBlocked, error.Message);
    }

    private const string Outside = """
        {"kind":"tree","complete":true,"statesObservedUtcTicks":100,"states":{"nativeIdle":false,"menu":false,"dialogue":false},
        "combatContext":{"schemaVersion":1,"planningVisible":false,"handVisible":false,"controls":[]}}
        """;

    [Fact]
    public void ExplicitClearReadAllowsAnApproachButLoadingRevokesIt()
    {
        var sample = Assert.IsType<W101CombatEntry.Sample>(W101CombatEntry.ParseLine(Outside, null));
        Assert.True(sample.Outside);
        Assert.False(sample.CombatVisible);
        Assert.Same(sample, W101CombatEntry.ParseLine("""{"kind":"loading","loading":false}""", sample));
        Assert.Null(W101CombatEntry.ParseLine("""{"kind":"loading","loading":true}""", sample));
        Assert.Null(W101CombatEntry.ParseLine(Outside.Replace("\"complete\":true", "\"complete\":false"), sample));
    }

    [Theory]
    [InlineData("menu")]
    [InlineData("nativeIdle")]
    [InlineData("dialogue")]
    public void MenusDialogueAndIdleWithholdMovement(string name)
    {
        var sample = Assert.IsType<W101CombatEntry.Sample>(
            W101CombatEntry.ParseLine(Outside.Replace($"\"{name}\":false", $"\"{name}\":true"), null));
        Assert.False(sample.Outside);
        Assert.Equal(name == "nativeIdle", sample.NativeIdle);
    }

    [Fact]
    public void ACombatantStopsMovementBeforeTheRoundCanBeRead()
    {
        var sample = Assert.IsType<W101CombatEntry.Sample>(W101CombatEntry.ParseLine(
            Outside.Replace("[]", """[{"kind":"combatant-container"}]"""), null));
        Assert.True(sample.CombatVisible);
        Assert.False(sample.Outside);
        Assert.Null(sample.PlanningRound);
    }

    [Fact]
    public void MenuFlagRequiresFreshIdlePixelsForOnlyTheFirstPulse()
    {
        var state = Assert.IsType<W101CombatEntry.Sample>(W101CombatEntry.ParseLine(
            Outside.Replace("\"menu\":false", "\"menu\":true"), null));
        Assert.True(W101CombatEntry.CanMove(state, true, true, 300, 100));
        Assert.False(W101CombatEntry.CanMove(state, true, false, 300, 100));
        Assert.False(W101CombatEntry.CanMove(state, true, true, 4001, 100));
        Assert.False(W101CombatEntry.CanMove(state, false, true, 300, 100));
        Assert.False(W101CombatEntry.CanMove(state, true, true, 300, 20_000_101));
    }

    [Fact]
    public void GraphicsOptionsRequiresOrderedCenterPanelLabels()
    {
        var size = new Size(1280, 720);
        PetDanceMenuWord[] labels = [new("Graphics", new(610, 166, 54, 14)),
            new("Resolution", new(468, 248, 78, 15)), new("Fullscreen", new(469, 279, 76, 15))];
        Assert.True(W101CombatEntry.GraphicsOptions(size, labels));
        Assert.False(W101CombatEntry.GraphicsOptions(size, labels[..2]));
        labels[2] = labels[2] with { Bounds = new(115, 279, 76, 15) };
        Assert.False(W101CombatEntry.GraphicsOptions(size, labels));
    }

    [Fact]
    public void SoloPilotRequiresThreeDistinctOwnersAndNoSecondWizard()
    {
        var pips = new[] { "generic", "power", "balance", "death", "fire", "ice", "life", "myth", "storm", "shadow" }
            .ToDictionary(name => name, _ => 0);
        W101CombatParticipantCandidate Participant(int index, bool player, int team) =>
            new(index, index.ToString(System.Globalization.CultureInfo.InvariantCulture), "4", team, player,
                5, 100, 100, false, pips, true, null);
        W101CombatFieldCandidates fields = new(1, "deimos-development-df2283f", "source-layout-only", false, null, null, null, [],
            [Participant(1, true, 0), Participant(2, false, 1), Participant(3, false, 1)], [], 0, 0);
        W101CombatDuelCandidates duel = new(1, "deimos-development-df2283f", "source-layout-only", false, "matched", null,
            "12", "planning", 2, 1, ["1", "2", "3"], null, null, 0, 0);
        W101CombatUiContext context = new(1, "structural-unqualified", "raw-layout-unqualified", false, false, true, true,
            [.. Enumerable.Range(1, 3).Select(i => new W101CombatUiControl(i, null, "CombatantControl", "combatant-container", null, true, true))], fields, duel);
        Assert.True(W101SoloCastPilot.NamedSolo(new(100, context), "1", "12"));
        Assert.False(W101SoloCastPilot.NamedSolo(new(100, context), "1", "13"));
        Assert.False(W101SoloCastPilot.NamedSolo(new(100, context), "2", "12"));
        fields.Participants[2] = Participant(3, true, 0);
        Assert.False(W101SoloCastPilot.NamedSolo(new(100, context), "1", "12"));
    }
}
