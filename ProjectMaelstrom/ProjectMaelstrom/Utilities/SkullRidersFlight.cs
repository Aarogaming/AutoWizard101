namespace ProjectMaelstrom.Utilities;

internal enum SkullRidersMove { Hold, Left, Right, Lift }

internal sealed record SkullRidersFrame(ModuleVisualFrame Frame, RectangleF Arena, RectangleF Rider, bool LiftReady);
internal sealed record SkullRidersHazardWindow(double EndMs, IReadOnlyList<RectangleF>? Blocked);
internal sealed record SkullRidersHazardRead(ModuleVisualFrame Frame, IReadOnlyList<RectangleF>? Bounds);
internal sealed record SkullRidersHazardMotionLimits(double HorizontalPxPerMs, double VerticalPxPerMs,
    float PositionErrorPx, double CoverageUntilMs);
internal sealed record SkullRidersFlightTiming(double ProposalToReleaseMs, double ReleaseToObservationMs);
internal sealed record SkullRidersFlightOption(SkullRidersMove Move, RectangleF[] Sweeps, RectangleF EndRegion,
    SkullRidersFlightTiming? Timing = null);

internal sealed record SkullRidersFlightAdvice(SkullRidersFrame Cue, SkullRidersMove Move, RectangleF EndRegion,
    float ClearancePx, double ProposedMs, double LastWindowStartMs, double HorizonMs, SkullRidersFlightTiming? Timing)
{
    internal string? ActionId => Move switch
    {
        SkullRidersMove.Left => "fairgrounds.skull-riders.left",
        SkullRidersMove.Right => "fairgrounds.skull-riders.right",
        SkullRidersMove.Lift => "fairgrounds.skull-riders.lift",
        _ => null
    };
}

internal sealed record SkullRidersMovementOutcome(string ProposalId, float MovementPx, double CueToObservationMs,
    double ReleaseToObservationMs, ModuleVisualFrame Frame);
internal sealed record SkullRidersPickupRead(SkullRidersFrame Scene, IReadOnlyDictionary<string, RectangleF>? Skulls, int? Score);
internal sealed record SkullRidersPickupOutcome(string TrackId, int BeforeScore, int AfterScore,
    double ApproachToConfirmationMs, double ContactToConfirmationMs, ModuleVisualFrame Frame);

/// <summary>Ranks calibrated sweeps against supplied hazard envelopes.
/// The separate end region is where the rider must be observed to verify movement.</summary>
internal static class SkullRidersFlight
{
    /// <summary>Bounds the reach of the currently observed hazards under supplied axis speeds and coverage.</summary>
    internal static SkullRidersHazardWindow[]? BoundHazards(SkullRidersFrame seen, SkullRidersHazardRead hazards,
        IReadOnlyList<double> windowEndsMs, SkullRidersHazardMotionLimits limits)
    {
        if (!Valid(seen) || KnownHazards(seen, hazards) is not { } bounds ||
            windowEndsMs.Count is < 1 or > 12 || !double.IsFinite(limits.HorizontalPxPerMs) || limits.HorizontalPxPerMs < 0 ||
            !double.IsFinite(limits.VerticalPxPerMs) || limits.VerticalPxPerMs < 0 ||
            !float.IsFinite(limits.PositionErrorPx) || limits.PositionErrorPx < 0 ||
            !double.IsFinite(limits.CoverageUntilMs) || limits.CoverageUntilMs < seen.Frame.CapturedMs) return null;

        var windows = new List<SkullRidersHazardWindow>(windowEndsMs.Count);
        double previousEnd = 0;
        foreach (var end in windowEndsMs)
        {
            if (!double.IsFinite(end) || end <= previousEnd || end > 500) return null;
            previousEnd = end;
            RectangleF[]? blocked = null;
            if (seen.Frame.CapturedMs + end <= limits.CoverageUntilMs)
            {
                var horizontal = limits.PositionErrorPx + end * limits.HorizontalPxPerMs;
                var vertical = limits.PositionErrorPx + end * limits.VerticalPxPerMs;
                // A hazard can approach from either direction during the window.
                blocked = bounds.Select(box => RectangleF.FromLTRB(
                    (float)Math.Max(seen.Arena.Left, box.Left - horizontal),
                    (float)Math.Max(seen.Arena.Top, box.Top - vertical),
                    (float)Math.Min(seen.Arena.Right, box.Right + horizontal),
                    (float)Math.Min(seen.Arena.Bottom, box.Bottom + vertical))).ToArray();
            }
            windows.Add(new(end, blocked));
        }
        return windows.ToArray();
    }

