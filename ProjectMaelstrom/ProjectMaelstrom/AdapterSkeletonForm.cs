using System.Globalization;
using System.Text.Json;
using ProjectMaelstrom.Data;
using ProjectMaelstrom.Utilities;

namespace ProjectMaelstrom;

/// <summary>
/// Visual setup & pinning workbench for <see cref="GameAdapterSkeleton"/>s.
/// Allows loading a recorded frame, drag-selecting normalized [0..1] ROIs,
/// previewing <see cref="MaelstromDesktopSensors"/> readings, and pinning/promoting
/// control bindings without writing game-specific C# code.
/// </summary>
internal sealed class AdapterSkeletonForm : Form
{
    private readonly Func<string, object, JobDeckReply?>? _forwardCommand;
    private readonly GameAdapterRegistry _localRegistry = new();
    private readonly MaelstromDataHub _localHub = new(seedDefaultW101Packs: false);
    private readonly bool _ownsLocalHub = true;

    private readonly ComboBox _gamePicker = new() { DropDownStyle = ComboBoxStyle.DropDownList, Width = 180 };
    private readonly Button _refreshBtn = new() { Text = "Refresh", AutoSize = true };
    private readonly Button _loadFrameBtn = new() { Text = "Load Frame (PNG)...", AutoSize = true };
    private readonly Label _statusLabel = new() { AutoSize = true, Text = "Select an adapter skeleton." };

    private readonly PictureBox _canvas = new()
    {
        Dock = DockStyle.Fill,
        BackColor = Color.FromArgb(24, 24, 28),
        SizeMode = PictureBoxSizeMode.Normal,
    };

    private readonly TextBox _roiKey = new() { Width = 170, PlaceholderText = "hud.hunger" };
    private readonly TextBox _roiX = new() { Width = 62, Text = "0.54" };
    private readonly TextBox _roiY = new() { Width = 62, Text = "0.85" };
    private readonly TextBox _roiW = new() { Width = 62, Text = "0.17" };
    private readonly TextBox _roiH = new() { Width = 62, Text = "0.03" };
    private readonly Button _pinRoiBtn = new() { Text = "Pin ROI", AutoSize = true };

    private readonly TextBox _factId = new() { Width = 170, PlaceholderText = "vital.hunger_ratio" };
    private readonly ComboBox _sensorKind = new() { DropDownStyle = ComboBoxStyle.DropDownList, Width = 130 };
    private readonly Button _pinSensorBtn = new() { Text = "Pin Sensor", AutoSize = true };
    private readonly Button _testSensorBtn = new() { Text = "Test Sensors on Frame", AutoSize = true };

    private readonly TextBox _actionName = new() { Width = 140, PlaceholderText = "Jump" };
    private readonly ComboBox _actionKind = new() { DropDownStyle = ComboBoxStyle.DropDownList, Width = 80 };
    private readonly TextBox _actionToken = new() { Width = 110, PlaceholderText = "SPACE" };
    private readonly Button _pinActionBtn = new() { Text = "Pin Candidate", AutoSize = true };
    private readonly Button _promoteActionBtn = new() { Text = "Promote Verified", AutoSize = true };

    private readonly TextBox _inspector = new()
    {
        Multiline = true,
        ReadOnly = true,
        ScrollBars = ScrollBars.Both,
        Dock = DockStyle.Fill,
        Font = new Font("Consolas", 9.5f),
    };

    private Bitmap? _loadedBitmap;
    private string? _loadedImagePath;
    private Point? _dragStart;
    private Rectangle? _dragRect;
    private readonly Dictionary<string, RectangleF> _pinnedRois = new(StringComparer.Ordinal);

