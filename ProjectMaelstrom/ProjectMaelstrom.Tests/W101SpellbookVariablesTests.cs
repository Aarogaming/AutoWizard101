using System.Text.Json;
using ProjectMaelstrom.Utilities;

namespace ProjectMaelstrom.Tests;

public sealed class W101SpellbookVariablesTests
{
    private static readonly DateTime Now = new(2026, 11, 23, 6, 30, 0, DateTimeKind.Utc);
    private static readonly W101DeckbookTarget Target = new(50, 100, "639309153237917251");

    [Fact]
    public void WatchShowsFreshValuesWithoutReplacingFalseOrZero()
    {
        var data = Snapshot(new()
        {
            ["nativeIdle"] = JsonSerializer.SerializeToElement(false),
            ["health.max"] = JsonSerializer.SerializeToElement(0)
        });
        var rows = W101SpellbookVariablesPanel.Project(data, null, Now);
        var idle = Assert.Single(rows, row => row.Id == "nativeIdle");
        Assert.Equal("Idle", idle.Aliases);
        Assert.Equal("BOOL", idle.Type);
        Assert.Equal("false", idle.Value);
        Assert.Equal("fresh", idle.Quality);
        Assert.Equal("fixture", idle.Source);
        Assert.Equal(0.5, idle.AgeSeconds);
        var health = Assert.Single(rows, row => row.Id == "health.max");
        Assert.Equal("DINT", health.Type);
        Assert.Equal("points", health.Unit);
        Assert.Equal("0", health.Value);
    }

    [Fact]
    public void StaleInvalidAndMissingRemainDistinctWithoutValues()
    {
        var data = Snapshot(new()
        {
            ["nativeIdle"] = JsonSerializer.SerializeToElement(true),
            ["health.max"] = JsonSerializer.SerializeToElement("invalid")
        });
        var rows = W101SpellbookVariablesPanel.Project(data, null, Now.AddSeconds(3));
        Assert.Equal("stale", Assert.Single(rows, row => row.Id == "nativeIdle").Quality);
        Assert.Equal("invalid", Assert.Single(rows, row => row.Id == "health.max").Quality);
        var mana = Assert.Single(rows, row => row.Id == "mana");
        Assert.Equal("unknown", mana.Quality);
        Assert.Equal("w101.resources", mana.Source);
        Assert.Null(mana.AgeSeconds);
        Assert.All(rows, row => Assert.Null(row.Value));
    }

    [Fact]
    public void SnapshotFromOldTargetOrDisconnectedHostCannotSupplyValues()
    {
        var data = Snapshot(new() { ["nativeIdle"] = JsonSerializer.SerializeToElement(true) });
        foreach (var target in new[] { Target with { ProcessId = Target.ProcessId + 1 }, null })
        {
            var row = Assert.Single(W101SpellbookVariablesPanel.Project(data with { Target = target }, null, Now),
                v => v.Id == "nativeIdle");
            Assert.Equal("unknown", row.Quality);
            Assert.Null(row.Value);
            Assert.Null(row.AgeSeconds);
        }
    }

    [Fact]
    public void SelectedRoutineIsTheOnlySourceOfScopedDefinitions()
    {
        var data = Snapshot(new()
        {
            ["dance.round"] = JsonSerializer.SerializeToElement(2),
            ["combat.pips"] = JsonSerializer.SerializeToElement(3)
        }) with
        {
            RoutineFacts = new()
            {
                ["dance"] = [new("dance.round", "number", "rounds", "dance-reader", true, "Current round.", DataType: "INT")],
                ["combat"] = [new("combat.pips", "number", "pips", "combat-reader", true, "Current pips.", DataType: "INT")]
            }
        };
        var dance = W101SpellbookVariablesPanel.Project(data, "dance", Now);
        Assert.Equal("2", Assert.Single(dance, row => row.Id == "dance.round").Value);
        Assert.DoesNotContain(dance, row => row.Id == "combat.pips");
        Assert.DoesNotContain(W101SpellbookVariablesPanel.Project(data, null, Now), row => row.Id == "dance.round");
    }

    private static W101DeckbookState Snapshot(Dictionary<string, JsonElement> values) =>
        new(Target, new(new("Fixture", "wizard101", []), 0, "Stopped", new()), [], [],
            new("wizard101", $"w101.{Target.ProcessId}.{Target.StartedUtcTicks}.{Target.Handle}", Now.AddSeconds(-0.5), values, "fixture"));
}
