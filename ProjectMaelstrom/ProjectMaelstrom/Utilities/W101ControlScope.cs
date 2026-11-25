using System.ComponentModel;
using System.Runtime.InteropServices;
using System.Security.Cryptography;

namespace ProjectMaelstrom.Utilities;

/// <summary>Bounded readiness diagnostics contain identities, sizes and activity
/// counters only; no window title, captured text or user key identities.</summary>
internal sealed record W101ControlReadiness(string? AdmissionFailure, bool TargetCurrent, bool Minimized,
    long TargetHandle, long ForegroundHandle, Size ExpectedGeometry, Size? ActualGeometry,
    bool MonitorInstalled, bool Cancelled, bool Stopping, bool EscapeRequested,
    long? ActivityRevision, long Baseline, double NowMs, double HeartbeatMs, string? InspectionFailure = null, bool OperatorPaused = false, bool OperatorStopped = false,
    bool SwitchModifierHeld = false, bool LayoutStyleMatches = true)
{
    internal string Code => OperatorStopped ? "operator-stopped" : Cancelled ? "cancelled" : Stopping ? "scope-stopping" :
        AdmissionFailure ?? (InspectionFailure is not null ? "target-inspection-failed" :
        !TargetCurrent ? "target-instance-changed" : Minimized ? "target-minimized" :
        !MonitorInstalled ? "activity-monitor-unavailable" : EscapeRequested ? "escape-takeover" :
        ActivityRevision != Baseline ? "desktop-activity-takeover" : ForegroundHandle != TargetHandle ? "target-not-foreground" :
        ActualGeometry != ExpectedGeometry ? "client-geometry-changed" :
        !LayoutStyleMatches ? "client-window-style-changed" :
        !double.IsFinite(NowMs) || !double.IsFinite(HeartbeatMs) ? "invalid-heartbeat-clock" :
        NowMs < HeartbeatMs ? "future-heartbeat" : NowMs - HeartbeatMs > 1500 ? "message-loop-stalled" :
        OperatorPaused ? "operator-paused" : SwitchModifierHeld ? "window-switch-modifier-held" : "ready");
    internal bool Ready => Code == "ready";
    internal string Describe()
    {
        var detail = FormattableString.Invariant(
            $"{Code}; owner={AdmissionFailure ?? "valid"}; target={TargetHandle}; current={TargetCurrent}; foreground={ForegroundHandle}; minimized={Minimized}; expected={ExpectedGeometry.Width}x{ExpectedGeometry.Height}; actual={(ActualGeometry is { } size ? size.Width + "x" + size.Height : "unknown")}; monitor={MonitorInstalled}; revision={ActivityRevision}; baseline={Baseline}; cancelled={Cancelled}; stopping={Stopping}; escape={EscapeRequested}; heartbeatAgeMs={NowMs - HeartbeatMs:F3}; inspection={InspectionFailure ?? "none"}");
        return detail.Length <= 512 ? detail : detail[..512];
    }
}

/// <summary>A short-lived foreground control scope for an already admitted W101
/// operation. The private input tag exempts only this run's injected input from
/// takeover detection. It never acquires ownership. Explicit initial quiet
/// admission may request foreground once; ongoing takeover is never overridden.
/// Explicit quiet recovery can rearm activity only between released stages.
/// Hooks live on one hidden STA message-loop thread.</summary>
internal sealed class W101ControlScope : IAsyncDisposable
{
    private const uint Quit = 0x0012;
    private readonly OperationContext _context;
    private readonly GameWindow _target;
    private readonly Size _geometry;
    private readonly uint? _layoutStyle;
    private readonly CancellationToken _token;
    private readonly bool _keyboardOnly;
    private readonly W101PlayerEmulationFocus? _emulation;
    private readonly bool _countdownSound;
    private readonly bool _restoreLayoutWhenQuiet;
    private readonly GameWindows.WindowPlacement? _originalPlacement;
    private readonly TaskCompletionSource _started = new(TaskCreationOptions.RunContinuationsAsynchronously);
    private readonly TaskCompletionSource _finished = new(TaskCreationOptions.RunContinuationsAsynchronously);
    private readonly Thread _thread;
    private CancellationTokenRegistration _cancel;
    private DesktopActivityMonitor? _monitor;
    private W101RunningNotice? _runningNotice;
    private readonly W101RoutineControl _operator = new();
    private long _baseline;
    private double _heartbeat;
    private uint _threadId;
    private int _stopRequested;
    private int _idleRetryAvailable;
    private int _movementResumes;
    private int _focusRequests;
    internal nuint Tag { get; }

