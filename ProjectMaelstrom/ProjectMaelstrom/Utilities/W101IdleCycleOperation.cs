using ProjectMaelstrom.Data;

namespace ProjectMaelstrom.Utilities;

/// <summary>Read owns observation resource cleanup: it must latch the current
/// lease before throwing if hook or capture cleanup cannot be confirmed.</summary>
internal sealed record W101IdleCycleRuntime(Func<bool> Ready, Size Geometry,
    Func<OperationContext, int, RoutineBinding, CancellationToken, Task<W101ModuleObservation>> Read,
    Func<OperationContext, ModuleDecision, W101ModuleObservation, Func<bool>, CancellationToken, Task<RoutineReceipt>> Dispatch,
    Func<double> Clock, Func<long> UtcTicks, Func<string>? ReadinessDiagnostic = null, Func<CancellationToken, Task<bool>>? WaitForFocus = null,
    MaelstromDataHub? Hub = null);

/// <summary>One owned Idle/options/Idle visit. No navigation, quest advancement,
/// purchases or unbounded retry. Real clicks use the existing tagged UI transport.</summary>
internal static class W101IdleCycleOperation
{
    private sealed record InterruptedIdleEvidence(string ImageSha256, double CapturedMs,
        long TreeObservedUtcTicks, double IdleReleasedMs);

    internal const string Id = "w101.idle-cycle";
    internal const string Version = "w101-idle-cycle-v1";

    internal static PreparedDeckJob Prepare(WizwalkerSession session, WizwalkerLaunch launch, bool enabled,
        W101IdleCycleRuntime? runtime = null, WizwalkerRuntime? validation = null, string mode = "round-trip", bool activateWhenQuiet = false,
        bool recordSafeHarborObservation = false)
    {
        if (!enabled) throw new InvalidOperationException("Enable this bounded module action check explicitly.");
        _ = W101IdleCycle.Graph(mode);
        var helper = W101UiTreeOperation.CommonHelperPath(launch);
        var helperDigest = W101UiTreeOperation.CommonHelperDigest(helper, verify: validation is null);
        var admitted = WizwalkerOperation.Prepare(session, launch, validation, Id, Version, W101UiTreeOperation.WorkerSha256);
        var pins = new Dictionary<string, string>(admitted.Pins, StringComparer.OrdinalIgnoreCase)
        { [helper] = helperDigest };
        var request = admitted with
        {
            TimeoutSeconds = 65,
            Pins = pins,
            PersistentFocusWait = mode is "idle" or "round-trip",
            Target = "pid-" + session.Target.ProcessId + "-start-" + session.Target.StartedUtcTicks
        };
        return new(request, async (context, token) =>
        {
            if (runtime != null) return await RunCommandAsync(context, session.Target, runtime, token, mode).ConfigureAwait(false);
            var target = session.Target;
            await using var scope = await W101ControlScope.CreateAsync(context, target.Window, GameWindows.ClientSize(target.Window),
                token, activateWhenQuiet, resumable: request.PersistentFocusWait).ConfigureAwait(false);
            var geometry = WindowObserver.GetCaptureSize(target.Window);
            var live = CreateRuntime(target, launch, scope, geometry, recordSafeHarborObservation);
            if (request.PersistentFocusWait)
            {
                var resumes = 0;
                async Task<bool> Resume(CancellationToken cancellation)
                {
                    using var paused = context.FocusBudget?.Pause();
                    while (scope.CanWaitForFocus())
                    {
                        if (await scope.ResumeWithCountdownAsync(Path.Combine(context.Directory, $"focus-resume-{++resumes:D2}"),
                            cancellation).ConfigureAwait(false)) return true;
                    }
                    return false;
                }
                live = live with { WaitForFocus = Resume };
            }
            if (mode != "idle") return await RunCommandAsync(context, target, live, token, mode).ConfigureAwait(false);
            var idle = await RunPendingIdleAsync(context, target, live, scope, token).ConfigureAwait(false);
            return await RecheckIdleAsync(context, target, live, idle, token).ConfigureAwait(false);
        });
    }

