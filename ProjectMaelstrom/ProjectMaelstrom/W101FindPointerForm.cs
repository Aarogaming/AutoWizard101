using System.Drawing.Drawing2D;
using System.Drawing.Imaging;
using System.Runtime.InteropServices;
using ProjectMaelstrom.Utilities;
using Windows.Globalization;
using Windows.Graphics.Imaging;
using Windows.Media.Ocr;
using Windows.Storage.Streams;

namespace ProjectMaelstrom;

internal sealed class W101FindPointerForm : Form
{
    private W101FindPointer _catalog;
    private readonly TextBox _text = new() { Width = 344, MaxLength = 256, AccessibleName = "Current quest text" };
    private readonly ComboBox _areas = new() { Width = 260, DropDownStyle = ComboBoxStyle.DropDownList, AccessibleName = "Unfinished journal area" };
    private readonly CheckBox _pin = new() { AutoSize = true, Text = "Reveal archive pin" };
    private readonly CheckBox _overlayEnabled = new() { AutoSize = true, Text = "Show over Wizard101" };
    private readonly CheckBox _follow = new() { AutoSize = true, Text = "Follow visible objective in Observe" };
    private readonly Label _status = new() { AutoSize = true, MaximumSize = new(370, 0) };
    private readonly Panel _preview = new() { Dock = DockStyle.Fill, BackColor = Color.FromArgb(21, 28, 43) };
    private readonly FindOverlay? _overlay;
    private W101FindQuest? _quest;
    private W101FindTracking _tracking = new();
    private W101FindTrackingState _tracked = new(null, null, 0);
    private readonly System.Windows.Forms.Timer _trackerTimer = new() { Interval = 850 };
    private long _lastRead;
    private int _trackingEpoch;
    private bool _reading;
    private string? _positionFile;

