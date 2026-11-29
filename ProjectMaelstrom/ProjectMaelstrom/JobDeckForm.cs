using System.Drawing.Drawing2D;
using System.Text.Json;
using ProjectMaelstrom.Utilities;

namespace ProjectMaelstrom;

/// <summary>The collection is a binder; only dealt cards enter the routine deck.
/// Fronts show intent/readiness. Backs edit the same persisted scheduler contracts.</summary>
internal sealed class JobDeckForm : Form
{
    private readonly JobDeckHost _host;
    private readonly FlowLayoutPanel _cards = new() { Dock = DockStyle.Fill, AutoScroll = true, Padding = new Padding(20), BackColor = Color.FromArgb(22, 17, 38) };
    private readonly CardChoiceButton _collection = new() { Width = 170 };
    private readonly Label _status = new() { AutoSize = true, MaximumSize = new Size(1000, 0), Padding = new Padding(12) };
    private readonly Label _count = new() { AutoSize = true, Padding = new Padding(8) };
    private readonly CheckBox _onlyDeck = new() { Text = "Routine Deck only", AutoSize = true, Padding = new Padding(8) };
    private readonly System.Windows.Forms.Timer _refresh = new() { Interval = 1000 };
    private long _revision = -1;
    private bool _closing;
    private bool _safeToClose;
    private readonly CancellationTokenSource _deckbookLifetime = new();
    private bool _deckbookOpen;
    internal JobDeckForm(JobDeckHost host)
    {
        _host = host; Text = "Maelstrom · Wizard101 · Deck Builder"; Font = new Font("Segoe UI", 10);
        Size = new Size(1210, 820); MinimumSize = new Size(800, 650); AutoScaleMode = AutoScaleMode.Dpi;
        BackColor = Color.FromArgb(22, 17, 38); ForeColor = Color.FromArgb(239, 222, 181);
        var header = new Label { Text = "MAELSTROM  /  WIZARD101\nYour collection. Your routine.", Dock = DockStyle.Top, Height = 100,
            Padding = new Padding(24, 16, 10, 6), Font = new Font("Georgia", 22, FontStyle.Bold), ForeColor = Color.FromArgb(232, 195, 109) };
        var toolbar = new FlowLayoutPanel { Dock = DockStyle.Top, AutoSize = true, AutoSizeMode = AutoSizeMode.GrowAndShrink, Padding = new Padding(18, 6, 10, 6), WrapContents = true };
        _collection.BackColor = Color.FromArgb(245, 231, 197); _collection.ForeColor = Color.FromArgb(35, 27, 30); _collection.FlatStyle = FlatStyle.Flat;
        _collection.Items.AddRange(new object[] { "All collections" }.Concat(host.Deck.Catalog.Select(c => c.Collection).Distinct().Cast<object>()).ToArray());
        _collection.SelectedIndex = 0; toolbar.Controls.Add(_collection); toolbar.Controls.Add(_onlyDeck);
        Button AddButton(string title, Action action)
        {
            var button = new Button { Text = title, AutoSize = true, FlatStyle = FlatStyle.Flat, Padding = new Padding(6), BackColor = Color.FromArgb(53, 38, 75) };
            button.Click += (_, _) => Attempt(action); toolbar.Controls.Add(button); return button;
        }
        AddButton("Play one", () => Run(false)); AddButton("Play deck", () => Run(true));
        AddButton("Pause", () => ShowResult(_host.Handle(Request("pause"))));
        AddButton("Stop", () => ShowResult(_host.Handle(Request("stop"))));
        AddButton("New run", () =>
        {
            if (MessageBox.Show(this, "Reset this deck's consumed copies and attempt counters for a new bounded run? Saved operation reports will remain.",
                "New run", MessageBoxButtons.OKCancel) == DialogResult.OK)
                ShowResult(_host.Handle(Request("reset", new { revision = _host.Deck.State.Revision })));
        });
        AddButton("Deck limits", EditLimits); AddButton("Connect W101", Connect);
        AddButton("Open Deckbook", () => _ = OpenDeckbookAsync());
        AddButton("Request Wizard101 focus", RequestWizardFocus);
        AddButton("Observe once", () => ShowResult(_host.Handle(Request("observe"))));
        AddButton("New", AddCard); AddButton("Load card", ImportCard); AddButton("Export", Export); AddButton("Import", Import);
        AddButton("Workshop", () => { using var editor = new CardPrototypeForm(_host.DataRoot, _host.Deck.State.Deck.GameId); editor.ShowDialog(this); });
        AddButton("Wizard profile", () => { using var builder = new WizardBuildForm(_host.DataRoot); builder.ShowDialog(this); });
        toolbar.Controls.Add(_count);
        var footer = new Panel { Dock = DockStyle.Bottom, Height = 84 }; footer.Controls.Add(_status);
        Controls.Add(_cards); Controls.Add(footer); Controls.Add(toolbar); Controls.Add(header);
        _collection.SelectedIndexChanged += (_, _) => Reload(); _onlyDeck.CheckedChanged += (_, _) => Reload();
        _refresh.Tick += (_, _) => RefreshState(); _refresh.Start(); Reload();
        FormClosing += async (_, e) =>
        {
            if (_safeToClose) return;
            e.Cancel = true;
            if (_closing) return;
            _closing = true;
            try { await _host.StopAndDrainAsync(); _safeToClose = true; Close(); }
            catch (Exception ex) { _closing = false; _status.Text = "Cleanup needs attention: " + ex.Message; }
        };
        FormClosed += (_, _) =>
        {
            _refresh.Stop(); _refresh.Dispose();
            _deckbookLifetime.Cancel();
            _deckbookLifetime.Dispose();
        };
    }
    private async Task OpenDeckbookAsync()
    {
        if (_deckbookOpen) return;
        _deckbookOpen = true;
        var token = _deckbookLifetime.Token;
        try
        {
            var connection = new W101DeckbookConnection(_host.DataRoot);
            var deck = await connection.ReadAsync(token);
            if (deck.Target is not { } target || GameWindows.Read((nint)target.Handle) is not { } window ||
                !target.Matches(window))
                throw new InvalidOperationException("Connect Wizard101 in this deck before opening Deckbook.");
            await using var book = await W101DeckbookOverlay.StartAsync(window, connection, token);
            if (!IsDisposed) _status.Text = "Switch to Wizard101 and click the Deckbook token.";
            await book.Completion.WaitAsync(token);
        }
        catch (OperationCanceledException) when (token.IsCancellationRequested) { }
        catch (Exception ex) when (ex is IOException or InvalidOperationException or TimeoutException or System.ComponentModel.Win32Exception)
        {
            if (!IsDisposed) _status.Text = ex.Message;
        }
        finally { _deckbookOpen = false; }
    }
    private static JobDeckRequest Request(string command, object? arguments = null) =>
        new(command, JsonSerializer.SerializeToElement(arguments ?? new { }, JobDeckRules.Json), Guid.NewGuid().ToString("N"));
    private void RequestWizardFocus()
    {
        var snapshot = _host.Handle(Request("deckbook"));
        if (!snapshot.Ok || snapshot.Result is not W101DeckbookState { Target: { } target })
            throw new InvalidOperationException("Connect Wizard101 in this deck first.");
        var reply = _host.Handle(Request("request-focus", new { target }));
        if (!reply.Ok) throw new InvalidOperationException(reply.Error);
        var status = JsonSerializer.SerializeToElement(reply.Result, JobDeckRules.Json).GetProperty("status").GetString();
        _status.Text = status switch
        {
            "foreground-verified" => "Wizard101 is in front.",
            "foreground-requested" => "Windows accepted the focus request. Waiting for Wizard101 to come forward.",
            "foreground-refused" => "Windows declined the focus request. You can still switch to the game manually.",
            _ => "The connected Wizard101 window changed. Reconnect it in this deck."
        };
    }
    private void Run(bool continuous) => ShowResult(_host.Handle(Request(continuous ? "start" : "step")));
    private void ShowResult(JobDeckReply result)
    {
        if (!result.Ok) throw new InvalidOperationException(result.Error);
        RefreshState();
    }
    private void Attempt(Action action)
    {
        try { action(); }
        catch (Exception ex) { _status.Text = ex.Message; MessageBox.Show(this, ex.Message, "Maelstrom deck", MessageBoxButtons.OK, MessageBoxIcon.Information); }
    }
    private void Reload()
    {
        var state = _host.Deck.State; _revision = state.Revision;
        _cards.SuspendLayout();
        foreach (Control control in _cards.Controls.Cast<Control>().ToArray()) control.Dispose();
        _cards.Controls.Clear();
        foreach (var card in state.Deck.Cards.OrderBy(c => c.Priority))
        {
            var info = _host.Deck.Catalog.Single(c => c.Id == card.RoutineId);
            if (_onlyDeck.Checked && !card.InDeck || _collection.SelectedIndex > 0 && info.Collection != _collection.SelectedItem?.ToString()) continue;
            var view = new JobCardView(card, info, updated => Attempt(() => SaveCard(updated)), () => Attempt(() => Duplicate(card)),
                _host.Deck.FactDefinitions[card.RoutineId], dataRoot: _host.DataRoot);
            _cards.Controls.Add(view);
        }
        _cards.ResumeLayout(); RefreshState();
    }
    private void SaveCard(JobCardSpec card)
    {
        var state = _host.Deck.State;
        _host.Deck.Replace(state.Deck with { Cards = state.Deck.Cards.Select(c => c.Id == card.Id ? card : c).ToArray() }, _revision);
        Reload();
    }
    private void Duplicate(JobCardSpec card)
    {
        var state = _host.Deck.State;
        var copy = JobDeckRules.Copy(card) with { Id = Guid.NewGuid().ToString("N"), Title = card.Title + " copy", InDeck = false };
        _host.Deck.Replace(state.Deck with { Cards = [.. state.Deck.Cards, copy] }, _revision); Reload();
    }
    private void AddCard()
    {
        var state = _host.Deck.State;
        var choices = _host.Deck.Catalog.Where(c => c.GameId == "*" || c.GameId == state.Deck.GameId).ToArray();
        using var dialog = new Form { Text = "Add a card to your collection", Width = 650, Height = 230,
            StartPosition = FormStartPosition.CenterParent, MinimizeBox = false, MaximizeBox = false };
        var flow = new FlowLayoutPanel { Dock = DockStyle.Fill, Padding = new Padding(16), FlowDirection = FlowDirection.TopDown };
        var picker = new ComboBox { DropDownStyle = ComboBoxStyle.DropDownList, Width = 590 };
        picker.Items.AddRange(choices.Select(c => (object)$"{c.Collection} · {c.Title} — {c.Qualification}").ToArray());
        if (choices.Length > 0) picker.SelectedIndex = 0;
        flow.Controls.Add(picker);
        flow.Controls.Add(new Label { Text = "New cards are undealt. Configure the card before adding it to your Routine Deck.", AutoSize = true });
        flow.Controls.Add(new Button { Text = "Add to collection", AutoSize = true, DialogResult = DialogResult.OK, Enabled = choices.Length > 0 });
        dialog.Controls.Add(flow); WorkspaceTheme.Apply(dialog);
        if (dialog.ShowDialog(this) != DialogResult.OK || picker.SelectedIndex < 0) return;
        var card = JobDeckRoutines.NewCard(choices[picker.SelectedIndex]);
        _host.Deck.Replace(state.Deck with { Cards = [.. state.Deck.Cards, card] }, state.Revision);
        _onlyDeck.Checked = false; _collection.SelectedIndex = 0; Reload();
    }
    private void RefreshState()
    {
        if (IsDisposed) return;
        var state = _host.Deck.State;
        if (state.Revision != _revision) { Reload(); return; }
        var eligibility = _host.Deck.Preview().ToDictionary(c => c.CardId);
        foreach (var card in _cards.Controls.OfType<JobCardView>())
            card.SetStatus(state.Progress.GetValueOrDefault(card.CardId, new()), eligibility[card.CardId]);
        _count.Text = $"{state.Deck.Cards.Count(c => c.InDeck)} dealt / {state.Deck.Cards.Length} collected";
        _status.Text = $"{state.Status} · {state.Progress.Values.Sum(p => p.Completed)} verified completions · {state.Progress.Values.Sum(p => p.Attempts)}/{state.Deck.AttemptLimit} attempts · {state.Deck.DurationSeconds / 60.0:0.#} min limit\n" +
            (state.Error ?? "Flip a card to configure it. Undealt cards stay in your collection. Missing facts wait; they are never guessed.");
    }
    private void EditLimits()
    {
        var state = _host.Deck.State;
        using var dialog = new Form { Text = "Routine Deck limits", Size = new Size(440, 280), StartPosition = FormStartPosition.CenterParent, FormBorderStyle = FormBorderStyle.FixedDialog };
        var flow = new FlowLayoutPanel { Dock = DockStyle.Fill, FlowDirection = FlowDirection.TopDown, Padding = new Padding(18), WrapContents = false };
        var name = new TextBox { Text = state.Deck.Name, Width = 360 };
        var attempts = new NumericUpDown { Minimum = 0, Maximum = 100000, Value = Math.Clamp(state.Deck.AttemptLimit, 0, 100000) };
        var seconds = new NumericUpDown { Minimum = 0, Maximum = 86400, Value = Math.Clamp(state.Deck.DurationSeconds, 0, 86400) };
        flow.Controls.Add(new Label { Text = "Deck name", AutoSize = true }); flow.Controls.Add(name);
        flow.Controls.Add(new Label { Text = "Total attempts / time limit in seconds", AutoSize = true }); flow.Controls.Add(attempts); flow.Controls.Add(seconds);
        var save = new Button { Text = "Save", DialogResult = DialogResult.OK }; flow.Controls.Add(save); dialog.Controls.Add(flow); WorkspaceTheme.Apply(dialog);
        if (dialog.ShowDialog(this) == DialogResult.OK)
            _host.Deck.Replace(state.Deck with { Name = name.Text, AttemptLimit = (int)attempts.Value, DurationSeconds = (int)seconds.Value }, state.Revision);
        RefreshState();
    }
    private void Export()
    {
        using var dialog = new SaveFileDialog { Filter = "Maelstrom deck (*.json)|*.json", FileName = "routine-deck.json" };
        if (dialog.ShowDialog(this) == DialogResult.OK) File.WriteAllText(dialog.FileName, JsonSerializer.Serialize(_host.Deck.State.Deck, JobDeckRules.Json));
    }
    private void Import()
    {
        using var dialog = new OpenFileDialog { Filter = "Maelstrom deck (*.json)|*.json" };
        if (dialog.ShowDialog(this) != DialogResult.OK) return;
        var deck = JsonSerializer.Deserialize<JobDeckDocument>(GameExperiments.BoundedBytes(dialog.FileName, 65536), JobDeckRules.Json) ?? throw new InvalidDataException("Empty deck.");
        _host.Deck.Replace(deck, _host.Deck.State.Revision); Reload();
    }
    private void ImportCard()
    {
        using var file = new OpenFileDialog { Filter = "Maelstrom card (*.json)|*.json" };
        if (file.ShowDialog(this) != DialogResult.OK) return;
        var card = JsonSerializer.Deserialize<JobCardSpec>(GameExperiments.BoundedBytes(file.FileName, 65536), JobDeckRules.Json)
            ?? throw new InvalidDataException("Missing card.");
        var state = _host.Deck.State;
        card = card with { Id = Guid.NewGuid().ToString("N"), InDeck = false };
        _host.Deck.Replace(state.Deck with { Cards = [.. state.Deck.Cards, card] }, state.Revision);
        Reload();
    }
    private void Connect()
    {
        using var dialog = new Form { Text = "Connect Wizard101 · optional client reader", Size = new Size(690, 380), StartPosition = FormStartPosition.CenterParent };
        var flow = new FlowLayoutPanel { Dock = DockStyle.Fill, FlowDirection = FlowDirection.TopDown, Padding = new Padding(20), WrapContents = false };
        var windows = GameWindows.List().Where(w => w.ProcessName == "WizardGraphicalClient").ToArray();
        var choice = new ComboBox { DropDownStyle = ComboBoxStyle.DropDownList, Width = 610 }; choice.Items.AddRange(windows.Cast<object>().ToArray()); if (windows.Length > 0) choice.SelectedIndex = 0;
        var path = new TextBox { Width = 610, PlaceholderText = "Maelstrom source workspace containing the reviewed optional adapter" };
        var observe = new CheckBox { Text = "Enable reviewed client observation and UI-tree reader", AutoSize = true };
        var actions = new CheckBox { Text = "Also allow my selected conversation cards to advance dialogue", AutoSize = true };
        var travel = new CheckBox { Text = "Also allow my configured Travel cards to select worlds and return Home", AutoSize = true };
        flow.Controls.Add(choice); flow.Controls.Add(path); flow.Controls.Add(observe); flow.Controls.Add(actions); flow.Controls.Add(travel);
        flow.Controls.Add(new Label { Text = "Connection alone sends no inputs. Observe once collects a bounded reading.\nUnobserved resources remain unknown. No networking or arbitrary client commands.", AutoSize = true });
        flow.Controls.Add(new Button { Text = "Connect", AutoSize = true, DialogResult = DialogResult.OK }); dialog.Controls.Add(flow); WorkspaceTheme.Apply(dialog);
        if (dialog.ShowDialog(this) != DialogResult.OK) return;
        if (choice.SelectedItem is not GameWindow window) throw new InvalidOperationException("Choose a current Wizard101 window.");
        ShowResult(_host.Handle(Request("connect", new { handle = window.Handle.ToInt64(), processId = window.ProcessId, startedUtcTicks = window.StartedUtcTicks,
            workspace = path.Text, enableClientObservation = observe.Checked, enableUiTree = observe.Checked, enableQuestActions = actions.Checked, enableTravelActions = travel.Checked })));
    }
}

