using System.Drawing.Imaging;
using System.Security.Cryptography;

namespace ProjectMaelstrom.Utilities;

internal sealed record W101ModuleImage(byte[] Png, Size Geometry, double CapturedMs);
internal sealed class W101FrameUnavailableException() : InvalidOperationException("No fresh timestamped game frame arrived within the capture budget.");
internal sealed class W101ModuleReadinessChangedException(string message) : InvalidOperationException(message);
internal sealed class W101CaptureLayoutChangedException() : InvalidOperationException("Capture geometry changed.");
internal sealed record W101ModuleDiagnostics(string Stage, double? ElapsedMs, int ExpectedWidth, int ExpectedHeight,
    int? CapturedWidth, int? CapturedHeight, int? PngBytes, double? CapturedMs, double? ObservedMs,
    double? FrameAgeMs, double? TreeAgeMs, int? BitmapBytes = null);
internal sealed record W101ModuleObservation(W101ModuleSample Sample, ModuleVisualRecognition Recognition,
    string ReadinessReason = "unqualified", W101ModuleDiagnostics? Diagnostics = null)
{
    internal Size Geometry => Recognition.Frame.Geometry;
}
internal sealed record W101ModuleObserverRuntime(
    Func<OperationContext, WizwalkerTarget, WizwalkerLaunch, int, CancellationToken, Task<W101UiTreeResult>> Read,
    Func<WizwalkerTarget, Size, Func<bool>, CancellationToken, Task<W101ModuleImage>> Capture,
    Func<byte[], ModuleVisualFrame, CancellationToken, Task<ModuleVisualRecognition>> Recognize,
    Func<double> Clock, Func<long> UtcTicks);

/// <summary>One bounded, game-window-only observation under the current input
/// owner. UI hooks are disconnected before capture/OCR; capture is disposed
/// before return. No input, outside-world inference or proposed-outcome echo.</summary>
internal static class W101ModuleObserver
{
    internal const string InterruptedObservationKey = "w101ModuleInterruptedObservation";
    private const int MaximumBitmapBytes = 16 * 1024 * 1024;
    private static readonly W101ModuleObserverRuntime Runtime = new(W101UiTreeOperation.ReadOwnedAsync,
        CaptureAsync, W101MenuRecognition.ReadPngAsync, FrameTimeline.TimestampMs, () => DateTime.UtcNow.Ticks);

