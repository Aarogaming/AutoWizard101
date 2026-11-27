using Xunit;
using ProjectMaelstrom.Utilities;

namespace ProjectMaelstrom.Tests;

public class NativeNavigationBridgeTests
{
    [Fact]
    public void ValidateWaypoints_ReturnsBooleanOrNullWhenNativeBridgeAbsent()
    {
        var points = new[] { new PathPoint(0, 0, 0, 25), new PathPoint(100, 0, 0, 25) };
        var result = NativeNavigationBridge.ValidateWaypoints(points);
        Assert.True(result is null or true);
    }

    [Fact]
    public void ResolveHeading_ReturnsFiniteOrNullWhenNativeBridgeAbsent()
    {
        var influences = new[]
        {
            new DirectionInfluence("hazard", 1.5708, 1.0, 0.8, "saved-detection"),
        };
        var result = NativeNavigationBridge.ResolveHeading(0.0, influences);
        Assert.True(result is null || double.IsFinite(result.Value));
    }

    [Fact]
    public void ValidateWaypoints_RejectsEmptyRouteLocally()
    {
        Assert.False(NativeNavigationBridge.ValidateWaypoints([]));
    }
}
