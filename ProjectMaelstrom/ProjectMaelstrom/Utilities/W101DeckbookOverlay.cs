using System;
using System.Collections.Generic;
using System.ComponentModel;
using System.Drawing;
using System.Drawing.Drawing2D;
using System.Linq;
using System.Runtime.InteropServices;
using System.Threading;
using System.Threading.Tasks;
using System.Windows.Forms;

namespace ProjectMaelstrom.Utilities;

/// <summary>
/// Native Wizard101-styled Secondary Deckbook Overlay.
/// Anchors non-invasively to the Wizard101 window client rect without memory injection or DLL hooks.
/// Operates as an external WS_EX_NOACTIVATE layered HUD that floats seamlessly when W101 is in focus.
/// </summary>
internal sealed class W101DeckbookOverlay : IAsyncDisposable
{
    private readonly CancellationTokenSource _stop;
    private readonly TaskCompletionSource _started = new(TaskCreationOptions.RunContinuationsAsynchronously);
    private readonly TaskCompletionSource _finished = new(TaskCreationOptions.RunContinuationsAsynchronously);
    private int _disposeRequested;

    private W101DeckbookOverlay(CancellationToken token) => _stop = CancellationTokenSource.CreateLinkedTokenSource(token);

    internal Task Completion => _finished.Task;

    internal static async Task<W101DeckbookOverlay> StartAsync(GameWindow target, W101DeckbookConnection connection, CancellationToken token)
    {
        ArgumentNullException.ThrowIfNull(target);
        ArgumentNullException.ThrowIfNull(connection);
        token.ThrowIfCancellationRequested();
        var initial = await connection.ReadAsync(token).ConfigureAwait(false);
        if (initial.Target?.Matches(target) != true || !GameWindows.IsCurrent(target))
            throw new InvalidOperationException("The running deck host is attached to a different window.");

        var overlay = new W101DeckbookOverlay(token);
        var thread = new Thread(() => overlay.Pump(target, connection))
        {
            IsBackground = true,
            Name = "Maelstrom W101 Deckbook Overlay"
        };
        thread.SetApartmentState(ApartmentState.STA);
        thread.Start();

        try
        {
            await overlay._started.Task.WaitAsync(TimeSpan.FromSeconds(3), token).ConfigureAwait(false);
            return overlay;
        }
        catch
        {
            await overlay.DisposeAsync().ConfigureAwait(false);
            throw;
        }
    }

    internal static bool ShouldShow(bool current, bool minimized, nint target, nint foreground) =>
        current && !minimized && target != 0 && target == foreground;

    internal static Rectangle DockBounds(Rectangle client, uint dpi)
    {
        if (client.Width <= 0 || client.Height <= 0) return Rectangle.Empty;
        var scale = Math.Clamp(dpi, 96u, 384u) / 96d;
        var size = (int)Math.Ceiling(52 * scale);
        var margin = (int)Math.Ceiling(16 * scale);
        if (client.Width < size + margin || client.Height < size + margin + (int)(32 * scale)) return Rectangle.Empty;
        return new Rectangle(client.Right - size - margin, client.Bottom - size - margin - (int)(32 * scale), size, size);
    }

    internal static Rectangle BookBounds(Rectangle client, uint dpi)
    {
        if (client.Width <= 0 || client.Height <= 0) return Rectangle.Empty;
        var scale = Math.Clamp(dpi, 96u, 384u) / 96d;
        var width = Math.Min(client.Width - (int)(32 * scale), (int)Math.Ceiling(940 * scale));
        var height = Math.Min(client.Height - (int)(32 * scale), (int)Math.Ceiling(600 * scale));
        if (width <= 0 || height <= 0) return Rectangle.Empty;
        return new Rectangle(
            client.Left + (client.Width - width) / 2,
            client.Top + (client.Height - height) / 2,
            width,
            height);
    }