    internal static async Task<W101ModuleObservation> ReadAsync(OperationContext context, WizwalkerTarget target,
        WizwalkerLaunch launch, int index, RoutineBinding binding, Size expectedGeometry, Func<bool> ready,
        CancellationToken token, W101ModuleObserverRuntime? runtime = null, bool recognize = true)
    {
        var useLocalRecognizer = runtime is null;
        runtime ??= Runtime;
        var stage = "admission";
        var started = runtime.Clock();
        W101ModuleImage? captured = null;
        int? bitmapBytes = null;
        W101UiTreeResult? observed = null;
        try
        {
        if (index is < 0 or > 23 || !ModuleRecognition.ValidGeometry(expectedGeometry) ||
            binding.TargetId != "pid-" + target.ProcessId + "-start-" + target.StartedUtcTicks || context.Request.Target != binding.TargetId)
            throw new InvalidDataException("Bind a bounded observation to the selected target and capture geometry.");
        using var deadline = CancellationTokenSource.CreateLinkedTokenSource(token);
        deadline.CancelAfter(TimeSpan.FromSeconds(12));
        bool Owned() => !deadline.IsCancellationRequested && context.Request.WritesGame && !context.Request.DelegatedInput &&
            context.Input is { CanDispatch: true } && ReferenceEquals(context.Input, GameInputLease.Current) && ready();
        void Check()
        {
            deadline.Token.ThrowIfCancellationRequested();
            if (!Owned()) throw new W101ModuleReadinessChangedException("Selected target, user takeover or ownership changed.");
        }
        Check();
        if (useLocalRecognizer && recognize)
        {
            stage = "recognizer-startup";
            await W101MenuRecognition.PrepareAsync(deadline.Token).ConfigureAwait(false);
            Check();
        }
        stage = "ui-read";
        W101UiTreeResult reading;
        try { reading = await runtime.Read(context, target, launch, index, deadline.Token).ConfigureAwait(false); }
        catch (W101UiObservationUnavailableException) { throw; }
        catch (W101UiObservationCancelledException) { throw; }
        catch
        {
            context.Input!.RequireRecovery("Module UI reader ended without a cleanup receipt.");
            throw;
        }
        observed = reading;
        stage = "ui-cleanup";
        if (!reading.CleanupConfirmed || !reading.HookRestored)
        {
            context.Input!.RequireRecovery("Module observation did not confirm UI hook cleanup.");
            throw new InvalidDataException("UI observation cleanup is unconfirmed.");
        }
        Check();
        stage = "ui-identity";
        if (reading.Target != target || reading.Operation != W101UiTreeOperation.Version ||
            reading.SourceSha256 != WizwalkerOperation.SourceSha256 || reading.SchemaVersion != 1 || reading.Status != "observed")
            throw new InvalidDataException("UI observation identity is invalid.");
        stage = "capture";
        var imagePath = Path.Combine(context.Directory, $"module-frame-{index:D2}");
        ModuleVisualRecognition recognition;
        if (useLocalRecognizer && recognize && FitsBitmapBudget(expectedGeometry))
        {
            // The tree selects a crop. Only the independent pixels can confirm either cue.
            var stable = reading.StableStates;
            var idleSigil = reading.Loading == false && stable is not null && stable.GetValueOrDefault("nativeIdle") == true &&
                stable.GetValueOrDefault("menu") == false && stable.GetValueOrDefault("dialogue") == false &&
                reading.StableInteractionTitle == "Mini Game Sigil";
            (recognition, bitmapBytes) = await ReadCapturedFrameAsync(target, expectedGeometry, Owned, (bitmap, stamp, ct) =>
            {
                stage = "bitmap-recognition";
                if (bitmap.Size != expectedGeometry || !double.IsFinite(stamp) || stamp < 0 || stamp > runtime.Clock())
                    throw new InvalidDataException("Captured bitmap has invalid geometry or timestamp.");
                return RecognizeAndSaveBitmapAsync(bitmap, stamp, binding, imagePath + ".bmp",
                    async (pixels, frame, cancellation) =>
                        (idleSigil ? await W101MenuRecognition.ReadFairgroundsIdleAsync(pixels, frame, cancellation).ConfigureAwait(false) : null) ??
                        await W101MenuRecognition.ReadCapturedBitmapAsync(pixels, frame, cancellation).ConfigureAwait(false), ct);
            }, deadline.Token).ConfigureAwait(false);
        }
        else
        {
            var image = await runtime.Capture(target, expectedGeometry, Owned, deadline.Token).ConfigureAwait(false);
            captured = image;
            Check();
            stage = "image-admission";
            if (image.Geometry != expectedGeometry || image.Png.Length is < 33 or > W101MenuRecognition.MaximumPngBytes ||
                !double.IsFinite(image.CapturedMs) || image.CapturedMs < 0 || image.CapturedMs > runtime.Clock())
                throw new InvalidDataException("Captured image has invalid geometry, size or timestamp.");
            var digest = Convert.ToHexString(SHA256.HashData(image.Png)).ToLowerInvariant();
            using (var saved = new FileStream(imagePath + ".png", FileMode.CreateNew, FileAccess.Write, FileShare.Read))
                await saved.WriteAsync(image.Png, deadline.Token).ConfigureAwait(false);
            var frame = new ModuleVisualFrame(digest, image.CapturedMs, image.Geometry, binding, "local-windows-ocr");
            stage = "recognition";
            var recognitionStarted = FrameTimeline.TimestampMs();
            recognition = recognize
                ? await runtime.Recognize(image.Png, frame, deadline.Token).ConfigureAwait(false)
                : new ModuleVisualRecognition(frame with { TextOrigin = "selected-window-capture" }, "Unknown", [], [], "capture-only-no-visual-facts");
            if (recognize && useLocalRecognizer)
                OperationPerformance.Observe(OperationTimingStage.RecognitionWork, recognitionStarted, FrameTimeline.TimestampMs());
            stage = "recognition-identity";
            if (recognition.Frame.ImageSha256 != digest || recognition.Frame.CapturedMs != image.CapturedMs)
                throw new InvalidDataException("Recognition does not describe the captured image.");
        }
        stage = "post-capture-readiness";
        try { Check(); }
        catch (W101ModuleReadinessChangedException error)
        {
            // The frame is saved and cleanup is confirmed. Keep it for diagnostics,
            // while propagating the readiness failure to the caller.
            error.Data[InterruptedObservationKey] = new W101ModuleObservation(new(reading, new()), recognition);
            throw;
        }
        var sourceStamp = recognition.Frame.CapturedMs;
        var now = runtime.UtcTicks();
        stage = "tree-freshness-after-recognition";
        var loadingWithoutTree = reading.Loading == true && reading.StatesObservedUtcTicks == 0 &&
            reading.States.Values.All(value => value is null) && reading.StableStates.Values.All(value => value is null);
        if ((!loadingWithoutTree && reading.StatesObservedUtcTicks <= 0) || reading.StatesObservedUtcTicks > reading.ObservedUtcTicks || reading.ObservedUtcTicks > now)
            throw new InvalidDataException("UI observation timestamp ordering is invalid.");
        var treeAge = loadingWithoutTree ? double.PositiveInfinity : (now - reading.StatesObservedUtcTicks) / (double)TimeSpan.TicksPerMillisecond;
        var treeFresh = treeAge <= 2000;
        stage = "visual-context";
        var clockAtEnd = runtime.Clock();
        var contextFacts = treeFresh ? W101ModuleBindings.FromVisual(recognition, binding, expectedGeometry, clockAtEnd) : new();
        var prompt = W101UiTreeOperation.ValidInteractionTitle(reading, now)
            ? reading.StableInteractionTitle : null;
        var readinessReason = loadingWithoutTree ? "paused-for-loading" : !treeFresh ? "stale-ui-tree" :
            !double.IsFinite(clockAtEnd) || clockAtEnd < sourceStamp || clockAtEnd - sourceStamp > ModuleRecognition.MaximumAgeMs
                ? "stale-or-invalid-image-clock" : "candidate-observation-only";
        static double? Number(double value) => double.IsFinite(value) ? value : null;
        return new(new(reading, contextFacts, InteractionPrompt: prompt), recognition, readinessReason,
            new("completed", Number(clockAtEnd - started), expectedGeometry.Width, expectedGeometry.Height,
                expectedGeometry.Width, expectedGeometry.Height, captured?.Png.Length, Number(sourceStamp), Number(clockAtEnd),
                Number(clockAtEnd - sourceStamp), treeAge, bitmapBytes));
        }
        catch (Exception error)
        {
            // Local diagnostics deliberately exclude pixels, UI text and credentials.
            // Preserve the original exception type so existing recovery handling is unchanged.
            static double? Finite(double? value) => value is { } number && double.IsFinite(number) ? number : null;
            var clock = runtime.Clock();
            error.Data["w101ModuleDiagnostics"] = new W101ModuleDiagnostics(stage, Finite(clock - started),
                expectedGeometry.Width, expectedGeometry.Height, captured?.Geometry.Width, captured?.Geometry.Height,
                captured?.Png.Length, Finite(captured?.CapturedMs), Finite(clock), Finite(clock - captured?.CapturedMs),
                observed is null ? null : Finite((runtime.UtcTicks() - observed.StatesObservedUtcTicks) / (double)TimeSpan.TicksPerMillisecond));
            throw;
        }
    }