    internal W101FindPointerForm(W101FindPointer catalog, GameWindow? target, Func<long, W101FindFrame?> recentFrame,
        Func<object?> currentCaptureSource)
    {
        _catalog = catalog;
        _overlay = target is null ? null : new(target,
            area => _positionFile is { } file ? W101FindPose.Read(file)?.BearingTo(target, area, DateTime.UtcNow.Ticks) : null);
        Text = "Maelstrom · Find quest pointer";
        ClientSize = new(420, 420);
        MinimumSize = new(436, 459);
        Font = new Font("Segoe UI", 10);
        _overlayEnabled.Enabled = _overlay is not null;
        var fields = new FlowLayoutPanel
        {
            Dock = DockStyle.Top, AutoSize = true, FlowDirection = FlowDirection.TopDown,
            WrapContents = false, Padding = new(10),
        };
        var read = new Button { Text = "Read visible quest", AutoSize = true };
        var import = new Button { Text = "Load catalog…", AutoSize = true };
        var position = new Button { Text = "Position feed…", AutoSize = true, Enabled = target is not null };
        var commands = new FlowLayoutPanel { AutoSize = true, WrapContents = false, Margin = Padding.Empty };
        commands.Controls.Add(read);
        commands.Controls.Add(import);
        commands.Controls.Add(position);
        fields.Controls.Add(commands);
        fields.Controls.Add(_text);
        fields.Controls.Add(_areas);
        fields.Controls.Add(_pin);
        fields.Controls.Add(_overlayEnabled);
        fields.Controls.Add(_follow);
        fields.Controls.Add(_status);
        Controls.Add(_preview);
        Controls.Add(fields);
        _text.PlaceholderText = "Find objective or quest title";
        _preview.Paint += (_, e) => PaintCue(e.Graphics, _preview.ClientRectangle, _areas.SelectedItem as W101FindArea, _pin.Checked);
        _text.TextChanged += (_, _) => { if (!_follow.Checked) Match(_catalog.FromShownText([_text.Text])); };
        _areas.SelectedIndexChanged += (_, _) => UpdateCue();
        _pin.CheckedChanged += (_, _) => UpdateCue();
        _overlayEnabled.CheckedChanged += (_, _) => UpdateCue();
        _follow.Enabled = target is not null;
        _follow.CheckedChanged += (_, _) =>
        {
            ResetTracking();
            read.Enabled = import.Enabled = _text.Enabled = !_follow.Checked;
            if (_follow.Checked) { Match(null); _trackerTimer.Start(); }
            else { _trackerTimer.Stop(); Match(_catalog.FromShownText([_text.Text])); }
        };
        _trackerTimer.Tick += async (_, _) => await TrackAsync(recentFrame, currentCaptureSource);
        position.Click += (_, _) =>
        {
            using var dialog = new OpenFileDialog { Filter = "Local position snapshots (*.json)|*.json" };
            if (dialog.ShowDialog(this) != DialogResult.OK) return;
            var file = Path.GetFullPath(dialog.FileName);
            var root = Path.GetPathRoot(file);
            if (root is null || root.StartsWith(@"\\", StringComparison.Ordinal) ||
                new DriveInfo(root).DriveType is not (DriveType.Fixed or DriveType.Removable or DriveType.Ram))
            {
                _status.Text = "Choose a local position feed.";
                return;
            }
            _positionFile = file;
            UpdateCue();
        };
        import.Click += (_, _) =>
        {
            using var dialog = new OpenFileDialog { Filter = "Find quest catalogs (*.json)|*.json" };
            if (dialog.ShowDialog(this) != DialogResult.OK) return;
            try
            {
                using var stream = new MemoryStream(GameExperiments.BoundedBytes(dialog.FileName, 1_048_576), writable: false);
                _catalog = W101FindPointer.Load(stream);
                Match(_catalog.FromShownText([_text.Text]));
            }
            catch (Exception ex) { _status.Text = $"Could not load the catalog. {ex.Message}"; }
        };
        read.Click += async (_, _) =>
        {
            read.Enabled = false;
            import.Enabled = false;
            var previousText = _text.Text;
            try
            {
                using var frame = recentFrame(0);
                if (frame is null)
                {
                    Match(null);
                    _status.Text = "Show the quest in the Observe preview first, or enter the objective here.";
                    return;
                }
                var lines = await ReadQuestLinesAsync(frame.Image);
                if (IsDisposed || _text.Text != previousText || !ReferenceEquals(frame.Source, currentCaptureSource())) return;
                var match = _catalog.FromShownText(lines);
                if (match is null)
                {
                    Match(null);
                    _status.Text = "No single known Find quest was readable. Enter the quest text to select it.";
                    return;
                }
                var resolvedText = match.Area is { } area ? $"Find {match.Quest.Item} in {area.Name}" : match.Quest.Title;
                if (_text.Text == resolvedText) Match(match);
                else _text.Text = resolvedText;
            }
            catch (Exception ex)
            {
                if (!IsDisposed && _text.Text == previousText)
                {
                    Match(null);
                    _status.Text = $"Local text recognition unavailable. {ex.Message}";
                }
            }
            finally
            {
                if (!IsDisposed) read.Enabled = import.Enabled = !_follow.Checked;
            }
        };
        FormClosed += (_, _) =>
        {
            _trackingEpoch++;
            _trackerTimer.Dispose();
            _overlay?.Dispose();
        };
        Match(null);
    }

    private void ResetTracking()
    {
        _trackingEpoch++;
        _lastRead = 0;
        _tracking = new();
        _tracked = new(null, null, 0);
    }

    private void BindTrackingSource(object? source)
    {
        var next = _tracking.ForCaptureSource(source);
        if (ReferenceEquals(next, _tracking)) return;
        _tracking = next;
        _lastRead = 0;
    }