    private void Pump(GameWindow target, W101DeckbookConnection connection)
    {
        var previousDpi = SetThreadDpiAwarenessContext(new nint(-4));
        try
        {
            using var context = new ApplicationContext();
            using var dockButton = new GrimoireDockButton();
            bool TargetFocused() => ShouldShow(GameWindows.IsCurrent(target), GameWindows.Minimized(target), target.Handle, GetForegroundWindow());
            using var bookWindow = new GrimoireBookWindow(connection, W101DeckbookTarget.From(target), TargetFocused, _stop.Token);

            bool bookExpanded = false;
            long nextRead = 0;

            void ToggleBook()
            {
                if (!TargetFocused()) return;
                bookExpanded = !bookExpanded;
                nextRead = 0;
                if (!bookExpanded) bookWindow.Hide();
            }

            dockButton.Clicked += () => ToggleBook();
            bookWindow.CloseRequested += () => ToggleBook();

            using var timer = new System.Windows.Forms.Timer { Interval = 150 };

            void Tick()
            {
                try
                {
                    if (_stop.IsCancellationRequested)
                    {
                        dockButton.Hide();
                        bookWindow.Hide();
                        context.ExitThread();
                        return;
                    }

                    var current = GameWindows.IsCurrent(target);
                    if (!current)
                    {
                        dockButton.Hide();
                        bookWindow.Hide();
                        context.ExitThread();
                        return;
                    }

                    var foreground = GetForegroundWindow();
                    var show = ShouldShow(current, GameWindows.Minimized(target), target.Handle, foreground);

                    if (!show || bookWindow.WorkshopOpen)
                    {
                        dockButton.Hide();
                        bookWindow.Hide();
                        nextRead = 0;
                        return;
                    }

                    if (!GetClientRect(target.Handle, out var rect)) throw new Win32Exception(Marshal.GetLastWin32Error());
                    var origin = new NativePoint();
                    if (!ClientToScreen(target.Handle, ref origin)) throw new Win32Exception(Marshal.GetLastWin32Error());

                    var dpi = Math.Clamp(GetDpiForWindow(target.Handle), 96u, 384u);
                    var clientBounds = new Rectangle(origin.X, origin.Y, rect.Right, rect.Bottom);

                    // Update Dock button bounds
                    var dockTarget = DockBounds(clientBounds, dpi);
                    if (!dockTarget.IsEmpty)
                    {
                        dockButton.Bounds = dockTarget;
                        if (!dockButton.Visible) dockButton.Show();
                        SetWindowPos(dockButton.Handle, new nint(-1), dockTarget.X, dockTarget.Y, dockTarget.Width, dockTarget.Height, 0x0010 | 0x0040);
                    }
                    else dockButton.Hide();

                    // Update Book window bounds if open
                    if (bookExpanded)
                    {
                        var bookTarget = BookBounds(clientBounds, dpi);
                        if (!bookTarget.IsEmpty)
                        {
                            bookWindow.Bounds = bookTarget;
                            if (!bookWindow.Visible) bookWindow.Show();
                            SetWindowPos(bookWindow.Handle, new nint(-1), bookTarget.X, bookTarget.Y, bookTarget.Width, bookTarget.Height, 0x0010 | 0x0040);
                            if (Environment.TickCount64 >= nextRead)
                            {
                                nextRead = Environment.TickCount64 + 1000;
                                _ = bookWindow.RefreshDeckAsync();
                            }
                        }
                        else bookWindow.Hide();
                    }
                }
                catch (Exception error)
                {
                    _started.TrySetException(error);
                    _finished.TrySetException(error);
                    context.ExitThread();
                }
            }

            try
            {
                timer.Tick += (_, _) => Tick();
                timer.Start();
                _started.TrySetResult();
                Application.Run(context);
            }
            finally
            {
                timer.Stop();
                dockButton.Hide();
                bookWindow.Hide();
            }
        }
        catch (Exception error)
        {
            _started.TrySetException(error);
            _finished.TrySetException(error);
        }
        finally
        {
            if (previousDpi != 0) _ = SetThreadDpiAwarenessContext(previousDpi);
            _finished.TrySetResult();
        }
    }