    internal static SkullRidersFlightAdvice? Choose(SkullRidersFrame seen, IReadOnlyList<SkullRidersHazardWindow> windows,
        IReadOnlyList<SkullRidersFlightOption> options, float clearanceMarginPx, double nowMs)
    {
        if (!Valid(seen) || !Fresh(seen.Frame, nowMs) || !float.IsFinite(clearanceMarginPx) || clearanceMarginPx < 0 ||
            windows.Count is < 1 or > 12 || options.Count is < 1 or > 4 ||
            options.Select(option => option.Move).Distinct().Count() != options.Count) return null;
        double horizon = 0;
        foreach (var window in windows)
        {
            if (!double.IsFinite(window.EndMs) || window.EndMs <= horizon || window.EndMs > 500 ||
                window.Blocked is not { Count: <= 32 } blocked ||
                blocked.Any(bounds => !ModuleRecognition.ValidBounds(bounds, seen.Frame.Geometry))) return null;
            horizon = window.EndMs;
        }
        if (nowMs - seen.Frame.CapturedMs >= horizon) return null;

        SkullRidersFlightAdvice? best = null;
        foreach (var option in options.OrderBy(option => option.Move))
        {
            if (!Enum.IsDefined(option.Move) || option.Move == SkullRidersMove.Lift && !seen.LiftReady ||
                option.Sweeps.Length != windows.Count || !option.Sweeps[0].Contains(seen.Rider) ||
                !ModuleRecognition.ValidBounds(option.EndRegion, seen.Frame.Geometry) ||
                !option.Sweeps[^1].Contains(option.EndRegion)) continue;
            var endsAtCue = option.EndRegion.Contains(seen.Rider);
            if (option.Move == SkullRidersMove.Hold ? !endsAtCue :
                endsAtCue || SignedMotion(option.Move, seen.Rider, option.EndRegion) <= 0) continue;
            if (option.Move != SkullRidersMove.Hold &&
                !TimingFits(option.Timing, nowMs - seen.Frame.CapturedMs, horizon)) continue;
            var clearance = float.PositiveInfinity;
            for (int i = 0; i < option.Sweeps.Length; i++)
            {
                var swept = option.Sweeps[i];
                if (!ModuleRecognition.ValidBounds(swept, seen.Frame.Geometry) || !seen.Arena.Contains(swept) ||
                    i > 0 && Separation(swept, option.Sweeps[i - 1]) > 0)
                {
                    clearance = 0;
                    break;
                }
                clearance = Math.Min(clearance, Math.Min(
                    Math.Min(swept.Left - seen.Arena.Left, seen.Arena.Right - swept.Right),
                    Math.Min(swept.Top - seen.Arena.Top, seen.Arena.Bottom - swept.Bottom)));
                foreach (var threat in windows[i].Blocked!)
                    clearance = Math.Min(clearance, Separation(swept, threat));
                if (clearance <= clearanceMarginPx) break;
            }
            if (clearance > clearanceMarginPx && (best is null || clearance > best.ClearancePx))
                best = new(seen, option.Move, option.EndRegion, clearance, nowMs,
                    windows.Count == 1 ? 0 : windows[^2].EndMs, horizon, option.Timing);
        }
        return best;
    }