    internal static bool FitsBitmapBudget(Size size) => ModuleRecognition.ValidGeometry(size) &&
        (long)size.Width * size.Height * 4 + 1024 <= MaximumBitmapBytes;

    internal static async Task<(ModuleVisualRecognition Result, int Bytes)> RecognizeAndSaveBitmapAsync(Bitmap bitmap, double stamp,
        RoutineBinding binding, string path, Func<Bitmap, ModuleVisualFrame, CancellationToken, Task<ModuleVisualRecognition>> recognize,
        CancellationToken token)
    {
        token.ThrowIfCancellationRequested();
        if (!FitsBitmapBudget(bitmap.Size)) throw new InvalidDataException("Capture exceeds the bitmap budget.");
        using var encoded = new MemoryStream();
        bitmap.Save(encoded, ImageFormat.Bmp);
        if (encoded.Length > MaximumBitmapBytes) throw new InvalidDataException("Capture exceeds the bitmap budget.");
        var bytes = encoded.GetBuffer().AsMemory(0, checked((int)encoded.Length));
        var hash = Convert.ToHexString(SHA256.HashData(bytes.Span)).ToLowerInvariant();
        var frame = new ModuleVisualFrame(hash, stamp, bitmap.Size, binding, "local-windows-ocr");
        var recognitionStarted = FrameTimeline.TimestampMs();
        var result = await recognize(bitmap, frame, token).ConfigureAwait(false);
        OperationPerformance.Observe(OperationTimingStage.RecognitionWork, recognitionStarted, FrameTimeline.TimestampMs());
        if (result.Frame.ImageSha256 != hash || result.Frame.CapturedMs != stamp ||
            result.Frame.Geometry != bitmap.Size || result.Frame.Binding != binding)
            throw new InvalidDataException("Recognition does not describe the captured bitmap.");
        token.ThrowIfCancellationRequested();
        using var saved = new FileStream(path, FileMode.CreateNew, FileAccess.Write, FileShare.Read);
        await saved.WriteAsync(bytes, token).ConfigureAwait(false);
        return (result, bytes.Length);
    }

