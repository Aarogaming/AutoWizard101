using System.Drawing.Imaging;
using System.Text.Json;

namespace ProjectMaelstrom.Utilities;

internal enum W101RecordingDecision { Wait, Start, VerifiedExit }

/// <summary>Requires distinct fresh frames. An absent hand or a loading frame cannot verify an exit.</summary>
internal sealed class W101CombatRecordingTrigger
{
    private long _sequence;
    private double _lastMs = -1;
    private W101RecordingScene _pending;
    private int _confirmations;
    internal bool InEncounter { get; private set; }

    internal W101RecordingDecision Observe(long sequence, double frameMs, W101RecordingScene scene)
    {
        if (sequence <= _sequence || !double.IsFinite(frameMs) || frameMs <= _lastMs || frameMs < 0)
            return W101RecordingDecision.Wait;
        var gap = frameMs - _lastMs;
        _sequence = sequence;
        _lastMs = frameMs;
        var expected = InEncounter ? W101RecordingScene.Overworld : W101RecordingScene.Planning;
        if (scene != expected)
        {
            _pending = W101RecordingScene.Unknown;
            _confirmations = 0;
            return W101RecordingDecision.Wait;
        }
        _confirmations = _pending == scene && gap <= 1750 ? _confirmations + 1 : 1;
        _pending = scene;
        if (_confirmations < (InEncounter ? 3 : 2)) return W101RecordingDecision.Wait;
        InEncounter = !InEncounter;
        _confirmations = 0;
        return InEncounter ? W101RecordingDecision.Start : W101RecordingDecision.VerifiedExit;
    }
}

internal static class W101AutomaticCombatRecording
{
    private const int MaximumClips = 8;
    private const double MaximumFrameAgeMs = 1200;
    private static readonly TimeSpan ClipLimit = TimeSpan.FromMinutes(30);
    private sealed record ReplayFrame(string File, double TimeMs, string Scene, string Decision);

    internal static async Task<bool> RunAsync(GameWindow target, int watchSeconds, string output, string? pairedWorkspace = null,
        Func<string, string, Task<string>>? review = null)
    {
        if (watchSeconds is < 5 or > 3600 || target.ProcessName != "WizardGraphicalClient" || !GameWindows.IsCurrent(target))
            throw new ArgumentException("Select a current Wizard101 window and a watch duration of 5–3600 seconds.");
        if (Directory.Exists(output) || File.Exists(output)) throw new IOException("Choose a new recording folder.");
        // Keep one handle across async continuations to exclude a second watcher of this target.
        if (!TryClaim(target, out var claim)) throw new InvalidOperationException("This Wizard101 session already has an automatic recorder.");
        using (claim)
        {
            return await RunOwnedAsync(target, watchSeconds, output, pairedWorkspace, review).ConfigureAwait(false);
        }
    }

    private static bool TryClaim(GameWindow target, out EventWaitHandle lifetime)
    {
        lifetime = new EventWaitHandle(false, EventResetMode.ManualReset,
            $@"Local\Maelstrom.CombatRecorder.Session.{target.ProcessId}.{target.StartedUtcTicks}", out var created);
        if (!created) lifetime.Dispose();
        return created;
    }

