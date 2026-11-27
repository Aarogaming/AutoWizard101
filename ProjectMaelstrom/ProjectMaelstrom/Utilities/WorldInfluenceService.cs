namespace ProjectMaelstrom.Utilities;

/// <summary>Saved, candidate world facts that may bend a desired heading. Every value is supplied
/// by the owning host from qualified observations; this service invents nothing and moves nothing.</summary>
internal sealed record WorldInfluenceInput(
    IReadOnlyList<VelocityObstacle> Obstacles,
    IReadOnlyList<AttractionTarget> Attractions,
    double OwnX, double OwnY, double OwnVx, double OwnVy,
    double HorizonMs, double MaximumAvoidanceWeight, double MaximumAttractionWeight);

internal sealed record AttractionTarget(string Id, double X, double Y, double Strength,
    string Source, double Confidence = 1.0);

/// <summary>Builds DirectionInfluences from saved world candidates: moving hazards repel,
/// qualified objectives attract. Outputs feed the existing DirectionField/PathFollower seam.</summary>
internal static class WorldInfluenceService
{
    internal static IReadOnlyList<DirectionInfluence> Build(WorldInfluenceInput input)
    {
        ArgumentNullException.ThrowIfNull(input);
        if (input.HorizonMs <= 0 || input.MaximumAvoidanceWeight <= 0 || input.MaximumAttractionWeight <= 0)
            throw new InvalidDataException("influence budgets must be positive");
        var result = new List<DirectionInfluence>(input.Obstacles.Count + input.Attractions.Count);
        result.AddRange(VelocityObstacleService.Influences(input.OwnX, input.OwnY,
            input.OwnVx, input.OwnVy, input.Obstacles, input.HorizonMs,
            input.MaximumAvoidanceWeight));
        foreach (var target in input.Attractions)
        {
            if (target is null || string.IsNullOrWhiteSpace(target.Id) ||
                !double.IsFinite(target.X) || !double.IsFinite(target.Y) ||
                !double.IsFinite(target.Strength) || target.Strength <= 0 ||
                !double.IsFinite(target.Confidence) || target.Confidence is < 0 or > 1 ||
                string.IsNullOrWhiteSpace(target.Source))
                throw new InvalidDataException("attraction targets must be qualified");
            var dx = target.X - input.OwnX;
            var dy = target.Y - input.OwnY;
            if (Math.Abs(dx) + Math.Abs(dy) < 1e-6)
                continue; // already at the objective; no direction invented
            result.Add(new(target.Id, Math.Atan2(dy, dx),
                input.MaximumAttractionWeight * target.Strength * target.Confidence,
                target.Confidence, target.Source));
        }
        return result;
    }
}
