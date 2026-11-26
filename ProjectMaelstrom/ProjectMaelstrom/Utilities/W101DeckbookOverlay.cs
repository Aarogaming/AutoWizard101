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
    /// Builds and operates a Maelstrom deck from the Wizard101 overlay.
    /// </summary>
    internal sealed class GrimoireBookWindow : Form
    {
        private const int HandPageSize = 3;
        private enum DeckPage { Deck, Hand, Editor }
        private static readonly Color Cover = Color.FromArgb(17, 21, 42);
        private static readonly Color PanelBackground = Color.FromArgb(10, 18, 35);
        private static readonly Color PageInk = Color.FromArgb(243, 225, 177);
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
        private DeckPage _page;
        private string? _category;
        private int _handPage;
        private int _collectionPage;
        private W101DeckbookState? _snapshot;
        private CardPrototypeForm? _workshop;
        private string? _commandError;
        private readonly Panel _cardsPane = new() { Dock = DockStyle.Fill, BackColor = PanelBackground };
        private readonly Panel _handPane = new() { Dock = DockStyle.Fill, BackColor = Color.Transparent, Visible = false };
        private readonly FlowLayoutPanel _cardDeckPanel = new();
        private readonly FlowLayoutPanel _dealtGrid = CardGrid("Dealt cards");
        private readonly Panel _collectionPane = new() { Dock = DockStyle.Fill, BackColor = Color.Transparent };
        private readonly Button _deckButton = new() { Text = "Deck", AutoSize = true };
        private readonly Button _handButton = new() { Text = "Hand", AutoSize = true };
        private readonly Button _categoryButton = new() { Text = "All collections ›", AccessibleName = "Change collection filter", AutoSize = true };
        private readonly Button _previousCollection = new() { Text = "‹", AccessibleName = "Previous collection cards", AutoSize = true };
        private readonly Button _nextCollection = new() { Text = "›", AccessibleName = "Next collection cards", AutoSize = true };
        private readonly Label _collectionPageLabel = new() { AutoSize = true, ForeColor = PageInk, Margin = new Padding(4, 8, 4, 0) };
        private readonly Label _copyCount = new() { AutoSize = true, ForeColor = PageInk, Margin = new Padding(6, 8, 6, 0) };
        private readonly Button _previousHand = new() { Text = "‹", AccessibleName = "Previous hand", AutoSize = true };
        private readonly Button _nextHand = new() { Text = "›", AccessibleName = "Next hand", AutoSize = true };
        private readonly Label _handPageLabel = new() { AutoSize = true, ForeColor = PageInk, Margin = new Padding(6, 8, 6, 0) };
        private readonly W101SpellbookVariablesPanel _variables = new() { Dock = DockStyle.Fill, Visible = false };
        private readonly Panel _sideDeckPanel = new();
        private readonly Label _titleLabel = new();
        private readonly Label _vitalsLabel = new();
        private Button? _workshopButton;

        private static FlowLayoutPanel CardGrid(string name) => new()
        {
            AccessibleName = name, Dock = DockStyle.Fill, AutoScroll = true, BackColor = Color.Transparent,
            Padding = new Padding(4, 7, 4, 4)
        };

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
            BackColor = Cover;
            DoubleBuffered = true;

            BuildLayout();
        }

        private void BuildLayout()
        {
            // Title Banner
            var header = new TableLayoutPanel { Dock = DockStyle.Top, Height = 44, ColumnCount = 3, RowCount = 1 };
            header.ColumnStyles.Add(new ColumnStyle(SizeType.Absolute, 52f));
            header.ColumnStyles.Add(new ColumnStyle(SizeType.Percent, 100f));
            header.ColumnStyles.Add(new ColumnStyle(SizeType.Absolute, 52f));
            _titleLabel.Text = "MAELSTROM · DECK BUILDER";
            _titleLabel.Font = new Font(W101CardArtwork.ResolveTitleFontFamily(), 16, FontStyle.Bold);
            _titleLabel.ForeColor = Color.FromArgb(243, 225, 177); // Parchment gold
            _titleLabel.TextAlign = ContentAlignment.MiddleCenter;
            _titleLabel.Dock = DockStyle.Fill;

            // Close Button
            var closeBtn = new Button
            {
                Text = "✖",
                AccessibleName = "Close Spellbook",
                Font = new Font("Segoe UI", 12, FontStyle.Bold),
                ForeColor = Color.FromArgb(243, 225, 177),
                BackColor = Color.FromArgb(64, 25, 25),
                FlatStyle = FlatStyle.Flat,
                Size = new Size(36, 32),
                Anchor = AnchorStyles.None,
                Cursor = Cursors.Hand
            };
            closeBtn.FlatAppearance.BorderSize = 0;
            closeBtn.Click += (_, _) => CloseRequested?.Invoke();
            header.Controls.Add(_titleLabel, 1, 0);
            header.Controls.Add(closeBtn, 2, 0);

            var contentContainer = new TableLayoutPanel
            {
                Dock = DockStyle.Fill,
                ColumnCount = 2,
                RowCount = 1,
                Padding = new Padding(22, 12, 22, 16)
            };
            contentContainer.ColumnStyles.Add(new ColumnStyle(SizeType.Percent, 43f));
            contentContainer.ColumnStyles.Add(new ColumnStyle(SizeType.Percent, 57f));

            _cardDeckPanel.Dock = DockStyle.Fill;
            _cardDeckPanel.AutoScroll = true;
            _cardDeckPanel.BackColor = Color.Transparent;
            _cardDeckPanel.Padding = new Padding(10);
            _cardDeckPanel.Visible = false;
            var cardNavigation = new FlowLayoutPanel
            {
                Dock = DockStyle.Top,
                AutoSize = true,
                AutoSizeMode = AutoSizeMode.GrowAndShrink,
                WrapContents = false,
                BackColor = Color.Transparent
            };
            _deckButton.Click += (_, _) => ShowDeck();
            _handButton.Click += (_, _) => ShowHand();
            _categoryButton.Click += (_, _) => SelectNextCategory();
            _previousCollection.Click += (_, _) => ChangeCollectionPage(-1);
            _nextCollection.Click += (_, _) => ChangeCollectionPage(1);
            _previousHand.Click += (_, _) => { _handPage--; ShowHandPage(); };
            _nextHand.Click += (_, _) => { _handPage++; ShowHandPage(); };
            foreach (var button in new[] { _deckButton, _handButton, _previousHand, _nextHand, _categoryButton, _previousCollection, _nextCollection })
            {
                button.AutoSizeMode = AutoSizeMode.GrowAndShrink;
                button.FlatStyle = FlatStyle.Flat;
                button.BackColor = Color.FromArgb(46, 38, 63);
                button.ForeColor = Color.FromArgb(243, 225, 177);
                button.FlatAppearance.BorderColor = Color.FromArgb(225, 183, 91);
                button.Padding = new Padding(8, 2, 8, 2);
            }
            cardNavigation.Controls.AddRange([_deckButton, _handButton, _copyCount, _previousHand, _handPageLabel, _nextHand]);
            _cardsPane.Controls.Add(_dealtGrid);
            _cardsPane.Controls.Add(_handPane);
            _cardsPane.Controls.Add(_cardDeckPanel);
            _cardsPane.Controls.Add(cardNavigation);
            UpdateHandNavigation(0);

            _sideDeckPanel.Dock = DockStyle.Fill;
            _sideDeckPanel.BackColor = PanelBackground;
            _sideDeckPanel.Padding = new Padding(8, 0, 4, 4);

            var deckTitle = new Label
            {
                AutoSize = true,
                Margin = new Padding(0, 4, 12, 0),
                Text = "Collection",
                Font = new Font(W101CardArtwork.ResolveTitleFontFamily(), 14, FontStyle.Bold),
                ForeColor = PageInk
            };
            var categoryRow = new FlowLayoutPanel { Dock = DockStyle.Top, AutoSize = true, BackColor = Color.Transparent };
            categoryRow.Controls.AddRange([deckTitle, _categoryButton, _previousCollection, _collectionPageLabel, _nextCollection]);
            _sideDeckPanel.Controls.Add(_collectionPane);
            _sideDeckPanel.Controls.Add(categoryRow);

            _vitalsLabel.Dock = DockStyle.Bottom;
            _vitalsLabel.Height = 24;
            _vitalsLabel.Padding = new Padding(20, 0, 10, 0);
            _vitalsLabel.Font = new Font("Segoe UI", 10, FontStyle.Regular);
            _vitalsLabel.ForeColor = Color.FromArgb(243, 225, 177);
            _vitalsLabel.AutoEllipsis = true;
            _vitalsLabel.Text = "Telemetry Vitals: Syncing...";

            // Action Buttons
            var btnContainer = new FlowLayoutPanel
            {
                Dock = DockStyle.Bottom,
                Height = 40,
                FlowDirection = FlowDirection.LeftToRight,
                WrapContents = false,
                Padding = new Padding(18, 0, 0, 0),
                BackColor = Cover
            };

            Button ActionButton(string text, Color bg, Action click)
            {
                var b = new Button
                {
                    Text = text,
                    AutoSize = true,
                    AutoSizeMode = AutoSizeMode.GrowAndShrink,
                    Padding = new Padding(8, 2, 8, 2),
                    BackColor = bg,
                    ForeColor = Color.FromArgb(243, 225, 177),
                    FlatStyle = FlatStyle.Flat,
                    Font = new Font("Segoe UI", 10, FontStyle.Bold),
                    Cursor = Cursors.Hand,
                    Margin = new Padding(0, 3, 6, 3)
                };
                b.FlatAppearance.BorderColor = Color.FromArgb(225, 183, 91);
                b.Click += (_, _) => click();
                return b;
            }

            btnContainer.Controls.Add(ActionButton("▶  Play deck", Color.FromArgb(30, 60, 35), () => _ = SendAsync("play")));
            btnContainer.Controls.Add(ActionButton("⏸  Pause after card", Color.FromArgb(65, 50, 25), () => _ = SendAsync("pause")));
            btnContainer.Controls.Add(ActionButton("■  Stop", Color.FromArgb(66, 31, 36), () => _ = SendAsync("stop")));
            _workshopButton = ActionButton("Card Workshop", Color.FromArgb(46, 38, 63), () => _ = OpenWorkshopAsync());
            _workshopButton.Enabled = false;
            btnContainer.Controls.Add(_workshopButton);
            var variablesButton = ActionButton("Variables", Color.FromArgb(46, 38, 63), ToggleVariables);
            variablesButton.Click += (_, _) => variablesButton.Text = _showVariables ? "Cards" : "Variables";
            btnContainer.Controls.Add(variablesButton);
            var deckPane = new Panel { Dock = DockStyle.Fill, BackColor = Color.Transparent };
            deckPane.Controls.Add(_cardsPane);
            deckPane.Controls.Add(_variables);
            contentContainer.Controls.Add(deckPane, 0, 0);
            contentContainer.Controls.Add(_sideDeckPanel, 1, 0);

            Controls.Add(contentContainer);
            Controls.Add(_vitalsLabel);
            Controls.Add(btnContainer);
            Controls.Add(header);
        }

        private void ToggleVariables()
        {
            if (!_focused() || _snapshot is not { } snapshot) return;
            _showVariables = !_showVariables;
            _cardsPane.Visible = !_showVariables;
            _variables.Visible = _showVariables;
            if (_showVariables) _variables.Display(snapshot);
        }

        internal static bool CanOpenWorkshop(W101DeckbookState data, W101DeckbookTarget target, bool focused) =>
            focused && data.Target == target && data.AuthoringReady;

        internal void ShowHand() => ShowPage(DeckPage.Hand);
        internal void ShowDeck() => ShowPage(DeckPage.Deck);

        private void ShowPage(DeckPage page)
        {
            _page = page;
            _dealtGrid.Visible = page == DeckPage.Deck;
            _cardDeckPanel.Visible = page == DeckPage.Editor;
            _handPane.Visible = page == DeckPage.Hand;
            _copyCount.Visible = page == DeckPage.Deck;
            ShowHandPage();
        }

        internal static JobCardSpec[] HandCards(W101DeckbookState data) => data.State.Deck.Cards
            .Where(card => card.InDeck && data.Catalog.Any(routine => routine.Id == card.RoutineId))
            .OrderBy(card => card.Priority).ToArray();

        private void ShowHandPage()
        {
            foreach (Control content in _handPane.Controls.Cast<Control>().ToArray()) content.Dispose();
            if (_page != DeckPage.Hand || _snapshot is not { } snapshot) { UpdateHandNavigation(0); return; }
            var cards = HandCards(snapshot);
            var pages = (cards.Length + HandPageSize - 1) / HandPageSize;
            _handPage = Math.Clamp(_handPage, 0, Math.Max(0, pages - 1));
            UpdateHandNavigation(pages);
            if (pages == 0)
            {
                _handPane.Controls.Add(new Label { Text = "Deal a routine from the collection to fill your hand.",
                    Dock = DockStyle.Fill, TextAlign = ContentAlignment.MiddleCenter, ForeColor = PageInk });
                return;
            }
            var hand = new MaelstromSelectionHand(cards.Skip(_handPage * HandPageSize).Take(HandPageSize).ToArray(),
                snapshot.State.Deck.GameId, _connection.DataRoot, snapshot.Catalog, ShowCardSettings)
            { Dock = DockStyle.Fill, AccessibleName = "Dealt hand" };
            _handPane.Controls.Add(hand);
        }

        private void UpdateHandNavigation(int pages)
        {
            var paged = pages > 1 && _page == DeckPage.Hand;
            _previousHand.Visible = _nextHand.Visible = _handPageLabel.Visible = paged;
            _previousHand.Enabled = paged && _handPage > 0;
            _nextHand.Enabled = paged && _handPage + 1 < pages;
            _handPageLabel.Text = paged ? $"{_handPage + 1}/{pages}" : string.Empty;
        }

        private void ShowCardSettings(JobCardSpec card)
        {
            if (!_focused() || _sending || _snapshot is not { } snapshot || !_views.TryGetValue(card.Id, out var view)) return;
            if (!CanOpenWorkshop(snapshot, _target, focused: true))
            {
                _vitalsLabel.Text = "Pause or stop the deck and let the active work finish before editing.";
                return;
            }
            ShowPage(DeckPage.Editor);
            _cardDeckPanel.ScrollControlIntoView(view);
            if (!view.ShowingBack) view.PreviewFlip();
        }

        private void SelectNextCategory()
        {
            if (_snapshot is not { } snapshot) return;
            var categories = snapshot.Catalog.Select(info => info.Collection).Distinct(StringComparer.Ordinal).Order(StringComparer.Ordinal).ToArray();
            var next = Array.IndexOf(categories, _category) + 1;
            _category = next < categories.Length ? categories[next] : null;
            _categoryButton.Text = $"{_category ?? "All collections"} ›";
            _collectionPage = 0;
            ShowCollectionPage(snapshot);
        }

        private void ChangeCollectionPage(int delta)
        {
            if (_snapshot is not { } snapshot) return;
            _collectionPage += delta;
            ShowCollectionPage(snapshot);
        }

        private void ShowGrids(W101DeckbookState snapshot)
        {
            var cards = HandCards(snapshot);
            var catalog = snapshot.Catalog.ToDictionary(info => info.Id, StringComparer.Ordinal);
            _copyCount.Text = $"{cards.Sum(card => card.Runs)} copies";
            FillGrid(_dealtGrid, cards.Select(card => CreateDealtTile(card, catalog[card.RoutineId])));
            ShowCollectionPage(snapshot);
        }

        private void ShowCollectionPage(W101DeckbookState snapshot)
        {
            foreach (Control content in _collectionPane.Controls.Cast<Control>().ToArray()) content.Dispose();
            var saved = snapshot.State.Deck.Cards.ToLookup(card => card.RoutineId, StringComparer.Ordinal);
            var routines = snapshot.Catalog.Where(info => (info.GameId == "*" || info.GameId == snapshot.State.Deck.GameId) &&
                (_category is null || info.Collection == _category));
            var cards = routines.OrderBy(info => info.Title, StringComparer.OrdinalIgnoreCase).SelectMany(info =>
                saved.Contains(info.Id) ? saved[info.Id] : [JobDeckRoutines.NewCard(info)]).ToArray();
            var pages = (cards.Length + HandPageSize - 1) / HandPageSize;
            _collectionPage = Math.Clamp(_collectionPage, 0, Math.Max(0, pages - 1));
            _previousCollection.Visible = _nextCollection.Visible = _collectionPageLabel.Visible = pages > 1;
            _previousCollection.Enabled = _collectionPage > 0;
            _nextCollection.Enabled = _collectionPage + 1 < pages;
            _collectionPageLabel.Text = $"{_collectionPage + 1}/{pages}";
            if (pages == 0)
            {
                _collectionPane.Controls.Add(new Label { Text = "No routines in this collection.",
                    Dock = DockStyle.Fill, TextAlign = ContentAlignment.MiddleCenter, ForeColor = PageInk });
                return;
            }
            var catalog = snapshot.Catalog.ToDictionary(info => info.Id, StringComparer.Ordinal);
            var hand = new MaelstromSelectionHand(cards.Skip(_collectionPage * HandPageSize).Take(HandPageSize).ToArray(),
                snapshot.State.Deck.GameId, _connection.DataRoot, snapshot.Catalog,
                card => _ = ConfigureCollectionCardAsync(card),
                card => _ = ChangeCopiesAsync(card, catalog[card.RoutineId], add: true))
            { Dock = DockStyle.Fill, AccessibleName = "Available cards" };
            _collectionPane.Controls.Add(hand);
        }

        private async Task ConfigureCollectionCardAsync(JobCardSpec card)
        {
            if (_snapshot is not { } snapshot || !CanOpenWorkshop(snapshot, _target, _focused()) || _sending) return;
            if (!snapshot.State.Deck.Cards.Any(saved => saved.Id == card.Id))
                await SendAsync("deal", card with { InDeck = false }, snapshot.State.Revision);
            ShowCardSettings(card);
        }

        private static void FillGrid(FlowLayoutPanel grid, IEnumerable<Control> tiles)
        {
            grid.SuspendLayout();
            var scroll = grid.AutoScrollPosition;
            try
            {
                foreach (Control tile in grid.Controls.Cast<Control>().ToArray()) tile.Dispose();
                grid.Controls.AddRange(tiles.ToArray());
            }
            finally { grid.ResumeLayout(); }
            grid.AutoScrollPosition = new(Math.Abs(scroll.X), Math.Abs(scroll.Y));
        }

        private Control CreateDealtTile(JobCardSpec card, JobRoutineInfo info)
        {
            var tile = new Panel { Size = new(118, 110), Margin = new Padding(3) };
            var thumbnail = new Bitmap(68, 38);
            using (var artwork = W101CardArtwork.LoadCardIllustration(card.RoutineId, card.ArtworkId, _connection.DataRoot))
            using (var graphics = Graphics.FromImage(thumbnail))
            {
                var bounds = new RectangleF(0, 0, thumbnail.Width, thumbnail.Height);
                if (artwork is null) W101CardArtwork.DrawDefaultCardArtwork(graphics, bounds);
                else W101CardArtwork.DrawIllustration(graphics, bounds, artwork);
            }
            var title = W101CardArtwork.DisplayTitle(card);
            Button TileButton(string text, DockStyle dock) => new()
            {
                Dock = dock, Text = text, AccessibleName = $"Remove a copy of {title}",
                Font = Font, BackColor = Color.FromArgb(38, 35, 58), ForeColor = Color.FromArgb(249, 232, 190), FlatStyle = FlatStyle.Flat,
                Margin = Padding.Empty, Cursor = Cursors.Hand
            };
            var face = TileButton(title, DockStyle.Fill);
            face.Image = thumbnail;
            face.TextImageRelation = TextImageRelation.ImageAboveText;
            face.ImageAlign = face.TextAlign = ContentAlignment.MiddleCenter;
            face.FlatAppearance.BorderColor = Color.FromArgb(179, 135, 73);
            face.Disposed += (_, _) => thumbnail.Dispose();
            face.Click += (_, _) => _ = ChangeCopiesAsync(card, info, add: false);
            var footer = new Panel { Dock = DockStyle.Bottom, Height = 22 };
            var countButton = TileButton($"− ×{card.Runs}", DockStyle.Fill);
            countButton.FlatAppearance.BorderColor = Color.FromArgb(179, 135, 73);
            countButton.Click += (_, _) => _ = ChangeCopiesAsync(card, info, add: false);
            footer.Controls.Add(countButton);
            tile.Controls.Add(face);
            var gear = new Button { Text = "⚙", AccessibleName = $"Settings for {title}", Dock = DockStyle.Right, Width = 25,
                FlatStyle = FlatStyle.Flat, BackColor = Color.FromArgb(49, 37, 53),
                ForeColor = Color.FromArgb(243, 225, 177), Margin = Padding.Empty };
            gear.Click += (_, _) => ShowCardSettings(card);
            footer.Controls.Add(gear);
            tile.Controls.Add(footer);
            return tile;
        }

        internal static JobCardSpec? ChangeCopy(JobCardSpec card, JobRoutineInfo info, bool add)
        {
            if (!add && card.InDeck)
                return card.Runs == 1 ? card with { InDeck = false } : card with { Runs = card.Runs - 1 };
            if (!add || card.InDeck && card.Runs >= 100) return null;
            if (card.InDeck) return card with { Runs = card.Runs + 1, AttemptLimit = Math.Max(card.AttemptLimit, card.Runs + 1) };
            if (info.Options.Any(option => option.Required && string.IsNullOrWhiteSpace(card.Settings?.GetValueOrDefault(option.Name))))
                return card;
            return card with { InDeck = true, Runs = 1 };
        }

        private async Task ChangeCopiesAsync(JobCardSpec row, JobRoutineInfo info, bool add)
        {
            if (_snapshot is not { } snapshot || !CanOpenWorkshop(snapshot, _target, _focused()) || _sending) return;
            var saved = snapshot.State.Deck.Cards.FirstOrDefault(card => card.Id == row.Id);
            var updated = ChangeCopy(saved ?? row, info, add);
            if (updated is null) return;
            if (saved is null || updated != saved)
                await SendAsync("deal", updated, snapshot.State.Revision);
            if (add && !updated.InDeck) ShowCardSettings(updated);
        }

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

        internal void Display(W101DeckbookState data)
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
            _vitalsLabel.Text = string.Join("  ·  ", new[] { state.Status, active,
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
                            () => { }, definitions, prototypeMode: false, dataRoot: _connection.DataRoot);
                        _views.Add(card.Id, view);
                        _cardDeckPanel.Controls.Add(view);
                    }
                    _displayedRevision = revision;
                    ShowGrids(data);
                    if (_page == DeckPage.Editor) ShowDeck();
                    else ShowHandPage();
                }
                finally { _cardDeckPanel.ResumeLayout(); }
            }
            else if (_page == DeckPage.Hand && _handPane.Controls.Count == 0) ShowHandPage();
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
