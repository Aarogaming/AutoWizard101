using System;
using System.Collections.Generic;
using System.IO;
using System.Linq;
using ProjectMaelstrom.Utilities;
using Xunit;

namespace ProjectMaelstrom.Tests;

public sealed class W101CombatBattleCardTests
{
    private static JobCardSpec NewBattleCard(string? maxTurns = "6", string? timeout = "180", string? mode = "mcts") =>
        new(Guid.NewGuid().ToString("N"), "w101.battle", "Battle", InDeck: true,
            Settings: new()
            {
                ["maxTurns"] = maxTurns ?? "6",
                ["timeoutSeconds"] = timeout ?? "180",
                ["planMode"] = mode ?? "mcts"
            });

    [Fact]
    public void DefaultRoutines_BattleCardIsUndealtAndUnbound()
    {
        var routines = JobDeckRoutines.Create();
        var battle = Assert.Single(routines, r => r.Info.Id == "w101.battle");
        Assert.False(battle.Info.Available);
        Assert.True(battle.Info.WritesGame);

        var card = NewBattleCard();
        Assert.Throws<InvalidOperationException>(() => battle.Prepare(card, null));
    }

    [Theory]
    [InlineData("0", "180", "mcts")]
    [InlineData("13", "180", "mcts")]
    [InlineData("6", "0", "mcts")]
    [InlineData("6", "601", "mcts")]
    [InlineData("6", "180", "invalid-mode")]
    public void Validation_RejectsInvalidSettings(string turns, string timeout, string mode)
    {
        var routines = JobDeckRoutines.Create();
        var battle = Assert.Single(routines, r => r.Info.Id == "w101.battle");
        var card = NewBattleCard(turns, timeout, mode);
        Assert.Throws<InvalidDataException>(() => battle.Validate(card));
    }

    [Theory]
    [InlineData("1", "1", "pass")]
    [InlineData("6", "180", "mcts")]
    [InlineData("12", "600", "pass")]
    public void Validation_AcceptsValidBounds(string turns, string timeout, string mode)
    {
        var routines = JobDeckRoutines.Create();
        var battle = Assert.Single(routines, r => r.Info.Id == "w101.battle");
        var card = NewBattleCard(turns, timeout, mode);
        battle.Validate(card);
    }

    [Fact]
    public void TrustedBattleAdapter_PreparesDeckJobWhenReady()
    {
        var called = false;
        var request = new OperationRequest("test-request-id", "w101.combat-battle", "test-version", 185, true, "target-1", new Dictionary<string, string>());
        var prepared = new PreparedDeckJob(request, (_, _) => Task.FromResult(new OperationOutcome(OperationState.Completed, "Battle test completed.", [])));

        var routines = JobDeckRoutines.Create(
            battle: (c, f) =>
            {
                called = true;
                return prepared;
            },
            battleBlock: (c, f) => null);

        var battle = Assert.Single(routines, r => r.Info.Id == "w101.battle");
        Assert.True(battle.Info.Available);
        Assert.Null(battle.Eligibility!(NewBattleCard(), null));

        var job = battle.Prepare(NewBattleCard(), null);
        Assert.True(called);
        Assert.Equal("w101.combat-battle", job.Request.Operation);
    }

    [Fact]
    public void Blocker_RejectsPreparationWhenBlocked()
    {
        const string blocker = "Connect Wizard101 and explicitly enable Combat actions.";
        var routines = JobDeckRoutines.Create(
            battle: (c, f) => throw new InvalidOperationException("Should not prepare"),
            battleBlock: (c, f) => blocker);

        var battle = Assert.Single(routines, r => r.Info.Id == "w101.battle");
        Assert.True(battle.Info.Available);
        Assert.Equal(blocker, battle.Eligibility!(NewBattleCard(), null));
        var ex = Assert.Throws<InvalidOperationException>(() => battle.Prepare(NewBattleCard(), null));
        Assert.Equal(blocker, ex.Message);
    }
}
