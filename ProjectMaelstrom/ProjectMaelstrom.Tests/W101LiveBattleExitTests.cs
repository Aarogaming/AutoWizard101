using ProjectMaelstrom.Utilities;

namespace ProjectMaelstrom.Tests;

public sealed class W101LiveBattleExitTests
{
    [Fact]
    public void RecordedBattleSeatJoinsTheArchiveEdge()
    {
        var battleSeat = new W101PosePoint(473.4665832519531, 2397.5849609375, .0491943396627903);

        Assert.Equal(new W101PosePoint(386.983, 2339.871, .224), W101LiveBattleExit.ArenaReconnectGoal(battleSeat));
    }

    [Theory]
    [InlineData(388, 2340)]
    [InlineData(200, 2338)]
    [InlineData(36, 2347)]
    public void FreshOnRoutePoseCanReenterTheSameConnector(double x, double y)
    {
        var checkpoint = new W101PosePoint(x, y, .22);

        Assert.Equal(new W101PosePoint(-93.017, 2339.871, .219), W101LiveBattleExit.ArenaReconnectGoal(checkpoint));
    }

    [Fact]
    public void ActiveConnectorKeepsItsDirectionUntilTheLaneAnchorIsReached()
    {
        var edge = new W101PosePoint(386.983, 2339.871, .224);
        var laneAnchor = W101LiveBattleExit.ArenaReconnectGoal(edge, edge);

        Assert.Equal(new W101PosePoint(-93.017, 2339.871, .219), laneAnchor);
        Assert.Equal(laneAnchor, W101LiveBattleExit.ArenaReconnectGoal(new(5, 2339, .22), laneAnchor));
        Assert.Null(W101LiveBattleExit.ArenaReconnectGoal(new(-80, 2342, .22), laneAnchor));
        Assert.Null(W101LiveBattleExit.ArenaReconnectGoal(new(5, 2380, .22), laneAnchor));
    }

    [Theory]
    [InlineData(495, 2421, .2)]
    [InlineData(200, 2361, .2)]
    [InlineData(200, 2339, 6)]
    [InlineData(-93, 2340, .2)]
    public void UncheckedLocationsAndTheExistingExitLaneDoNotUseTheReconnect(double x, double y, double z)
    {
        Assert.Null(W101LiveBattleExit.ArenaReconnectGoal(new(x, y, z)));
    }
}