internal sealed class JobCardView : UserControl
{
    private readonly JobCardSpec _card;
    private readonly JobRoutineInfo _info;
    private readonly IReadOnlyList<JobFactDefinition> _factDefinitions;
    private readonly Action<JobCardSpec> _save;
    private readonly Action _duplicate;
    private readonly bool _prototypeMode;
    private readonly string? _dataRoot;
    private readonly Lazy<Bitmap?> _illustration;
    private readonly string _requirements;
    private readonly Panel _back = new() { Dock = DockStyle.Fill, AutoScroll = true, BackColor = Color.FromArgb(45, 31, 64), Padding = new Padding(12) };
    private readonly System.Windows.Forms.Timer _flip = new() { Interval = 16 };
    private readonly ToolTip _tip = new() { AutoPopDelay = 15000 };
    private readonly Dictionary<string, Control> _options = [];
    private JobCardProgress _progress = new();
    private JobEligibility? _eligibility;
    private bool _showBack;
    private bool _gearHovered;
    private int _frame;
    private TextBox _title = null!, _include = null!, _exclude = null!, _fact = null!, _conditions = null!;
    private JobCondition[] _editedConditions = [];
    private NumericUpDown _copies = null!, _attempts = null!, _priority = null!, _cooldown = null!;
    internal string CardId => _card.Id;
    internal string RoutineId => _info.Id;
    internal bool ShowingBack => _showBack && !_flip.Enabled;
    internal void PreviewFlip() => Flip();
    internal JobCardView(JobCardSpec card, JobRoutineInfo info, Action<JobCardSpec> save, Action duplicate,
        IReadOnlyList<JobFactDefinition>? factDefinitions = null, bool prototypeMode = false, string? dataRoot = null)
    {
        _card = card; _info = info; _save = save; _duplicate = duplicate; _prototypeMode = prototypeMode;
        _dataRoot = dataRoot;
        _illustration = new(() => W101CardArtwork.LoadCardIllustration(info.Id, card.ArtworkId, _dataRoot));
        _requirements = W101CardArtwork.RequirementSummary(card, info);
        _factDefinitions = factDefinitions ?? JobFactCatalog.All;
        Size = new Size(330, 540); Margin = new Padding(10, 8, 10, 12); DoubleBuffered = true;
        AccessibleName = W101CardArtwork.DisplayTitle(card); AccessibleDescription = info.Description; TabStop = true;
        _editedConditions = JobDeckRules.Copy(card.Conditions ?? []);
        Cursor = Cursors.Hand; BuildBack(); _back.Visible = false; Controls.Add(_back);
        _flip.Tick += (_, _) =>
        {
            if (++_frame >= 12) { _flip.Stop(); _showBack = !_showBack; _back.Visible = _showBack; _frame = 0; }
            Invalidate();
        };
        MouseClick += (_, e) =>
        {
            if (_showBack || _flip.Enabled) return;
            if (!_prototypeMode && _progress.Status == "Running")
            {
                MessageBox.Show(this, "Maelstrom is actively running in player-emulation mode. Pause or stop the run before modifying routine cards or settings.", "Run Mode Active", MessageBoxButtons.OK, MessageBoxIcon.Information);
                return;
            }
            if (!_prototypeMode && e.Y > Height - 53) _save(_card with { InDeck = !_card.InDeck }); else Flip();
        };
        MouseMove += (_, e) =>
        {
            if (_showBack || _flip.Enabled) return;
            var gearBounds = new Rectangle(Width - 46, 8, 38, 38);
            var hovered = gearBounds.Contains(e.Location);
            if (_gearHovered != hovered)
            {
                _gearHovered = hovered;
                Invalidate(gearBounds);
            }
        };
        MouseLeave += (_, _) =>
        {
            if (_gearHovered)
            {
                _gearHovered = false;
                Invalidate(new Rectangle(Width - 46, 8, 38, 38));
            }
        };
        KeyDown += (_, e) => { if (e.KeyCode is Keys.Enter or Keys.Space) { Flip(); e.Handled = true; } };
    }
    internal void SetStatus(JobCardProgress progress, JobEligibility eligibility)
    {
        if (_progress == progress && _eligibility == eligibility) return;
        _progress = progress; _eligibility = eligibility;
        AccessibleDescription = _info.Description + " " + eligibility.Reason;
        _tip.SetToolTip(this, _info.Description + Environment.NewLine + eligibility.Reason + (progress.Reason == null ? "" : Environment.NewLine + progress.Reason));
        Invalidate();
    }
    private void Flip() { if (_flip.Enabled) return; _back.Visible = false; _frame = 0; _flip.Start(); }
    private void BuildBack()
    {
        var flow = new FlowLayoutPanel { AutoSize = true, FlowDirection = FlowDirection.TopDown, WrapContents = false, Width = 292, ForeColor = Color.FromArgb(241, 226, 189) };
        void Label(string text) => flow.Controls.Add(new Label { Text = text, AutoSize = true, MaximumSize = new Size(286, 0) });
        TextBox Text(string text) { var box = new TextBox { Width = 286, Text = text }; flow.Controls.Add(box); return box; }
        NumericUpDown Number(string label, int value, int min, int max)
        { Label(label); var box = new NumericUpDown { Width = 100, Minimum = min, Maximum = max, Value = value }; flow.Controls.Add(box); return box; }
        var ladderPanel = new Panel
        {
            Width = 286,
            Height = 110,
            BackColor = Color.FromArgb(24, 28, 36),
            Margin = new Padding(0, 4, 0, 8)
        };
        ladderPanel.Paint += (_, pe) =>
        {
            var energized = _eligibility?.Ready == true;
            W101CardArtwork.DrawLadderLogicDiagram(pe.Graphics, ladderPanel.ClientRectangle, _editedConditions, _info.Title, energized);
        };
        flow.Controls.Add(new Label { Text = "STUDIO 5000 · LADDER LOGIC", Font = new Font("Segoe UI", 9, FontStyle.Bold), AutoSize = true, ForeColor = Color.FromArgb(0, 180, 240) });
        flow.Controls.Add(ladderPanel);

        Label("SETTINGS"); _title = Text(_card.Title);
        var artworkId = _card.ArtworkId;
        string? selectedArtwork = null;
        if (_dataRoot is not null)
        {
            var artStatus = new Label { Text = artworkId is null ? "Artwork · default" : "Artwork · custom", AutoSize = true };
            var chooseArt = new Button { Text = "Choose artwork…", AutoSize = true };
            chooseArt.Click += (_, _) =>
            {
                using var picker = new OpenFileDialog { Filter = "Images (*.png;*.jpg;*.jpeg)|*.png;*.jpg;*.jpeg" };
                if (picker.ShowDialog(this) != DialogResult.OK) return;
                selectedArtwork = picker.FileName;
                artStatus.Text = "Artwork · ready to apply";
            };
            var defaultArt = new Button { Text = "Use default artwork", AutoSize = true };
            defaultArt.Click += (_, _) => { artworkId = null; selectedArtwork = null; artStatus.Text = "Artwork · default"; };
            flow.Controls.Add(artStatus);
            flow.Controls.Add(chooseArt);
            flow.Controls.Add(defaultArt);
        }
        _copies = Number("Copies to complete", _card.Runs, 1, 100); _attempts = Number("Maximum attempts", _card.AttemptLimit, 1, 100);
        _priority = Number("Priority (lower plays first)", _card.Priority, 0, 999); _cooldown = Number("Cooldown · seconds", _card.CooldownSeconds, 1, 3600);
        foreach (var option in _info.Options)
        {
            Label(option.Label + (option.Required ? " *" : ""));
            if (option.Kind.StartsWith("choice:", StringComparison.Ordinal))
            {
                var choices = new CardChoiceButton { Width = 286, ForeColor = Color.FromArgb(35, 27, 30), BackColor = Color.FromArgb(245, 231, 197) };
                choices.Items.AddRange(option.Kind[7..].Split(',').Cast<object>().ToArray());
                choices.SelectedItem = option.Name == "mode" && _info.Id == "w101.questing" ? JobDeckRoutines.QuestMode(_card) : _card.Settings?.GetValueOrDefault(option.Name) ?? option.Default;
                if (choices.SelectedIndex < 0) choices.SelectedIndex = 0;
                _options.Add(option.Name, choices); flow.Controls.Add(choices); continue;
            }
            var box = Text(_card.Settings?.GetValueOrDefault(option.Name) ?? option.Default ?? ""); _options.Add(option.Name, box);
            if (option.Kind == "file")
            {
                var browse = new Button { Text = "Choose file…", AutoSize = true };
                browse.Click += (_, _) => { using var picker = new OpenFileDialog { Filter = "JSON files (*.json)|*.json" }; if (picker.ShowDialog(this) == DialogResult.OK) box.Text = picker.FileName; };
                flow.Controls.Add(browse);
            }
        }
        Label("Scope fact (quest.area, quest.action, quest.id)"); _fact = Text(_card.Filters?.FirstOrDefault()?.Fact ?? (_info.Id == "w101.questing" ? "quest.area" : "area"));
        var factPicker = new ComboBox { Width = 286, DropDownStyle = ComboBoxStyle.DropDownList, AccessibleName = "Registered scope fact" };
        factPicker.Items.AddRange(_factDefinitions.Where(f => f.Kind == "string").Select(f => (object)f.Id).ToArray());
        factPicker.SelectedItem = _fact.Text;
        factPicker.SelectedIndexChanged += (_, _) => _fact.Text = factPicker.SelectedItem?.ToString() ?? _fact.Text;
        flow.Controls.Add(factPicker);
        Label("Only these values · one per line"); _include = Text(string.Join(Environment.NewLine, _card.Filters?.FirstOrDefault()?.Include ?? [])); _include.Multiline = true; _include.Height = 48;
        Label("Exclude these values · one per line"); _exclude = Text(string.Join(Environment.NewLine, _card.Filters?.FirstOrDefault()?.Exclude ?? [])); _exclude.Multiline = true; _exclude.Height = 48;
        Label("Requirements to play");
        _conditions = Text(string.Join(Environment.NewLine, _editedConditions.Select(c => $"{c.Fact} {c.Operator} {c.Value}")));
        _conditions.Multiline = true; _conditions.Height = 65; _conditions.ReadOnly = true;
        var editRequirements = new Button { Text = "Edit requirements...", AutoSize = true };
        editRequirements.Click += (_, _) =>
        {
            using var editor = new CardRequirementsForm(_editedConditions, _factDefinitions);
            if (editor.ShowDialog(this) != DialogResult.OK) return;
            _editedConditions = editor.Conditions;
            _conditions.Text = string.Join(Environment.NewLine, _editedConditions.Select(c => $"{c.Fact} {c.Operator} {c.Value}"));
            ladderPanel.Invalidate();
        };
        flow.Controls.Add(editRequirements);
        var factHelp = new Button { Text = "Available facts and requirements…", AutoSize = true };
        factHelp.Click += (_, _) => MessageBox.Show(this, string.Join(Environment.NewLine + Environment.NewLine,
            _factDefinitions.Select(f => $"{f.Id} ({f.Kind}, {f.Unit})\n{f.Description}\nProducer: {f.Producer}. {(f.ProducerAvailable ? "Producer supported; current reading may still be unknown." : "Producer not connected; conditions will wait.")}")),
            "Registered facts · definitions, not live readings", MessageBoxButtons.OK, MessageBoxIcon.Information);
        flow.Controls.Add(factHelp);
        Label("Unknown facts wait. Exclusions override inclusions. No automatic purchases or snack use.");
        var save = new Button { Text = "Save & flip", AutoSize = true }; save.Click += (_, _) =>
        {
            if (!_prototypeMode && _progress.Status == "Running")
            {
                MessageBox.Show(this, "Pause or stop Maelstrom before saving card changes during an active run.", "Run Mode Active", MessageBoxButtons.OK, MessageBoxIcon.Information);
                return;
            }
            try
            {
                var filters = (_card.Filters ?? []).Skip(1).ToList();
                string[] Lines(TextBox box) => box.Lines.Select(s => s.Trim()).Where(s => s.Length != 0).ToArray();
                var include = Lines(_include); var exclude = Lines(_exclude);
                if (include.Length + exclude.Length > 0) filters.Insert(0, new(_fact.Text.Trim(), include, exclude));
                var conditions = _editedConditions;
                if (selectedArtwork is not null && _dataRoot is not null)
                    artworkId = W101CardArtwork.SaveCustomIllustration(_dataRoot, selectedArtwork);
                _save(_card with { Title = _title.Text.Trim(), Runs = (int)_copies.Value, AttemptLimit = (int)_attempts.Value,
                    Priority = (int)_priority.Value, CooldownSeconds = (int)_cooldown.Value, Settings = _options.ToDictionary(o => o.Key, o => o.Value is CardChoiceButton choice ? choice.SelectedItem?.ToString() ?? "" : o.Value.Text), Conditions = conditions, Filters = filters.ToArray(), ArtworkId = artworkId });
            }
            catch (Exception ex) { MessageBox.Show(this, ex.Message, "Card settings", MessageBoxButtons.OK, MessageBoxIcon.Information); }
        };
        flow.Controls.Add(save);
        var cancel = new Button { Text = "Flip back", AutoSize = true }; cancel.Click += (_, _) => Flip(); flow.Controls.Add(cancel);
        var duplicate = new Button { Text = "Make another card", AutoSize = true }; duplicate.Click += (_, _) => _duplicate(); flow.Controls.Add(duplicate);
        var test = new Button { Text = "Test recording...", AutoSize = true };
        test.Click += (_, _) => { using var review = new RecordedCardReviewForm(_card, _factDefinitions, _info.GameId); review.ShowDialog(this); };
        if (!_prototypeMode) flow.Controls.Add(test); else test.Dispose();
        var export = new Button { Text = "Export...", AutoSize = true };
        export.Click += (_, _) =>
        {
            using var file = new SaveFileDialog { Filter = "Maelstrom card (*.json)|*.json", FileName = "custom-card.json" };
            if (file.ShowDialog(this) != DialogResult.OK) return;
            try { using var output = new FileStream(file.FileName, FileMode.CreateNew); JsonSerializer.Serialize(output, _card, JobDeckRules.Json); }
            catch (Exception e) { MessageBox.Show(this, e.Message, "Save card"); }
        };
        if (!_prototypeMode) flow.Controls.Add(export); else export.Dispose();
        Label("Save changes before testing.");
        _back.Controls.Add(flow);
    }
    protected override void OnPaint(PaintEventArgs e)
    {
        base.OnPaint(e);
        if (_showBack && !_flip.Enabled) return;
        var g = e.Graphics;
        var state = g.Save();
        g.SmoothingMode = SmoothingMode.AntiAlias;

        if (_flip.Enabled)
        {
            var scale = Math.Max(.02f, Math.Abs(1f - (_frame / 6f)));
            g.TranslateTransform(Width * (1 - scale) / 2, 0);
            g.ScaleTransform(scale, 1);
        }

        var status = _prototypeMode ? "UNQUALIFIED PROTOTYPE" : !_info.Available ? "PREPARATION ONLY" : !_card.InDeck ? "COLLECTION" : _progress.Status == "Running" ? "PLAYING" :
            _progress.Completed >= _card.Runs ? "COMPLETED" : _eligibility?.Ready == true ? "READY" : "WAITING";

        W101CardArtwork.DrawW101CardFront(
            g,
            ClientRectangle,
            W101CardArtwork.DisplayTitle(_card),
            _info.Collection,
            W101CardArtwork.DefaultEmblem,
            _card.Priority,
            status,
            _info.Description,
            _info.Qualification,
            _editedConditions,
            _progress,
            _card.Runs,
            _card.AttemptLimit,
            _card.InDeck,
            _prototypeMode,
            _gearHovered,
            _illustration.Value,
            _requirements);

        g.Restore(state);
    }
    protected override void Dispose(bool disposing)
    {
        if (disposing)
        {
            _flip.Dispose();
            _tip.Dispose();
            if (_illustration.IsValueCreated) _illustration.Value?.Dispose();
        }
        base.Dispose(disposing);
    }
}