    private static async Task<OperationOutcome> RunCommandAsync(OperationContext context, WizwalkerTarget target,
        W101IdleCycleRuntime runtime, CancellationToken token, string mode)
    {
        if (mode == "idle") return await RunConfirmedIdleAsync(context, target, runtime, token).ConfigureAwait(false);
        if (mode == "wake") return await RunOwnedAsync(context, target, runtime, token, mode).ConfigureAwait(false);

        bool wakeReleased = false;
        var watched = runtime with
        {
            Dispatch = async (owner, decision, evidence, ready, cancellation) =>
        {
            var receipt = await runtime.Dispatch(owner, decision, evidence, ready, cancellation).ConfigureAwait(false);
            wakeReleased |= decision.Action == W101IdleCycle.Wake && receipt.ProposalId == decision.ProposalId &&
                receipt.ActionId == decision.ActionId && receipt.Accepted && receipt.InputReleased;
            return receipt;
        }
        };
        // Reserve part of the operation budget for restoration if observation
        // after the released wake stalls. Cleanup stays under the original owner.
        using var fallbackBudget = context.FocusBudget is null ? new OperationFocusBudget() : null;
        var budget = context.FocusBudget ?? fallbackBudget!;
        OperationOutcome result;
        using (var bodyDeadline = budget.CreateDeadline(TimeSpan.FromSeconds(36), token))
        {
            result = await RunOwnedAsync(context, target, watched, bodyDeadline.Token, mode).ConfigureAwait(false);
            if (result.State == OperationState.Cancelled && !token.IsCancellationRequested && bodyDeadline.Token.IsCancellationRequested)
                result = result with { State = OperationState.TimedOut, Message = "round-trip-observation-deadline" };
        }
        if (!wakeReleased) return result;

        using var deadline = budget.CreateDeadline(TimeSpan.FromSeconds(24), token);
        return await RecheckIdleAsync(context, target, runtime, result, deadline.Token, preserveOriginalFailure: true).ConfigureAwait(false);
    }

    internal static async Task<OperationOutcome> RunConfirmedIdleAsync(OperationContext context, WizwalkerTarget target,
        W101IdleCycleRuntime runtime, CancellationToken token)
    {
        var result = await RunOwnedAsync(context, target, runtime, token, "idle").ConfigureAwait(false);
        return await RecheckIdleAsync(context, target, runtime, result, token).ConfigureAwait(false);
    }

    private static async Task<OperationOutcome> RecheckIdleAsync(OperationContext context, WizwalkerTarget target,
        W101IdleCycleRuntime runtime, OperationOutcome result, CancellationToken token, bool preserveOriginalFailure = false)
    {
        if (token.IsCancellationRequested || result.State == OperationState.CleanupFailed || context.Input?.RecoveryRequired == true ||
            (!runtime.Ready() && runtime.WaitForFocus is null) || result.Message == "capture-binding-or-geometry-changed") return result;

        var directory = Path.Combine(context.Directory, "idle-recheck");
        Directory.CreateDirectory(directory);
        var child = context with { Directory = directory, Request = context.Request with { Id = Guid.NewGuid().ToString("N") } };
        var idle = await RunOwnedAsync(child, target, runtime, token, "idle", menuRecoveryOnly: true).ConfigureAwait(false);
        var verified = idle.State == OperationState.Completed;
        var state = idle.State == OperationState.CleanupFailed ? idle.State :
            verified && !preserveOriginalFailure ? OperationState.Completed :
            result.State == OperationState.Completed && !verified ? OperationState.Failed : result.State;
        return new(state,
            result.Message + (verified ? "; native Idle independently rechecked" : "; native Idle recheck unverified"),
            [.. result.Artifacts, .. idle.Artifacts]);
    }

