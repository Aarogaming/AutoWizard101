using System.Diagnostics;
using ProjectMaelstrom.Data;
using ProjectMaelstrom.Routing;
using ProjectMaelstrom.Utilities;

namespace ProjectMaelstrom;

/// <summary>Windows entry point for the player and authoring tools.</summary>
internal sealed class MaelstromHomeForm : Form
{
    private Process? _workshop;
    private OwnedProcessJob? _job;
    private GameWorkspaceForm? _workspace;
    private ExperimentsForm? _experiments;
    private HomeMovementForm? _homeMovement;
    private DodgeWorkspaceForm? _dodgeWorkspace;
    private JobDeckForm? _deck;
    private AdapterSkeletonForm? _adapterSkeleton;
    private OverlayHudForm? _dataHubHud;
    private readonly MaelstromDataHub _dataHub = new();
    private readonly MaelstromCapabilityRouter _capabilityRouter;
    private readonly MaelstromDataHubObservationPump _observationPump;
    private readonly System.Windows.Forms.Timer _hudPollTimer = new() { Interval = 500 };
    private readonly Label _status = new() { AutoSize = true, MaximumSize = new Size(680, 0) };
    private readonly Button _open = new() { Text = "Open Game Pack Workshop", AutoSize = true, Padding = new Padding(16, 10, 16, 10) };
    private readonly Button _hudToggle = new() { Text = "Show live DataHub HUD", AutoSize = true, Padding = new Padding(8) };
    private readonly Button _recordToggle = new() { Text = "Start Analysis Recording", AutoSize = true, Padding = new Padding(8) };
    private readonly Button _lifecycleBtn = new() { Text = "Check Host Lifecycle", AutoSize = true, Padding = new Padding(8) };
    private readonly MaelstromHostLifecycle _lifecycle = new([new W101LifecycleAdapter()]);
    private readonly JobDeckHost? _attachedHost;
    private MaelstromSessionRecorder? _activeRecorder;