    /// <summary>Rechecks the recorded cue and requires known clearance on the outcome frame.</summary>
    internal static SkullRidersMovementOutcome? VerifyMovement(SkullRidersFrame before,
        IReadOnlyList<SkullRidersHazardWindow> windows, IReadOnlyList<SkullRidersFlightOption> options,
        float clearanceMarginPx, SkullRidersFlightAdvice advice,
        string expectedProposalId, RoutineReceipt receipt, SkullRidersFrame after,
        SkullRidersHazardRead afterHazards, float minimumMovementPx, double nowMs)
    {
        var cueDelay = after.Frame.CapturedMs - before.Frame.CapturedMs;
        if (!Valid(before) || !Valid(after) || before.Arena != after.Arena ||
            before.Frame.Geometry != after.Frame.Geometry || before.Frame.Binding != after.Frame.Binding ||
            advice.ActionId is not { } action || string.IsNullOrWhiteSpace(expectedProposalId) ||
            receipt.ProposalId != expectedProposalId || receipt.ActionId != action || !receipt.Accepted || !receipt.InputReleased ||
            !Fresh(before.Frame, advice.ProposedMs) || !Fresh(before.Frame, receipt.TimeMs) ||
            receipt.TimeMs < advice.ProposedMs || !Fresh(after.Frame, nowMs) ||
            advice.Timing is not { } timing ||
            !TimingFits(timing, advice.ProposedMs - before.Frame.CapturedMs, advice.HorizonMs) ||
            receipt.TimeMs - advice.ProposedMs > timing.ProposalToReleaseMs ||
            after.Frame.CapturedMs <= receipt.TimeMs || after.Frame.CapturedMs - receipt.TimeMs > timing.ReleaseToObservationMs ||
            !(cueDelay >= advice.LastWindowStartMs && cueDelay <= advice.HorizonMs) ||
            !float.IsFinite(minimumMovementPx) || minimumMovementPx <= 0 || !advice.EndRegion.Contains(after.Rider) ||
            KnownHazards(after, afterHazards) is not { } observedHazards ||
            observedHazards.Any(hazard => Separation(after.Rider, hazard) <= clearanceMarginPx) ||
            after.Frame.ImageSha256.Equals(before.Frame.ImageSha256, StringComparison.OrdinalIgnoreCase) ||
            Choose(before, windows, options, clearanceMarginPx, advice.ProposedMs) != advice) return null;

        var movement = SignedMotion(advice.Move, before.Rider, after.Rider);
        return movement < minimumMovementPx ? null : new(receipt.ProposalId, movement,
            cueDelay, after.Frame.CapturedMs - receipt.TimeMs, after.Frame);
    }

    /// <summary>Confirms collection from independent annotated observations, regardless
    /// of whether the rider reached the skull through a proposed input or natural motion.</summary>
    internal static SkullRidersPickupOutcome? VerifyPickup(string trackId, SkullRidersPickupRead approach,
        SkullRidersPickupRead contact, SkullRidersPickupRead after, double nowMs, double maximumSampleGapMs)
    {
        if (string.IsNullOrWhiteSpace(trackId) || !(maximumSampleGapMs is > 0 and <= 5000) ||
            !KnownPickupRead(approach) || !KnownPickupRead(contact) || !KnownPickupRead(after) ||
            !Fresh(after.Scene.Frame, nowMs) || !Follows(approach.Scene, contact.Scene, maximumSampleGapMs) ||
            !Follows(contact.Scene, after.Scene, maximumSampleGapMs) ||
            approach.Scene.Frame.ImageSha256.Equals(after.Scene.Frame.ImageSha256, StringComparison.OrdinalIgnoreCase) ||
            approach.Score != contact.Score || after.Score <= contact.Score) return null;

        var initial = approach.Skulls!;
        var touched = contact.Skulls!;
        var remaining = after.Skulls!;
        if (!initial.TryGetValue(trackId, out var initialTarget) || !touched.TryGetValue(trackId, out var contactTarget) ||
            approach.Scene.Rider.IntersectsWith(initialTarget) || !contact.Scene.Rider.IntersectsWith(contactTarget) ||
            initial.Count != touched.Count || !initial.Keys.All(touched.ContainsKey) ||
            remaining.ContainsKey(trackId) || remaining.Count != touched.Count - 1 ||
            !touched.Keys.Where(key => key != trackId).All(remaining.ContainsKey) ||
            HasCompetingContact(initial, approach.Scene.Rider, trackId) ||
            HasCompetingContact(touched, contact.Scene.Rider, trackId) ||
            HasCompetingContact(remaining, after.Scene.Rider, trackId)) return null;

        var stamp = after.Scene.Frame.CapturedMs;
        return new(trackId, contact.Score!.Value, after.Score!.Value, stamp - approach.Scene.Frame.CapturedMs,
            stamp - contact.Scene.Frame.CapturedMs, after.Scene.Frame);
    }