    internal AdapterSkeletonForm(
        Func<string, object, JobDeckReply?>? forwardCommand = null,
        string? gamesDirectory = null)
    {
        _forwardCommand = forwardCommand;
        _localRegistry.Discover(gamesDirectory);

        Text = "Maelstrom · Adapter Skeleton Setup";
        Size = new Size(1060, 700);
        MinimumSize = new Size(860, 560);

        _sensorKind.Items.AddRange(["bar_gauge", "ocr_region", "template_match", "audio_cue", "adapter_hook"]);
        _sensorKind.SelectedIndex = 0;
        _actionKind.Items.AddRange(["key", "mouse"]);
        _actionKind.SelectedIndex = 0;

        var topBar = new FlowLayoutPanel
        {
            Dock = DockStyle.Top,
            AutoSize = true,
            Padding = new Padding(10),
            WrapContents = true,
        };
        topBar.Controls.Add(new Label { Text = "Adapter:", AutoSize = true, Margin = new Padding(0, 6, 4, 0) });
        topBar.Controls.Add(_gamePicker);
        topBar.Controls.Add(_refreshBtn);
        topBar.Controls.Add(_loadFrameBtn);
        topBar.Controls.Add(_statusLabel);

        var split = new SplitContainer
        {
            Dock = DockStyle.Fill,
            SplitterDistance = 540,
        };
        split.Panel1.Controls.Add(_canvas);

        var rightLayout = new TableLayoutPanel
        {
            Dock = DockStyle.Fill,
            ColumnCount = 1,
            RowCount = 4,
            Padding = new Padding(8),
        };
        rightLayout.RowStyles.Add(new RowStyle(SizeType.AutoSize));
        rightLayout.RowStyles.Add(new RowStyle(SizeType.AutoSize));
        rightLayout.RowStyles.Add(new RowStyle(SizeType.AutoSize));
        rightLayout.RowStyles.Add(new RowStyle(SizeType.Percent, 100));

        var roiGroup = new GroupBox { Text = "1. Pin Normalized ROI (drag on frame or enter [0..1])", Dock = DockStyle.Top, AutoSize = true };
        var roiFlow = new FlowLayoutPanel { Dock = DockStyle.Fill, AutoSize = true, Padding = new Padding(6) };
        roiFlow.Controls.Add(new Label { Text = "Key:", AutoSize = true, Margin = new Padding(0, 6, 2, 0) });
        roiFlow.Controls.Add(_roiKey);
        roiFlow.Controls.Add(new Label { Text = "X:", AutoSize = true, Margin = new Padding(6, 6, 2, 0) });
        roiFlow.Controls.Add(_roiX);
        roiFlow.Controls.Add(new Label { Text = "Y:", AutoSize = true, Margin = new Padding(4, 6, 2, 0) });
        roiFlow.Controls.Add(_roiY);
        roiFlow.Controls.Add(new Label { Text = "W:", AutoSize = true, Margin = new Padding(4, 6, 2, 0) });
        roiFlow.Controls.Add(_roiW);
        roiFlow.Controls.Add(new Label { Text = "H:", AutoSize = true, Margin = new Padding(4, 6, 2, 0) });
        roiFlow.Controls.Add(_roiH);
        roiFlow.Controls.Add(_pinRoiBtn);
        roiGroup.Controls.Add(roiFlow);

        var sensorGroup = new GroupBox { Text = "2. Pin & Test Fact Sensor", Dock = DockStyle.Top, AutoSize = true };
        var sensorFlow = new FlowLayoutPanel { Dock = DockStyle.Fill, AutoSize = true, Padding = new Padding(6) };
        sensorFlow.Controls.Add(new Label { Text = "Fact:", AutoSize = true, Margin = new Padding(0, 6, 2, 0) });
        sensorFlow.Controls.Add(_factId);
        sensorFlow.Controls.Add(_sensorKind);
        sensorFlow.Controls.Add(_pinSensorBtn);
        sensorFlow.Controls.Add(_testSensorBtn);
        sensorGroup.Controls.Add(sensorFlow);

        var actionGroup = new GroupBox { Text = "3. Pin & Promote Action Binding", Dock = DockStyle.Top, AutoSize = true };
        var actionFlow = new FlowLayoutPanel { Dock = DockStyle.Fill, AutoSize = true, Padding = new Padding(6) };
        actionFlow.Controls.Add(new Label { Text = "Action:", AutoSize = true, Margin = new Padding(0, 6, 2, 0) });
        actionFlow.Controls.Add(_actionName);
        actionFlow.Controls.Add(_actionKind);
        actionFlow.Controls.Add(_actionToken);
        actionFlow.Controls.Add(_pinActionBtn);
        actionFlow.Controls.Add(_promoteActionBtn);
        actionGroup.Controls.Add(actionFlow);

        rightLayout.Controls.Add(roiGroup, 0, 0);
        rightLayout.Controls.Add(sensorGroup, 0, 1);
        rightLayout.Controls.Add(actionGroup, 0, 2);
        rightLayout.Controls.Add(_inspector, 0, 3);
        split.Panel2.Controls.Add(rightLayout);

        Controls.Add(split);
        Controls.Add(topBar);

        _refreshBtn.Click += (_, _) => RefreshAdapters();
        _gamePicker.SelectedIndexChanged += (_, _) => InspectSelected();
        _loadFrameBtn.Click += (_, _) => BrowseAndLoadFrame();
        _pinRoiBtn.Click += (_, _) => PinCurrentRoi();
        _pinSensorBtn.Click += (_, _) => PinCurrentSensor();
        _testSensorBtn.Click += (_, _) => TestSensorsOnLoadedFrame();
        _pinActionBtn.Click += (_, _) => PinCurrentAction();
        _promoteActionBtn.Click += (_, _) => PromoteCurrentAction();

        _canvas.Paint += Canvas_Paint;
        _canvas.MouseDown += Canvas_MouseDown;
        _canvas.MouseMove += Canvas_MouseMove;
        _canvas.MouseUp += Canvas_MouseUp;

        RefreshAdapters();
    }