    public MaelstromHomeForm(JobDeckHost? attachedHost = null)
    {
        _attachedHost = attachedHost;
        _observationPump = new MaelstromDataHubObservationPump(_dataHub);
        _capabilityRouter = new MaelstromCapabilityRouter(_dataHub, _observationPump);
        Text = "Maelstrom";
        Icon = Icon.ExtractAssociatedIcon(Application.ExecutablePath);
        StartPosition = FormStartPosition.CenterScreen;
        Size = new Size(800, 520);
        MinimumSize = new Size(740, 480);
        AutoScaleMode = AutoScaleMode.Dpi;
        Font = new Font("Segoe UI", 11);
        var body = new FlowLayoutPanel { Dock = DockStyle.Fill, FlowDirection = FlowDirection.TopDown, WrapContents = false, AutoScroll = true, Padding = new Padding(32) };
        body.Controls.Add(new Label { Text = "Maelstrom", AutoSize = true, Font = new Font(Font.FontFamily, 28, FontStyle.Bold) });
        body.Controls.Add(new Label { Text = "Desktop game player · Game Pack Workshop", AutoSize = true, Margin = new Padding(0, 8, 0, 20) });
        body.Controls.Add(new Label { Text = "Build draft rules, save versions, and review offline recordings.\nStart with the included keyboard and pointer samples.", AutoSize = true, Margin = new Padding(0, 0, 0, 20) });
        _open.Click += (_, _) => OpenWorkshop();
        var workspace = new Button { Text = "Open game workspace · Observe", AutoSize = true, Padding = new Padding(16, 10, 16, 10) };
        workspace.Click += (_, _) =>
        {
            if (_workspace == null || _workspace.IsDisposed) _workspace = new GameWorkspaceForm(path => OpenWorkshop(path), openDodgeReplay: session => OpenWorkshop(dodgeSession: session));
            _workspace.Show(this);
            _workspace.Activate();
        };
        body.Controls.Add(workspace);
        body.Controls.Add(_open);
        var experiments = new Button { Text = "Experiments · compare players and review footage", AutoSize = true, Padding = new Padding(8) };
        experiments.Click += (_, _) =>
        {
            if (_experiments == null || _experiments.IsDisposed) _experiments = new ExperimentsForm();
            _experiments.Show(this);
            _experiments.Activate();
        };
        body.Controls.Add(experiments);
        var homeMovement = new Button { Text = "Wizard101 · routines and Auto-Idle", AutoSize = true, Padding = new Padding(8) };
        homeMovement.Click += (_, _) =>
        {
            if (_homeMovement == null || _homeMovement.IsDisposed) _homeMovement = new HomeMovementForm(openPack: path => OpenWorkshop(path),
                openObserve: () => { workspace.PerformClick(); _workspace?.PreferWizard101(); },
                beforeDancePlayer: () => _workspace != null && !_workspace.IsDisposed ? _workspace.PreparePetDancePlayerAsync() : Task.CompletedTask);
            _homeMovement.Show(this); _homeMovement.Activate();
        };
        body.Controls.Add(homeMovement);
        var dodgeWorkspace = new Button { Text = "Dodge the Creeps · game workspace", AutoSize = true, Padding = new Padding(8) };
        dodgeWorkspace.Click += (_, _) =>
        {
            if (_dodgeWorkspace == null || _dodgeWorkspace.IsDisposed)
                _dodgeWorkspace = new DodgeWorkspaceForm(WorkshopHost.DataRoot(AppContext.BaseDirectory),
                    openObserve: advice =>
                    {
                        workspace.PerformClick();
                        if (_workspace != null) { _workspace.PreferDodge(advice); WorkspaceTheme.Apply(_workspace); }
                    },
                    openExperiments: () => { experiments.PerformClick(); if (_experiments != null) WorkspaceTheme.Apply(_experiments); },
                    openWorkshop: () => OpenWorkshop(), openPack: path => OpenWorkshop(path));
            _dodgeWorkspace.Show(this);
            _dodgeWorkspace.Activate();
        };
        body.Controls.Add(dodgeWorkspace);
        var deck = new Button { Text = "Wizard101 · Card collection & Routine Deck", AutoSize = true, Padding = new Padding(16, 10, 16, 10) };
        deck.Click += (_, _) =>
        {
            try
            {
                if (_deck == null || _deck.IsDisposed) _deck = new JobDeckForm(ApplicationJobDeck.For(WorkshopHost.DataRoot(AppContext.BaseDirectory)));
                _deck.Show(this); _deck.Activate();
            }
            catch (Exception ex) { ShowError(ex.Message); }
        };
        body.Controls.Add(deck);
        var adapterSkeleton = new Button { Text = "Adapter Skeleton · pin ROIs & actions", AutoSize = true, Padding = new Padding(8) };
        adapterSkeleton.Click += (_, _) =>
        {
            if (_adapterSkeleton == null || _adapterSkeleton.IsDisposed)
                _adapterSkeleton = new AdapterSkeletonForm((cmd, args) => TryForwardHostCommand(ResolveDataRoot(), cmd, args));
            _adapterSkeleton.Show(this);
            _adapterSkeleton.Activate();
        };
        body.Controls.Add(adapterSkeleton);
        var data = new Button { Text = "Open packs and reports folder", AutoSize = true, Padding = new Padding(8) };
        data.Click += (_, _) =>
        {
            try
            {
                var path = WorkshopHost.BuildStartInfo(AppContext.BaseDirectory).WorkingDirectory;
                Process.Start(new ProcessStartInfo(path) { UseShellExecute = true });
            }
            catch (Exception ex) { ShowError(ex.Message); }
        };
        body.Controls.Add(data);
        var settings = new Button { Text = "Settings", AutoSize = true, Padding = new Padding(8) };
        settings.Click += (_, _) => { using var form = new ResearchSettingsForm(WorkshopHost.DataRoot(AppContext.BaseDirectory)); form.ShowDialog(this); };
        body.Controls.Add(settings);
        _hudToggle.Click += (_, _) => ToggleDataHubHud();
        body.Controls.Add(_hudToggle);
        var hubDiag = new Button { Text = "Inspect DataHub telemetry", AutoSize = true, Padding = new Padding(8) };
        hubDiag.Click += (_, _) => MessageBox.Show(this, BuildDataHubDiagnosticsText(), "Maelstrom DataHub Telemetry", MessageBoxButtons.OK, MessageBoxIcon.Information);
        body.Controls.Add(hubDiag);
        _recordToggle.Click += (_, _) => ToggleAnalysisRecording();
        body.Controls.Add(_recordToggle);
        _lifecycleBtn.Click += (_, _) => RefreshLifecycleStatus();
        body.Controls.Add(_lifecycleBtn);
        var trayBtn = new Button { Text = "Launch Taskbar Tray Host", AutoSize = true, Padding = new Padding(8) };
        trayBtn.Click += (_, _) => LaunchTrayHost();
        body.Controls.Add(trayBtn);
        if (ToolIntegrationService.FindWorkspace(AppContext.BaseDirectory) != null)
        {
            var tools = new Button { Text = "Development tools", AutoSize = true, Padding = new Padding(8) };
            tools.Click += (_, _) => new ToolCenterForm().Show(this);
            body.Controls.Add(tools);
        }
        _status.Text = File.Exists(Path.Combine(AppContext.BaseDirectory, "portable.mode"))
            ? "Portable edition • your packs and reports are stored in the Data folder."
            : "Observe a game window or build packs offline. Gameplay control is still in development.";
        _status.Margin = new Padding(0, 20, 0, 0);
        body.Controls.Add(_status);
        Controls.Add(body);
        WorkspaceTheme.Apply(this);
        var closingHome = false;
        FormClosing += async (_, e) =>
        {
            if (_workshop is { HasExited: false })
            {
                e.Cancel = true;
                ShowError("Close the Workshop window first so you can save any draft changes.");
                return;
            }
            if (_homeMovement != null && !_homeMovement.IsDisposed)
            {
                e.Cancel = true; if (closingHome) return; closingHome = true;
                await _homeMovement.StopForOwnerCloseAsync(); _homeMovement.Close(); _homeMovement = null; Close();
            }
        };
        FormClosed += (_, _) =>
        {
            if (_activeRecorder is not null)
            {
                _activeRecorder = null;
                TryForwardHostCommand(ResolveDataRoot(), "record-session", new { path = (string?)null });
            }
            _hudPollTimer.Stop();
            _hudPollTimer.Dispose();
            if (_dataHubHud is { IsDisposed: false })
            {
                _dataHubHud.Close();
                _dataHubHud.Dispose();
                _dataHubHud = null;
            }
            _capabilityRouter.Inspector.Dispose();
            _dataHub.Dispose();
            _job?.Dispose();
            _workshop?.Dispose();
        };
        _hudPollTimer.Tick += (_, _) => PollTelemetryForHud();
    }