    internal static async Task<OperationOutcome> RunPendingIdleAsync(OperationContext context, WizwalkerTarget target,
        W101IdleCycleRuntime runtime, W101ControlScope scope, CancellationToken token)
    {
        // Park the outer clock once gameplay has ended. Each actual observation
        // attempt still gets its own active-time limit and is independently verified.
        using var parked = context.FocusBudget?.Pause();
        bool afterLoading = false;
        var consecutiveLoading = 0;
        for (var index = 0; ; index++)
        {
            token.ThrowIfCancellationRequested();
            var directory = index == 0 ? context.Directory : Path.Combine(context.Directory, $"idle-attempt-{index:D2}");
            Directory.CreateDirectory(directory);
            using var attemptClock = new OperationFocusBudget(unboundedPause: true);
            using var attemptDeadline = attemptClock.CreateDeadline(TimeSpan.FromSeconds(W101VisitPolicy.IdleBudgetSeconds), token);
            var countdown = 0;
            async Task<bool> Resume(CancellationToken ct)
            {
                using var paused = attemptClock.Pause();
                return await scope.ResumeWithCountdownAsync(Path.Combine(directory, $"countdown-{++countdown:D2}"), ct)
                    .ConfigureAwait(false);
            }
            var attempt = context with { Directory = directory, FocusBudget = attemptClock };
            var result = await RunOwnedAsync(attempt, target, runtime with { WaitForFocus = Resume },
                attemptDeadline.Token, "idle", afterLoading ? Resume : null).ConfigureAwait(false);
            if (result.State is OperationState.Completed or OperationState.CleanupFailed || token.IsCancellationRequested ||
                context.Input?.RecoveryRequired == true || !scope.CanWaitForFocus()) return result;
            afterLoading |= result.Message == "loading-pending";
            if (result.Message == "loading-pending" && ++consecutiveLoading <= 3)
            {
                await Task.Delay(1000, token).ConfigureAwait(false);
                continue;
            }
            if (!await scope.WaitForIdleRetryAsync(Path.Combine(directory, "retry-idle"), token).ConfigureAwait(false)) return result;
            afterLoading = false;
            consecutiveLoading = 0;
        }
    }

