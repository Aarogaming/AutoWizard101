using System.Text.Json;

namespace ProjectMaelstrom.Utilities;

internal enum W101EncounterMode { Paired, ScreenOnly, LoadingOnly }

/// <summary>One continuous video with optional bounded, sequential backend reads.
/// This operation only observes. The backend owns its reviewed hook restoration.</summary>
internal static class W101EncounterRecording
{
    internal const int MaximumEncounterSeconds = 30 * 60;

    private sealed record CaptureStart(double SourceTimeMs, double HostTimeMs, DateTime Utc);
    private sealed record ObserverWindow(DateTime StartedUtc, OperationReceipt Receipt);

    internal static async Task<bool> RunAsync(string workspace, GameWindow window, int maximumSeconds, string output,
        CaptureOcrOptions? ocrOptions = null, W101EncounterMode mode = W101EncounterMode.Paired,
        WorkspaceCapture? sharedCapture = null, CancellationToken clipStop = default)
    {
        if (!SupportsDuration(maximumSeconds))
            throw new ArgumentOutOfRangeException(nameof(maximumSeconds));
        if (ocrOptions is { Valid: false }) throw new ArgumentOutOfRangeException(nameof(ocrOptions));
        if (Directory.Exists(output) || File.Exists(output))
            throw new IOException("Choose a new encounter recording directory.");

        var captureMode = mode switch
        {
            W101EncounterMode.Paired => "paired",
            W101EncounterMode.ScreenOnly => "screen-only",
            W101EncounterMode.LoadingOnly => "loading-only",
            _ => throw new ArgumentOutOfRangeException(nameof(mode))
        };
        var target = WizwalkerTarget.FromWindow(window);
        var launch = mode == W101EncounterMode.ScreenOnly ? null : WizwalkerLaunch.FromWorkspace(workspace);
        if (mode == W101EncounterMode.Paired)
            launch = launch! with { Worker = Path.Combine(workspace, "tools", "w101_ui_tree.py") };
        Directory.CreateDirectory(output);
        var backend = Path.Combine(output, "backend");
        var videoDirectory = Path.Combine(output, "video");
        var stopFile = Path.Combine(output, "stop.request");
        var readyFile = Path.Combine(output, "recording-ready.json");
        await using var scheduler = mode == W101EncounterMode.ScreenOnly ? null : new OperationScheduler(backend);
        using var videoStop = CancellationTokenSource.CreateLinkedTokenSource(clipStop);
        using var observerStop = new CancellationTokenSource();
        await using var framePublisher = ocrOptions is null ? null : new CaptureFramePublisher(W101QuestStep.TargetBinding(target));
        var firstFrame = new TaskCompletionSource<CaptureStart>(TaskCreationOptions.RunContinuationsAsynchronously);
        var lastFrame = new TaskCompletionSource(TaskCreationOptions.RunContinuationsAsynchronously);
        var windows = new List<ObserverWindow>();
        int observerRefreshes = 0;
        bool ready = false, stopRequested = false;
        string? videoError = null, observerError = null;
        var admittedUtc = DateTime.UtcNow;
        var ocr = framePublisher is not null && ocrOptions is not null
            ? CaptureOcrFeed.RunAsync(framePublisher, ocrOptions, Path.Combine(output, CaptureOcrFeed.SnapshotName), observerStop.Token)
            : null;

        var video = GpuVideoRecording.RunAsync(window, videoDirectory, TimeSpan.FromSeconds(maximumSeconds),
            videoStop.Token, () => { },
            (sourceTime, hostTime) => firstFrame.TrySetResult(new(sourceTime, hostTime, DateTime.UtcNow)),
            _ => lastFrame.TrySetResult(), framePublisher: framePublisher, sharedCapture: sharedCapture);
        var monitor = MonitorStopAsync();
        var readiness = mode == W101EncounterMode.ScreenOnly ? RecordScreenReadyAsync() : RecordBackendAsync();
        try { await video.ConfigureAwait(false); }
        catch (Exception error) { videoError = error.Message; }
        finally
        {
            lastFrame.TrySetResult();
            await monitor.ConfigureAwait(false);
            await readiness.ConfigureAwait(false);
            if (framePublisher is not null) await framePublisher.CompleteAsync().ConfigureAwait(false);
        }

        GameExperiments.WriteAtomic(Path.Combine(output, "encounter.json"), new
        {
            schemaVersion = 1,
            admittedUtc,
            target = new { handle = window.Handle.ToInt64(), window.ProcessId, window.StartedUtcTicks },
            maximumSeconds,
            captureMode,
            ready,
            stopReason = stopRequested || clipStop.IsCancellationRequested ? "requested" : videoError is null ? "duration-cap" : "recording-failed",
            videoPath = Path.Combine(videoDirectory, "capture.mp4"),
            videoComplete = videoError is null,
            videoError,
            observerError,
            observerRefreshes,
            observerWindows = windows,
            captureViews = framePublisher is null ? null : new { framePublisher.SessionId, framePublisher.Skipped, framePublisher.ReadbackError },
            ocr = ocr is null ? null : await ocr.ConfigureAwait(false),
            inputSent = false
        });
        return ready && videoError is null && observerError is null;

        async Task MarkReadyAsync(string? observerOperationId)
        {
            GameExperiments.WriteAtomic(readyFile, new
            {
                schemaVersion = 1,
                captureMode,
                utc = DateTime.UtcNow,
                frame = await firstFrame.Task.ConfigureAwait(false),
                observerOperationId
            });
            ready = true;
        }

        async Task RecordScreenReadyAsync()
        {
            await Task.WhenAny(firstFrame.Task, lastFrame.Task).ConfigureAwait(false);
            if (firstFrame.Task.IsCompletedSuccessfully)
                await MarkReadyAsync(null).ConfigureAwait(false);
        }

        async Task MonitorStopAsync()
        {
            try
            {
                while (!lastFrame.Task.IsCompleted)
                {
                    if (File.Exists(stopFile))
                    {
                        stopRequested = true;
                        videoStop.Cancel();
                        break;
                    }
                    await Task.WhenAny(lastFrame.Task, Task.Delay(100)).ConfigureAwait(false);
                }
            }
            finally { observerStop.Cancel(); }
        }

        async Task RecordBackendAsync()
        {
            try
            {
                var receipt = await ObserveInSequenceAsync(async stop =>
                {
                    var started = DateTime.UtcNow;
                    var loadingOnly = mode == W101EncounterMode.LoadingOnly;
                    var ticket = loadingOnly
                        ? WizwalkerLoadingWatch.Submit(scheduler!, new(target, true), launch!,
                            durationSeconds: Math.Min(maximumSeconds + 2, WizwalkerLoadingWatch.MaximumWatchSeconds))
                        : W101UiTreeOperation.Submit(scheduler!, new(target, true), launch!,
                            uiTreeEnabled: true, durationSeconds: 60, includeQuestContext: sharedCapture is not null, includeCombatContext: true);
                    using var cancellation = stop.Register(ticket.Cancel);
                    var trace = Path.Combine(backend, "operations", ticket.Request.Id,
                        loadingOnly ? WizwalkerLoadingWatch.ReadyName : "ui-observations.jsonl");
                    try
                    {
                        while (!ready && !ticket.Completion.IsCompleted && !stop.IsCancellationRequested)
                        {
                            if (firstFrame.Task.IsCompletedSuccessfully && HasObserverSamples(trace))
                            {
                                await MarkReadyAsync(ticket.Request.Id).ConfigureAwait(false);
                                break;
                            }
                            await Task.WhenAny(ticket.Completion, Task.Delay(100, stop)).ConfigureAwait(false);
                        }
                    }
                    catch
                    {
                        ticket.Cancel();
                        windows.Add(new(started, await ticket.Completion.ConfigureAwait(false)));
                        throw;
                    }
                    var result = await ticket.Completion.ConfigureAwait(false);
                    windows.Add(new(started, result));
                    return result;
                }, observerStop.Token, result =>
                {
                    if (mode != W101EncounterMode.Paired || !target.IsCurrent() || !RecoverableStaleWindow(result)) return false;
                    observerRefreshes++;
                    return true;
                }).ConfigureAwait(false);
                if (receipt is not null && receipt.State != OperationState.Completed &&
                    !(receipt.State == OperationState.Cancelled && observerStop.IsCancellationRequested && HasVerifiedCleanup(receipt, mode)))
                    observerError = receipt.Message;
            }
            catch (Exception error) { observerError = error.Message; }
            finally
            {
                // An active video remains useful if a later backend window fails.
                // Before readiness there is no paired capture to begin playing into.
                if (!ready && sharedCapture is null && !video.IsCompleted) videoStop.Cancel();
            }
        }
    }

