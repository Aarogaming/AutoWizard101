namespace ProjectMaelstrom.Utilities;

internal enum HotShotsTargetKind { Incoming, Opponent, Gem }
internal enum HotShotsResolution { Unknown, InterceptSeen, HitSeen, GemCollected }

internal sealed record HotShotsTarget(string Id, HotShotsTargetKind Kind, RectangleF Sprite, string TimingClass, double? ExpiresMs);
internal sealed record HotShotsCue(ModuleVisualFrame Frame, RectangleF Playfield, bool ChargeReady,
    int? Score, IReadOnlyList<HotShotsTarget> Targets);
internal sealed record HotShotsChargeSample(string GeometryId, Size FrameSize, string TimingClass, int HoldMs,
    int HoldToleranceMs, double ReleaseToCueUpperMs, double ReleaseAimMaximumAgeMs);
internal sealed record HotShotsShotProposal(HotShotsCue Cue, HotShotsTarget Target, PointF Cursor,
    HotShotsChargeSample Timing, double ProposedMs, double DispatchUpperMs);
internal sealed record HotShotsAimRead(ModuleVisualFrame Frame, IReadOnlyList<HotShotsTarget>? Targets, int? Score);
internal sealed record HotShotsChargeTrace(string ProposalId, ModuleVisualFrame Cue, IReadOnlyList<GameplayInputEvent> Events,
    HotShotsAimRead? AimBeforeRelease);
internal sealed record HotShotsTargetResolution(string TargetId, HotShotsResolution Kind);
internal sealed record HotShotsResultFrame(ModuleVisualFrame Frame, int? Score, IReadOnlyList<HotShotsTargetResolution> Observed);
internal sealed record HotShotsShotOutcome(string ProposalId, string TargetId, HotShotsResolution Resolution,
    double CueToObservationMs, double ReleaseToObservationMs, double ObservedHoldMs, ModuleVisualFrame Frame,
    int? ScoreBeforeRelease, int? ScoreAfterRelease);

/// <summary>Replays an in-game cursor and charge choice from labeled,
/// layout-specific timing samples. It contains no projectile model.</summary>
internal static class HotShotsReplay
{
    internal const string ChargeReleaseActionId = "fairgrounds.hot-shots.charge-release";

    internal static HotShotsShotProposal? Propose(HotShotsCue cue, IReadOnlyList<HotShotsChargeSample> timings,
        double dispatchUpperMs, double nowMs)
    {
        if (!ValidFrame(cue.Frame) || !Fresh(cue.Frame, nowMs) || !cue.ChargeReady || cue.Score is < 0 ||
            !ModuleRecognition.ValidBounds(cue.Playfield, cue.Frame.Geometry) ||
            !PositiveBudget(dispatchUpperMs) || timings.Count is < 1 or > 64 ||
            !ValidTargets(cue.Targets, cue.Frame.Geometry, cue.Playfield)) return null;

        var defend = cue.Targets.Any(target => target.Kind == HotShotsTargetKind.Incoming);
        foreach (var target in cue.Targets.OrderBy(target => target.Kind).ThenBy(target => target.ExpiresMs))
        {
            if (defend && target.Kind != HotShotsTargetKind.Incoming) break;
            if (target.ExpiresMs is not { } expires || !double.IsFinite(expires) || expires <= nowMs ||
                target.Kind != HotShotsTargetKind.Incoming && cue.Score is null) continue;
            var sample = timings.Where(candidate => candidate.GeometryId == cue.Frame.Binding.GeometryId &&
                    candidate.FrameSize == cue.Frame.Geometry && candidate.TimingClass == target.TimingClass &&
                    ValidTiming(candidate) &&
                    dispatchUpperMs + candidate.HoldMs + candidate.HoldToleranceMs + candidate.ReleaseToCueUpperMs <= expires - nowMs)
                .OrderBy(candidate => candidate.HoldMs + candidate.HoldToleranceMs + candidate.ReleaseToCueUpperMs).FirstOrDefault();
            if (sample is not null)
                return new(cue, target, new(target.Sprite.Left + target.Sprite.Width / 2, target.Sprite.Top + target.Sprite.Height / 2),
                    sample, nowMs, dispatchUpperMs);
        }
        return null;
    }