    internal MaelstromDataHub DataHub => _dataHub;
    internal MaelstromCapabilityRouter CapabilityRouter => _capabilityRouter;
    internal MaelstromDataHubObservationPump ObservationPump => _observationPump;
    internal bool IsDataHubHudVisible => _dataHubHud is { IsDisposed: false, Visible: true };
    internal bool IsHudAutoPolling => _hudPollTimer.Enabled;
    internal bool IsAnalysisRecording => _activeRecorder is not null;

    internal string? ToggleAnalysisRecording(string? customPath = null)
    {
        string dataRoot = ResolveDataRoot();
        if (_activeRecorder is not null)
        {
            _dataHub.AttachSessionRecorder(null);
            TryForwardHostCommand(dataRoot, "record-session", new { path = (string?)null });
            _activeRecorder = null;
            _recordToggle.Text = "Start Analysis Recording";
            _status.Text = "Analysis recording stopped.";
            return null;
        }

        string path = string.IsNullOrWhiteSpace(customPath)
            ? Path.Combine(
                dataRoot,
                "recordings",
                $"live-analysis-{DateTimeOffset.UtcNow:yyyyMMdd-HHmmss}.jsonl")
            : Path.GetFullPath(customPath);
        Directory.CreateDirectory(Path.GetDirectoryName(path)!);
        var recorder = new MaelstromSessionRecorder(path);
        _dataHub.AttachSessionRecorder(recorder);
        TryForwardHostCommand(dataRoot, "record-session", new { path });
        _activeRecorder = recorder;
        _recordToggle.Text = "Stop Analysis Recording";
        _status.Text = $"Recording read-only analysis to {Path.GetFileName(path)}";
        return path;
    }

