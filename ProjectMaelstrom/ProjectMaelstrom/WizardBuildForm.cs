using System.Text.Json;
using ProjectMaelstrom.Utilities;

namespace ProjectMaelstrom;

/// <summary>Offline character-sheet import using the same profile builder as Inspect Current Wizard.</summary>
internal sealed class WizardBuildForm : Form
{
    private readonly TextBox _main = new() { Dock = DockStyle.Fill, ReadOnly = true };
    private readonly TextBox _advanced = new() { Dock = DockStyle.Fill, ReadOnly = true };
    private readonly TextBox _receipt = new() { Dock = DockStyle.Fill, ReadOnly = true };
    private readonly Button _save = new() { Text = "Build and save profile…", AutoSize = true, Enabled = false };
    private readonly Label _summary = new() { AutoSize = true, Dock = DockStyle.Fill };
    private readonly DataGridView _stats = new()
    {
        Dock = DockStyle.Fill, ReadOnly = true, AllowUserToAddRows = false, AllowUserToDeleteRows = false,
        RowHeadersVisible = false, AutoSizeColumnsMode = DataGridViewAutoSizeColumnsMode.Fill,
        AutoSizeRowsMode = DataGridViewAutoSizeRowsMode.AllCells
    };
    private CancellationTokenSource? _work;

    internal WizardBuildForm(string dataRoot)
    {
        Text = "Wizard profile"; AutoScaleMode = AutoScaleMode.Dpi; StartPosition = FormStartPosition.CenterParent;
        ClientSize = new Size(790, 540); MinimumSize = new Size(590, 420);
        var layout = new TableLayoutPanel { Dock = DockStyle.Fill, ColumnCount = 2, RowCount = 6, Padding = new Padding(12) };
        layout.ColumnStyles.Add(new ColumnStyle(SizeType.AutoSize));
        layout.ColumnStyles.Add(new ColumnStyle(SizeType.Percent, 100));
        for (var row = 0; row < 5; row++) layout.RowStyles.Add(new RowStyle(SizeType.AutoSize));
        layout.RowStyles.Add(new RowStyle(SizeType.Percent, 100));
        void AddFile(string title, TextBox field, int row, string filter)
        {
            var choose = new Button { Text = title, AutoSize = true, Dock = DockStyle.Fill };
            choose.Click += (_, _) =>
            {
                using var picker = new OpenFileDialog { Title = title, Filter = filter, CheckFileExists = true };
                if (picker.ShowDialog(this) != DialogResult.OK) return;
                field.Text = picker.FileName; _stats.Rows.Clear(); _summary.Text = "";
                _save.Enabled = _main.Text.Length > 0 && _advanced.Text.Length > 0;
            };
            layout.Controls.Add(choose, 0, row); layout.Controls.Add(field, 1, row);
        }
        const string images = "Sheet images|*.png;*.jpg;*.jpeg;*.bmp";
        AddFile("Damage and resistance page…", _main, 0, images);
        AddFile("Critical and block page…", _advanced, 1, images);
        AddFile("Capture receipt (optional)…", _receipt, 2, "Capture receipt|*.json");
        var clear = new Button { Text = "Clear receipt", AutoSize = true };
        clear.Click += (_, _) => { _receipt.Clear(); _stats.Rows.Clear(); _summary.Text = ""; };
        var actions = new FlowLayoutPanel { Dock = DockStyle.Fill, AutoSize = true };
        actions.Controls.Add(_save); actions.Controls.Add(clear);
        layout.Controls.Add(actions, 0, 3); layout.SetColumnSpan(actions, 2);
        layout.Controls.Add(_summary, 0, 4); layout.SetColumnSpan(_summary, 2);
        layout.Controls.Add(_stats, 0, 5); layout.SetColumnSpan(_stats, 2);
        foreach (var title in new[] { "School", "Damage %", "Resist %", "Accuracy %", "Critical", "Block", "Pierce %" })
            _stats.Columns.Add(title, title);
        Controls.Add(layout); WorkspaceTheme.Apply(this);
        _save.Click += async (_, _) =>
        {
            using var destination = new SaveFileDialog
            {
                Title = "Save a new wizard profile", Filter = "Wizard profile|*.json", DefaultExt = "json",
                FileName = $"wizard-profile-{DateTime.Now:yyyyMMdd-HHmmss}.json", InitialDirectory = dataRoot
            };
            if (destination.ShowDialog(this) != DialogResult.OK) return;
            using var cancellation = new CancellationTokenSource();
            _work = cancellation; layout.Enabled = false; _stats.Rows.Clear(); _summary.Text = "Reading character sheets…";
            try
            {
                var capture = string.IsNullOrEmpty(_receipt.Text) ? null :
                    JsonSerializer.Deserialize<W101FullWizardProfile.Capture>(GameExperiments.BoundedBytes(_receipt.Text, 2_000_000), GameExperiments.Json)
                    ?? throw new InvalidDataException("The capture receipt is empty.");
                var profile = await W101FullWizardProfile.FromFilesAsync(_main.Text, _advanced.Text, destination.FileName, cancellation.Token, capture: capture);
                using var saved = JsonDocument.Parse(GameExperiments.BoundedBytes(destination.FileName, 2_000_000));
                var qualification = saved.RootElement.GetProperty("qualification").GetString() == "bound" ?
                    "Wizard and equipment bound" : "What-if replay only";
                foreach (var (school, row) in profile.Schools)
                    _stats.Rows.Add(school, row.DamagePercent, row.ResistancePercent, row.AccuracyBonusPercent,
                        row.CriticalRating, row.BlockRating, row.ArmorPiercingPercent);
                _summary.Text = $"{profile.Name} · Level {profile.Level} · {qualification}\nStun resistance {profile.StunResistancePercent}% · " +
                    $"Healing in {profile.HealingInPercent}% / out {profile.HealingOutPercent}%\nSaved {destination.FileName}";
            }
            catch (OperationCanceledException) when (cancellation.IsCancellationRequested) { _summary.Text = "Import cancelled."; }
            catch (Exception error) { _summary.Text = error.Message; }
            finally
            {
                _work = null; layout.Enabled = true;
                if (cancellation.IsCancellationRequested) Close();
            }
        };
        FormClosing += (_, e) =>
        {
            if (_work is null) return;
            _work.Cancel(); e.Cancel = true;
            _summary.Text = "Cancelling import…";
        };
    }
}