    private W101ControlScope(OperationContext context, GameWindow target, Size geometry, CancellationToken token,
        AppPreferences preferences, bool resumable, bool activateWhenQuiet)
    {
        _keyboardOnly = true;
        _countdownSound = preferences.ActionCountdownSound;
        if (resumable && preferences.W101PlayerEmulation) _emulation = new();
        _restoreLayoutWhenQuiet = activateWhenQuiet || _emulation is not null;
        _originalPlacement = _restoreLayoutWhenQuiet ? GameWindows.ReadPlacement(target) : null;
        _layoutStyle = GameWindows.ReadLayoutStyle(target);
        _context = context; _target = target; _geometry = geometry; _token = token;
        Tag = (nuint)RandomNumberGenerator.GetInt32(1, int.MaxValue);
        _thread = new Thread(Pump) { IsBackground = true, Name = "Maelstrom W101 control scope" };
        _thread.SetApartmentState(ApartmentState.STA);
    }

    internal static async Task<W101ControlScope> CreateAsync(OperationContext context, GameWindow target,
        Size clientGeometry, CancellationToken token, bool activateWhenQuiet = false, bool resumable = false)
    {
        if (AdmissionFailure(context, target, clientGeometry) is { } rejected)
            throw new InvalidOperationException("W101 control admission rejected: " + rejected);
        token.ThrowIfCancellationRequested();
        var dataRoot = Directory.GetParent(context.Directory)?.Parent?.FullName
            ?? throw new InvalidOperationException("Operation settings directory unavailable.");
        var preferences = AppPreferences.Load(dataRoot);
        var scope = new W101ControlScope(context, target, clientGeometry, token, preferences, resumable, activateWhenQuiet);
        scope._thread.Start();
        scope._cancel = token.Register(scope.RequestStop);
        try
        {
            await scope._started.Task.WaitAsync(TimeSpan.FromSeconds(3), token).ConfigureAwait(false);
            if (scope._emulation is null && activateWhenQuiet && scope.InspectReadiness().Code == "target-not-foreground")
                await scope.ActivateAfterQuietAsync(token).ConfigureAwait(false);
            if (scope.CanWaitForFocus() && !scope.Ready())
                await scope.WaitForFocusAsync(token).ConfigureAwait(false);
            var readiness = scope.InspectReadiness();
            if (!readiness.Ready) throw new InvalidOperationException("W101 control not ready: " + readiness.Describe());
            GameExperiments.WriteAtomic(Path.Combine(context.Directory, "control-policy.json"),
                new { keyboardOnlyTakeover = true, keyboardTakeoverRequiresTargetFocus = true, escapeRequiresTargetFocus = true,
                    foregroundRequired = true, playerEmulation = scope._emulation is not null });
            await ActionStartNotice.ShowAsync(target, scope.Ready,
                preferences.ActionCountdownSound, token, context.Directory, scope.CountdownMayWait, () => context.FocusBudget?.Pause()).ConfigureAwait(false);
            if (!scope.Ready()) throw new InvalidOperationException("W101 changed during the start countdown.");
            if (preferences.W101RunningCaption || context.Request.PersistentFocusWait || scope._emulation is not null)
                scope._runningNotice = await W101RunningNotice.StartAsync(target, () => scope._operator.Stopped ? "Stopping" :
                    Volatile.Read(ref scope._idleRetryAvailable) != 0 ? "Retry Idle" : scope.Ready() ? "Running" : "Paused", token,
                    resumable ? scope._operator.Resume : null, resumable ? scope._operator.Pause : null, scope._operator.Stop,
                    context.Request.PersistentFocusWait ? () =>
                    {
                        if (Volatile.Read(ref scope._idleRetryAvailable) != 0) scope._operator.RequestRetry();
                    } : null).ConfigureAwait(false);
            return scope;
        }
        catch
        {
            await scope.DisposeAsync().ConfigureAwait(false);
            throw;
        }
    }