    private static bool HasCompetingContact(IReadOnlyDictionary<string, RectangleF> skulls, RectangleF rider, string trackId) =>
        skulls.Any(skull => skull.Key != trackId && rider.IntersectsWith(skull.Value));

    private static IReadOnlyList<RectangleF>? KnownHazards(SkullRidersFrame scene, SkullRidersHazardRead read) =>
        read.Frame == scene.Frame && read.Bounds is { Count: <= 32 } bounds &&
        bounds.All(box => ModuleRecognition.ValidBounds(box, scene.Frame.Geometry) && scene.Arena.Contains(box)) ? bounds : null;

    private static bool KnownPickupRead(SkullRidersPickupRead read) =>
        Valid(read.Scene) && read.Score is >= 0 && read.Skulls is { Count: <= 32 } skulls &&
        skulls.All(pair => !string.IsNullOrWhiteSpace(pair.Key) && ModuleRecognition.ValidBounds(pair.Value, read.Scene.Frame.Geometry) &&
            read.Scene.Arena.Contains(pair.Value));

    private static bool Follows(SkullRidersFrame before, SkullRidersFrame after, double maximumSampleGapMs)
    {
        var gap = after.Frame.CapturedMs - before.Frame.CapturedMs;
        return gap > 0 && gap <= maximumSampleGapMs && before.Frame.Binding == after.Frame.Binding &&
            before.Frame.Geometry == after.Frame.Geometry && before.Arena == after.Arena &&
            !before.Frame.ImageSha256.Equals(after.Frame.ImageSha256, StringComparison.OrdinalIgnoreCase);
    }

    private static bool TimingFits(SkullRidersFlightTiming? timing, double cueAgeMs, double horizonMs) =>
        timing is { ProposalToReleaseMs: > 0, ReleaseToObservationMs: > 0 } &&
        cueAgeMs + timing.ProposalToReleaseMs + timing.ReleaseToObservationMs <= horizonMs;

    private static float SignedMotion(SkullRidersMove move, RectangleF before, RectangleF after)
    {
        var dx = after.Left + after.Width / 2 - (before.Left + before.Width / 2);
        var dy = after.Top + after.Height / 2 - (before.Top + before.Height / 2);
        return move switch
        {
            SkullRidersMove.Left => -dx,
            SkullRidersMove.Right => dx,
            SkullRidersMove.Lift => -dy,
            _ => 0
        };
    }

    private static bool Valid(SkullRidersFrame seen)
    {
        try { ModuleRecognition.ValidateFrame(seen.Frame); }
        catch (InvalidDataException) { return false; }
        return ModuleRecognition.ValidBounds(seen.Arena, seen.Frame.Geometry) &&
            ModuleRecognition.ValidBounds(seen.Rider, seen.Frame.Geometry) && seen.Arena.Contains(seen.Rider);
    }

    private static bool Fresh(ModuleVisualFrame frame, double nowMs) =>
        double.IsFinite(nowMs) && nowMs - frame.CapturedMs is >= 0 and <= ModuleRecognition.MaximumAgeMs;

    private static float Separation(RectangleF a, RectangleF b)
    {
        var dx = Math.Max(0, Math.Max(a.Left - b.Right, b.Left - a.Right));
        var dy = Math.Max(0, Math.Max(a.Top - b.Bottom, b.Top - a.Bottom));
        return MathF.Sqrt(dx * dx + dy * dy);
    }
}