    private static async Task<bool> RunOwnedAsync(GameWindow target, int watchSeconds, string output, string? pairedWorkspace,
        Func<string, string, Task<string>>? review)
    {
        Directory.CreateDirectory(output);
        var status = Path.Combine(output, "watch.json");
        var stopFile = Path.Combine(output, "stop.request");
        var trigger = new W101CombatRecordingTrigger();
        var started = DateTime.UtcNow;
        var deadlineMs = FrameTimeline.TimestampMs() + watchSeconds * 1000d;
        var stopReason = "watch-limit";
        string? error = null;
        var reviewed = 0;
        var clips = 0;
        var finishedClips = 0;
        Task? recording = null;
        Task<bool>? pairedRecording = null;
        Task lastReview = Task.CompletedTask;
        CancellationTokenSource? clipStop = null;
        string? clipDirectory = null;
        CaptureFrameStamp? entry = null;
        CaptureFrameStamp? exit = null;
        var lastPublishMs = double.NegativeInfinity;
        using var stop = new CancellationTokenSource();
        using var cues = new W101CombatRecordingCues();
        await using var capture = new WorkspaceCapture(target);
        using var subscription = capture.Views.Subscribe(CaptureView.Real, 2);

        void Publish(string state) => GameExperiments.WriteAtomic(status, new
        {
            schemaVersion = 1,
            state,
            started,
            updatedUtc = DateTime.UtcNow,
            target = GameWindows.Describe(target),
            captureSession = capture.Views.SessionId,
            captureMode = pairedWorkspace is null ? "screen-only" : "paired",
            reviewed,
            clips,
            finishedClips,
            inEncounter = trigger.InEncounter,
            currentClip = clipDirectory,
            stopReason = state is "stopped" or "failed" ? stopReason : null,
            error,
            inputsSent = 0
        });

        async Task FinishClipAsync(string reason)
        {
            if (recording is null) return;
            clipStop!.Cancel();
            string? failure = null;
            bool? pairedReady = null;
            bool videoVerified = false;
            try
            {
                await recording.ConfigureAwait(false);
                videoVerified = true;
                if (pairedRecording is not null)
                {
                    pairedReady = await pairedRecording.ConfigureAwait(false);
                    using var manifest = JsonDocument.Parse(GameExperiments.BoundedBytes(
                        Path.Combine(clipDirectory!, "training", "encounter.json"), 4 * 1024 * 1024));
                    videoVerified = manifest.RootElement.GetProperty("videoComplete").GetBoolean();
                    if (!videoVerified) failure = "Paired encounter video did not complete.";
                }
            }
            catch (Exception fault) when (fault is not OutOfMemoryException) { failure = fault.Message; }
            finally
            {
                recording = null;
                pairedRecording = null;
                clipStop.Dispose();
                clipStop = null;
            }
            if (failure is null) finishedClips++;
            GameExperiments.WriteNew(Path.Combine(clipDirectory!, "clip.json"), new
            {
                schemaVersion = 1,
                entry,
                exit,
                reason = failure is null ? reason : "encoder-error",
                exitVerified = exit is not null,
                videoVerified = videoVerified && failure is null,
                pairedReady,
                encounterFolder = pairedReady.HasValue ? "training" : null,
                error = failure,
                inputsSent = 0
            });
            if (failure is null && pairedReady == true && exit is not null && review is not null)
            {
                var folder = clipDirectory!;
                var previous = lastReview;
                lastReview = Task.Run(async () =>
                {
                    await previous.ConfigureAwait(false);
                    await ReviewCompletedClipAsync(folder, review).ConfigureAwait(false);
                });
            }
            clipDirectory = null;
            if (failure is not null) throw new IOException(failure);
        }

        async Task MonitorAsync()
        {
            try
            {
                using var timer = new PeriodicTimer(TimeSpan.FromMilliseconds(250));
                while (await timer.WaitForNextTickAsync(stop.Token).ConfigureAwait(false))
                {
                    if (File.Exists(stopFile)) { stopReason = "requested"; stop.Cancel(); break; }
                    if (FrameTimeline.TimestampMs() >= deadlineMs && Volatile.Read(ref recording) is null)
                    { stop.Cancel(); break; }
                    capture.CheckTarget();
                }
            }
            catch (OperationCanceledException) when (stop.IsCancellationRequested) { }
            catch (Exception fault) when (fault is not OutOfMemoryException)
            { stopReason = "capture-target-unavailable"; error = fault.Message; stop.Cancel(); }
        }

        Publish("waiting-for-frame");
        capture.Start();
        var monitor = MonitorAsync();
        try
        {
            while (!stop.IsCancellationRequested && await subscription.ReadAsync(async frame =>
            {
                if (recording?.IsCompleted == true) await FinishClipAsync("clip-limit").ConfigureAwait(false);
                var captured = frame.Stamp.CapturedMs;
                if (!Fresh(captured)) return;
                using var image = frame.Copy(CaptureView.Real);
                if (image is null) return;
                var scene = await cues.ReadAsync(image, stop.Token).ConfigureAwait(false);
                if (!Fresh(captured)) return;
                reviewed++;
                var decision = trigger.Observe(frame.Stamp.Sequence, captured, scene);
                if (decision == W101RecordingDecision.Start)
                {
                    if (captured >= deadlineMs) { stop.Cancel(); return; }
                    if (clips >= MaximumClips) { stopReason = "clip-count-limit"; stop.Cancel(); return; }
                    entry = frame.Stamp;
                    exit = null;
                    clipDirectory = Path.Combine(output, $"clip-{++clips:D3}");
                    Directory.CreateDirectory(clipDirectory);
                    image.Save(Path.Combine(clipDirectory, "entry.png"), ImageFormat.Png);
                    clipStop = CancellationTokenSource.CreateLinkedTokenSource(stop.Token);
                    if (pairedWorkspace is null)
                        recording = GpuVideoRecording.RunAsync(target, Path.Combine(clipDirectory, "video"), ClipLimit,
                            clipStop.Token, () => { }, sharedCapture: capture);
                    else
                        recording = pairedRecording = W101EncounterRecording.RunAsync(pairedWorkspace, target,
                            (int)ClipLimit.TotalSeconds, Path.Combine(clipDirectory, "training"),
                            sharedCapture: capture, clipStop: clipStop.Token);
                }
                if (decision == W101RecordingDecision.VerifiedExit && recording is not null)
                {
                    exit = frame.Stamp;
                    image.Save(Path.Combine(clipDirectory!, "exit.png"), ImageFormat.Png);
                    await FinishClipAsync("verified-exit").ConfigureAwait(false);
                }
                if (decision != W101RecordingDecision.Wait || captured - lastPublishMs >= 5000)
                {
                    Publish(recording is not null ? "recording" : trigger.InEncounter ? "waiting-for-exit" : "armed");
                    lastPublishMs = captured;
                }
            }, stop.Token).ConfigureAwait(false)) { }
        }
        catch (OperationCanceledException) when (stop.IsCancellationRequested) { }
        catch (Exception fault) when (fault is not OutOfMemoryException)
        { stopReason = "recorder-error"; error = fault.Message; }
        finally
        {
            stop.Cancel();
            await monitor.ConfigureAwait(false);
            try { await FinishClipAsync(stopReason).ConfigureAwait(false); }
            catch (Exception fault) when (fault is not OutOfMemoryException) { error ??= fault.Message; }
            Publish(error is null ? "stopped" : "failed");
            await lastReview.ConfigureAwait(false);
        }
        return error is null;
    }