    /// <summary>Creates transports under an existing owner/control scope; never acquires or activates.</summary>
    internal static W101IdleCycleRuntime CreateRuntime(WizwalkerTarget target, WizwalkerLaunch launch,
        W101ControlScope scope, Size geometry, bool recordSafeHarborObservation = false)
    {
        var menu = new PetDanceMenuInput(scope.Tag);
        return new W101IdleCycleRuntime(scope.Ready, geometry,
        async (owner, index, binding, cancellation) =>
        {
            var sample = await W101ModuleObserver.ReadAsync(owner, target, launch, index, binding, geometry,
                scope.Ready, cancellation).ConfigureAwait(false);
            if (recordSafeHarborObservation &&
                W101SafeHarborFinalization.ProjectModuleObservation(owner, target, sample, binding, scope.InspectReadiness(),
                    geometry, DateTime.UtcNow, releaseVerified: false) is { } observation &&
                (observation.NativeIdleVerified || observation.State.Loading == true))
            {
                var name = observation.NativeIdleVerified ? "safe-harbor-idle-observation.json" : "safe-harbor-loading-observation.json";
                var path = Path.Combine(owner.Directory, name);
                if (!File.Exists(path)) GameExperiments.WriteAtomic(path, observation);
            }
            var first = sample.Recognition;
            if (scope.Ready() && ForegroundRecoveryScene(sample) is { } expected &&
                W101CombatShimmerLive.TryBounds(target.Window, out var visible, out var client) && visible.Size == geometry)
            {
                try
                {
                    using var bitmap = Capture.CaptureProvider.Default.CaptureRegion(visible);
                    var stamp = FrameTimeline.TimestampMs();
                    if (scope.Ready() && W101CombatShimmerLive.TryBounds(target.Window, out var current, out var currentClient) &&
                        current == visible && currentClient == client)
                    {
                        var recovered = await W101ModuleObserver.RecognizeAndSaveBitmapAsync(bitmap, stamp, binding,
                            Path.Combine(owner.Directory, $"module-frame-{index:D2}-foreground.bmp"), async (pixels, frame, ct) =>
                            {
                                if (expected == "NativeIdle")
                                    return await W101MenuRecognition.ReadNativeIdleBannerAsync(pixels, frame, ct).ConfigureAwait(false);
                                var recognition = await W101MenuRecognition.ReadCapturedBitmapAsync(pixels, frame, ct).ConfigureAwait(false);
                                return recognition.Scene == expected ? recognition :
                                    await W101MenuRecognition.ReadOptionsIdleAsync(pixels, frame, ct).ConfigureAwait(false);
                            }, cancellation).ConfigureAwait(false);
                        if (recovered.Result.Scene == expected)
                            return sample with { Recognition = recovered.Result, ReadinessReason = "foreground-visual-refresh" };
                    }
                }
                catch (System.ComponentModel.Win32Exception) { }
            }
            if (!scope.Ready() || first.Scene != "MenuObserved" ||
                FrameTimeline.TimestampMs() - first.Frame.CapturedMs <= ModuleRecognition.MaximumAgeMs - 50)
                return sample;

            // Preserve the original tree and evidence. Only replace visual
            // admission with a newer, independently recognized menu frame.
            var fresh = await W101ModuleObserver.ReadCapturedFrameAsync(target, geometry, scope.Ready,
                async (bitmap, stamp, ct) =>
                {
                    if (stamp <= first.Frame.CapturedMs) return first;
                    using var encoded = new MemoryStream();
                    bitmap.Save(encoded, System.Drawing.Imaging.ImageFormat.Bmp);
                    var path = Path.Combine(owner.Directory, $"module-frame-{index:D2}-menu-refresh.bmp");
                    var bytes = encoded.GetBuffer().AsMemory(0, checked((int)encoded.Length));
                    var hash = Convert.ToHexString(System.Security.Cryptography.SHA256.HashData(bytes.Span)).ToLowerInvariant();
                    await using (var file = new FileStream(path, FileMode.CreateNew, FileAccess.Write, FileShare.Read))
                        await file.WriteAsync(bytes, ct).ConfigureAwait(false);
                    return await W101MenuRecognition.ReadCapturedBitmapAsync(bitmap,
                        new(hash, stamp, geometry, binding, "local-windows-ocr"), ct).ConfigureAwait(false);
                }, cancellation).ConfigureAwait(false);
            return sample with { Recognition = fresh, ReadinessReason = "menu-visual-refresh" };
        },
            async (owner, proposal, evidence, ready, cancellation) =>
            {
                if (proposal.Action == W101IdleCycle.SelectIdle)
                {
                    var controls = evidence.Recognition.Controls.Where(c => c.ControlId == "game-menu.idle").ToArray();
                    if (controls.Length != 1 || !ready())
                        return new(proposal.ProposalId!, proposal.ActionId!, FrameTimeline.TimestampMs(), false, true);
                    var receipt = await menu.DispatchAsync(new(PetDanceLifecycleAction.SelectIdle, true, "verified-options-idle",
                        controls[0].Bounds), target.Window, geometry, ready, cancellation, continuing: scope.Ready).ConfigureAwait(false);
                    return new(proposal.ProposalId!, proposal.ActionId!, FrameTimeline.TimestampMs(), receipt.Accepted, receipt.InputReleased);
                }
                return await W101ModuleInput.DispatchAsync(proposal, owner, ready,
                    (key, release) => W101ModuleInput.Send(target, key, release), FrameTimeline.TimestampMs, cancellation,
                    continuing: scope.Ready).ConfigureAwait(false);
            }, FrameTimeline.TimestampMs, () => DateTime.UtcNow.Ticks, () => scope.ReadinessReason, scope.WaitForFocusAsync);
    }

    internal static string? ForegroundRecoveryScene(W101ModuleObservation sample)
    {
        var reading = sample.Sample.Reading;
        bool State(string name, bool expected) => reading.States.GetValueOrDefault(name) == expected &&
            reading.StableStates.GetValueOrDefault(name) == expected;
        if (reading is not { Loading: false, HookRestored: true, CleanupConfirmed: true, TreeSamples: >= 2 } ||
            !State("dialogue", false)) return null;
        if (State("menu", true) && State("nativeIdle", false) && sample.Recognition.Scene != "MenuObserved")
            return "MenuObserved";
        return State("menu", false) && State("nativeIdle", true) && sample.Recognition.Scene != "NativeIdle" ? "NativeIdle" : null;
    }