    internal HostLifecycleSnapshot RefreshLifecycleStatus()
    {
        string dataRoot = ResolveDataRoot();
        HostLifecycleSnapshot? hostSnap = null;
        if (_attachedHost is not null)
        {
            var reply = _attachedHost.Handle(new JobDeckRequest("lifecycle", EmptyJsonObject()));
            if (reply.Ok && reply.Result is HostLifecycleSnapshot s)
                hostSnap = s;
        }
        else
        {
            hostSnap = TryPipeLifecycle(dataRoot);
        }
        var snap = hostSnap ?? _lifecycle.Tick();
        _status.Text = MaelstromTrayController.FormatStatus(snap);
        return snap;
    }

    private void LaunchTrayHost()
    {
        try
        {
            string dataRoot = ResolveDataRoot();
            string stopFile = Path.Combine(dataRoot, "stop-host");
            if (File.Exists(stopFile))
                File.Delete(stopFile);
            Process.Start(new ProcessStartInfo(Application.ExecutablePath)
            {
                Arguments = $"--deck-tray \"{dataRoot}\" \"{stopFile}\"",
                WorkingDirectory = Path.GetDirectoryName(Application.ExecutablePath) ?? AppContext.BaseDirectory,
                UseShellExecute = false,
            });
            _status.Text = "Launched taskbar tray host.";
        }
        catch (Exception ex)
        {
            ShowError(ex.Message);
        }
    }

    private static string ResolveDataRoot() =>
        Environment.GetEnvironmentVariable("MAELSTROM_DATA_ROOT") is { Length: > 0 } envRoot
            ? Path.GetFullPath(envRoot)
            : WorkshopHost.DataRoot(AppContext.BaseDirectory);

    private JobDeckReply? TryForwardHostCommand(string dataRoot, string command, object arguments)
    {
        if (_attachedHost is not null)
        {
            using var doc = System.Text.Json.JsonDocument.Parse(
                System.Text.Json.JsonSerializer.Serialize(arguments, JobDeckRules.Json));
            return _attachedHost.Handle(new JobDeckRequest(command, doc.RootElement.Clone()));
        }

        // Talk to an already-running --deck-tray / --deck-host via the named pipe instead of
        // calling ApplicationJobDeck.For(dataRoot) (which would collide on scheduler.lock).
        try
        {
            byte[] reqBytes = System.Text.Json.JsonSerializer.SerializeToUtf8Bytes(
                new { command, arguments }, JobDeckRules.Json);
            var json = Task.Run(() => Maelstrom.DeckApi.JobDeckWire.CallAsync(dataRoot, reqBytes))
                .GetAwaiter().GetResult();
            bool ok = json.TryGetProperty("ok", out var okEl) && okEl.GetBoolean();
            string? err = json.TryGetProperty("error", out var errEl) && errEl.ValueKind == System.Text.Json.JsonValueKind.String
                ? errEl.GetString()
                : null;
            return new JobDeckReply(ok, null, err);
        }
        catch
        {
            return null;
        }
    }

    private static HostLifecycleSnapshot? TryPipeLifecycle(string dataRoot)
    {
        try
        {
            byte[] reqBytes = System.Text.Json.JsonSerializer.SerializeToUtf8Bytes(
                new { command = "lifecycle", arguments = new { } }, JobDeckRules.Json);
            var json = Task.Run(() => Maelstrom.DeckApi.JobDeckWire.CallAsync(dataRoot, reqBytes))
                .GetAwaiter().GetResult();
            if (json.TryGetProperty("ok", out var okEl) && okEl.GetBoolean() &&
                json.TryGetProperty("result", out var resEl))
            {
                return System.Text.Json.JsonSerializer.Deserialize<HostLifecycleSnapshot>(
                    resEl.GetRawText(), JobDeckRules.Json);
            }
            return null;
        }
        catch
        {
            return null;
        }
    }