    internal static async Task ReviewCompletedClipAsync(string folder, Func<string, string, Task<string>> review)
    {
        string? report = null, error = null;
        try
        {
            var training = Path.Combine(folder, "training");
            var coach = Path.Combine(folder, "coach");
            using var manifest = JsonDocument.Parse(GameExperiments.BoundedBytes(Path.Combine(training, "encounter.json"), 2_000_000));
            var windows = manifest.RootElement.GetProperty("observerWindows");
            if (windows.GetArrayLength() <= 15)
                report = await review(training, coach).ConfigureAwait(false);
            else
            {
                // The deck pins two files per window, plus its reviewer and manifest (32 pins per job).
                var ids = windows.EnumerateArray().Select(w => w.GetProperty("Receipt").GetProperty("Request")
                    .GetProperty("Id").GetString()).ToArray();
                if (ids.Any(id => !Guid.TryParseExact(id, "N", out _)) || ids.Distinct(StringComparer.OrdinalIgnoreCase).Count() != ids.Length)
                    throw new InvalidDataException("Invalid or repeated observer window in encounter.");
                Directory.CreateDirectory(coach);
                var reports = new List<string>();
                foreach (var id in ids)
                    reports.Add(await review(Path.Combine(training, "backend", "operations", id!), Path.Combine(coach, id!)).ConfigureAwait(false));
                report = Path.Combine(coach, "window-reports.json");
                GameExperiments.WriteAtomic(report, new { reports });
            }
        }
        catch (Exception fault) when (fault is not OutOfMemoryException) { error = fault.Message; }
        GameExperiments.WriteAtomic(Path.Combine(folder, "review.json"), new { report, error, inputsSent = 0 });
    }

    internal static async Task<bool> ReplayAsync(string manifestPath, string output)
    {
        if (File.Exists(output)) throw new IOException("Choose a new replay report.");
        var manifest = JsonSerializer.Deserialize<ReplayFrame[]>(GameExperiments.BoundedBytes(manifestPath, 64 * 1024), JobDeckRules.Json);
        if (manifest is null || manifest.Length is < 1 or > 64) throw new InvalidDataException("Choose 1–64 saved frames.");
        var trigger = new W101CombatRecordingTrigger();
        using var cues = new W101CombatRecordingCues();
        using var stop = new CancellationTokenSource(TimeSpan.FromSeconds(30));
        var outcomes = new List<object>();
        var passed = true;
        for (int i = 0; i < manifest.Length; i++)
        {
            var item = manifest[i];
            var path = Path.GetFullPath(item.File, Path.GetDirectoryName(manifestPath)!);
            var bytes = GameExperiments.BoundedBytes(path, 8 * 1024 * 1024);
            using var image = PetDanceEntryImageReview.Decode(bytes);
            var scene = await cues.ReadAsync(image, stop.Token).ConfigureAwait(false);
            var decision = trigger.Observe(i + 1, item.TimeMs, scene);
            var matches = scene.ToString() == item.Scene && decision.ToString() == item.Decision;
            passed &= matches;
            outcomes.Add(new { path, sha256 = GameExperiments.Digest(path), item.TimeMs, scene = scene.ToString(), decision = decision.ToString(), matches });
        }
        GameExperiments.WriteNew(output, new { schemaVersion = 1, passed, outcomes, inputsSent = 0 });
        return passed;
    }

    private static bool Fresh(double captured) => FrameTimeline.TimestampMs() - captured is >= 0 and <= MaximumFrameAgeMs;
}
