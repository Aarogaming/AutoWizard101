using System.Text.Json;
using ProjectMaelstrom.Utilities;

namespace ProjectMaelstrom;

internal sealed class CardRequirementsForm : Form
{
    internal JobCondition[] Conditions { get; private set; }
    internal CardRequirementsForm(JobCondition[] conditions, IReadOnlyList<JobFactDefinition> definitions)
    {
        Conditions = conditions;
        Text = "Card back · Requirements"; Size = new(720, 470); StartPosition = FormStartPosition.CenterParent;
        var grid = new DataGridView { Dock = DockStyle.Fill, AutoSizeColumnsMode = DataGridViewAutoSizeColumnsMode.Fill,
            AllowUserToAddRows = true, AllowUserToDeleteRows = true, RowHeadersVisible = true };
        var facts = new DataGridViewComboBoxColumn { HeaderText = "Observed fact or alias", Name = "fact" };
        var names = definitions.SelectMany(fact => new[] { fact.Id }.Concat(JobAliasRegister.Names(fact)))
            .Distinct(StringComparer.Ordinal).ToArray();
        facts.Items.AddRange(names); grid.Columns.Add(facts);
        var ops = new DataGridViewComboBoxColumn { HeaderText = "Comparison", Name = "operator" };
        ops.Items.AddRange("eq", "gte", "lte"); grid.Columns.Add(ops);
        grid.Columns.Add("value", "Value (text, number, true/false)");
        foreach (var condition in conditions)
        {
            var row = grid.Rows[grid.Rows.Add()];
            var factCell = (DataGridViewComboBoxCell)row.Cells[0];
            // Keep unknown saved facts visible so the user can repair them.
            // Do not offer them in the pickers for other rows.
            if (!factCell.Items.Contains(condition.Fact)) factCell.Items.Add(condition.Fact);
            factCell.Value = condition.Fact;
            row.Cells[1].Value = condition.Operator;
            row.Cells[2].Value = condition.Value.ToString();
        }
        grid.CellValueChanged += (_, args) =>
        {
            if (args.RowIndex >= 0 && args.ColumnIndex == facts.Index)
                FlagUnknown(grid.Rows[args.RowIndex]);
        };
        foreach (DataGridViewRow row in grid.Rows) FlagUnknown(row);

        void FlagUnknown(DataGridViewRow row) =>
            row.Cells[0].ErrorText = row.Cells[0].Value is string id && !names.Contains(id, StringComparer.Ordinal)
                ? "This fact is outside the card's vocabulary. Replace it or delete the row."
                : "";

        var info = new Label { Dock = DockStyle.Top, Height = 82, Text = "All requirements need fresh observations. Aliases are saved under their registered fact names.\nReplace unrecognized facts or select their row and press Delete.", Padding = new(12) };
        var buttons = new FlowLayoutPanel { Dock = DockStyle.Bottom, Height = 50 };
        var save = new Button { Text = "Use requirements", AutoSize = true };
        save.Click += (_, _) =>
        {
            try
            {
                grid.EndEdit();
                var result = grid.Rows.Cast<DataGridViewRow>().Where(row => !row.IsNewRow)
                    .Select(row => ParseRequirement(row.Cells[0].Value?.ToString() ?? "",
                        row.Cells[1].Value?.ToString() ?? "eq", row.Cells[2].Value?.ToString() ?? "", definitions))
                    .ToArray();
                if (result.Length > 16) throw new InvalidDataException("Use at most 16 requirements.");
                Conditions = result; DialogResult = DialogResult.OK;
            }
            catch (Exception e) { MessageBox.Show(this, e.Message, "Check requirement"); }
        };
        buttons.Controls.Add(save); buttons.Controls.Add(new Button { Text = "Cancel", DialogResult = DialogResult.Cancel });
        Controls.Add(grid); Controls.Add(info); Controls.Add(buttons); WorkspaceTheme.Apply(this);
    }

    internal static JobCondition ParseRequirement(string factName, string comparison, string text,
        IReadOnlyList<JobFactDefinition> definitions)
    {
        var fact = JobFactCatalog.Find(factName, definitions);
        if (fact is null || !definitions.Any(definition => definition.Id == fact.Id))
            throw new InvalidDataException(string.IsNullOrEmpty(factName)
                ? "Choose a registered fact." : $"Replace or remove the unrecognized fact '{factName}'.");
        var value = fact.Kind == "string" ? JsonSerializer.SerializeToElement(text) :
            JsonSerializer.Deserialize<JsonElement>(text.ToLowerInvariant());
        var condition = new JobCondition(fact.Id, comparison, value);
        JobFactCatalog.ValidateCondition(condition, definitions);
        return condition;
    }
}