    internal static bool SupportsDuration(int seconds) => seconds is >= 2 and <= MaximumEncounterSeconds;

    internal static async Task<OperationReceipt?> ObserveInSequenceAsync(
        Func<CancellationToken, Task<OperationReceipt>> observe, CancellationToken stop,
        Func<OperationReceipt, bool>? refresh = null)
    {
        OperationReceipt? receipt = null;
        while (!stop.IsCancellationRequested)
        {
            receipt = await observe(stop).ConfigureAwait(false);
            if (receipt.State != OperationState.Completed &&
                (stop.IsCancellationRequested || refresh?.Invoke(receipt) != true)) break;
        }
        return receipt;
    }

    // Refresh the observation only after the previous worker has released the client.
    // The failed window remains in the manifest with its original receipt.
    internal static bool RecoverableStaleWindow(OperationReceipt receipt) =>
        receipt.State == OperationState.Failed && !receipt.Request.DelegatedInput &&
        receipt.Request.Operation == W101UiTreeOperation.Id && receipt.Request.Version == W101UiTreeOperation.Version &&
        receipt.Message == W101UiTreeOperation.UnusableStateMessage &&
        HasVerifiedCleanup(receipt, W101EncounterMode.Paired);

    private static bool HasObserverSamples(string trace)
    {
        var info = new FileInfo(trace);
        return info.Exists && info.Length > 0;
    }

    internal static bool HasVerifiedCleanup(OperationReceipt receipt, W101EncounterMode mode)
    {
        var loadingOnly = mode == W101EncounterMode.LoadingOnly;
        var evidence = loadingOnly ? "loading-watch.json" : "ui-result.json";
        var artifact = receipt.Artifacts.FirstOrDefault(path => Path.GetFileName(path) == evidence);
        if (artifact is null) return false;
        using var data = JsonDocument.Parse(GameExperiments.BoundedBytes(artifact, 256 * 1024));
        // The hook-free watch only returns a cancellation receipt after the one-shot
        // worker exits. Unconfirmed disconnect is a separate CleanupFailed state.
        if (loadingOnly)
            return (data.RootElement.GetProperty("state").Deserialize<OperationState>() is OperationState.Completed or OperationState.Cancelled) &&
                data.RootElement.GetProperty("desktopDispatchCount").GetInt32() == 0;
        return data.RootElement.TryGetProperty("CleanupConfirmed", out var cleanup) && cleanup.ValueKind == JsonValueKind.True &&
               data.RootElement.TryGetProperty("HookRestored", out var restored) && restored.ValueKind == JsonValueKind.True;
    }
}