    private async Task TrackAsync(Func<long, W101FindFrame?> recentFrame, Func<object?> currentCaptureSource)
    {
        if (!_follow.Checked || _reading) return;
        int epoch = _trackingEpoch;
        _reading = true;
        try
        {
            BindTrackingSource(currentCaptureSource());
            using var frame = recentFrame(_lastRead);
            if (frame is not null)
            {
                _lastRead = frame.CapturedUtcTicks;
                var image = frame.Image;
                var lines = await ReadFindHudAsync(image, _catalog);
                if (IsDisposed || epoch != _trackingEpoch) return;
                bool selection = _tracking.HasEvidence && !_catalog.HasSingleHudArea(lines) &&
                    ReferenceEquals(frame.Source, currentCaptureSource()) &&
                    await W101CharacterSelectionVision.ReadFooterAsync(image, CancellationToken.None);
                if (IsDisposed || epoch != _trackingEpoch) return;
                var source = currentCaptureSource();
                BindTrackingSource(source);
                if (ReferenceEquals(frame.Source, source))
                {
                    long now = DateTime.UtcNow.Ticks;
                    if (selection) _tracking = _tracking.ObserveCharacterSelection(frame.CapturedUtcTicks, now);
                    else _tracking.Observe(_catalog, lines, frame.CapturedUtcTicks, now);
                }
            }
            var next = _tracking.Current(DateTime.UtcNow.Ticks);
            var changed = next.Target != _tracked.Target;
            _tracked = next;
            if (changed) Match(next.Target);
            else UpdateCue();
        }
        catch (Exception ex)
        {
            if (!IsDisposed && epoch == _trackingEpoch)
            {
                ResetTracking();
                Match(null);
                _status.Text = $"Could not read the visible objective. {ex.Message}";
            }
        }
        finally { _reading = false; }
    }

    private void Match(W101FindMatch? match)
    {
        _quest = match?.Quest;
        _areas.BeginUpdate();
        try
        {
            _areas.Items.Clear();
            if (_quest is { } quest)
                _areas.Items.AddRange(quest.Areas.Cast<object>().ToArray());
            _areas.Enabled = _quest is not null && !_follow.Checked;
            if (match?.Area is { } area) _areas.SelectedItem = area;
        }
        finally { _areas.EndUpdate(); }
        UpdateCue();
    }

    private void UpdateCue()
    {
        var area = _areas.SelectedItem as W101FindArea;
        _status.Text = _follow.Checked
            ? $"{(area is null ? "Waiting for a fresh Find objective" : $"Following {area.Name}")} · {_tracked.ConfirmedPickups} pickups observed" +
                (_tracked.Progress is { } progress ? $" · {progress.Current}/{progress.Total} shown" : "")
            : _quest is null ? "Read the current objective or enter a Find quest title." :
            area is null ? "Select an unfinished area from your quest journal." :
            "Select Follow to watch the visible tracker as you play.";
        _preview.Invalidate();
        _overlay?.SetCue(_overlayEnabled.Checked ? area : null, _pin.Checked);
    }

    internal static Task<string[]> ReadQuestHudAsync(Bitmap source, bool yellowText = true) =>
        ReadQuestLinesAsync(source, new Rectangle(source.Width * 8 / 25, source.Height * 13 / 20,
            Math.Max(1, source.Width * 9 / 25), Math.Max(1, source.Height * 32 / 100)), yellowText);

    internal static async Task<string[]> ReadFindHudAsync(Bitmap source, W101FindPointer catalog)
    {
        var lines = await ReadQuestHudAsync(source);
        if (catalog.HasSingleHudArea(lines)) return lines;

        // The tracker rises above interaction prompts. Limit retries to its two
        // observed vertical bands so nameplates, mounts and scene highlights
        // do not compete with the objective during line segmentation.
        foreach (var (top, height) in new[] { (91, 6), (78, 7) })
        {
            var band = new Rectangle(source.Width * 8 / 25, source.Height * top / 100,
                Math.Max(1, source.Width * 9 / 25), Math.Max(1, source.Height * height / 100));
            var candidate = await ReadQuestLinesAsync(source, band, yellowText: true, isolateHudInk: true);
            lines = [.. lines, .. candidate];
            if (catalog.HasSingleHudArea(lines)) return lines;
        }

        return lines;
    }