    internal string? SelectedGameId => _gamePicker.SelectedItem as string;

    internal void LoadFrameFromFile(string imagePath)
    {
        string full = Path.GetFullPath(imagePath);
        using var tmp = new Bitmap(full);
        _loadedBitmap?.Dispose();
        _loadedBitmap = new Bitmap(tmp);
        _loadedImagePath = full;
        _statusLabel.Text = $"Loaded {Path.GetFileName(full)} ({_loadedBitmap.Width}x{_loadedBitmap.Height})";
        _canvas.Invalidate();
    }

    internal void RefreshAdapters()
    {
        _gamePicker.Items.Clear();
        if (InvokeCommand("adapter-list", new { }) is { Ok: true, Result: not null } reply)
        {
            using var doc = JsonDocument.Parse(JsonSerializer.Serialize(reply.Result, JobDeckRules.Json));
            foreach (var item in doc.RootElement.EnumerateArray())
            {
                if (item.TryGetProperty("gameId", out var gid) && gid.GetString() is { Length: > 0 } id)
                    _gamePicker.Items.Add(id);
            }
        }
        else
        {
            _localRegistry.Discover();
            foreach (var s in _localRegistry.ListSummaries())
                _gamePicker.Items.Add(s.GameId);
        }

        if (_gamePicker.Items.Count > 0 && _gamePicker.SelectedIndex < 0)
            _gamePicker.SelectedIndex = 0;
        InspectSelected();
    }

    internal void InspectSelected()
    {
        if (SelectedGameId is not { Length: > 0 } gameId)
            return;

        var reply = InvokeCommand("adapter-inspect", new { gameId });
        if (reply is not { Ok: true, Result: not null })
        {
            _statusLabel.Text = reply?.Error ?? $"Could not inspect '{gameId}'.";
            return;
        }

        string json = JsonSerializer.Serialize(reply.Result, new JsonSerializerOptions(JobDeckRules.Json) { WriteIndented = true });
        _inspector.Text = json;

        _pinnedRois.Clear();
        using var doc = JsonDocument.Parse(json);
        if (doc.RootElement.TryGetProperty("rois", out var roisObj) && roisObj.ValueKind == JsonValueKind.Object)
        {
            foreach (var prop in roisObj.EnumerateObject())
            {
                if (prop.Value.TryGetProperty("x", out var x) &&
                    prop.Value.TryGetProperty("y", out var y) &&
                    prop.Value.TryGetProperty("width", out var w) &&
                    prop.Value.TryGetProperty("height", out var h))
                {
                    _pinnedRois[prop.Name] = new RectangleF(x.GetSingle(), y.GetSingle(), w.GetSingle(), h.GetSingle());
                }
            }
        }
        _canvas.Invalidate();
    }

    internal bool PinCurrentRoi()
    {
        if (SelectedGameId is not { Length: > 0 } gameId) return false;
        if (!float.TryParse(_roiX.Text, NumberStyles.Float, CultureInfo.InvariantCulture, out float x) ||
            !float.TryParse(_roiY.Text, NumberStyles.Float, CultureInfo.InvariantCulture, out float y) ||
            !float.TryParse(_roiW.Text, NumberStyles.Float, CultureInfo.InvariantCulture, out float w) ||
            !float.TryParse(_roiH.Text, NumberStyles.Float, CultureInfo.InvariantCulture, out float h))
        {
            _statusLabel.Text = "ROI coordinates must be valid numbers in [0..1].";
            return false;
        }
        var reply = InvokeCommand("adapter-pin-roi", new { gameId, roiKey = _roiKey.Text.Trim(), x, y, width = w, height = h });
        return ApplyMutationReply(reply, $"Pinned ROI '{_roiKey.Text.Trim()}'");
    }

