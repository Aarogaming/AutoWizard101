using System.Text.Json;
using ProjectMaelstrom.Utilities;

namespace ProjectMaelstrom.Tests;

public sealed class CardRequirementsAliasTests
{
    private static readonly JobFactDefinition LocalFact = new("lives", "number", "count", "fixture", true,
        "Lives remaining.", DataType: "INT", Aliases: ["CurrentLives"]);

    [Theory]
    [InlineData("Idle", "eq", "False", "nativeIdle", "false")]
    [InlineData("Health.Current", "gte", "123", "health", "123")]
    [InlineData("CurrentLives", "lte", "3", "lives", "3")]
    [InlineData("quest.target", "eq", "Fire Elf", "quest.target", "\"Fire Elf\"")]
    public void RegisteredAliasesAndIdsSaveAsCanonicalConditions(string picked, string op, string input,
        string expectedId, string expectedJson)
    {
        var condition = CardRequirementsForm.ParseRequirement(picked, op, input, [.. JobFactCatalog.All, LocalFact]);

        Assert.Equal(expectedId, condition.Fact);
        Assert.Equal(op, condition.Operator);
        Assert.Equal(expectedJson, condition.Value.GetRawText());
    }

    [Fact]
    public void ConditionsKeepTheCatalogTypeAndScopeChecks()
    {
        Assert.Throws<InvalidDataException>(() =>
            CardRequirementsForm.ParseRequirement("CurrentLives", "eq", "32768", [.. JobFactCatalog.All, LocalFact]));
        Assert.Throws<InvalidDataException>(() =>
            CardRequirementsForm.ParseRequirement("Idle", "lte", "true", JobFactCatalog.All));
        var unavailable = Assert.Throws<InvalidDataException>(() =>
            CardRequirementsForm.ParseRequirement("CurrentLives", "eq", "3", JobFactCatalog.All));
        Assert.Contains("Replace or remove", unavailable.Message);
        Assert.Contains("CurrentLives", unavailable.Message);
    }

    [Fact]
    public async Task EditorCanDisplayAnImportedAliasAndKeepAnUnknownFactForRepair()
    {
        var completed = new TaskCompletionSource(TaskCreationOptions.RunContinuationsAsynchronously);
        var thread = new Thread(() =>
        {
            try
            {
                using var form = new CardRequirementsForm(
                    [new("Idle", "eq", JsonSerializer.SerializeToElement(false)),
                        new("removed.fact", "eq", JsonSerializer.SerializeToElement(4))],
                    JobFactCatalog.All);
                var grid = Assert.Single(form.Controls.OfType<DataGridView>());
                var alias = Assert.IsType<DataGridViewComboBoxCell>(grid.Rows[0].Cells[0]);
                Assert.Equal("Idle", alias.FormattedValue);
                Assert.Empty(alias.ErrorText);
                var unknown = Assert.IsType<DataGridViewComboBoxCell>(grid.Rows[1].Cells[0]);
                Assert.Equal("removed.fact", unknown.FormattedValue);
                Assert.NotEmpty(unknown.ErrorText);
                Assert.DoesNotContain("removed.fact", alias.Items.Cast<string>());

                unknown.Value = "Health.Current";
                Assert.Equal("Health.Current", unknown.FormattedValue);
                Assert.Empty(unknown.ErrorText);
                completed.SetResult();
            }
            catch (Exception error) { completed.SetException(error); }
        })
        { IsBackground = true };
        thread.SetApartmentState(ApartmentState.STA);
        thread.Start();
        await completed.Task.WaitAsync(TimeSpan.FromSeconds(10));
    }
}
