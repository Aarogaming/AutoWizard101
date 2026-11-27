using Xunit;
using ProjectMaelstrom.Utilities;

namespace ProjectMaelstrom.Tests;

/// <summary>Velocity-obstacle influences: closest-approach urgency, goal clamp still owned by
/// DirectionFieldService. Pure math only — no process, window, input or movement authority.</summary>
public class VelocityObstacleServiceTests
{
    private const double Horizon = 4000;
    private const double MaxWeight = 2.0;

    [Fact]
    public void NoObstacles_ProducesNoInfluences()
        => Assert.Empty(VelocityObstacleService.Influences(0, 0, 0, 0, [], Horizon, MaxWeight));

    [Fact]
    public void HeadOnApproach_IsStrongerThanStationaryObstacle()
    {
        var stationary = new VelocityObstacle("far", 300, 0, 0, 0, 100, 1.0, "test");
        var approaching = new VelocityObstacle("head-on", 300, 0, -100, 0, 150, 1.0, "test");
        var still = VelocityObstacleService.Influences(0, 0, 0, 0, [stationary], Horizon, MaxWeight);
        var moving = VelocityObstacleService.Influences(0, 0, 0, 0, [approaching], Horizon, MaxWeight);
        Assert.Empty(still); // outside radius at closest approach
        Assert.NotEmpty(moving);
        Assert.True(moving[0].Weight > 0);
        Assert.Equal(Math.PI, Math.Abs(moving[0].Heading), 4); // points away, back toward -X
    }

    [Fact]
    public void LowerConfidence_LowersWeight()
    {
        var high = new VelocityObstacle("h", 100, 0, -100, 0, 100, 1.0, "test");
        var low = high with { Id = "l", Confidence = 0.25 };
        var first = VelocityObstacleService.Influences(0, 0, 0, 0, [high], Horizon, MaxWeight)[0];
        var second = VelocityObstacleService.Influences(0, 0, 0, 0, [low], Horizon, MaxWeight)[0];
        Assert.True(first.Weight > second.Weight);
    }

    [Fact]
    public void DirectionFieldStillClampsGoalDeviation()
    {
        var influence = VelocityObstacleService.Influences(0, 0, 0, 0,
            [new("h", 100, 0, -100, 0, 150, 1.0, "test")], Horizon, MaxWeight)[0];
        var result = DirectionFieldService.Resolve(0, [influence], new(0.7, 0.5, 0.1));
        Assert.True(result.Deviation <= 0.7 + 1e-4);
        Assert.Contains("clamped=True", result.Rationale);
    }

    [Fact]
    public void InvalidInputsFailClosed()
    {
        Assert.Throws<InvalidDataException>(() =>
            VelocityObstacleService.Influences(0, 0, 0, 0, [], 0, MaxWeight));
        Assert.Throws<InvalidDataException>(() =>
            VelocityObstacleService.Influences(0, 0, 0, 0,
                [new("bad", 0, 0, 0, 0, -1, 1.0, "test")], Horizon, MaxWeight));
    }
}