    private static string? AdmissionFailure(OperationContext context, GameWindow target, Size geometry) =>
        !context.Request.WritesGame ? "request-does-not-own-control" : context.Request.DelegatedInput ? "delegated-input-not-supported" :
        context.Request.Target != "pid-" + target.ProcessId + "-start-" + target.StartedUtcTicks ? "request-target-mismatch" :
        target.ProcessName != "WizardGraphicalClient" || target.Handle == 0 || target.ProcessId <= 0 || target.StartedUtcTicks <= 0 ? "invalid-target-identity" :
        !ModuleRecognition.ValidGeometry(geometry) ? "invalid-client-geometry" :
        context.Input is not { CanDispatch: true } ? "input-owner-unavailable" :
        !ReferenceEquals(context.Input, GameInputLease.Current) ? "input-owner-scope-mismatch" : null;

    internal bool Ready() => InspectReadiness().Ready;
    internal static bool TargetHasFocus(GameWindow target) => GetForegroundWindow() == target.Handle &&
        !GameWindows.Minimized(target);
    internal static bool CanSendAddressedInput(WizwalkerTarget target, bool release) =>
        target.IsCurrent() && (release || TargetHasFocus(target.Window));
    internal string ReadinessReason => InspectReadiness().Describe();

    internal static bool FocusWaitAllowed(W101ControlReadiness state, bool allowMinimized = false) =>
        state.Code is "ready" or "target-not-foreground" or "operator-paused" or "window-switch-modifier-held" ||
        allowMinimized && state.Code == "target-minimized" && state.MonitorInstalled &&
        !state.EscapeRequested && state.ActivityRevision == state.Baseline;

    internal bool CanWaitForFocus() => FocusWaitAllowed(InspectReadiness(), _context.Request.PersistentFocusWait);

    private bool CountdownMayWait()
    {
        var state = InspectReadiness();
        var canWait = FocusWaitAllowed(state, _context.Request.PersistentFocusWait);
        if (canWait) TryRecoverAtCheckpoint(state, _token);
        return canWait;
    }

    private void TryRecoverAtCheckpoint(W101ControlReadiness state, CancellationToken token)
    {
        if (_emulation is null || token.IsCancellationRequested || !W101PlayerEmulationFocus.Eligible(state)) return;
        var monitor = Volatile.Read(ref _monitor);
        if (monitor is null) return;
        var contact = monitor.LastOperatorContactMs;
        if (DesktopActivityMonitor.AnyKeyHeld() || !_emulation.Observe(state, contact, releasedCheckpoint: true)) return;
        var current = InspectReadiness();
        if (!W101PlayerEmulationFocus.Eligible(current) || current.ForegroundHandle != state.ForegroundHandle ||
            current.SwitchModifierHeld || token.IsCancellationRequested || monitor.LastOperatorContactMs != contact) return;
        var status = GameWindows.RequestAttachedForeground(_target);
        var attempt = Interlocked.Increment(ref _focusRequests);
        GameExperiments.WriteAtomic(Path.Combine(_context.Directory, $"player-emulation-focus-{attempt:D2}.json"),
            new { status, target = state.TargetHandle, previousForeground = state.ForegroundHandle, quietMs = W101PlayerEmulationFocus.QuietMilliseconds });
    }

