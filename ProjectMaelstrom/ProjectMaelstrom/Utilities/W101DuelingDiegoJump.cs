using System.Drawing.Imaging;
using System.Runtime.InteropServices;
using System.Security.Cryptography;

namespace ProjectMaelstrom.Utilities;

/// <summary>Tests one stationary jump in an independently recognized Diego board.</summary>
internal static class W101DuelingDiegoJump
{
    internal const string ReportName = "diego-opening-jump.json";
    internal static readonly DiegoLandingCalibration Calibration = new(135, 4, 10, 40);
    internal sealed record Result(int Frames, bool Verified);

    internal static bool Grounded(DiegoPoseRead? previous, DiegoPoseRead current) =>
        current.MarkerY is { } marker && Math.Abs(marker - Calibration.GroundY) <= Calibration.GroundTolerancePx &&
        (previous is null || previous.Frame.Binding == current.Frame.Binding && previous.Frame.Geometry == current.Frame.Geometry &&
            current.Frame.CapturedMs - previous.Frame.CapturedMs is > 0 and <= 40);

    internal static DiegoPoseRead? ReadPose(CaptureFrameViews frame, Rectangle bounds, byte[] pixels, Size geometry, RoutineBinding binding)
    {
        using var crop = frame.Copy(CaptureView.Real, bounds);
        if (crop is null) return null;
        var data = crop.LockBits(new(Point.Empty, crop.Size), ImageLockMode.ReadOnly, PixelFormat.Format32bppArgb);
        try
        {
            if (data.Stride != bounds.Width * 4) return null;
            Marshal.Copy(data.Scan0, pixels, 0, pixels.Length);
        }
        finally { crop.UnlockBits(data); }
        var digest = Convert.ToHexString(SHA256.HashData(pixels)).ToLowerInvariant();
        return new(new(digest, frame.Stamp.CapturedMs, geometry, binding, "selected-window-capture"),
            DuelingDiegoPosePixels.ReadNativeMarkerY(pixels, crop.Size, bounds.Width * 4));
    }

    internal static async Task<Result> RunAsync(OperationContext owner, GameWindow window, Size geometry, double after,
        Func<bool> ready, nuint tag, CancellationToken token)
    {
        var path = Path.Combine(owner.Directory, ReportName);
        const double freshnessMs = 100;
        var samples = new List<DiegoPoseRead>();
        DodgePulseResult? receipt = null;
        Task<DodgePulseResult>? pending = null;
        DiegoPoseRead? cue = null;
        DiegoLandingEvidence? landing = null;
        var reason = "calibrated-pose-unavailable";
        var lastStamp = after;

        bool Owned() => owner.Request.WritesGame && !owner.Request.DelegatedInput &&
            owner.Input is { CanDispatch: true } && ReferenceEquals(owner.Input, GameInputLease.Current) && ready();

        try
        {
            if (DuelingDiegoPosePixels.LocateNativeMarker(geometry) is not { } bounds || !Owned()) return new(0, false);
            var pixels = new byte[bounds.Width * bounds.Height * 4];
            var binding = new RoutineBinding(owner.Request.Target, $"capture-{geometry.Width}x{geometry.Height}", owner.Request.Id);
            var clientSize = GameWindows.ClientSize(window);
            var pulse = new DodgeInputPulse(new WindowsDodgeKeySink(tag, watchSpace: true), Owned);
            await using var capture = new WorkspaceCapture(window);
            if (capture.Size != geometry) return new(0, false);
            using var subscription = capture.Views.Subscribe(CaptureView.Real, 60);
            capture.Start();

            using var clock = CancellationTokenSource.CreateLinkedTokenSource(token);
            clock.CancelAfter(2500);
            var grounded = 0;
            DiegoPoseRead? previous = null;
            while (Owned() && await subscription.ReadAsync(frame =>
            {
                var stamp = frame.Stamp.CapturedMs;
                if (stamp <= lastStamp || FrameTimeline.TimestampMs() - stamp is < 0 or > freshnessMs) return ValueTask.CompletedTask;
                var reading = ReadPose(frame, bounds, pixels, geometry, binding);
                if (reading is null) return ValueTask.CompletedTask;
                lastStamp = stamp;
                samples.Add(reading);
                if (pending is null)
                {
                    grounded = Grounded(previous, reading) ? grounded + 1 : 0;
                    if (grounded == 3 && Owned())
                    {
                        cue = reading;
                        reason = "landing-unverified";
                        pending = pulse.RunAsync(window, clientSize, "SPACE", 90, stamp, token,
                            maximumCaptureAgeMs: freshnessMs, allowJump: true);
                    }
                }
                previous = reading;
                return ValueTask.CompletedTask;
            }, clock.Token).ConfigureAwait(false))
            {
                if (pending is not { IsCompleted: true } || cue is null) continue;
                receipt = await pending.ConfigureAwait(false);
                if (receipt is not { Status: "dispatched", DownMs: { } down, UpMs: not null }) break;
                landing = DuelingDiegoLandingReplay.Verify(cue.Frame, down,
                    samples.Where(sample => sample.Frame.CapturedMs > down).ToArray(), Calibration, FrameTimeline.TimestampMs());
                if (landing is not null) break;
            }
        }
        catch (OperationCanceledException) when (!token.IsCancellationRequested) { }
        catch (InvalidOperationException) when (!Owned()) { reason = "control-interrupted"; }
        finally
        {
            if (pending is not null) receipt ??= await pending.ConfigureAwait(false);
            if (landing is not null) reason = "verified-jump-and-landing";
            GameExperiments.WriteAtomic(path, new { reason, receipt, landing, calibration = Calibration, samples });
        }
        return new(samples.Count, landing is not null);
    }
}
