using Xunit;
using ProjectMaelstrom.Utilities;

namespace ProjectMaelstrom.Tests;

/// <summary>G4 geometry normalizer: client-relative ↔ normalized with bounds and freshness
/// gates. Synthetic snapshots only — no window, capture or input is touched.</summary>
public class GameGeometryServiceTests
{
    private static GameGeometrySnapshot Geometry()
        => new("client-1280x720.abc", new Rectangle(100, 50, 1280, 720), 1_000_000_000);

    [Fact]
    public void NormalizeAndToClientRoundTrip()
    {
        var geometry = Geometry();
        var bounds = new RectangleF(740, 410, 128, 72);
        var normalized = GameGeometryService.Normalize(geometry, bounds);
        Assert.True(GameGeometryService.IsNormalized(normalized.X));
        Assert.Equal(0.5, normalized.X, 4);
        Assert.Equal(0.5, normalized.Y, 4);
        var point = GameGeometryService.ToClient(geometry, normalized.X, normalized.Y);
        Assert.Equal(740f, point.X, 3);
        Assert.Equal(410f, point.Y, 3);
    }

    [Fact]
    public void NormalizeRejectsBoundsOutsideVerifiedClient()
    {
        var geometry = Geometry();
        Assert.Throws<InvalidDataException>(() => GameGeometryService.Normalize(
            geometry, new RectangleF(50, 50, 10, 10)));
        Assert.Throws<InvalidDataException>(() => GameGeometryService.Normalize(
            geometry, new RectangleF(100, 50, 2000, 10)));
    }

    [Fact]
    public void ToClientRejectsOutOfRangeNormalizedValues()
    {
        var geometry = Geometry();
        Assert.Throws<InvalidDataException>(() => GameGeometryService.ToClient(geometry, -0.1, 0.5));
        Assert.Throws<InvalidDataException>(() => GameGeometryService.ToClient(geometry, 0.5, double.NaN));
    }

    [Fact]
    public void FreshnessFailsClosedOnStaleOrFutureObservations()
    {
        var geometry = Geometry();
        Assert.True(GameGeometryService.IsFresh(geometry, geometry.ObservedUtcTicks + 500 * TimeSpan.TicksPerMillisecond, 1000));
        Assert.False(GameGeometryService.IsFresh(geometry, geometry.ObservedUtcTicks + 2000 * TimeSpan.TicksPerMillisecond, 1000));
        Assert.False(GameGeometryService.IsFresh(geometry, geometry.ObservedUtcTicks - 1, 1000));
    }
}
