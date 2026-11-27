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
    public void ValidateWaypoints_RejectsEmptyRouteLocally()
    {
        Assert.False(NativeNavigationBridge.ValidateWaypoints([]));
    }
}
