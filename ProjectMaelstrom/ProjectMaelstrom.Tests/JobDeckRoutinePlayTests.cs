using ProjectMaelstrom.Utilities;
using Xunit;

namespace ProjectMaelstrom.Tests;

public sealed class JobDeckRoutinePlayTests
{
    private static JobCardSpec Card(params (string Key, string Value)[] settings) =>
        new("card", "w101.fairgrounds.skull-riders", "Skull Riders", Settings: settings.ToDictionary(s => s.Key, s => s.Value));

    [Fact]
    public void RoutinePlayDefaultsToInstructionsAndOneRound()
    {
        Assert.Equal("instructions", JobDeckRoutines.RoutinePlayMode(Card()));
        Assert.Equal(1, JobDeckRoutines.RoutinePlayRounds(Card()));
    }

    [Theory]
    [InlineData("1")]
    [InlineData("5")]
    public void PlayModeAcceptsOneToFiveRounds(string rounds)
    {
        var card = Card(("mode", "play"), ("rounds", rounds));
        Assert.Equal("play", JobDeckRoutines.RoutinePlayMode(card));
        Assert.Equal(int.Parse(rounds), JobDeckRoutines.RoutinePlayRounds(card));
    }

    [Theory]
    [InlineData("0")]
    [InlineData("6")]
    [InlineData("many")]
    public void RoundsOutsideTheBoundAreRejected(string rounds) =>
        Assert.Throws<InvalidDataException>(() => JobDeckRoutines.RoutinePlayRounds(Card(("mode", "play"), ("rounds", rounds))));
}