    // Only call after input release; never replace the immediate Ready input guard.
    internal Task<bool> WaitForFocusAsync(CancellationToken token) => WaitForFocusAsync(token, recoverLayout: false);

    private async Task<bool> WaitForFocusAsync(CancellationToken token, bool recoverLayout, Func<bool>? captureSizeMatches = null)
    {
        var layout = recoverLayout ? new W101LayoutRecovery(_emulation is not null) : null;
        var quiet = new W101ForegroundQuietGate();
        var nextFocusRequest = double.NegativeInfinity;
        var nextPlacementRequest = double.NegativeInfinity;
        IDisposable? pause = null;
        var timer = System.Diagnostics.Stopwatch.StartNew();
        double? stableSince = null;
        try
        {
            while (_context.Request.PersistentFocusWait || timer.Elapsed.TotalSeconds < 300)
            {
                token.ThrowIfCancellationRequested();
                var state = InspectReadiness();
                var captureMatches = !state.Ready || captureSizeMatches?.Invoke() != false;
                var layoutChanged = state.ActualGeometry != state.ExpectedGeometry || !state.LayoutStyleMatches || !captureMatches;
                if (!(layout?.CanWait(state, captureMatches, _context.Request.PersistentFocusWait) ??
                    FocusWaitAllowed(state, _context.Request.PersistentFocusWait))) return false;
                if (!state.Ready || layoutChanged) pause ??= _context.FocusBudget?.Pause();
                if (layout is not null && layoutChanged && _restoreLayoutWhenQuiet)
                {
                    var activity = ReadDesktopActivity();
                    var held = DesktopActivityMonitor.AnyKeyHeld();
                    var eligible = state with { ActualGeometry = state.ExpectedGeometry, LayoutStyleMatches = true };
                    if (!quiet.CanRequest(eligible, held, activity)) quiet = new();
                    else if (quiet.Observe(eligible, held, activity))
                    {
                        var current = InspectReadiness();
                        if (quiet.CanRequest(current with { ActualGeometry = current.ExpectedGeometry, LayoutStyleMatches = true },
                            DesktopActivityMonitor.AnyKeyHeld(), ReadDesktopActivity()))
                        {
                            var nextRequest = _emulation is null ? double.PositiveInfinity :
                                current.NowMs + W101PlayerEmulationFocus.QuietMilliseconds;
                            if (current.NowMs >= nextFocusRequest && current.ForegroundHandle != current.TargetHandle)
                            {
                                nextFocusRequest = nextRequest;
                                GameWindows.RequestAttachedForeground(_target);
                            }
                            else if (current.NowMs >= nextPlacementRequest && _originalPlacement is { } placement && current.ForegroundHandle == current.TargetHandle)
                            {
                                nextPlacementRequest = nextRequest;
                                GameWindows.RequestRestorePlacement(_target, placement);
                            }
                        }
                    }
                }
                else if (!state.Ready) TryRecoverAtCheckpoint(state, token);
                if (state.Ready && !layoutChanged && !DesktopActivityMonitor.AnyKeyHeld(true))
                {
                    stableSince ??= timer.Elapsed.TotalMilliseconds;
                    if (timer.Elapsed.TotalMilliseconds - stableSince >= 500) return Ready() && captureSizeMatches?.Invoke() != false;
                }
                else stableSince = null;
                await Task.Delay(100, token).ConfigureAwait(false);
            }
            return false;
        }
        finally { pause?.Dispose(); }
    }