    public async ValueTask DisposeAsync()
    {
        if (Interlocked.Exchange(ref _disposeRequested, 1) != 0) return;
        _stop.Cancel();
        try { await _finished.Task.WaitAsync(TimeSpan.FromSeconds(3)).ConfigureAwait(false); }
        finally { if (_finished.Task.IsCompleted) _stop.Dispose(); }
    }

    [StructLayout(LayoutKind.Sequential)] private struct NativeRect { public int Left, Top, Right, Bottom; }
    [StructLayout(LayoutKind.Sequential)] private struct NativePoint { public int X, Y; }

    [DllImport("user32.dll", SetLastError = true)] private static extern bool GetClientRect(nint window, out NativeRect rect);
    [DllImport("user32.dll", SetLastError = true)] private static extern bool ClientToScreen(nint window, ref NativePoint point);
    [DllImport("user32.dll")] private static extern nint GetForegroundWindow();
    [DllImport("user32.dll")] private static extern uint GetDpiForWindow(nint window);
    [DllImport("user32.dll")] private static extern nint SetThreadDpiAwarenessContext(nint context);
    [DllImport("user32.dll", SetLastError = true)] private static extern bool SetWindowPos(nint window, nint after, int x, int y, int width, int height, uint flags);

    /// <summary>
    /// Compact circular dock bookmark pinned near the bottom-right of W101.
    /// Clicking it unfolds the Deckbook while the game window is focused.
    /// </summary>
    internal sealed class GrimoireDockButton : Form
    {
        internal event Action? Clicked;
        private bool _hovered;

        protected override bool ShowWithoutActivation => true;
        protected override CreateParams CreateParams
        {
            get
            {
                var cp = base.CreateParams;
                cp.ExStyle |= 0x08000000; // WS_EX_NOACTIVATE
                cp.ExStyle |= 0x00000080; // WS_EX_TOOLWINDOW
                return cp;
            }
        }

        internal GrimoireDockButton()
        {
            FormBorderStyle = FormBorderStyle.None;
            ShowInTaskbar = false;
            TopMost = true;
            StartPosition = FormStartPosition.Manual;
            Size = new Size(52, 52);
            BackColor = Color.FromArgb(42, 24, 16); // Leather brown
            DoubleBuffered = true;
            Cursor = Cursors.Hand;

            MouseEnter += (_, _) => { _hovered = true; Invalidate(); };
            MouseLeave += (_, _) => { _hovered = false; Invalidate(); };
            MouseClick += (_, e) => { if (e.Button == MouseButtons.Left) Clicked?.Invoke(); };
        }

        protected override void OnPaint(PaintEventArgs e)
        {
            base.OnPaint(e);
            var g = e.Graphics;
            g.SmoothingMode = SmoothingMode.AntiAlias;

            var rect = ClientRectangle;
            rect.Inflate(-2, -2);

            // Draw circular leather token with gold filigree border
            using var leatherBrush = new LinearGradientBrush(rect, Color.FromArgb(58, 30, 22), Color.FromArgb(32, 16, 12), 45f);
            g.FillEllipse(leatherBrush, rect);

            using var goldPen = new Pen(_hovered ? Color.FromArgb(255, 215, 0) : Color.FromArgb(225, 183, 91), _hovered ? 3f : 2f);
            g.DrawEllipse(goldPen, rect);

            // Center emblem: Maelstrom gold vortex
            var iconBounds = new RectangleF(rect.X + 8, rect.Y + 8, rect.Width - 16, rect.Height - 16);
            W101CardArtwork.DrawIcon(g, iconBounds, "maelstrom", _hovered ? Color.FromArgb(255, 235, 150) : Color.FromArgb(225, 183, 91));
        }
    }

