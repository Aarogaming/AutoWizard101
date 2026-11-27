namespace ProjectMaelstrom.Utilities;

using ProjectMaelstrom.Utilities.Contracts;

/// <summary>A verified, snapshot-local client geometry. It is a fact about one observation,
/// never permission to click: the host still owns the lease and the freshness gate.</summary>
internal sealed record GameGeometrySnapshot(string GeometryId, Rectangle ClientBounds, long ObservedUtcTicks);

/// <summary>
/// Game-neutral geometry normalization: client-relative coordinates ⇄ [0,1] normalized
/// coordinates, with explicit bounds and freshness checks. No game name, fixed resolution or
/// control layout lives here. Out-of-bounds or stale geometry fails closed.
/// </summary>
internal static class GameGeometryService
{
    internal static bool IsNormalized(double value)
        => double.IsFinite(value) && value is >= 0.0 and <= 1.0;

    internal static NormalizedRect Normalize(GameGeometrySnapshot geometry, RectangleF bounds)
    {
        ArgumentNullException.ThrowIfNull(geometry);
        var client = geometry.ClientBounds;
        if (client.Width <= 0 || client.Height <= 0)
            throw new InvalidDataException("Verified client geometry has no area.");
        if (bounds.Width < 0 || bounds.Height < 0 ||
            bounds.X < client.X || bounds.Y < client.Y ||
            bounds.Right > client.Right || bounds.Bottom > client.Bottom)
            throw new InvalidDataException("Bounds fall outside the verified client area.");
        return new NormalizedRect(
            (bounds.X - client.X) / client.Width,
            (bounds.Y - client.Y) / client.Height,
            bounds.Width / client.Width,
            bounds.Height / client.Height);
    }

    internal static PointF ToClient(GameGeometrySnapshot geometry, double u, double v)
    {
        ArgumentNullException.ThrowIfNull(geometry);
        if (!IsNormalized(u) || !IsNormalized(v))
            throw new InvalidDataException("Normalized coordinates must be in 0..1.");
        var client = geometry.ClientBounds;
        if (client.Width <= 0 || client.Height <= 0)
            throw new InvalidDataException("Verified client geometry has no area.");
        return new PointF((float)(client.X + u * client.Width), (float)(client.Y + v * client.Height));
    }

    internal static bool IsFresh(GameGeometrySnapshot geometry, long nowTicks, long maximumAgeMs)
    {
        ArgumentNullException.ThrowIfNull(geometry);
        if (geometry.ObservedUtcTicks <= 0 || geometry.ObservedUtcTicks > nowTicks || maximumAgeMs < 0)
            return false;
        return nowTicks - geometry.ObservedUtcTicks <= maximumAgeMs * TimeSpan.TicksPerMillisecond;
    }
}