    internal static async Task<string[]> ReadQuestLinesAsync(Bitmap source, Rectangle? region = null, bool yellowText = false,
        bool isolateHudInk = false)
    {
        var engine = OcrEngine.TryCreateFromLanguage(new Language("en-US")) ??
            throw new InvalidOperationException("English recognition is unavailable in Windows.");
        var crop = region ?? new Rectangle(Point.Empty, source.Size);
        double scale = Math.Min(region.HasValue ? 3.0 : 1.0, 2000.0 / Math.Max(crop.Width, crop.Height));
        using var image = new Bitmap(Math.Max(1, (int)(crop.Width * scale)), Math.Max(1, (int)(crop.Height * scale)),
            PixelFormat.Format32bppArgb);
        using (var graphics = Graphics.FromImage(image))
        {
            graphics.InterpolationMode = InterpolationMode.HighQualityBicubic;
            graphics.DrawImage(source, new Rectangle(Point.Empty, image.Size), crop, GraphicsUnit.Pixel);
        }
        var data = image.LockBits(new Rectangle(Point.Empty, image.Size), ImageLockMode.ReadOnly, PixelFormat.Format32bppArgb);
        var pixels = new byte[checked(image.Width * image.Height * 4)];
        try
        {
            for (int y = 0; y < image.Height; y++)
                Marshal.Copy(data.Scan0 + y * data.Stride, pixels, y * image.Width * 4, image.Width * 4);
        }
        finally { image.UnlockBits(data); }
        if (yellowText)
        {
            for (int offset = 0; offset < pixels.Length; offset += 4)
            {
                int b = pixels[offset], g = pixels[offset + 1], r = pixels[offset + 2];
                bool ink = isolateHudInk
                    ? r >= 200 && g >= 180 && r - b >= 90 && g - b >= 80
                    : r >= 150 && g >= 145 && r - b >= 55 && g - b >= 50 && r - g <= 45;
                pixels[offset] = pixels[offset + 1] = pixels[offset + 2] = ink ? (byte)0 : (byte)255;
            }
        }
        using var writer = new DataWriter();
        writer.WriteBytes(pixels);
        var buffer = writer.DetachBuffer();
        using var bitmap = SoftwareBitmap.CreateCopyFromBuffer(buffer, BitmapPixelFormat.Bgra8,
            image.Width, image.Height, BitmapAlphaMode.Ignore);
        var result = await engine.RecognizeAsync(bitmap);
        return result.Lines.Select(line => line.Text).ToArray();
    }

    internal static void PaintCue(Graphics g, Rectangle bounds, W101FindArea? area, bool reveal, W101FindBearing? bearing = null)
    {
        g.Clear(Color.FromArgb(21, 28, 43));
        if (area is null) return;
        g.SmoothingMode = SmoothingMode.AntiAlias;
        using var primary = new SolidBrush(Color.FromArgb(118, 224, 238));
        using var secondary = new SolidBrush(Color.FromArgb(216, 224, 236));
        using var title = new Font("Segoe UI", 12, FontStyle.Bold);
        using var caption = new Font("Segoe UI", 9);
        g.DrawString(area.Name, title, primary, bounds.Left + 11, bounds.Top + 7);
        string detail = bearing is null ? (reveal ? "Archive pin · local map" : area.Detail ?? "Search area from your journal") :
            bearing.ClockwiseRadians.HasValue ? "Direct bearing · check terrain" : "Near the archive position";
        g.DrawString(detail,
            caption, secondary, bounds.Left + 12, bounds.Top + 34);
        if (!reveal || bounds.Height < 88 || bounds.Width < 40) return;
        var center = new PointF(bounds.Left + bounds.Width / 2f, (bounds.Top + 51 + bounds.Bottom) / 2f);
        if (bearing is { } direction)
        {
            if (direction.ClockwiseRadians is { } radians)
            {
                var saved = g.Save();
                g.TranslateTransform(center.X, center.Y);
                g.RotateTransform((float)(radians * 180 / Math.PI));
                g.FillPolygon(primary, [new Point(0, -25), new Point(16, 9), new Point(5, 5),
                    new Point(5, 21), new Point(-5, 21), new Point(-5, 5), new Point(-16, 9)]);
                g.Restore(saved);
            }
            else g.FillEllipse(primary, center.X - 6, center.Y - 6, 12, 12);
            return;
        }
        float scale = Math.Min(bounds.Width - 20, bounds.Height - 58) / 1702f;
        PointF Project(double x, double y) => new(center.X + (float)(x - area.Position[0]) * scale,
            center.Y - (float)(y - area.Position[1]) * scale);
        using var graph = new Pen(Color.FromArgb(91, 111, 140), 1.4f);
        foreach (var line in area.MapLines)
            g.DrawLine(graph, Project(line[0], line[1]), Project(line[2], line[3]));
        g.FillPolygon(primary, [new PointF(center.X - 7, center.Y - 12), new(center.X + 7, center.Y - 12),
            new(center.X + 7, center.Y - 4), new(center.X, center.Y + 7), new(center.X - 7, center.Y - 4)]);
    }