    internal static RoutineObservation Observe(WizwalkerTarget target, W101ModuleObservation sample,
        RoutineBinding binding, double clock, long utcTicks)
    {
        var reading = sample.Sample.Reading;
        bool State(string name, bool value) => reading.States?.GetValueOrDefault(name) == value && reading.StableStates?.GetValueOrDefault(name) == value;
        var valid = reading.Target == target && reading.SchemaVersion == 1 && reading.Operation == W101UiTreeOperation.Version &&
            reading.SourceSha256 == WizwalkerOperation.SourceSha256 && reading.Status == "observed" && reading.CleanupConfirmed && reading.HookRestored &&
            reading.TreeSamples >= 2 && reading.StatesObservedUtcTicks > 0 && reading.StatesObservedUtcTicks <= reading.ObservedUtcTicks &&
            reading.ObservedUtcTicks <= utcTicks && utcTicks - reading.StatesObservedUtcTicks <= TimeSpan.FromSeconds(2).Ticks;
        var scene = "Unknown"; var control = false;
        if (valid && reading.Loading == true) scene = "Loading";
        else if (valid && reading.Loading == false && State("dialogue", false))
        {
            // A newer capture timestamp does not resolve a contradiction in the visible scene.
            var visual = sample.Recognition;
            if (State("nativeIdle", true) && State("menu", false) && visual.Scene == "NativeIdle" &&
                visual.Frame.TextOrigin == "local-windows-ocr" && ModuleRecognition.AsObservation(visual, binding,
                    sample.Geometry, clock, targetReady: true, contextVerified: true, inputOwned: true).Observation.Fresh)
            { scene = "NativeIdle"; control = true; }
            else if (State("nativeIdle", false) && State("menu", false) && visual.Scene is not ("NativeIdle" or "MenuObserved") &&
                visual.Reason != W101MenuRecognition.BlankClientFrameReason)
            { scene = "AwakeCandidate"; control = true; }
            else if (State("nativeIdle", false) && State("menu", true))
            {
                var context = W101ModuleBindings.FromVisual(visual, binding, visual.Frame.Geometry, clock);
                if (context.GameMenuVerified && context.IdleControlVerified)
                { scene = "MenuObserved"; control = true; }
            }
        }
        return new(valid ? clock - (utcTicks - reading.StatesObservedUtcTicks) / (double)TimeSpan.TicksPerMillisecond : clock,
            scene, binding, valid, true, scene is not ("Unknown" or "Loading"), true, control);
    }

