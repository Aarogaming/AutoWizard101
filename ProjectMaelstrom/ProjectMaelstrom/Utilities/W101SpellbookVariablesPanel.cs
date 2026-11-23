using System.Globalization;
using System.Text.Json;

namespace ProjectMaelstrom.Utilities;

/// <summary>A passive view of the existing Deckbook snapshot. It does not request observations or dispatch actions.</summary>
internal sealed class W101SpellbookVariablesPanel : UserControl
{
    internal sealed record Variable(string Id, string Aliases, string Type, string? Value, string Unit,
        string Quality, string Source, double? AgeSeconds, string Description);

    private readonly DataGridView _grid = new()
    {
        Dock = DockStyle.Fill,
        AccessibleName = "Observed variables",
        ReadOnly = true,
        AllowUserToAddRows = false,
        AllowUserToDeleteRows = false,
        AllowUserToResizeRows = false,
        RowHeadersVisible = false,
        AutoSizeColumnsMode = DataGridViewAutoSizeColumnsMode.Fill,
        SelectionMode = DataGridViewSelectionMode.FullRowSelect,
        BackgroundColor = Color.FromArgb(48, 28, 18),
        BorderStyle = BorderStyle.None
    };
    private readonly Button _previous = new() { Text = "‹", AccessibleName = "Previous variable scope", AutoSize = true };
    private readonly Button _next = new() { Text = "›", AccessibleName = "Next variable scope", AutoSize = true };
    private readonly Label _scope = new() { AutoSize = true, Text = "Waiting for variables", Margin = new(8, 8, 8, 0) };
    private W101DeckbookState? _snapshot;
    private string? _routineId;
    private Variable[] _displayed = [];

    internal W101SpellbookVariablesPanel()
    {
        ForeColor = Color.FromArgb(243, 225, 177);
        BackColor = Color.FromArgb(48, 28, 18);
        var scopes = new FlowLayoutPanel { Dock = DockStyle.Top, AutoSize = true, WrapContents = false };
        scopes.Controls.AddRange([_previous, _next, _scope]);
        _previous.Click += (_, _) => SelectScope(-1);
        _next.Click += (_, _) => SelectScope(1);
        foreach (var (heading, width) in new[] { ("Variable", 130), ("Type", 45), ("Value", 85),
                     ("Unit", 50), ("Quality", 63), ("Source", 105), ("Age", 45) })
        {
            _grid.Columns.Add(new DataGridViewTextBoxColumn
            {
                HeaderText = heading, MinimumWidth = width, FillWeight = width, SortMode = DataGridViewColumnSortMode.NotSortable
            });
        }
        _grid.DefaultCellStyle.ForeColor = Color.FromArgb(34, 24, 15);
        _grid.DefaultCellStyle.BackColor = Color.FromArgb(249, 239, 216);
        _grid.AlternatingRowsDefaultCellStyle.BackColor = Color.FromArgb(237, 221, 185);
        _grid.DefaultCellStyle.SelectionBackColor = Color.FromArgb(93, 60, 29);
        _grid.DefaultCellStyle.SelectionForeColor = Color.White;
        Controls.Add(_grid);
        Controls.Add(scopes);
        _previous.Enabled = _next.Enabled = false;
    }

    internal void Display(W101DeckbookState data)
    {
        _snapshot = data;
        if (_routineId is { } id && Extensions(data, id).Count == 0) _routineId = null;
        _previous.Enabled = _next.Enabled = ScopedRoutines().Length > 0;
        Render();
    }

    internal void ClearSnapshot()
    {
        _snapshot = null;
        _scope.Text = "Waiting for variables";
        _previous.Enabled = _next.Enabled = false;
        _displayed = [];
        _grid.Rows.Clear();
    }

    private void SelectScope(int change)
    {
        var routines = ScopedRoutines();
        if (routines.Length == 0) return;
        var index = Array.FindIndex(routines, routine => routine.Id == _routineId) + 1;
        var next = (index + change + routines.Length + 1) % (routines.Length + 1);
        _routineId = next == 0 ? null : routines[next - 1].Id;
        Render();
    }

    private JobRoutineInfo[] ScopedRoutines() => _snapshot is { } data
        ? data.Catalog.Where(routine => Extensions(data, routine.Id).Count > 0)
            .OrderBy(routine => routine.Title, StringComparer.CurrentCulture).ToArray()
        : [];

    private void Render()
    {
        if (_snapshot is not { } data) return;
        var scopeTitle = data.Catalog.FirstOrDefault(routine => routine.Id == _routineId)?.Title;
        _scope.Text = scopeTitle is null ? "Shared variables" : scopeTitle;
        var rows = Project(data, _routineId, DateTime.UtcNow);
        if (rows.Length != _displayed.Length)
        {
            _grid.Rows.Clear();
            _grid.Rows.Add(rows.Length);
            _displayed = [];
        }
        for (var i = 0; i < rows.Length; i++)
        {
            var row = rows[i];
            if (i < _displayed.Length && row == _displayed[i]) continue;
            var visual = _grid.Rows[i];
            visual.Cells[0].ToolTipText = row.Aliases.Length == 0 ? row.Description : $"{row.Description} Aliases: {row.Aliases}";
            visual.SetValues(row.Id, row.Type, row.Value ?? "—", row.Unit, row.Quality, row.Source,
                row.AgeSeconds?.ToString("0.0", CultureInfo.CurrentCulture) is { } age ? age + " s" : "—");
        }
        _displayed = rows;
    }

    private static IReadOnlyList<JobFactDefinition> Extensions(W101DeckbookState data, string? routineId) =>
        routineId is not null && data.RoutineFacts?.TryGetValue(routineId, out var definitions) == true ? definitions : [];

    internal static Variable[] Project(W101DeckbookState data, string? routineId, DateTime now)
    {
        var facts = data.Target is { } target && data.Facts is { } sample && sample.GameId == data.State.Deck.GameId &&
            sample.TargetId == FormattableString.Invariant($"w101.{target.ProcessId}.{target.StartedUtcTicks}.{target.Handle}") ? sample : null;
        var extensions = Extensions(data, routineId);
        return JobAliasRegister.Snapshot(facts, now, extensions)
            .Zip(JobFactCatalog.All.Concat(extensions), (alias, definition) =>
            {
                var observed = facts?.Values.ContainsKey(alias.Id) == true && alias.ObservedUtc <= now;
                return new Variable(alias.Id, string.Join(", ", alias.Aliases), alias.DataType,
                    alias.Value is { } value ? value.ValueKind == JsonValueKind.String ? value.GetString() : value.GetRawText() : null,
                    alias.Unit, alias.Quality, observed && alias.Source is { } source ? source : definition.Producer,
                    observed && alias.ObservedUtc is { } observedUtc ? Math.Round((now - observedUtc).TotalSeconds, 1) : null,
                    definition.Description);
            }).ToArray();
    }
}