    internal bool PinCurrentSensor()
    {
        if (SelectedGameId is not { Length: > 0 } gameId) return false;
        var kind = _sensorKind.SelectedItem?.ToString() ?? "bar_gauge";
        var reply = InvokeCommand("adapter-pin-sensor", new { gameId, factId = _factId.Text.Trim(), kind, roiKey = _roiKey.Text.Trim() });
        return ApplyMutationReply(reply, $"Pinned sensor '{_factId.Text.Trim()}'");
    }

    internal bool PinCurrentAction()
    {
        if (SelectedGameId is not { Length: > 0 } gameId) return false;
        var kind = _actionKind.SelectedItem?.ToString() ?? "key";
        var reply = InvokeCommand("adapter-pin-action", new
        {
            gameId,
            action = _actionName.Text.Trim(),
            inputKind = kind,
            inputToken = _actionToken.Text.Trim(),
            verified = false,
        });
        return ApplyMutationReply(reply, $"Pinned candidate action '{_actionName.Text.Trim()}'");
    }

    internal bool PromoteCurrentAction()
    {
        if (SelectedGameId is not { Length: > 0 } gameId) return false;
        var reply = InvokeCommand("adapter-promote-action", new { gameId, action = _actionName.Text.Trim() });
        return ApplyMutationReply(reply, $"Promoted '{_actionName.Text.Trim()}' to Verified");
    }

    internal bool TestSensorsOnLoadedFrame()
    {
        if (SelectedGameId is not { Length: > 0 } gameId || string.IsNullOrWhiteSpace(_loadedImagePath))
        {
            _statusLabel.Text = "Load a PNG frame first to test sensors.";
            return false;
        }
        var reply = InvokeCommand("adapter-test-sensor", new { gameId, imagePath = _loadedImagePath });
        if (reply is not { Ok: true, Result: not null })
        {
            _statusLabel.Text = reply?.Error ?? "Sensor test failed.";
            return false;
        }
        _inspector.Text = JsonSerializer.Serialize(reply.Result, new JsonSerializerOptions(JobDeckRules.Json) { WriteIndented = true });
        _statusLabel.Text = $"Evaluated sensors for '{gameId}' on {Path.GetFileName(_loadedImagePath)}.";
        return true;
    }

    private bool ApplyMutationReply(JobDeckReply? reply, string successMessage)
    {
        if (reply is not { Ok: true })
        {
            _statusLabel.Text = reply?.Error ?? "Operation failed.";
            return false;
        }
        _statusLabel.Text = successMessage;
        InspectSelected();
        return true;
    }

    private JobDeckReply? InvokeCommand(string command, object arguments)
    {
        if (_forwardCommand is not null)
        {
            var forwarded = _forwardCommand(command, arguments);
            if (forwarded is not null)
                return forwarded;
        }

        try
        {
            using var doc = JsonDocument.Parse(JsonSerializer.Serialize(arguments, JobDeckRules.Json));
            var args = doc.RootElement;
            object? result = command switch
            {
                "adapter-list" => _localRegistry.ListSummaries(),
                "adapter-inspect" => _localRegistry.Inspect(args.TryGetProperty("gameId", out var g) ? g.GetString() : null),
                "adapter-pin-roi" => _localRegistry.PinRoi(
                    args.GetProperty("gameId").GetString(),
                    args.GetProperty("roiKey").GetString()!,
                    new RectangleF(args.GetProperty("x").GetSingle(), args.GetProperty("y").GetSingle(), args.GetProperty("width").GetSingle(), args.GetProperty("height").GetSingle())),
                "adapter-pin-sensor" => _localRegistry.PinSensor(
                    args.GetProperty("gameId").GetString(),
                    args.GetProperty("factId").GetString()!,
                    args.GetProperty("kind").GetString()!,
                    args.GetProperty("roiKey").GetString()!),
                "adapter-pin-action" => _localRegistry.PinAction(
                    args.GetProperty("gameId").GetString(),
                    args.GetProperty("action").GetString()!,
                    args.GetProperty("inputKind").GetString()!,
                    args.GetProperty("inputToken").GetString()!,
                    verified: args.TryGetProperty("verified", out var v) && v.ValueKind == JsonValueKind.True),
                "adapter-promote-action" => _localRegistry.PromoteAction(
                    args.GetProperty("gameId").GetString(),
                    args.GetProperty("action").GetString()!),
                "adapter-test-sensor" => _localRegistry.TestSensorFromImage(
                    args.GetProperty("gameId").GetString(),
                    args.GetProperty("imagePath").GetString()!,
                    _localHub),
                _ => null,
            };
            return result is null ? null : new JobDeckReply(true, result);
        }
        catch (Exception ex)
        {
            return new JobDeckReply(false, Error: ex.Message);
        }
    }