    /// <summary>Runs inside an existing scheduler/control owner. The caller owns
    /// the control scope and supplies a distinct context/evidence directory per stage.</summary>
    internal static async Task<OperationOutcome> RunOwnedAsync(OperationContext context, WizwalkerTarget target,
        W101IdleCycleRuntime runtime, CancellationToken token, string mode, Func<CancellationToken, Task<bool>>? refreshCountdown = null,
        bool menuRecoveryOnly = false)
    {
        var binding = new RoutineBinding(context.Request.Target, "capture-" + runtime.Geometry.Width + "x" + runtime.Geometry.Height,
            "w101-idle-cycle.visit." + context.Request.Id);
        var cycle = new W101IdleCycle(binding, context.Request.Id, mode);
        var started = runtime.Clock(); var events = new List<object>();
        var initialPause = context.FocusBudget?.PausedDuration.TotalMilliseconds ?? 0;
        double PausedMs() => (context.FocusBudget?.PausedDuration.TotalMilliseconds ?? 0) - initialPause;
        RoutineObservation Logical(RoutineObservation observation) => observation with { TimeMs = observation.TimeMs - PausedMs() };
        var state = OperationState.Unknown; var reason = "observation-budget-exhausted";
        RoutineReceipt? releasedIdle = null;
        InterruptedIdleEvidence? interruptedIdleEvidence = null;
        ModuleVisualFrame? idleBeforeWake = null;
        var idleFrameReads = 0;
        bool Ready() => !token.IsCancellationRequested && context.Input is { CanDispatch: true } && ReferenceEquals(context.Input, GameInputLease.Current) &&
            runtime.Ready() && double.IsFinite(runtime.Clock()) && runtime.Clock() >= started && runtime.Clock() - started - PausedMs() < 60000;
        async Task<bool> WaitForReadinessAsync()
        {
            if (token.IsCancellationRequested || context.Input is not { CanDispatch: true } ||
                !ReferenceEquals(context.Input, GameInputLease.Current) || runtime.WaitForFocus is not { } wait) return false;
            return await wait(token).ConfigureAwait(false) && Ready();
        }
        void RecordInterruptedIdle(W101ModuleObservation sample)
        {
            if (releasedIdle is null || context.Input?.RecoveryRequired != false || sample.Geometry != runtime.Geometry ||
                sample.Recognition.Frame.Binding != binding || sample.Recognition.Frame.CapturedMs <= releasedIdle.TimeMs) return;
            try
            {
                var observed = Observe(target, sample, binding, runtime.Clock(), runtime.UtcTicks());
                if (observed.Scene == "NativeIdle" && observed.TimeMs > releasedIdle.TimeMs)
                    interruptedIdleEvidence = new(sample.Recognition.Frame.ImageSha256, sample.Recognition.Frame.CapturedMs,
                        sample.Sample.Reading.StatesObservedUtcTicks, releasedIdle.TimeMs);
            }
            catch (InvalidDataException) { /* Invalid evidence leaves the original interruption intact. */ }
        }
        try
        {
            runtime.Hub?.PublishActions(a => a with
            {
                ActiveOperationId = context.Request.Id,
                ActiveActionKind = $"{Id}:{mode}",
                ActiveTargetId = target.ProcessId.ToString(),
            });
            for (var index = 0; index < 16; index++)
            {
                if (!Ready())
                {
                    idleBeforeWake = null;
                    if (!await WaitForReadinessAsync().ConfigureAwait(false))
                    { reason = "target-takeover-or-deadline"; break; }
                }
                // The observer owns hook/capture cleanup and latches uncertain
                // release itself. OCR, evidence-write and takeover failures after
                // confirmed cleanup must not create a false recovery lock.
                W101ModuleObservation sample;
                try { sample = await runtime.Read(context, index, binding, token).ConfigureAwait(false); }
                catch (W101ModuleReadinessChangedException error)
                {
                    idleBeforeWake = null;
                    if (error.Data[W101ModuleObserver.InterruptedObservationKey] is W101ModuleObservation saved)
                        RecordInterruptedIdle(saved);
                    if (!await WaitForReadinessAsync().ConfigureAwait(false)) throw;
                    continue;
                }
                if (!sample.Sample.Reading.CleanupConfirmed || !sample.Sample.Reading.HookRestored)
                { context.Input!.RequireRecovery("Idle cycle hook cleanup is unconfirmed."); break; }
                if (sample.Geometry != runtime.Geometry || sample.Recognition.Frame.Binding != binding)
                { state = OperationState.Failed; reason = "capture-binding-or-geometry-changed"; break; }
                if (!Ready())
                {
                    idleBeforeWake = null;
                    RecordInterruptedIdle(sample);
                    if (await WaitForReadinessAsync().ConfigureAwait(false)) continue;
                    reason = "target-takeover-or-deadline"; break;
                }
                var observed = Observe(target, sample, binding, runtime.Clock(), runtime.UtcTicks());
                if (mode == "round-trip" && cycle.Actions == 0)
                {
                    // Fresh capture timestamps can continue while the client draws the same stale view.
                    // A maintenance wake must leave verified Idle only after the window shows progress.
                    if (observed.Scene != "NativeIdle") idleBeforeWake = null;
                    else
                    {
                        var frame = sample.Recognition.Frame;
                        if (idleBeforeWake is null) idleFrameReads = 0;
                        if (idleBeforeWake is null || frame.CapturedMs <= idleBeforeWake.CapturedMs ||
                            frame.ImageSha256.Equals(idleBeforeWake.ImageSha256, StringComparison.OrdinalIgnoreCase))
                        {
                            idleBeforeWake ??= frame;
                            events.Add(new { kind = "observation", sample, observed, reason = "waiting-for-rendered-idle-change" });
                            if (++idleFrameReads < 3) continue;
                            state = OperationState.Failed;
                            reason = "window-pixels-unchanged-before-wake";
                            break;
                        }
                    }
                }
                if (menuRecoveryOnly && observed.Scene == "AwakeCandidate")
                    observed = observed with { Scene = "Unknown", ContextVerified = false, ControlVerified = false };
                if (mode == "idle" && context.Request.PersistentFocusWait && observed.Scene == "Loading")
                {
                    events.Add(new { kind = "observation", sample, observed });
                    state = OperationState.Interrupted; reason = "loading-pending"; break;
                }
                if (refreshCountdown is not null && observed.Scene is ("AwakeCandidate" or "MenuObserved"))
                {
                    if (!await refreshCountdown(token).ConfigureAwait(false)) { reason = "resume-not-ready"; break; }
                    refreshCountdown = null;
                    continue; // The countdown made the previous frame ineligible for input.
                }
                var decision = cycle.Observe(Logical(observed));
                events.Add(new { kind = "observation", sample, observed, decision });
                if (decision.Completed) { state = OperationState.Completed; reason = mode == "wake" ? "awake-state-independently-observed" : "idle-state-independently-observed"; break; }
                if (decision.Stopped) { state = OperationState.Failed; reason = decision.Reason; break; }
                if (!decision.IsProposal) continue;
                bool FreshReady()
                {
                    if (!Ready()) return false;
                    var current = Observe(target, sample, binding, runtime.Clock(), runtime.UtcTicks());
                    return current.Fresh && current.ControlVerified && current.Scene == observed.Scene;
                }
                if (!FreshReady()) { reason = "evidence-expired-before-input"; break; }
                RoutineReceipt receipt;
                try { receipt = await runtime.Dispatch(context, decision, sample, FreshReady, token).ConfigureAwait(false); }
                catch { context.Input!.RequireRecovery("Idle cycle transport returned no release receipt."); throw; }
                if (!receipt.InputReleased) context.Input!.RequireRecovery("Idle cycle input release is unconfirmed.");
                if (decision.Action == W101IdleCycle.SelectIdle && receipt.Accepted && receipt.InputReleased &&
                    receipt.ProposalId == decision.ProposalId && receipt.ActionId == decision.ActionId) releasedIdle = receipt;
                cycle.RecordReceipt(receipt with { TimeMs = receipt.TimeMs - PausedMs() }); events.Add(new { kind = "receipt", receipt });
                if (cycle.Status.Stopped) { state = OperationState.Failed; reason = cycle.Status.Reason; break; }
            }
        }
        catch (OperationCanceledException) when (token.IsCancellationRequested) { state = OperationState.Cancelled; reason = "cancelled"; }
        catch (Exception error)
        {
            state = OperationState.Failed; reason = error.GetType().Name + ": " + error.Message;
            if (error.Data[W101ModuleObserver.InterruptedObservationKey] is W101ModuleObservation sample)
                RecordInterruptedIdle(sample);
        }
        if (context.Input?.RecoveryRequired == true) state = OperationState.CleanupFailed;
        // Preserve the concrete scope guard after an observer failure instead of
        // asking the user to repeat tests against an undifferentiated error.
        string? readinessDiagnostic = null;
        if (state != OperationState.Completed && runtime.ReadinessDiagnostic is { } diagnostic)
        {
            try
            {
                var detail = diagnostic();
                readinessDiagnostic = detail.Length <= 512 ? detail : detail[..512];
            }
            catch { readinessDiagnostic = "diagnostic-unavailable"; }
        }
        if (state == OperationState.Failed && interruptedIdleEvidence is not null)
            reason += " The saved frame and UI tree both showed native Idle after the click. The final recheck did not complete.";
        var report = Path.Combine(context.Directory, "idle-cycle.json");
        runtime.Hub?.PublishContext(c => c with
        {
            Loading = reason == "loading-pending",
        });
        runtime.Hub?.PublishGovernance(g => g with
        {
            DispatchState = state == OperationState.Completed && mode != "wake" ? "Idle" : g.DispatchState,
            RecoveryRequired = context.Input?.RecoveryRequired == true,
        });
        runtime.Hub?.PublishActions(a => a with
        {
            ActiveOperationId = null,
            ActiveActionKind = null,
            ActiveTargetId = null,
            LastReceiptId = context.Request.Id,
            LastReceiptAction = Id,
            LastReceiptAccepted = state == OperationState.Completed,
            LastReceiptReleased = context.Input?.RecoveryRequired != true,
            LastReceiptSummary = reason,
        });
        GameExperiments.WriteAtomic(report, new
        {
            schemaVersion = 1,
            mode,
            state = state.ToString(),
            reason,
            binding,
            actions = cycle.Actions,
            elapsedMs = runtime.Clock() - started,
            events,
            readinessDiagnostic,
            interruptedIdleEvidence,
            finalIdleVerified = state == OperationState.Completed && mode != "wake",
            finalAwakeVerified = state == OperationState.Completed && mode == "wake"
        });
        return new(state, reason, [report]);
    }
}