    private static System.Text.Json.JsonElement EmptyJsonObject()
    {
        using var doc = System.Text.Json.JsonDocument.Parse("{}");
        return doc.RootElement.Clone();
    }

    internal bool PollTelemetryForHud()
    {
        if (IsDisposed || _dataHubHud is not { IsDisposed: false })
        {
            return false;
        }

        return _observationPump.PollW101TelemetryService("wizard101");
    }

    internal bool ToggleDataHubHud(bool showForm = true)
    {
        if (_dataHubHud is { IsDisposed: false })
        {
            _hudPollTimer.Stop();
            _dataHubHud.Close();
            _dataHubHud.Dispose();
            _dataHubHud = null;
            _hudToggle.Text = "Show live DataHub HUD";
            _status.Text = "Live DataHub HUD closed.";
            return false;
        }

        _dataHubHud = new OverlayHudForm();
        _dataHubHud.BindToDataHub(_dataHub);
        _dataHubHud.FormClosed += (_, _) =>
        {
            _hudPollTimer.Stop();
            _dataHubHud = null;
            if (!IsDisposed)
            {
                _hudToggle.Text = "Show live DataHub HUD";
            }
        };
        if (showForm)
        {
            _dataHubHud.Show(this);
        }
        _hudPollTimer.Start();
        _hudToggle.Text = "Hide live DataHub HUD";
        _status.Text = "Live DataHub HUD active.";
        return true;
    }

    internal string BuildDataHubDiagnosticsText() =>
        DiagnosticsService.FormatDataHubDiagnostics(_dataHub, _capabilityRouter.Inspector, _capabilityRouter);

    internal void OpenWorkshop(string? packPath = null, string? dodgeSession = null)
    {
        if (_workshop is { HasExited: false })
        {
            _status.Text = dodgeSession == null
                ? "The Workshop is already open. Switch to its window to continue."
                : $"The Workshop is already open. Choose Dodge sample there and browse to this replay: {dodgeSession}";
            return;
        }
        Process? process = null;
        OwnedProcessJob? job = null;
        var started = false;
        try
        {
            process = new Process { StartInfo = WorkshopHost.BuildStartInfo(AppContext.BaseDirectory) };
            if (dodgeSession != null)
            {
                process.StartInfo.ArgumentList.Add("--dodge-session");
                process.StartInfo.ArgumentList.Add(dodgeSession);
            }
            if (packPath != null)
            {
                process.StartInfo.ArgumentList.Add("--pack");
                process.StartInfo.ArgumentList.Add(packPath);
                process.StartInfo.ArgumentList.Add("--library");
                process.StartInfo.ArgumentList.Add(Path.Combine(WorkshopHost.DataRoot(AppContext.BaseDirectory), "game-packs"));
            }
            job = new OwnedProcessJob();
            started = process.Start();
            if (!started) throw new InvalidOperationException("The Workshop could not start.");
            job.Attach(process);
            _workshop?.Dispose();
            _job?.Dispose();
            _workshop = process;
            _job = job;
            _open.Enabled = false;
            _status.Text = "Workshop is open. Your drafts stay local.";
            _ = ObserveWorkshopAsync(process, job);
        }
        catch (Exception ex)
        {
            if (started && process is { HasExited: false }) process.Kill(entireProcessTree: true);
            job?.Dispose();
            process?.Dispose();
            ShowError(ex.Message);
        }
    }

    private async Task ObserveWorkshopAsync(Process process, OwnedProcessJob job)
    {
        // Drain both streams so a helper cannot block on a full pipe.
        var output = process.StandardOutput.ReadToEndAsync();
        var errors = process.StandardError.ReadToEndAsync();
        await process.WaitForExitAsync();
        await output;
        var error = await errors;
        job.Dispose();
        if (IsDisposed) return;
        _open.Enabled = true;
        _status.Text = process.ExitCode == 0 ? "Workshop closed. Your saved versions are ready for next time." : "Workshop could not complete. " + error[..Math.Min(error.Length, 500)];
    }

    private void ShowError(string message)
    {
        _status.Text = message;
        MessageBox.Show(this, message, "Maelstrom", MessageBoxButtons.OK, MessageBoxIcon.Information);
    }
}
