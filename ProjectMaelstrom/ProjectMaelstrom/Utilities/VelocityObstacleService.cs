namespace ProjectMaelstrom.Utilities;

/// <summary>A moving candidate obstacle: position, velocity, radius and qualification. It is a
/// fact candidate, never an action command or authority over the input owner.</summary>
internal sealed record VelocityObstacle(string Id, double X, double Y, double Vx, double Vy,
    double Radius, double Confidence, string Source);

/// <summary>Simplified velocity-obstacle influences: closest-approach time and distance determine
/// how strongly a moving hazard should bend the desired heading. Outputs feed
/// `DirectionFieldService`, which still clamps deviation from the active goal.</summary>
internal static class VelocityObstacleService
{
    internal static IReadOnlyList<DirectionInfluence> Influences(double ownX, double ownY,
        double ownVx, double ownVy, IReadOnlyList<VelocityObstacle> obstacles,
        double horizonMs, double maximumWeight)
    {
        ArgumentNullException.ThrowIfNull(obstacles);
        if (!new[] { ownX, ownY, ownVx, ownVy, horizonMs, maximumWeight }.All(double.IsFinite) ||
            horizonMs <= 0 || maximumWeight <= 0)
            throw new InvalidDataException("Velocity obstacle inputs must be finite and bounded.");
        var horizonSeconds = horizonMs / 1000.0;
        var result = new List<DirectionInfluence>();
        foreach (var obstacle in obstacles)
        {
            if (obstacle is null || string.IsNullOrWhiteSpace(obstacle.Id) ||
                !new[] { obstacle.X, obstacle.Y, obstacle.Vx, obstacle.Vy, obstacle.Radius, obstacle.Confidence }
                    .All(double.IsFinite) || obstacle.Radius <= 0 || obstacle.Confidence is < 0 or > 1 ||
                string.IsNullOrWhiteSpace(obstacle.Source))
                throw new InvalidDataException("Each velocity obstacle must be qualified.");

            var rvx = obstacle.Vx - ownVx;
            var rvy = obstacle.Vy - ownVy;
            var rpx = obstacle.X - ownX;
            var rpy = obstacle.Y - ownY;
            var rv2 = rvx * rvx + rvy * rvy;
            var time = rv2 > 1e-9
                ? Math.Clamp(-(rpx * rvx + rpy * rvy) / rv2, 0, horizonSeconds)
                : 0;
            var closestX = rpx + rvx * time;
            var closestY = rpy + rvy * time;
            var distance = Math.Sqrt(closestX * closestX + closestY * closestY);
            if (distance >= obstacle.Radius)
                continue;
            var urgency = (1 - distance / obstacle.Radius) * (1 - time / horizonSeconds) * obstacle.Confidence;
            var weight = maximumWeight * urgency;
            if (weight <= 0)
                continue;
            result.Add(new(obstacle.Id, Math.Atan2(-closestY, -closestX), weight,
                obstacle.Confidence, obstacle.Source));
        }
        return result.OrderByDescending(influence => influence.Weight).ToArray();
    }
}