    internal async Task<bool> WaitForIdleRetryAsync(string directory, CancellationToken token)
    {
        const string message = "Return focus to Wizard101 or select Retry Idle to refresh cleanup.";
        Directory.CreateDirectory(directory);
        var status = Path.Combine(directory, "idle-pending.json");
        var retryVersion = _operator.RetryVersion;
        bool focusWasAway = false;
        using var pause = _context.FocusBudget?.Pause();
        Volatile.Write(ref _idleRetryAvailable, 1);
        try
        {
            GameExperiments.WriteAtomic(status, new { state = "pending", message });
            while (true)
            {
                token.ThrowIfCancellationRequested();
                var readiness = InspectReadiness();
                if (!FocusWaitAllowed(readiness, allowMinimized: true)) return false;
                if (!readiness.Ready) TryRecoverAtCheckpoint(readiness, token);
                focusWasAway |= readiness.Code is "target-not-foreground" or "target-minimized";
                if (readiness.Ready && (focusWasAway || _operator.RetryVersion != retryVersion) &&
                    await ResumeWithCountdownAsync(directory, token).ConfigureAwait(false))
                {
                    GameExperiments.WriteAtomic(status, new { state = "refreshing", message = "Reading fresh Wizard101 state before Idle." });
                    return Ready();
                }
                await Task.Delay(150, token).ConfigureAwait(false);
            }
        }
        finally { Volatile.Write(ref _idleRetryAvailable, 0); }
    }

    internal async Task<bool> ResumeWithCountdownAsync(string directory, CancellationToken token, Func<bool>? captureSizeMatches = null)
    {
        Directory.CreateDirectory(directory);
        var initial = InspectReadiness();
        var restored = await WaitForFocusAsync(token, recoverLayout: true, captureSizeMatches).ConfigureAwait(false);
        var final = InspectReadiness();
        GameExperiments.WriteAtomic(Path.Combine(directory, "window-recovery.json"), new
        {
            initial = initial.Code, final = final.Code, restored,
            initialLayoutStyleMatches = initial.LayoutStyleMatches, finalLayoutStyleMatches = final.LayoutStyleMatches,
            elapsedMs = final.NowMs - initial.NowMs, playerEmulation = _emulation is not null
        });
        if (!restored) return false;
        bool ReadyWithLayout() => Ready() && captureSizeMatches?.Invoke() != false;
        var layout = new W101LayoutRecovery(_emulation is not null);
        bool CountdownMayRecover()
        {
            var state = InspectReadiness();
            var canWait = layout.CanWait(state, captureSizeMatches?.Invoke() != false, _context.Request.PersistentFocusWait);
            if (canWait) TryRecoverAtCheckpoint(state, token);
            return canWait;
        }
        await ActionStartNotice.ShowAsync(_target, ReadyWithLayout, _countdownSound, token, directory, CountdownMayRecover,
            () => _context.FocusBudget?.Pause()).ConfigureAwait(false);
        return ReadyWithLayout();
    }

    internal Task<bool> ResumeMovementAsync(CancellationToken token) => _emulation is null
        ? WaitForFocusAsync(token, recoverLayout: true)
        : ResumeWithCountdownAsync(Path.Combine(_context.Directory, $"movement-resume-{++_movementResumes:D2}"), token);

    private static uint? ReadDesktopActivity()
    {
        try { return W101DialogueInput.Activity(); }
        catch (InvalidOperationException) { return null; }
    }

    private async Task ActivateAfterQuietAsync(CancellationToken token)
    {
        var gate = new W101ForegroundQuietGate();
        var started = System.Diagnostics.Stopwatch.StartNew();
        bool attempted = false, accepted = false;
        while (started.Elapsed < TimeSpan.FromSeconds(7))
        {
            token.ThrowIfCancellationRequested();
            var state = InspectReadiness();
            var held = DesktopActivityMonitor.AnyKeyHeld();
            var activity = ReadDesktopActivity();
            if (!gate.CanRequest(state, held, activity)) break;
            if (gate.Observe(state, held, activity))
            {
                // Recheck immediately before the single OS activation request.
                if (!gate.CanRequest(InspectReadiness(), DesktopActivityMonitor.AnyKeyHeld(), ReadDesktopActivity())) break;
                attempted = true;
                _ = SetForegroundWindow(_target.Handle);
                for (var i = 0; i < 10; i++)
                {
                    await Task.Delay(100, token).ConfigureAwait(false);
                    if (Ready()) { accepted = true; break; }
                    if (!W101ForegroundQuietGate.Eligible(InspectReadiness())) break;
                }
                break;
            }
            await Task.Delay(100, token).ConfigureAwait(false);
        }
        GameExperiments.WriteAtomic(Path.Combine(_context.Directory, "foreground-admission.json"),
            new { attempted, accepted, quietSeconds = 5, readiness = ReadinessReason });
    }