    /// <summary>
    /// Expanded W101-styled Grimoire / Deckbook window.
    /// Double-page parchment with leather binding, card flow, side deck, and transport controls.
    /// </summary>
    internal sealed class GrimoireBookWindow : Form
    {
        private readonly W101DeckbookConnection _connection;
        private readonly W101DeckbookTarget _target;
        private readonly Func<bool> _focused;
        private readonly CancellationToken _token;
        private readonly Dictionary<string, JobCardView> _views = new(StringComparer.Ordinal);
        private JobDeckState? _state;
        private long? _displayedRevision;
        private CancellationTokenSource? _read;
        private bool _sending;
        private bool _stopQueued;
        private bool _openingWorkshop;
        private bool _showVariables;
        private W101DeckbookState? _snapshot;
        private CardPrototypeForm? _workshop;
        private string? _commandError;
        private readonly FlowLayoutPanel _cardDeckPanel = new();
        private readonly W101SpellbookVariablesPanel _variables = new() { Dock = DockStyle.Fill, Visible = false };
        private readonly Panel _sideDeckPanel = new();
        private readonly Label _titleLabel = new();
        private readonly Label _vitalsLabel = new();
        private Button? _workshopButton;

        internal event Action? CloseRequested;
        internal bool WorkshopOpen => _workshop is { IsDisposed: false };

        protected override bool ShowWithoutActivation => true;
        protected override CreateParams CreateParams
        {
            get
            {
                var cp = base.CreateParams;
                cp.ExStyle |= 0x08000000; // WS_EX_NOACTIVATE
                cp.ExStyle |= 0x00000080; // WS_EX_TOOLWINDOW
                return cp;
            }
        }

        internal GrimoireBookWindow(W101DeckbookConnection connection, W101DeckbookTarget target,
            Func<bool> focused, CancellationToken token)
        {
            _connection = connection;
            _target = target;
            _focused = focused;
            _token = token;

            FormBorderStyle = FormBorderStyle.None;
            ShowInTaskbar = false;
            TopMost = true;
            StartPosition = FormStartPosition.Manual;
            Size = new Size(940, 600);
            BackColor = Color.FromArgb(38, 22, 14); // Dark leather
            DoubleBuffered = true;

            BuildLayout();
        }