/// <summary>Keyboard-accessible native menu picker with a managed text face.
/// The selected value stays distinct from the displayed dropdown indicator.</summary>
internal sealed class CardChoiceButton : Button
{
    private int _selectedIndex = -1;
    private ContextMenuStrip? _menu;
    internal List<object> Items { get; } = [];
    internal event EventHandler? SelectedIndexChanged;
    [System.ComponentModel.DesignerSerializationVisibility(System.ComponentModel.DesignerSerializationVisibility.Hidden)]
    internal int SelectedIndex
    {
        get => _selectedIndex;
        set
        {
            if (value < -1 || value >= Items.Count) throw new ArgumentOutOfRangeException(nameof(value));
            _selectedIndex = value; Text = (SelectedItem?.ToString() ?? "Choose…") + "  ▾";
            AccessibleName = SelectedItem?.ToString() ?? "Choose an option";
            SelectedIndexChanged?.Invoke(this, EventArgs.Empty);
        }
    }
    [System.ComponentModel.DesignerSerializationVisibility(System.ComponentModel.DesignerSerializationVisibility.Hidden)]
    internal object? SelectedItem { get => _selectedIndex >= 0 ? Items[_selectedIndex] : null; set => SelectedIndex = value == null ? -1 : Items.IndexOf(value); }
    internal CardChoiceButton()
    {
        Height = 32; FlatStyle = FlatStyle.Flat; TextAlign = ContentAlignment.MiddleLeft;
        UseVisualStyleBackColor = false; AccessibleRole = AccessibleRole.ComboBox;
    }
    protected override void OnClick(EventArgs e)
    {
        base.OnClick(e); _menu?.Dispose(); _menu = new ContextMenuStrip();
        for (int i = 0; i < Items.Count; i++)
        {
            var index = i; var item = new ToolStripMenuItem(Items[i].ToString()) { Checked = i == SelectedIndex };
            item.Click += (_, _) => SelectedIndex = index; _menu.Items.Add(item);
        }
        _menu.Show(this, new Point(0, Height));
    }
    protected override void Dispose(bool disposing) { if (disposing) _menu?.Dispose(); base.Dispose(disposing); }
}