    /// <summary>Replays admission with the original timing set and checks an independent visual resolution for the exact target.</summary>
    internal static HotShotsShotOutcome? Verify(HotShotsShotProposal proposal, IReadOnlyList<HotShotsChargeSample> timings,
        string expectedProposalId, RoutineReceipt receipt,
        HotShotsChargeTrace input, HotShotsResultFrame after, double nowMs)
    {
        var before = proposal.Cue.Frame;
        var stamp = after.Frame.CapturedMs;
        if (Propose(proposal.Cue, timings, proposal.DispatchUpperMs, proposal.ProposedMs) != proposal ||
            !ValidFrame(after.Frame) || before.Binding != after.Frame.Binding ||
            before.Geometry != after.Frame.Geometry || !Fresh(after.Frame, nowMs) ||
            before.ImageSha256.Equals(after.Frame.ImageSha256, StringComparison.OrdinalIgnoreCase) ||
            string.IsNullOrWhiteSpace(expectedProposalId) || receipt.ProposalId != expectedProposalId ||
            receipt.ActionId != ChargeReleaseActionId || !receipt.Accepted || !receipt.InputReleased ||
            !double.IsFinite(receipt.TimeMs) || stamp <= receipt.TimeMs ||
            !(stamp <= proposal.Target.ExpiresMs) || after.Score is < 0 || after.Observed.Count > 24) return null;
        if (input.AimBeforeRelease is not { } aim || aim.Score is < 0 || ReadCharge(proposal, receipt, input, aim) is not { } charge ||
            after.Frame.ImageSha256.Equals(aim.Frame.ImageSha256, StringComparison.OrdinalIgnoreCase)) return null;
        var delay = stamp - charge.ReleasedMs;
        if (delay > proposal.Timing.ReleaseToCueUpperMs) return null;

        var expected = proposal.Target.Kind switch
        {
            HotShotsTargetKind.Incoming => HotShotsResolution.InterceptSeen,
            HotShotsTargetKind.Opponent => HotShotsResolution.HitSeen,
            HotShotsTargetKind.Gem => HotShotsResolution.GemCollected,
            _ => HotShotsResolution.Unknown
        };
        if (expected == HotShotsResolution.Unknown) return null;
        var matched = after.Observed.Where(item => item.TargetId == proposal.Target.Id).ToArray();
        if (matched.Length != 1 || matched[0].Kind != expected ||
            expected != HotShotsResolution.InterceptSeen && !(after.Score > aim.Score)) return null;
        return new(receipt.ProposalId, proposal.Target.Id, expected, stamp - before.CapturedMs, delay, charge.HoldMs,
            after.Frame, aim.Score, after.Score);
    }

    // Input timestamps use the same clock as the replayed frames. A gap from
    // lost focus or an extra button event cannot verify one continuous hold.
    private static (double HoldMs, double ReleasedMs)? ReadCharge(HotShotsShotProposal proposal,
        RoutineReceipt receipt, HotShotsChargeTrace input, HotShotsAimRead aim)
    {
        if (input.ProposalId != receipt.ProposalId || input.Cue != proposal.Cue.Frame ||
            input.Events.Count is < 2 or > 128) return null;
        var press = input.Events[0];
        var release = input.Events[^1];
        var held = release.TimeMs - press.TimeMs;
        var dispatch = press.TimeMs - proposal.ProposedMs;
        if (press is not { Type: "mouse_down", Control: "Left" } ||
            release is not { Type: "mouse_up", Control: "Left" } ||
            !(dispatch >= 0 && dispatch <= proposal.DispatchUpperMs) || !(release.TimeMs <= receipt.TimeMs) ||
            Math.Abs(held - proposal.Timing.HoldMs) > proposal.Timing.HoldToleranceMs ||
            !InRegion(press, proposal.Cue.Playfield) || !ReleaseAimMatches(proposal, aim, press, release)) return null;

        var previous = press.TimeMs;
        for (var i = 1; i < input.Events.Count - 1; i++)
        {
            var motion = input.Events[i];
            if (motion.Type != "mouse_move" || !(motion.TimeMs >= previous && motion.TimeMs <= release.TimeMs) ||
                !InRegion(motion, proposal.Cue.Playfield)) return null;
            previous = motion.TimeMs;
        }
        return (held, release.TimeMs);
    }

