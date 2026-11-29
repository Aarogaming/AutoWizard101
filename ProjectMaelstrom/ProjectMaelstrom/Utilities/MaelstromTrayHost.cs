using System.Text.Json;

namespace ProjectMaelstrom.Utilities;

internal sealed record TrayMenuState(
    string TooltipText,
    string StatusLabel,
    bool IsRecording,
    string? RecordingPath,
    bool IsPausedOrStopped);

/// <summary>
/// Testable controller driving the taskbar tray UI over <see cref="JobDeckHost"/>.
/// Keeps all state transitions (status polling, read-only recording toggle, pause/stop)
/// independent of WinForms message-loop hosting.
/// </summary>
internal sealed class MaelstromTrayController
{
    private readonly JobDeckHost _host;
    private readonly string _recordingsDir;
    private string? _activeRecordingPath;

    internal MaelstromTrayController(JobDeckHost host, string? recordingsDir = null)
    {
        ArgumentNullException.ThrowIfNull(host);
        _host = host;
        _recordingsDir = string.IsNullOrWhiteSpace(recordingsDir)
            ? Path.Combine(host.DataRoot, "recordings")
            : Path.GetFullPath(recordingsDir);
    }

    internal bool IsRecording => !string.IsNullOrWhiteSpace(_activeRecordingPath);
    internal string? ActiveRecordingPath => _activeRecordingPath;

    internal HostLifecycleSnapshot? PollLifecycle()
    {
        var reply = _host.Handle(new JobDeckRequest("lifecycle", EmptyJsonObject()));
        return reply.Ok && reply.Result is HostLifecycleSnapshot snap ? snap : null;
    }

    internal TrayMenuState GetMenuState() => BuildMenuState(PollLifecycle());

    internal TrayMenuState BuildMenuState(HostLifecycleSnapshot? snap)
    {
        string statusText = FormatStatus(snap);
        string tooltip = statusText.Length <= 63 ? statusText : statusText[..63];
        bool pausedOrStopped = snap is { ExplicitPausePreserved: true } or { ExplicitStopPreserved: true };
        return new TrayMenuState(tooltip, statusText, IsRecording, _activeRecordingPath, pausedOrStopped);
    }

    internal string? ToggleRecording(DateTimeOffset? nowUtc = null)
    {
        if (IsRecording)
        {
            _host.Handle(new JobDeckRequest("record-session", SerializeArgs(new { path = (string?)null })));
            _activeRecordingPath = null;
            return null;
        }

        Directory.CreateDirectory(_recordingsDir);
        string stamp = (nowUtc ?? DateTimeOffset.UtcNow).ToString("yyyyMMdd-HHmmss");
        string path = Path.Combine(_recordingsDir, $"live-analysis-{stamp}.jsonl");
        var reply = _host.Handle(new JobDeckRequest("record-session", SerializeArgs(new { path })));
        if (!reply.Ok)
            throw new InvalidOperationException(reply.Error ?? "Failed to start session recording.");

        _activeRecordingPath = path;
        return path;
    }

    internal void StopHostWork()
    {
        _host.Handle(new JobDeckRequest("stop", EmptyJsonObject()));
    }

    internal bool SelectTarget(long handle, int processId)
    {
        var reply = _host.Handle(new JobDeckRequest("lifecycle-pick", SerializeArgs(new { handle, processId })));
        return reply.Ok;
    }

    internal static string FormatStatus(HostLifecycleSnapshot? snap)
    {
        if (snap is null)
            return "Maelstrom: Host ready";

        return snap.Status switch
        {
            HostLifecycleStatus.PlanningHandActive when snap.ActiveClient is { } c =>
                $"Maelstrom: Planning hand ({c.GameId} PID {c.ProcessId})",
            HostLifecycleStatus.AttachedReadOnly when snap.ActiveClient is { } c =>
                $"Maelstrom: Attached read-only ({c.GameId} PID {c.ProcessId})",
            HostLifecycleStatus.TargetPickerRequired =>
                $"Maelstrom: Pick target ({snap.PickerCandidates.Count} windows)",
            HostLifecycleStatus.Paused => "Maelstrom: Paused (read-only)",
            HostLifecycleStatus.Stopped => "Maelstrom: Stopped",
            _ => "Maelstrom: Waiting for game client",
        };
    }

