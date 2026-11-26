using Xunit;
using ProjectMaelstrom.Utilities;

namespace ProjectMaelstrom.Tests;

/// <summary>Weighted direction field: intent remains dominant, influences are qualified
/// candidates, and smoothing/deadband produce fluid output. Pure math only.</summary>
public class DirectionFieldServiceTests
{
    private static readonly DirectionFieldOptions Options = new(0.7, 0.5, 0.1);
    private static DirectionInfluence Influence(string name, double heading, double weight)
        => new(name, heading, weight, 1.0, "test");

    [Fact]
    public void GoalAlone_KeepsIntentExactly()
    {
        var result = DirectionFieldService.Resolve(0.5, [], Options);
        Assert.Equal(0.5, result.Heading, 4);
        Assert.Equal(0, result.Deviation, 4);
    }

    [Fact]
    public void Attraction_PullsTowardReagentButNeverForgetsGoal()
    {
        // Goal east (0), reagent north (pi/2) with a strong pull.
        var result = DirectionFieldService.Resolve(0, [Influence("reagent", Math.PI / 2, 2.0)], Options);
        Assert.True(result.Heading > 0);
        Assert.True(result.Heading <= 0.7 + 1e-4, "goal deviation limit must hold");
        Assert.Contains("clamped=True", result.Rationale);
    }

    [Fact]
    public void EnemyAvoidance_BendsAwayFromHazard()
    {
        // Goal east, hazard at pi (west) — repel vector points east, so no meaningful bend.
        var away = DirectionFieldService.Resolve(0, [Influence("enemy", Math.PI, 1.0)], Options);
        Assert.Equal(0, away.Heading, 4);
        // Hazard northeast pushes desired direction southwest, clamped within limit.
        var near = DirectionFieldService.Resolve(0, [Influence("enemy", -Math.PI / 2, 1.0)], Options);
        Assert.True(near.Heading < 0);
        Assert.True(near.Heading >= -0.7 - 1e-4);
    }

    [Fact]
    public void Deadband_HoldsHeadingAgainstTinyNoise()
    {
        var result = DirectionFieldService.Resolve(0, [Influence("noise", 1.0, 0.05)], Options, previousHeading: 0);
        Assert.Equal(0, result.Heading, 4);
    }

    [Fact]
    public void Smoothing_LowPassesLargeChanges()
    {
        var result = DirectionFieldService.Resolve(0, [], Options with { Deadband = 0 }, previousHeading: 0.4);
        Assert.Equal(0.2, result.Heading, 4); // alpha 0.5 from 0.4 toward 0
    }

    [Fact]
    public void UnqualifiedInfluences_Rejected()
    {
        Assert.Throws<InvalidDataException>(() => DirectionFieldService.Resolve(
            double.NaN, [], Options));
        Assert.Throws<InvalidDataException>(() => DirectionFieldService.Resolve(
            0, [new("bad", 0, 1, 2.0, "test")], Options));
    }
}
