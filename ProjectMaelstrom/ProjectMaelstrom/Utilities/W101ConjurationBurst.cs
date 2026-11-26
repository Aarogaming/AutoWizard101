using System.Diagnostics;

namespace ProjectMaelstrom.Utilities;

/// <summary>Captures a short fairgrounds burst from the shared window source.
/// The bounded writer may skip images if encoding falls behind.</summary>
internal static class W101ConjurationBurst
{
    internal const int MaximumFrames = 64;
    internal const int TargetFramesPerSecond = 12;
    internal const int PreviewFramesPerSecond = 30;
    internal const int ActionCaptureFramesPerSecond = 60;
    private const int DurationMilliseconds = 5000;
    private const int MatchDurationMilliseconds = 8500;
    private const int MatchFrameGapMilliseconds = 900;

    internal static bool IsSampleDue(double stamp, double previous, double after, double now,
        int framesPerSecond = TargetFramesPerSecond) =>
        double.IsFinite(stamp) && stamp >= 0 && stamp > after && stamp > previous && stamp <= now && now - stamp <= 500 &&
        stamp - previous >= 1000d / framesPerSecond - 1;

    internal static async Task<int> CaptureAsync(WizwalkerTarget target, Size geometry, string directory,
        double after, Func<bool> ready, CancellationToken token, Action<Bitmap, double>? inspect = null,
        W101FairgroundsGame? namedGame = null, int maximumSavedFrames = MaximumFrames)
    {
        ArgumentOutOfRangeException.ThrowIfNegative(maximumSavedFrames);
        ArgumentOutOfRangeException.ThrowIfGreaterThan(maximumSavedFrames, MaximumFrames);
        if (!ready() || !target.IsCurrent()) return 0;
        var evidencePrefix = namedGame?.Id ?? "conjuration";
        var capture = new WorkspaceCapture(target.Window);
        var writer = new PetDanceSnapshotWriter();
        var queued = new List<(string Path, double CapturedMs)>();
        var captureTimes = new List<double>();
        var pixelTimes = new List<double>();
        var recognizedTimes = new List<double>();
        var clock = Stopwatch.StartNew();
        var duration = inspect is null ? DurationMilliseconds : MatchDurationMilliseconds;
        var actionCapture = namedGame == W101FairgroundsGame.DuelingDiego;
        var rate = actionCapture ? ActionCaptureFramesPerSecond :
            inspect is not null ? PreviewFramesPerSecond : TargetFramesPerSecond;
        var view = actionCapture && inspect is null ? CaptureView.Reduced : CaptureView.Real;
        var limit = (int)Math.Ceiling(duration * rate / 1000d) + 1;
        double previous = double.NegativeInfinity;
        double previousSaved = double.NegativeInfinity;
        double? firstCandidateMs = null;
        double? lastCandidateMs = null;
        var candidates = 0;
        var rejectedTimestamps = 0;
        long skippedDeliveries = 0;
        var reason = "duration-limit";
        using var deadline = CancellationTokenSource.CreateLinkedTokenSource(token);
        deadline.CancelAfter(duration);
        using var frameGap = CancellationTokenSource.CreateLinkedTokenSource(deadline.Token);
        var limitFrameGap = inspect is not null && namedGame is null;
        if (limitFrameGap) frameGap.CancelAfter(MatchFrameGapMilliseconds);
        try
        {
            if (capture.Size != geometry)
                throw new InvalidDataException("Fairgrounds capture geometry changed.");
            using var subscription = capture.Views.Subscribe(view, rate);
            capture.Start();
            try
            {
                while (!deadline.IsCancellationRequested && captureTimes.Count < limit)
                {
                    if (!ready() || !target.IsCurrent()) { reason = "target-not-ready"; break; }
                    capture.CheckTarget();
                    using var frame = await WorkspaceCapture.ReadAsync(subscription, view, 250, frameGap.Token, stamp =>
                    {
                        candidates++;
                        firstCandidateMs ??= stamp;
                        lastCandidateMs = stamp;
                        if (IsSampleDue(stamp, previous, after, FrameTimeline.TimestampMs(), rate)) return true;
                        rejectedTimestamps++;
                        return false;
                    }).ConfigureAwait(false);
                    if (!ready() || !target.IsCurrent()) { reason = "target-not-ready"; break; }
                    if (frame?.CaptureTime is not { } time) continue;
                    previous = time.TotalMilliseconds;
                    if (limitFrameGap) frameGap.CancelAfter(MatchFrameGapMilliseconds);
                    var pixelsReady = FrameTimeline.TimestampMs();
                    captureTimes.Add(previous);
                    pixelTimes.Add(pixelsReady);
                    var save = queued.Count < maximumSavedFrames && writer.Error is null &&
                        IsSampleDue(previous, previousSaved, after, pixelsReady);
                    if (save || inspect is not null)
                    {
                        var width = Math.Min(1280, frame.Image.Width);
                        using var resized = view == CaptureView.Real
                            ? new Bitmap(frame.Image, new Size(width, width * frame.Image.Height / frame.Image.Width)) : null;
                        var reduced = resized ?? frame.Image;
                        if (inspect is not null)
                        {
                            inspect(reduced, previous);
                            var recognized = FrameTimeline.TimestampMs();
                            recognizedTimes.Add(recognized);
                            OperationPerformance.Observe(OperationTimingStage.RecognitionWork, pixelsReady, recognized);
                        }
                        if (save)
                        {
                            previousSaved = previous;
                            var path = Path.Combine(directory, $"{evidencePrefix}-board-{queued.Count:D2}.png");
                            if (writer.TrySave(reduced, path)) queued.Add((path, previous));
                        }
                    }
                }
            }
            finally { skippedDeliveries = subscription.Skipped; }
            if (captureTimes.Count == limit) reason = "frame-limit";
        }
        catch (OperationCanceledException) when (deadline.IsCancellationRequested)
        {
            if (token.IsCancellationRequested) reason = "cancelled";
        }
        catch (OperationCanceledException) when (frameGap.IsCancellationRequested)
        {
            reason = "capture-gap";
        }
        catch
        {
            reason = "capture-failed";
            throw;
        }
        finally
        {
            var cleanup = capture.DisposeAsync().AsTask();
            try { await cleanup.WaitAsync(TimeSpan.FromSeconds(3)).ConfigureAwait(false); }
            catch
            {
                _ = cleanup.ContinueWith(task => { _ = task.Exception; }, CancellationToken.None,
                    TaskContinuationOptions.OnlyOnFaulted | TaskContinuationOptions.ExecuteSynchronously, TaskScheduler.Default);
                GameInputLease.Current?.RequireRecovery("Fairgrounds window capture cleanup remains pending or failed.");
                throw;
            }
            finally
            {
                await writer.CompleteAsync().WaitAsync(TimeSpan.FromSeconds(3)).ConfigureAwait(false);
                var images = writer.Error is null ? queued.Select(item => new { item.Path, item.CapturedMs }).ToArray() : [];
                GameExperiments.WriteAtomic(Path.Combine(directory, $"{evidencePrefix}-board-frames.json"), images);
                GameExperiments.WriteAtomic(Path.Combine(directory, $"{evidencePrefix}-burst.json"), new
                {
                    status = reason == "capture-failed" ? "failed" :
                        (reason is "frame-limit" or "duration-limit") && captureTimes.Count > 0 ? "complete" : "incomplete",
                    reason, width = geometry.Width, height = geometry.Height, targetFramesPerSecond = rate,
                    maximumFrames = maximumSavedFrames, maximumCaptureFrames = limit, evidenceFramesPerSecond = TargetFramesPerSecond,
                    elapsedMs = clock.Elapsed.TotalMilliseconds, queued = queued.Count, inspected = recognizedTimes.Count,
                    writer.Saved, writer.Skipped, writer.Error, captured = captureTimes.Count, capture_timestamp_ms = captureTimes,
                    pixel_ready_timestamp_ms = pixelTimes,
                    source = "workspace-capture", view = view.ToString(), minimumCaptureTimestampMs = double.IsFinite(after) ? after : (double?)null,
                    candidates, rejectedTimestamps, firstCandidateMs, lastCandidateMs,
                    skippedReadbacks = capture.Views.Skipped, skippedDeliveries, readbackError = capture.Views.ReadbackError,
                    recognition_done_timestamp_ms = inspect is null ? null : recognizedTimes,
                    source_frame_alignment = "admitted-pixel-reads; PNG evidence is sampled separately"
                });
            }
        }
        if (reason is not ("duration-limit" or "frame-limit" or "capture-gap")) return 0;
        return inspect is not null ? recognizedTimes.Count : writer.Error is null ? writer.Saved : 0;
    }
}