    private static JsonElement EmptyJsonObject()
    {
        using var doc = JsonDocument.Parse("{}");
        return doc.RootElement.Clone();
    }

    private static JsonElement SerializeArgs(object payload)
    {
        using var doc = JsonDocument.Parse(JsonSerializer.Serialize(payload, JobDeckRules.Json));
        return doc.RootElement.Clone();
    }
}

/// <summary>
/// Single-owner Windows taskbar tray host (<c>--deck-tray &lt;data-root&gt; &lt;stop-file&gt;</c>).
/// Runs in the user's interactive desktop session without Windows Task Scheduler.
/// </summary>
internal sealed class MaelstromTrayApplicationContext : ApplicationContext
{
    private readonly string _dataRoot;
    private readonly string _stopFile;
    private readonly Mutex _singleOwnerMutex;
    private readonly OperationScheduler _scheduler;
    private readonly JobDeckHost _host;
    private readonly MaelstromTrayController _controller;
    private readonly NotifyIcon _trayIcon;
    private readonly ToolStripMenuItem _statusItem;
    private readonly ToolStripMenuItem _pickerMenu;
    private readonly ToolStripMenuItem _recordItem;
    private readonly System.Windows.Forms.Timer _pollTimer;
    private JobDeckForm? _deckForm;
    private MaelstromHomeForm? _homeForm;
    private int _exiting;

    internal MaelstromTrayApplicationContext(
        string dataRoot,
        string stopFile,
        Mutex singleOwnerMutex,
        OperationScheduler scheduler,
        JobDeckHost host)
    {
        _dataRoot = dataRoot;
        _stopFile = stopFile;
        _singleOwnerMutex = singleOwnerMutex;
        _scheduler = scheduler;
        _host = host;
        _controller = new MaelstromTrayController(host);

        _statusItem = new ToolStripMenuItem("Maelstrom: Starting...") { Enabled = false };
        _pickerMenu = new ToolStripMenuItem("Select Target Window") { Visible = false };
        _recordItem = new ToolStripMenuItem("Start Analysis Recording");
        _recordItem.Click += (_, _) => OnToggleRecording();

        var openDeckItem = new ToolStripMenuItem("Open Spellbook (Routine Deck)");
        openDeckItem.Click += (_, _) => OpenDeckForm();

        var openHomeItem = new ToolStripMenuItem("Open Maelstrom Home");
        openHomeItem.Click += (_, _) => OpenHomeForm();

        var stopWorkItem = new ToolStripMenuItem("Stop Active Operations");
        stopWorkItem.Click += (_, _) => { _controller.StopHostWork(); RefreshUi(); };

        var exitItem = new ToolStripMenuItem("Exit Maelstrom Host");
        exitItem.Click += (_, _) => ExitTrayHost();

        var menu = new ContextMenuStrip();
        menu.Items.AddRange([_statusItem, _pickerMenu, new ToolStripSeparator(), _recordItem, openDeckItem, openHomeItem, stopWorkItem, new ToolStripSeparator(), exitItem]);

        _trayIcon = new NotifyIcon
        {
            Icon = Icon.ExtractAssociatedIcon(Application.ExecutablePath) ?? SystemIcons.Application,
            Text = "Maelstrom Host",
            ContextMenuStrip = menu,
            Visible = true,
        };
        _trayIcon.DoubleClick += (_, _) => OpenHomeForm();

        _pollTimer = new System.Windows.Forms.Timer { Interval = 1000 };
        _pollTimer.Tick += (_, _) =>
        {
            if (File.Exists(_stopFile))
            {
                ExitTrayHost();
                return;
            }
            RefreshUi();
        };
        RefreshUi();
        _pollTimer.Start();
    }