    private static bool ReleaseAimMatches(HotShotsShotProposal proposal, HotShotsAimRead aim,
        GameplayInputEvent press, GameplayInputEvent release)
    {
        var cue = proposal.Cue.Frame;
        var age = release.TimeMs - aim.Frame.CapturedMs;
        if (!ValidFrame(aim.Frame) || aim.Frame.Binding != cue.Binding || aim.Frame.Geometry != cue.Geometry ||
            aim.Frame.ImageSha256.Equals(cue.ImageSha256, StringComparison.OrdinalIgnoreCase) ||
            aim.Frame.CapturedMs <= press.TimeMs || age < 0 || age > proposal.Timing.ReleaseAimMaximumAgeMs ||
            aim.Targets is not { } targets || !ValidTargets(targets, cue.Geometry, proposal.Cue.Playfield) ||
            proposal.Target.Kind != HotShotsTargetKind.Incoming && targets.Any(target => target.Kind == HotShotsTargetKind.Incoming))
            return false;

        var seen = targets.FirstOrDefault(target => target.Id == proposal.Target.Id);
        return seen is not null && seen.Kind == proposal.Target.Kind && seen.TimingClass == proposal.Target.TimingClass &&
            seen.ExpiresMs is { } expires && double.IsFinite(expires) &&
            proposal.Timing.ReleaseToCueUpperMs <= expires - release.TimeMs && InRegion(release, seen.Sprite) &&
            !targets.Any(target => target.Id != seen.Id && InRegion(release, target.Sprite));
    }

    private static bool ValidTargets(IReadOnlyList<HotShotsTarget> targets, Size geometry, RectangleF playfield) =>
        targets.Count is >= 1 and <= 24 && targets.All(target => target is not null && !string.IsNullOrWhiteSpace(target.Id) &&
            !string.IsNullOrWhiteSpace(target.TimingClass) && Enum.IsDefined(target.Kind) &&
            ModuleRecognition.ValidBounds(target.Sprite, geometry) && playfield.Contains(target.Sprite)) &&
        targets.Select(target => target.Id).Distinct(StringComparer.Ordinal).Count() == targets.Count;

    private static bool InRegion(GameplayInputEvent input, RectangleF region) =>
        input.X is { } x && input.Y is { } y && region.Contains(x, y);

    private static bool ValidTiming(HotShotsChargeSample timing) =>
        timing.HoldMs is > 0 and <= 1000 && timing.HoldToleranceMs >= 0 &&
        timing.HoldToleranceMs < timing.HoldMs && timing.HoldToleranceMs <= 1000 - timing.HoldMs &&
        PositiveBudget(timing.ReleaseToCueUpperMs) &&
        timing.ReleaseAimMaximumAgeMs is > 0 and <= ModuleRecognition.MaximumAgeMs;

    private static bool PositiveBudget(double milliseconds) => double.IsFinite(milliseconds) && milliseconds is > 0 and <= 1000;

    private static bool Fresh(ModuleVisualFrame frame, double nowMs) =>
        double.IsFinite(nowMs) && nowMs - frame.CapturedMs is >= 0 and <= ModuleRecognition.MaximumAgeMs;

    private static bool ValidFrame(ModuleVisualFrame frame)
    {
        try { ModuleRecognition.ValidateFrame(frame); }
        catch (InvalidDataException) { return false; }
        return true;
    }
}