    /// <summary>Explicit opt-in only, called between fully released stages.
    /// Never activates a window, clears Escape, or resets a recovery latch.</summary>
    internal async Task<bool> ResumeAfterQuietAsync(int quietSeconds, CancellationToken token)
    {
        var quiet = new W101QuietPeriod();
        var started = System.Diagnostics.Stopwatch.StartNew();
        while (started.Elapsed < TimeSpan.FromSeconds(12))
        {
            token.ThrowIfCancellationRequested();
            var state = InspectReadiness();
            if (state.Code is not ("ready" or "desktop-activity-takeover" or "target-not-foreground")) return false;
            if (quiet.Observe(state, DesktopActivityMonitor.AnyKeyHeld(_keyboardOnly), quietSeconds))
            {
                var current = InspectReadiness();
                if (current.ActivityRevision != state.ActivityRevision || DesktopActivityMonitor.AnyKeyHeld(_keyboardOnly) ||
                    !(current with { Baseline = current.ActivityRevision ?? -1 }).Ready) return false;
                Interlocked.Exchange(ref _baseline, current.ActivityRevision!.Value);
                return Ready();
            }
            await Task.Delay(200, token).ConfigureAwait(false);
        }
        return false;
    }

    internal W101ControlReadiness InspectReadiness()
    {
        var monitor = Volatile.Read(ref _monitor);
        bool current = false, minimized = false, layoutStyleMatches = false;
        long foreground = 0;
        Size? actual = null;
        string? failure = null;
        try
        {
            foreground = GetForegroundWindow().ToInt64();
            current = GameWindows.IsCurrent(_target);
            if (current)
            {
                minimized = GameWindows.Minimized(_target);
                actual = GameWindows.ClientSize(_target);
                layoutStyleMatches = _layoutStyle.HasValue && GameWindows.ReadLayoutStyle(_target) == _layoutStyle;
            }
        }
        catch (Exception error) { failure = error.GetType().Name; }
        // Read the cross-thread heartbeat BEFORE sampling our clock. Sampling
        // now first can misclassify a concurrent heartbeat update as future time.
        var heartbeat = Volatile.Read(ref _heartbeat);
        var now = FrameTimeline.TimestampMs();
        var readiness = new W101ControlReadiness(AdmissionFailure(_context, _target, _geometry), current, minimized,
            _target.Handle.ToInt64(), foreground, _geometry, actual, monitor?.Installed == true,
            _token.IsCancellationRequested, Volatile.Read(ref _stopRequested) != 0, monitor?.EscapeRequested == true,
            monitor?.Revision, _baseline, now, heartbeat, failure, _operator.Paused, _operator.Stopped,
            DesktopActivityMonitor.WindowSwitchModifierHeld(), layoutStyleMatches);
        if (_emulation is not null && monitor is not null)
            _emulation.Observe(readiness, monitor.LastOperatorContactMs);
        return readiness;
    }

    /// <summary>Pure scope policy: changes to activity can never be acknowledged
    /// away, and the message loop must still be servicing the hooks.</summary>
    internal static bool Allows(bool cancelled, bool stopping, bool installed, bool escape,
        long activity, long baseline, bool targetReady, double now, double heartbeat) =>
        !cancelled && !stopping && installed && !escape && activity == baseline && targetReady &&
        double.IsFinite(now) && double.IsFinite(heartbeat) && now >= heartbeat && now - heartbeat <= 1500;

