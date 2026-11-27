using ProjectMaelstrom.Utilities;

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
}
