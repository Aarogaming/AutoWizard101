namespace ProjectMaelstrom.Utilities;

internal sealed record DiegoPoseRead(ModuleVisualFrame Frame, double? MarkerY);
internal sealed record DiegoLandingCalibration(double GroundY, double GroundTolerancePx, double AirborneDistancePx,
    double MaximumGapMs);
internal sealed record DiegoLandingEvidence(ModuleVisualFrame FirstGroundFrame, ModuleVisualFrame ConfirmedGroundFrame,
    double JumpToConfirmationMs);

/// <summary>Verifies a return to a calibrated ground pose on the same capture clock as the jump.</summary>
internal static class DuelingDiegoLandingReplay
{
    internal static DiegoLandingEvidence? Verify(ModuleVisualFrame jumpCue, double jumpMs,
        IReadOnlyList<DiegoPoseRead> observations, DiegoLandingCalibration calibration, double nowMs)
    {
        if (!ValidFrame(jumpCue) || !double.IsFinite(nowMs) || !double.IsFinite(jumpMs) ||
            jumpMs < jumpCue.CapturedMs || jumpMs > nowMs ||
            !double.IsFinite(calibration.GroundY) || calibration.GroundY < 0 || calibration.GroundY >= jumpCue.Geometry.Height ||
            !double.IsFinite(calibration.GroundTolerancePx) || calibration.GroundTolerancePx <= 0 ||
            !double.IsFinite(calibration.AirborneDistancePx) || calibration.AirborneDistancePx <= calibration.GroundTolerancePx ||
            !double.IsFinite(calibration.MaximumGapMs) || calibration.MaximumGapMs <= 0) return null;

        bool airborne = false;
        int grounded = 0;
        ModuleVisualFrame? firstGround = null;
        var previous = jumpCue;
        var previousDistinctMs = jumpCue.CapturedMs;
        foreach (var sample in observations)
        {
            var frame = sample.Frame;
            if (!ValidFrame(frame) || frame.Binding != jumpCue.Binding || frame.Geometry != jumpCue.Geometry ||
                frame.CapturedMs <= jumpMs || frame.CapturedMs <= previous.CapturedMs || frame.CapturedMs > nowMs)
                return null;

            var repeated = frame.ImageSha256.Equals(previous.ImageSha256, StringComparison.OrdinalIgnoreCase);
            var gap = frame.CapturedMs - previous.CapturedMs > calibration.MaximumGapMs ||
                frame.CapturedMs - previousDistinctMs > calibration.MaximumGapMs;
            previous = frame;
            if (!repeated) previousDistinctMs = frame.CapturedMs;
            if (gap || sample.MarkerY is not { } y || !double.IsFinite(y) || y < 0 || y >= frame.Geometry.Height)
            {
                airborne = false;
                grounded = 0;
                continue;
            }
            // A brief repeated capture adds no evidence. Only a gap in distinct
            // evidence breaks continuity across otherwise grounded readings.
            if (repeated) continue;

            var aboveGround = calibration.GroundY - y;
            if (aboveGround >= calibration.AirborneDistancePx) airborne = true;
            if (!airborne || Math.Abs(aboveGround) > calibration.GroundTolerancePx)
            {
                grounded = 0;
                continue;
            }

            if (grounded == 0) firstGround = frame;
            grounded++;
            if (grounded >= 3 && nowMs - frame.CapturedMs <= ModuleRecognition.MaximumAgeMs)
                return new(firstGround!, frame, frame.CapturedMs - jumpMs);
        }
        return null;
    }

    private static bool ValidFrame(ModuleVisualFrame frame)
    {
        try { ModuleRecognition.ValidateFrame(frame); }
        catch (InvalidDataException) { return false; }
        return true;
    }
}
