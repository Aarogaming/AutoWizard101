using ProjectMaelstrom.Utilities;
using System.Text.Json;

namespace ProjectMaelstrom.Tests;

public sealed class W101BattleCardReplayTests
{
    [Theory]
    [InlineData("rust-replay", false)]
    [InlineData("mcts", true)]
    [InlineData("pass", true)]
    public void OnlySavedBattleModeReleasesInputRequirement(string mode, bool writes)
    {
        var battle = JobDeckRoutines.Create().Single(r => r.Info.Id == "w101.battle");
        var card = JobDeckRoutines.NewCard(battle.Info);
        card.Settings!["planMode"] = mode;
        Assert.Equal(writes, battle.WritesGame(card));
        if (!writes) Assert.Throws<InvalidDataException>(() => battle.Validate(card));
    }

    [Theory]
    [InlineData("{}", "roster-missing")]
    [InlineData("""{"fieldCandidates":{"participants":[]}}""", "no-player-observed")]
    [InlineData("""{"fieldCandidates":{"participants":[{"isPlayer":true}]}}""", "player-owner-id-missing")]
    [InlineData("""{"fieldCandidates":{"participants":[{"isPlayer":true,"ownerId":17}]}}""", "player-owner-id-missing")]
    [InlineData("""{"fieldCandidates":{"participants":[{"isPlayer":true,"ownerId":"17"},{}]}}""", "player-flag-unknown")]
    public void IncompleteRostersGiveTheRecorderAReasonToWithhold(string context, string reason)
    {
        using var observed = JsonDocument.Parse(context);
        Assert.Equal(((string?)null, reason), W101BattleCardReplay.ReadSoloOwner(observed.RootElement));
    }

    [Theory]
    [InlineData(false)]
    [InlineData(true)]
    public void LocalOwnerBindingIsIndependentOfRosterOrder(bool reversed)
    {
        var subjects = new[] { new { isPlayer = true, ownerId = "31" }, new { isPlayer = false, ownerId = "32" } };
        var roster = reversed ? subjects.Reverse().ToArray() : subjects;
        var solo = JsonSerializer.SerializeToElement(new { fieldCandidates = new { participants = roster } });
        Assert.Equal(("31", (string?)null), W101BattleCardReplay.ReadSoloOwner(solo));

        var ally = new { isPlayer = true, ownerId = "33" };
        var party = JsonSerializer.SerializeToElement(new { fieldCandidates = new { participants = reversed ? roster.Prepend(ally) : roster.Append(ally) } });
        Assert.Equal(((string?)null, "multiple-players-without-local-binding"), W101BattleCardReplay.ReadSoloOwner(party));
    }
}