    internal static Task<W101ModuleImage> CaptureAsync(WizwalkerTarget target, Size expected,
        Func<bool> ready, CancellationToken token) => ReadCapturedFrameAsync(target, expected, ready, (frame, stamp, _) =>
    {
        using var encoded = new MemoryStream();
        frame.Save(encoded, ImageFormat.Png);
        if (encoded.Length > W101MenuRecognition.MaximumPngBytes) throw new InvalidDataException("Capture exceeds image budget.");
        return Task.FromResult(new W101ModuleImage(encoded.ToArray(), frame.Size, stamp));
    }, token);

    /// <summary>Processes one owned, timestamped window frame in place and
    /// releases the capture before returning the caller's result.</summary>
    internal static async Task<T> ReadCapturedFrameAsync<T>(WizwalkerTarget target, Size expected,
        Func<bool> ready, Func<Bitmap, double, CancellationToken, Task<T>> read, CancellationToken token)
    {
        await using var capture = new FrameReader(target, expected, ready);
        return await capture.ReadAsync(read, token).ConfigureAwait(false);
    }

    /// <summary>One serial reader for the current visit phase. Close it before
    /// a focus wait or handing capture to another phase.</summary>
    internal sealed class FrameReader(WizwalkerTarget target, Size expected, Func<bool> ready) : IAsyncDisposable
    {
        private WorkspaceCapture? _capture;
        private double _last = double.NegativeInfinity;

        internal Task<T> ReadAsync<T>(Func<Bitmap, double, CancellationToken, Task<T>> read, CancellationToken token,
            double after = double.NegativeInfinity) =>
            RetryFreshFrameAsync(ct => ReadOnceAsync(read, ct, after), CheckReady, token);