    private void Pump()
    {
        nuint timer = 0;
        try
        {
            // Establish the queue before publishing the thread ID for shutdown.
            _ = PeekMessageW(out _, 0, 0, 0, 0);
            Volatile.Write(ref _threadId, GetCurrentThreadId());
            if (Volatile.Read(ref _stopRequested) != 0 || _token.IsCancellationRequested)
                throw new OperationCanceledException(_token);
            using var monitor = DesktopActivityMonitor.Install(Tag, _keyboardOnly, _target.Handle);
            _baseline = monitor.Revision;
            Volatile.Write(ref _monitor, monitor);
            if (DesktopActivityMonitor.AnyKeyHeld(_keyboardOnly))
                throw new InvalidOperationException("Release existing desktop keys before control begins.");
            timer = SetTimer(0, 0, 200, 0);
            if (timer == 0) throw new Win32Exception(Marshal.GetLastWin32Error(), "Control heartbeat could not start.");
            Volatile.Write(ref _heartbeat, FrameTimeline.TimestampMs());
            _started.TrySetResult();
            while (Volatile.Read(ref _stopRequested) == 0)
            {
                var result = GetMessageW(out var message, 0, 0, 0);
                if (result == 0) break;
                if (result < 0) throw new Win32Exception(Marshal.GetLastWin32Error(), "Control message loop failed.");
                Volatile.Write(ref _heartbeat, FrameTimeline.TimestampMs());
                _ = TranslateMessage(ref message);
                _ = DispatchMessageW(ref message);
            }
        }
        catch (Exception error)
        {
            _started.TrySetException(error);
            // If startup already completed, the vanished monitor/heartbeat blocks
            // further dispatch; Dispose still waits for thread-side hook removal.
        }
        finally
        {
            if (timer != 0) _ = KillTimer(0, timer);
            Volatile.Write(ref _monitor, null);
            Volatile.Write(ref _threadId, 0);
            _finished.TrySetResult();
        }
    }

    private void RequestStop()
    {
        Interlocked.Exchange(ref _stopRequested, 1);
        var id = Volatile.Read(ref _threadId);
        if (id != 0) _ = PostThreadMessageW(id, Quit, 0, 0);
    }

    public async ValueTask DisposeAsync()
    {
        RequestStop(); _cancel.Dispose();
        try
        {
            try { if (_runningNotice is not null) await _runningNotice.DisposeAsync().ConfigureAwait(false); }
            finally { await _finished.Task.WaitAsync(TimeSpan.FromSeconds(3)).ConfigureAwait(false); }
        }
        catch
        {
            _context.Input?.RequireRecovery("W101 control resources did not confirm bounded shutdown.");
            throw;
        }
    }

    [StructLayout(LayoutKind.Sequential)] private struct NativePoint { public int X, Y; }
    [StructLayout(LayoutKind.Sequential)] private struct Message
    {
        public nint Window; public uint Id; public nuint WParam; public nint LParam;
        public uint Time; public NativePoint Point; public uint Private;
    }
    [DllImport("kernel32.dll")] private static extern uint GetCurrentThreadId();
    [DllImport("user32.dll")] private static extern nint GetForegroundWindow();
    [DllImport("user32.dll")] private static extern bool SetForegroundWindow(nint window);
    [DllImport("user32.dll")] private static extern bool PeekMessageW(out Message message, nint window, uint first, uint last, uint remove);
    [DllImport("user32.dll", SetLastError = true)] private static extern int GetMessageW(out Message message, nint window, uint first, uint last);
    [DllImport("user32.dll")] private static extern bool TranslateMessage(ref Message message);
    [DllImport("user32.dll")] private static extern nint DispatchMessageW(ref Message message);
    [DllImport("user32.dll", SetLastError = true)] private static extern bool PostThreadMessageW(uint thread, uint message, nuint wParam, nint lParam);
    [DllImport("user32.dll", SetLastError = true)] private static extern nuint SetTimer(nint window, nuint id, uint milliseconds, nint callback);
    [DllImport("user32.dll")] private static extern bool KillTimer(nint window, nuint id);
}