    private void RefreshUi()
    {
        var snap = _controller.PollLifecycle();
        var state = _controller.BuildMenuState(snap);
        _trayIcon.Text = state.TooltipText;
        _statusItem.Text = state.StatusLabel;
        _recordItem.Text = state.IsRecording ? "Stop Analysis Recording" : "Start Analysis Recording";

        _pickerMenu.DropDownItems.Clear();
        if (snap is { Status: HostLifecycleStatus.TargetPickerRequired, PickerCandidates.Count: > 1 })
        {
            foreach (var c in snap.PickerCandidates)
            {
                long h = c.Handle;
                int pid = c.ProcessId;
                var item = new ToolStripMenuItem($"{c.GameId}: {c.WindowTitle} (PID {pid})");
                item.Click += (_, _) => { _controller.SelectTarget(h, pid); RefreshUi(); };
                _pickerMenu.DropDownItems.Add(item);
            }
            _pickerMenu.Visible = true;
        }
        else
        {
            _pickerMenu.Visible = false;
        }
    }

    private void OnToggleRecording()
    {
        try
        {
            string? path = _controller.ToggleRecording();
            RefreshUi();
            _trayIcon.ShowBalloonTip(
                2000,
                "Maelstrom Analysis",
                path is not null ? $"Recording to {Path.GetFileName(path)}" : "Analysis recording stopped.",
                ToolTipIcon.Info);
        }
        catch (Exception ex)
        {
            _trayIcon.ShowBalloonTip(3000, "Maelstrom Error", ex.Message, ToolTipIcon.Error);
        }
    }

    private void OpenDeckForm()
    {
        if (_deckForm is null || _deckForm.IsDisposed)
            _deckForm = new JobDeckForm(_host);
        _deckForm.Show();
        _deckForm.Activate();
    }

    private void OpenHomeForm()
    {
        if (_homeForm is null || _homeForm.IsDisposed)
            _homeForm = new MaelstromHomeForm(_host);
        _homeForm.Show();
        _homeForm.Activate();
    }

    private void ExitTrayHost()
    {
        if (Interlocked.Exchange(ref _exiting, 1) != 0)
            return;

        _pollTimer.Stop();
        _pollTimer.Dispose();
        try
        {
            if (_deckForm is { IsDisposed: false }) { _deckForm.Close(); _deckForm.Dispose(); }
            if (_homeForm is { IsDisposed: false }) { _homeForm.Close(); _homeForm.Dispose(); }
            _trayIcon.Visible = false;
            _trayIcon.ContextMenuStrip?.Dispose();
            _trayIcon.Dispose();
            _host.DisposeAsync().AsTask().GetAwaiter().GetResult();
            _scheduler.DisposeAsync().AsTask().GetAwaiter().GetResult();
        }
        finally
        {
            try { _singleOwnerMutex.ReleaseMutex(); } catch (ApplicationException) { }
            _singleOwnerMutex.Dispose();
            ExitThread();
        }
    }

    internal static void Run(string dataRoot, string stopFile)
    {
        string fullRoot = Path.GetFullPath(dataRoot);
        string fullStop = Path.GetFullPath(stopFile);
        if (File.Exists(fullStop))
            return;

        var mutex = MaelstromSignInStartup.TryAcquireSingleHostOwnership();
        if (mutex is null)
            throw new InvalidOperationException("Another Maelstrom deck host already owns this desktop session.");

        var scheduler = new OperationScheduler(fullRoot);
        var host = new JobDeckHost(fullRoot, scheduler);
        ApplicationConfiguration.Initialize();
        Application.Run(new MaelstromTrayApplicationContext(fullRoot, fullStop, mutex, scheduler, host));
    }
}