        private async Task<T> ReadOnceAsync<T>(Func<Bitmap, double, CancellationToken, Task<T>> read, CancellationToken token, double after)
        {
            using var deadline = CancellationTokenSource.CreateLinkedTokenSource(token);
            deadline.CancelAfter(3000);
            var acquiring = true;
            try
            {
                deadline.Token.ThrowIfCancellationRequested();
                CheckReady();
                var capture = _capture ??= new WorkspaceCapture(target.Window);
                if (capture.Size != expected) throw new W101CaptureLayoutChangedException();
                using var subscription = capture.Views.Subscribe(CaptureView.Real, 60);
                capture.Start();
                while (true)
                {
                    deadline.Token.ThrowIfCancellationRequested();
                    CheckReady();
                    capture.CheckTarget();
                    using var frame = await WorkspaceCapture.ReadAsync(subscription, CaptureView.Real, 250, deadline.Token,
                        stamp => FitsCaptureWindow(stamp, Math.Max(_last, after), FrameTimeline.TimestampMs())).ConfigureAwait(false);
                    if (frame?.CaptureTime is { } stamp &&
                        FitsCaptureWindow(stamp.TotalMilliseconds, Math.Max(_last, after), FrameTimeline.TimestampMs()))
                    {
                        CheckReady();
                        capture.CheckTarget();
                        if (frame.Image.Size != expected) throw new W101CaptureLayoutChangedException();
                        _last = stamp.TotalMilliseconds;
                        acquiring = false;
                        subscription.Dispose();
                        return await read(frame.Image, _last, token).ConfigureAwait(false);
                    }
                }
            }
            catch (OperationCanceledException) when (acquiring && deadline.IsCancellationRequested && !token.IsCancellationRequested)
            {
                await DisposeAsync().ConfigureAwait(false);
                throw new W101FrameUnavailableException();
            }
            catch
            {
                await DisposeAsync().ConfigureAwait(false);
                throw;
            }
        }

        private void CheckReady()
        {
            if (!ready() || !target.IsCurrent()) throw new W101ModuleReadinessChangedException("Selected window changed during capture.");
        }

        public async ValueTask DisposeAsync()
        {
            var capture = _capture;
            _capture = null;
            if (capture is null) return;
            var cleanup = capture.DisposeAsync().AsTask();
            try { await cleanup.WaitAsync(TimeSpan.FromSeconds(3)).ConfigureAwait(false); }
            catch
            {
                _ = cleanup.ContinueWith(done => { _ = done.Exception; }, CancellationToken.None,
                    TaskContinuationOptions.OnlyOnFaulted | TaskContinuationOptions.ExecuteSynchronously, TaskScheduler.Default);
                GameInputLease.Current?.RequireRecovery("Module capture cleanup remains pending or failed.");
                throw;
            }
        }
    }

    // The failed read has already disposed its capture. Re-ground in the same window
    // before rebuilding it. Action dispatch and failed cleanup never pass through here.
    internal static async Task<T> RetryFreshFrameAsync<T>(Func<CancellationToken, Task<T>> attempt,
        Action checkTarget, CancellationToken token)
    {
        try { return await attempt(token).ConfigureAwait(false); }
        catch (W101FrameUnavailableException) when (!token.IsCancellationRequested && GameInputLease.Current?.RecoveryRequired != true)
        {
            checkTarget();
            await Task.Delay(150, token).ConfigureAwait(false);
            checkTarget();
            return await attempt(token).ConfigureAwait(false);
        }
    }

    internal static bool FitsCaptureWindow(double stamp, double after, double now) =>
        double.IsFinite(stamp) && stamp >= 0 && stamp > after &&
        now - stamp is >= 0 and <= ModuleRecognition.MaximumAgeMs;
}