    private sealed class FindOverlay(GameWindow target, Func<W101FindArea, W101FindBearing?> readBearing) : Form
    {
        private readonly System.Windows.Forms.Timer _timer = new() { Interval = 250 };
        private bool _initialized, _reveal;
        private W101FindArea? _area;
        private W101FindBearing? _bearing;
        protected override bool ShowWithoutActivation => true;
        protected override CreateParams CreateParams
        {
            get
            {
                var parameters = base.CreateParams;
                // Layered + transparent passes hits to the game even on a different thread.
                parameters.ExStyle |= 0x08000000 | 0x00080000 | 0x20 | 0x80;
                return parameters;
            }
        }

        internal void SetCue(W101FindArea? area, bool reveal)
        {
            _area = area;
            _reveal = reveal;
            _bearing = null;
            if (!_initialized)
            {
                FormBorderStyle = FormBorderStyle.None;
                ShowInTaskbar = false;
                StartPosition = FormStartPosition.Manual;
                Opacity = 0.96;
                TopMost = true;
                AccessibleName = "Maelstrom Find quest pointer";
                _timer.Tick += (_, _) => Place();
                _initialized = true;
            }
            if (area is null) { _timer.Stop(); Hide(); }
            else { Place(); Invalidate(); _timer.Start(); }
        }

        private void Place()
        {
            if (_area is null || WinAPI.GetForegroundWindow() != target.Handle ||
                !GameWindows.IsCurrent(target) || GameWindows.Minimized(target) ||
                !GetClientRect(target.Handle, out var rect))
            { Hide(); return; }
            var p = new NativePoint();
            if (!ClientToScreen(target.Handle, ref p) || rect.Right < 280 || rect.Bottom < 250)
            { Hide(); return; }
            int width = Math.Min(276, rect.Right - 24), height = _reveal ? 154 : 60;
            Bounds = new(p.X + rect.Right - width - 12, p.Y + rect.Bottom - height - 64, width, height);
            var bearing = _reveal ? readBearing(_area) : null;
            if (bearing != _bearing) { _bearing = bearing; Invalidate(); }
            if (!Visible) Show();
        }

        protected override void OnPaint(PaintEventArgs e) => PaintCue(e.Graphics, ClientRectangle, _area, _reveal, _bearing);
        protected override void WndProc(ref Message message)
        {
            if (message.Msg == 0x0084) { message.Result = new IntPtr(-1); return; }
            base.WndProc(ref message);
        }
        protected override void Dispose(bool disposing)
        {
            if (disposing) _timer.Dispose();
            base.Dispose(disposing);
        }
        [StructLayout(LayoutKind.Sequential)] private struct NativePoint { public int X, Y; }
        [StructLayout(LayoutKind.Sequential)] private struct NativeRect { public int Left, Top, Right, Bottom; }
        [DllImport("user32.dll")] private static extern bool ClientToScreen(nint target, ref NativePoint point);
        [DllImport("user32.dll")] private static extern bool GetClientRect(nint target, out NativeRect rect);
    }
}
