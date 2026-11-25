namespace ProjectMaelstrom.Utilities;

internal sealed record CaptureOcrOptions(int FramesPerSecond, CaptureView View, int[]? Sectors = null)
{
    internal bool Valid => FramesPerSecond is >= 1 and <= 10 && View is CaptureView.Real or CaptureView.Reduced &&
        ScreenSearchGrid.ValidSelection(Sectors);
}

internal sealed record CaptureOcrStatus(int Samples, long Skipped, string? Error);

/// <summary>Runs one local OCR reader and shares its latest timestamped result
/// with every consumer of the recording's local snapshot.</summary>
internal static class CaptureOcrFeed
{
    internal const string SnapshotName = "capture-ocr.json";

    internal static async Task<CaptureOcrStatus> RunAsync(CaptureFramePublisher publisher, CaptureOcrOptions options,
        string path, CancellationToken token,
        Func<Bitmap, CancellationToken, Task<IReadOnlyList<PetDanceMenuWord>>>? read = null)
    {
        if (!options.Valid) throw new ArgumentOutOfRangeException(nameof(options));
        var sectors = options.Sectors?.Order().ToArray();
        var viewRegions = new Dictionary<Size, IReadOnlyList<Rectangle>>();
        using var subscription = publisher.Subscribe(options.View == CaptureView.Reduced ? CaptureView.Both : CaptureView.Real,
            options.FramesPerSecond);
        int samples = 0;
        string? failure = null;
        PetDanceMenuOcr? ocr = null;
        try
        {
            await WriteAsync("waiting", null, null, null, null, [], token).ConfigureAwait(false);
            while (await subscription.ReadAsync(async frame =>
            {
                var view = options.View;
                var (size, words) = await RecognizeAsync(frame, view).ConfigureAwait(false);
                if (view == CaptureView.Reduced && words.Count == 0)
                {
                    view = CaptureView.Real;
                    (size, words) = await RecognizeAsync(frame, view).ConfigureAwait(false);
                }
                // Reuse one OCR result. Consumers can check age against its original
                // capture clock and use the explicit sampled view coordinates.
                double validUntilMs = frame.Stamp.CapturedMs + 3000d / options.FramesPerSecond;
                await WriteAsync("observed", frame.Stamp, view, size, validUntilMs, words.Take(128).ToArray(), token).ConfigureAwait(false);
                samples++;
            }, token).ConfigureAwait(false)) { }
        }
        catch (OperationCanceledException) when (token.IsCancellationRequested) { }
        catch (Exception error) when (error is not OutOfMemoryException) { failure = error.GetType().Name; }

        try { await WriteAsync(failure is null ? "stopped" : "unavailable", null, null, null, null, [], CancellationToken.None).ConfigureAwait(false); }
        catch (Exception error) when (error is IOException or UnauthorizedAccessException) { failure ??= error.GetType().Name; }
        return new(samples, subscription.Skipped, failure);

        async ValueTask<(Size Size, IReadOnlyList<PetDanceMenuWord> Words)> RecognizeAsync(CaptureFrameViews frame, CaptureView view)
        {
            var size = frame.Size(view) ?? throw new InvalidDataException("The requested OCR view is unavailable.");
            if (!viewRegions.TryGetValue(size, out var regions))
                viewRegions[size] = regions = ScreenSearchGrid.Regions(size, sectors);
            var words = new List<PetDanceMenuWord>();
            foreach (var region in regions)
            {
                using var image = frame.Copy(view, region) ?? throw new InvalidDataException("The requested OCR crop is unavailable.");
                var local = read is null
                    ? await (ocr ??= new PetDanceMenuOcr()).ReadRegionAsync(image, new(Point.Empty, image.Size), 1, token).ConfigureAwait(false)
                    : await read(image, token).ConfigureAwait(false);
                words.AddRange(local.Select(word => word with { Bounds = new RectangleF(
                    word.Bounds.X + region.X, word.Bounds.Y + region.Y, word.Bounds.Width, word.Bounds.Height) }));
            }
            return (size, words);
        }

        async ValueTask WriteAsync(string status, CaptureFrameStamp? frame, CaptureView? view, Size? viewSize, double? validUntilMs,
            PetDanceMenuWord[] words, CancellationToken stop)
        {
            var snapshot = new
            {
                schemaVersion = 1,
                publisher.SessionId,
                status,
                frame,
                requestedView = ViewName(options.View),
                sectors,
                view = view.HasValue ? ViewName(view.Value) : null,
                width = viewSize?.Width,
                height = viewSize?.Height,
                validUntilCaptureMs = validUntilMs,
                words,
                error = failure
            };
            for (var attempt = 0; ; attempt++)
            {
                stop.ThrowIfCancellationRequested();
                try { GameExperiments.WriteAtomic(path, snapshot); return; }
                catch (IOException error) when (attempt < 3 && (error.HResult & 0xffff) is 32 or 33)
                { await Task.Delay(25, stop).ConfigureAwait(false); }
            }
        }
    }

    private static string ViewName(CaptureView view) => view == CaptureView.Real ? "REAL" : "REDUCED";
}