        private void BuildLayout()
        {
            // Title Banner
            _titleLabel.Text = "MAELSTROM CONTROLLER GRIMOIRE";
            _titleLabel.Font = new Font(W101CardArtwork.ResolveTitleFontFamily(), 16, FontStyle.Bold);
            _titleLabel.ForeColor = Color.FromArgb(243, 225, 177); // Parchment gold
            _titleLabel.TextAlign = ContentAlignment.MiddleCenter;
            _titleLabel.Dock = DockStyle.Top;
            _titleLabel.Height = 44;

            // Close Button
            var closeBtn = new Button
            {
                Text = "✖",
                Font = new Font("Segoe UI", 12, FontStyle.Bold),
                ForeColor = Color.FromArgb(243, 225, 177),
                BackColor = Color.FromArgb(64, 25, 25),
                FlatStyle = FlatStyle.Flat,
                Size = new Size(36, 32),
                Location = new Point(Width - 48, 8),
                Anchor = AnchorStyles.Top | AnchorStyles.Right,
                Cursor = Cursors.Hand
            };
            closeBtn.FlatAppearance.BorderSize = 0;
            closeBtn.Click += (_, _) => CloseRequested?.Invoke();

            // Main Split Panel (Left: Deck cards, Right: Side Deck & Vitals)
            var contentContainer = new TableLayoutPanel
            {
                Dock = DockStyle.Fill,
                ColumnCount = 2,
                RowCount = 1,
                Padding = new Padding(20, 10, 20, 20)
            };
            contentContainer.ColumnStyles.Add(new ColumnStyle(SizeType.Percent, 62f));
            contentContainer.ColumnStyles.Add(new ColumnStyle(SizeType.Percent, 38f));

            // Left Page: Card Flow Panel
            _cardDeckPanel.Dock = DockStyle.Fill;
            _cardDeckPanel.AutoScroll = true;
            _cardDeckPanel.BackColor = Color.FromArgb(48, 28, 18);
            _cardDeckPanel.Padding = new Padding(10);

            // Right Page: Side Deck, Telemetry Vitals & Actions
            _sideDeckPanel.Dock = DockStyle.Fill;
            _sideDeckPanel.BackColor = Color.FromArgb(48, 28, 18);
            _sideDeckPanel.Padding = new Padding(12);

            _vitalsLabel.Dock = DockStyle.Top;
            _vitalsLabel.Height = 110;
            _vitalsLabel.Font = new Font("Segoe UI", 10, FontStyle.Regular);
            _vitalsLabel.ForeColor = Color.FromArgb(241, 226, 189);
            _vitalsLabel.Text = "Telemetry Vitals: Syncing...";

            // Action Buttons
            var btnContainer = new FlowLayoutPanel
            {
                Dock = DockStyle.Bottom,
                Height = 200,
                FlowDirection = FlowDirection.TopDown,
                WrapContents = false
            };

            Button ActionButton(string text, Color bg, Action click)
            {
                var b = new Button
                {
                    Text = text,
                    Width = 300,
                    Height = 32,
                    BackColor = bg,
                    ForeColor = Color.FromArgb(243, 225, 177),
                    FlatStyle = FlatStyle.Flat,
                    Font = new Font("Segoe UI", 10, FontStyle.Bold),
                    Cursor = Cursors.Hand,
                    Margin = new Padding(0, 4, 0, 4)
                };
                b.FlatAppearance.BorderColor = Color.FromArgb(225, 183, 91);
                b.Click += (_, _) => click();
                return b;
            }

            btnContainer.Controls.Add(ActionButton("▶  Play", Color.FromArgb(30, 60, 35), () => _ = SendAsync("play")));
            btnContainer.Controls.Add(ActionButton("⏸  Pause after card", Color.FromArgb(65, 50, 25), () => _ = SendAsync("pause")));
            btnContainer.Controls.Add(ActionButton("■  Stop", Color.FromArgb(66, 31, 36), () => _ = SendAsync("stop")));
            _workshopButton = ActionButton("Card Workshop", Color.FromArgb(46, 38, 63), () => _ = OpenWorkshopAsync());
            _workshopButton.Enabled = false;
            btnContainer.Controls.Add(_workshopButton);
            var variablesButton = ActionButton("Variables", Color.FromArgb(46, 38, 63), ToggleVariables);
            variablesButton.Click += (_, _) => variablesButton.Text = _showVariables ? "Cards" : "Variables";
            btnContainer.Controls.Add(variablesButton);
            btnContainer.SizeChanged += (_, _) =>
            {
                foreach (Control button in btnContainer.Controls)
                    button.Width = Math.Max(1, btnContainer.ClientSize.Width - button.Margin.Horizontal);
            };

            _sideDeckPanel.Controls.Add(btnContainer);
            _sideDeckPanel.Controls.Add(_vitalsLabel);

            var leftPage = new Panel { Dock = DockStyle.Fill };
            leftPage.Controls.Add(_cardDeckPanel);
            leftPage.Controls.Add(_variables);
            contentContainer.Controls.Add(leftPage, 0, 0);
            contentContainer.Controls.Add(_sideDeckPanel, 1, 0);

            Controls.Add(contentContainer);
            Controls.Add(closeBtn);
            Controls.Add(_titleLabel);
        }

        private void ToggleVariables()
        {
            if (!_focused() || _snapshot is not { } snapshot) return;
            _showVariables = !_showVariables;
            _cardDeckPanel.Visible = !_showVariables;
            _variables.Visible = _showVariables;
            if (_showVariables) _variables.Display(snapshot);
        }

        internal static bool CanOpenWorkshop(W101DeckbookState data, W101DeckbookTarget target, bool focused) =>
            focused && data.Target == target && data.AuthoringReady;