    private void BrowseAndLoadFrame()
    {
        using var dialog = new OpenFileDialog { Filter = "PNG Images (*.png)|*.png|All Files (*.*)|*.*" };
        if (dialog.ShowDialog(this) == DialogResult.OK)
            LoadFrameFromFile(dialog.FileName);
    }

    private Rectangle ImageViewport()
    {
        if (_loadedBitmap is null || _canvas.ClientSize.Width <= 0 || _canvas.ClientSize.Height <= 0)
            return Rectangle.Empty;
        float scale = Math.Min(
            (float)_canvas.ClientSize.Width / _loadedBitmap.Width,
            (float)_canvas.ClientSize.Height / _loadedBitmap.Height);
        int w = Math.Max(1, (int)(_loadedBitmap.Width * scale));
        int h = Math.Max(1, (int)(_loadedBitmap.Height * scale));
        int x = (_canvas.ClientSize.Width - w) / 2;
        int y = (_canvas.ClientSize.Height - h) / 2;
        return new Rectangle(x, y, w, h);
    }

    private void Canvas_Paint(object? sender, PaintEventArgs e)
    {
        var vp = ImageViewport();
        if (_loadedBitmap is not null && !vp.IsEmpty)
        {
            e.Graphics.DrawImage(_loadedBitmap, vp);
            using var roiPen = new Pen(Color.LimeGreen, 2f);
            foreach (var kv in _pinnedRois)
            {
                var r = kv.Value;
                var px = new RectangleF(vp.X + r.X * vp.Width, vp.Y + r.Y * vp.Height, r.Width * vp.Width, r.Height * vp.Height);
                e.Graphics.DrawRectangle(roiPen, px.X, px.Y, px.Width, px.Height);
                e.Graphics.DrawString(kv.Key, Font, Brushes.LimeGreen, px.X, Math.Max(0, px.Y - 16));
            }
        }
        if (_dragRect is { Width: > 2, Height: > 2 } sel)
        {
            using var selPen = new Pen(Color.Gold, 2f);
            e.Graphics.DrawRectangle(selPen, sel);
        }
    }

    private void Canvas_MouseDown(object? sender, MouseEventArgs e)
    {
        if (e.Button != MouseButtons.Left || _loadedBitmap is null) return;
        _dragStart = e.Location;
        _dragRect = new Rectangle(e.Location, Size.Empty);
    }

    private void Canvas_MouseMove(object? sender, MouseEventArgs e)
    {
        if (_dragStart is not { } start) return;
        _dragRect = new Rectangle(
            Math.Min(start.X, e.X),
            Math.Min(start.Y, e.Y),
            Math.Abs(e.X - start.X),
            Math.Abs(e.Y - start.Y));
        _canvas.Invalidate();
    }

    private void Canvas_MouseUp(object? sender, MouseEventArgs e)
    {
        if (_dragStart is null || _dragRect is not { Width: > 2, Height: > 2 } sel)
        {
            _dragStart = null;
            return;
        }
        _dragStart = null;
        var vp = ImageViewport();
        if (vp.Width <= 0 || vp.Height <= 0) return;

        float nx = Math.Clamp((sel.X - vp.X) / (float)vp.Width, 0f, 1f);
        float ny = Math.Clamp((sel.Y - vp.Y) / (float)vp.Height, 0f, 1f);
        float nw = Math.Clamp(sel.Width / (float)vp.Width, 0.001f, 1f - nx);
        float nh = Math.Clamp(sel.Height / (float)vp.Height, 0.001f, 1f - ny);
        _roiX.Text = nx.ToString("0.0000", CultureInfo.InvariantCulture);
        _roiY.Text = ny.ToString("0.0000", CultureInfo.InvariantCulture);
        _roiW.Text = nw.ToString("0.0000", CultureInfo.InvariantCulture);
        _roiH.Text = nh.ToString("0.0000", CultureInfo.InvariantCulture);
    }

    protected override void Dispose(bool disposing)
    {
        if (disposing)
        {
            _loadedBitmap?.Dispose();
            if (_ownsLocalHub)
                _localHub.Dispose();
        }
        base.Dispose(disposing);
    }
}
