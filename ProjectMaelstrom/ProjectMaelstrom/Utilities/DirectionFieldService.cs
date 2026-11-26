namespace ProjectMaelstrom.Utilities;

/// <summary>One candidate influence on desired heading. Never authority: source and confidence
/// must come from an owned, qualified observation.</summary>
internal sealed record DirectionInfluence(string Name, double Heading, double Weight,
    double Confidence, string Source);

internal sealed record DirectionFieldOptions(double GoalDeviationLimit = 0.9,
    double SmoothingAlpha = 0.6, double Deadband = 0.15);

internal sealed record DirectionResult(double Heading, double Deviation, string Rationale);

/// <summary>Game-neutral weighted direction field. Combines candidate influences into a desired
/// heading, clamps deviation from the active goal, and low-passes output for smooth motion.
/// It does not move anything: the existing PathFollower owns bounded steering intentions.</summary>
internal static class DirectionFieldService
{
    internal static DirectionResult Resolve(double goalHeading,
        IReadOnlyList<DirectionInfluence> influences, DirectionFieldOptions options,
        double? previousHeading = null)
    {
        ArgumentNullException.ThrowIfNull(influences);
        ArgumentNullException.ThrowIfNull(options);
        if (!double.IsFinite(goalHeading) ||
            !double.IsFinite(options.GoalDeviationLimit) || options.GoalDeviationLimit < 0 ||
            !double.IsFinite(options.SmoothingAlpha) || options.SmoothingAlpha is < 0 or > 1 ||
            !double.IsFinite(options.Deadband) || options.Deadband < 0 ||
            previousHeading is { } previous && !double.IsFinite(previous))
            throw new InvalidDataException("Direction field inputs must be finite and bounded.");

        var x = Math.Cos(goalHeading);
        var y = Math.Sin(goalHeading);
        foreach (var influence in influences)
        {
            if (influence is null || string.IsNullOrWhiteSpace(influence.Name) ||
                !double.IsFinite(influence.Heading) || !double.IsFinite(influence.Weight) ||
                !double.IsFinite(influence.Confidence) || influence.Confidence is < 0 or > 1 ||
                string.IsNullOrWhiteSpace(influence.Source))
                throw new InvalidDataException("Each direction influence must be qualified.");
            var strength = influence.Weight * influence.Confidence;
            x += Math.Cos(influence.Heading) * strength;
            y += Math.Sin(influence.Heading) * strength;
        }
        var magnitude = Math.Sqrt(x * x + y * y);
        var desired = magnitude < 1e-9 ? goalHeading : Math.Atan2(y, x);
        var deviation = Delta(desired, goalHeading);
        var clamped = Math.Abs(deviation) > options.GoalDeviationLimit;
        if (clamped)
            desired = Normalize(goalHeading + Math.CopySign(options.GoalDeviationLimit, deviation));

        if (previousHeading is { } prior)
        {
            var delta = Delta(desired, prior);
            desired = Math.Abs(delta) <= options.Deadband
                ? Normalize(prior)
                : Normalize(prior + options.SmoothingAlpha * delta);
        }
        var finalDeviation = Delta(desired, goalHeading);
        return new(Normalize(desired), finalDeviation,
            $"influences={influences.Count}; deviation={finalDeviation:F3}; clamped={clamped}");
    }

    private static double Normalize(double angle)
    {
        var value = (angle + Math.PI) % (2 * Math.PI);
        if (value < 0) value += 2 * Math.PI;
        return value - Math.PI;
    }

    private static double Delta(double from, double to) => Normalize(from - to);
}