        private async Task OpenWorkshopAsync()
        {
            if (IsDisposed || _token.IsCancellationRequested || WorkshopOpen || _openingWorkshop || _sending ||
                _snapshot is not { } snapshot || !CanOpenWorkshop(snapshot, _target, _focused())) return;
            _openingWorkshop = true;
            _read?.Cancel();
            UpdateWorkshopButton();
            try
            {
                var current = await _connection.ReadAsync(_token);
                if (IsDisposed || _token.IsCancellationRequested || _sending || !_focused()) return;
                _snapshot = current.Target == _target ? current : null;
                if (!CanOpenWorkshop(current, _target, focused: true))
                {
                    _vitalsLabel.Text = _snapshot is null ? "The selected Wizard101 window changed."
                        : "Pause or stop the deck and let the active work finish.";
                    return;
                }
                var editor = new CardPrototypeForm(_connection.DataRoot, current.State.Deck.GameId, showWithoutActivation: true)
                {
                    StartPosition = FormStartPosition.CenterScreen
                };
                if (!_focused() || _token.IsCancellationRequested)
                {
                    editor.Dispose();
                    return;
                }
                _workshop = editor;
                editor.FormClosed += (_, _) =>
                {
                    _workshop = null;
                    UpdateWorkshopButton();
                };
                Hide();
                try { editor.Show(); }
                catch
                {
                    _workshop = null;
                    editor.Dispose();
                    throw;
                }
            }
            catch (OperationCanceledException) when (_token.IsCancellationRequested) { }
            catch (Exception error) when (IsConnectionError(error))
            {
                _commandError = error.Message;
                if (!IsDisposed && !_token.IsCancellationRequested) _vitalsLabel.Text = error.Message;
            }
            finally
            {
                _openingWorkshop = false;
                if (!IsDisposed) UpdateWorkshopButton();
            }
        }

        private void UpdateWorkshopButton()
        {
            if (_workshopButton is not null)
                _workshopButton.Enabled = !WorkshopOpen && !_openingWorkshop && !_sending &&
                    _snapshot is { } snapshot && CanOpenWorkshop(snapshot, _target, _focused());
        }

        internal async Task RefreshDeckAsync()
        {
            if (_read is not null || _sending || _openingWorkshop || WorkshopOpen || !_focused() || _token.IsCancellationRequested) return;
            using var read = CancellationTokenSource.CreateLinkedTokenSource(_token);
            _read = read;
            try
            {
                var data = await _connection.ReadAsync(read.Token);
                if (read.IsCancellationRequested || IsDisposed || !_focused()) return;
                if (data.Target != _target) throw new InvalidOperationException("The running host changed its selected window.");
                Display(data);
            }
            catch (OperationCanceledException) when (read.IsCancellationRequested) { }
            catch (Exception error) when (IsConnectionError(error))
            {
                _state = null;
                _snapshot = null;
                _variables.ClearSnapshot();
                UpdateWorkshopButton();
                if (!IsDisposed && !_token.IsCancellationRequested) _vitalsLabel.Text = error.Message;
            }
            finally { _read = null; }
        }

        private async Task SendAsync(string action, JobCardSpec? card = null, long? revision = null)
        {
            if (!_focused() || _token.IsCancellationRequested || IsDisposed) return;
            if ((_openingWorkshop || WorkshopOpen) && action is not ("pause" or "stop")) return;
            if (_sending)
            {
                _stopQueued |= action == "stop";
                return;
            }
            if (_state is null && action is not ("stop" or "pause")) return;
            _read?.Cancel();
            _sending = true;
            UpdateWorkshopButton();
            _commandError = null;
            try { await _connection.SendAsync(_target, action, revision ?? _state?.Revision ?? 0, _token, card); }
            catch (Exception error) when (IsConnectionError(error))
            {
                _commandError = error.Message;
                if (!IsDisposed && !_token.IsCancellationRequested) _vitalsLabel.Text = _commandError;
            }
            finally
            {
                _sending = false;
                if (!IsDisposed) UpdateWorkshopButton();
            }
            if (_stopQueued)
            {
                _stopQueued = false;
                await SendAsync("stop");
            }
            else if (!IsDisposed) await RefreshDeckAsync();
        }

        private static bool IsConnectionError(Exception error) => error is IOException or TimeoutException or
            UnauthorizedAccessException or OperationCanceledException or InvalidOperationException or InvalidDataException or System.Text.Json.JsonException;

        private void Display(W101DeckbookState data)
        {
            _snapshot = data;
            UpdateWorkshopButton();
            if (_showVariables) _variables.Display(data);
            var state = _state = data.State;
            var facts = data.Facts;
            var now = DateTime.UtcNow;
            string Fact(string id, string suffix = "") =>
                facts is not null && facts.ObservedUtc <= now && now - facts.ObservedUtc <= TimeSpan.FromSeconds(2) &&
                facts.Values.TryGetValue(id, out var value) && value.ValueKind == System.Text.Json.JsonValueKind.Number &&
                value.TryGetDouble(out var number) && double.IsFinite(number) ? $"{number:0.#}{suffix}" : "Unknown";
            var active = state.Deck.Cards.FirstOrDefault(card => card.Id == state.ActiveCard)?.Title;
            _vitalsLabel.Text = string.Join(Environment.NewLine, new[] { state.Status, active,
                $"HP {Fact("health.percent", "%")} · Mana {Fact("mana.percent", "%")} · Potions {Fact("potions")}",
                _commandError ?? state.Error }.Where(value => !string.IsNullOrEmpty(value)));

            if (_displayedRevision != state.Revision)
            {
                _cardDeckPanel.SuspendLayout();
                try
                {
                    foreach (var view in _views.Values) view.Dispose();
                    _views.Clear();
                    var revision = state.Revision;
                    foreach (var card in state.Deck.Cards.OrderBy(card => card.Priority))
                    {
                        var routine = data.Catalog.FirstOrDefault(info => info.Id == card.RoutineId);
                        if (routine is null) continue;
                        var extensions = data.RoutineFacts?.GetValueOrDefault(card.RoutineId) ?? [];
                        var definitions = JobFactCatalog.All.Concat(extensions).ToArray();
                        var view = new JobCardView(card, routine, updated => _ = SendAsync("deal", updated, revision),
                            () => { }, definitions, prototypeMode: false);
                        _views.Add(card.Id, view);
                        _cardDeckPanel.Controls.Add(view);
                    }
                    _displayedRevision = revision;
                }
                finally { _cardDeckPanel.ResumeLayout(); }
            }
            foreach (var (id, view) in _views)
                view.SetStatus(state.Progress.GetValueOrDefault(id, new()),
                    data.Eligibility.FirstOrDefault(item => item.CardId == id) ?? new(id, false, "Waiting"));
        }

        protected override void Dispose(bool disposing)
        {
            if (disposing) _workshop?.Dispose();
            base.Dispose(disposing);
        }

        protected override void OnVisibleChanged(EventArgs e)
        {
            base.OnVisibleChanged(e);
            if (Visible || IsDisposed || Disposing) return;
            _snapshot = null;
            _variables.ClearSnapshot();
            UpdateWorkshopButton();
        }

        protected override void OnPaint(PaintEventArgs e)
        {
            base.OnPaint(e);
            var g = e.Graphics;
            g.SmoothingMode = SmoothingMode.AntiAlias;

            // Paint ornamental golden double-border
            using var goldPen = new Pen(Color.FromArgb(225, 183, 91), 3f);
            using var innerPen = new Pen(Color.FromArgb(140, 100, 45), 1.5f);

            var outer = ClientRectangle;
            outer.Inflate(-4, -4);
            g.DrawRectangle(goldPen, outer);

            var inner = outer;
            inner.Inflate(-6, -6);
            g.DrawRectangle(innerPen, inner);
        }
    }
}
