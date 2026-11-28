using System.Text.Json;
using System.Text.Json.Nodes;
using ProjectMaelstrom.Data;
using ProjectMaelstrom.Utilities;

namespace ProjectMaelstrom.Tests;

public sealed class W101RecordedCombatPanelTests
{
    private static JsonObject Row(bool planning = true, bool hand = true, int ms = 100)
    {
        var controls = new List<W101CombatUiControl>();
        if (planning) controls.Add(new(7, null, "CombatPlanning", "planning-container", null, true, true));
        if (hand) controls.Add(new(9, 7, "SpellSelection", "hand-container", null, true, true));
        long acquired = 100000000 + ms * TimeSpan.TicksPerMillisecond;
        return JsonSerializer.SerializeToNode(new
        {
            kind = "tree",
            complete = true,
            combatContextIncluded = true,
            statesObservedUtcTicks = acquired,
            observedUtcTicks = acquired + 10000,
            stableQuestContext = new { objectiveText = "Talk To Penny in Unicorn Way" },
            combatContext = new W101CombatUiContext(1, "structural-unqualified", "raw-layout-unqualified",
                false, false, planning, hand, controls.ToArray())
        }, JsonSerializerOptions.Web)!.AsObject();
    }

    [Fact]
    public void TeachingImportRetainsObservedPanelTransitionsAtAcquisitionTime()
    {
        var folder = Directory.CreateTempSubdirectory("panel-import-");
        try
        {
            var session = new TeachingSession(1, "demo", "wizard101", 0, "complete",
                [new("chunk", 0, 1000, "complete", 0)], [], new(10, 20, 30, "game"), 100000000);
            var request = Path.Combine(folder.FullName, "ui-request.json");
            File.WriteAllText(request, """{"Target":{"Handle":30,"ProcessId":10,"StartedUtcTicks":20,"ProcessName":"game"}}""");
            var shown = Row();
            // Unrelated spell-layout data has no bearing on whether these two UI controls were observed.
            shown["combatContext"]!["fieldCandidates"] = "unreadable";
            File.WriteAllLines(Path.Combine(folder.FullName, "ui-observations.jsonl"),
                [shown.ToJsonString(), Row(true, false, 200).ToJsonString(), Row(false, false, 300).ToJsonString(),
                """{"kind":"loading","loading":true,"observedUtcTicks":104000000}"""]);
            var path = W101TeachingStateImport.Import(request, Path.Combine(folder.FullName, "session.json"), session);
            var track = TeachingStateTrack.Read(path, session);
            Assert.Equal(new double[] { 100, 200, 300, 400 }, track.Select(s => s.TimeMs));
            Assert.Equal(new[] { true, false, false }, track.Take(3).Select(s => s.Facts["combat.hand_visible"].GetBoolean()));
            Assert.Equal(new[] { true, true, false }, track.Take(3).Select(s => s.Facts["combat.planning_visible"].GetBoolean()));
            Assert.All(track, s => Assert.DoesNotContain("in_combat", s.Facts.Keys));
            Assert.Equal("loading", TeachingStateTrack.At(track, 450).Status);
            Assert.Empty(track[3].Facts);
        }
        finally { folder.Delete(true); }
    }

    [Theory]
    [InlineData("stale")]
    [InlineData("future")]
    [InlineData("bad-time")]
    [InlineData("loading")]
    [InlineData("partial")]
    [InlineData("not-requested")]
    [InlineData("wrong-kind")]
    [InlineData("optional-flag-absent")]
    [InlineData("wrong-schema")]
    [InlineData("card-without-planning")]
    [InlineData("missing-controls")]
    [InlineData("duplicate-controls")]
    [InlineData("bad-controls")]
    public void UnverifiedPanelsRemainUnknown(string problem)
    {
        var row = Row();
        var panel = row["combatContext"]!.AsObject();
        switch (problem)
        {
            case "stale": row["observedUtcTicks"] = 200000000; break;
            case "future": row["statesObservedUtcTicks"] = 101020000; break;
            case "bad-time": row["statesObservedUtcTicks"] = "missing"; break;
            case "loading": row["loading"] = true; break;
            case "partial": row["complete"] = false; break;
            case "not-requested": row["combatContextIncluded"] = false; break;
            case "wrong-kind": row["kind"] = "tree-unavailable"; break;
            case "optional-flag-absent": panel.Remove("handVisible"); break;
            case "wrong-schema": panel["schemaVersion"] = 2; break;
            case "card-without-planning": panel["planningVisible"] = false; break;
            case "missing-controls": panel["controls"] = new JsonArray(); break;
            case "duplicate-controls": panel["controls"]!.AsArray().Add(panel["controls"]![0]!.DeepClone()); break;
            case "bad-controls": panel["controls"] = "unavailable"; break;
        }
        var facts = W101RecordedFacts.Read(JsonSerializer.SerializeToElement(row));
        Assert.DoesNotContain("combat.hand_visible", facts.Keys);
        Assert.DoesNotContain("combat.planning_visible", facts.Keys);
        if (problem != "loading") Assert.Equal("Penny", facts["quest.target"].GetString());
    }

    [Theory]
    [InlineData(true)]
    [InlineData(false)]
    public void SavedModuleResultRequiresSuccessfulObserverCleanup(bool clean)
    {
        var row = Row();
        foreach (var field in new[] { "kind", "complete", "combatContextIncluded" }) row.Remove(field);
        row["hookRestored"] = clean;
        row["cleanupConfirmed"] = true;
        row["loading"] = false;
        row["status"] = "observed";
        var typed = row["combatContext"]!.Deserialize<W101CombatUiContext>(JsonSerializerOptions.Web);
        row["combatContext"] = JsonSerializer.SerializeToNode(typed);
        Assert.Equal(clean, W101RecordedFacts.Read(JsonSerializer.SerializeToElement(row)).ContainsKey("combat.hand_visible"));
    }

    [Fact]
    public void HiddenPanelsPreserveAnActiveDuelUntilAnIndependentExit()
    {
        using var hub = new MaelstromDataHub(seedDefaultW101Packs: false);
        var time = DateTime.UtcNow;
        var shown = W101RecordedFacts.Read(JsonSerializer.SerializeToElement(Row()));
        var hidden = W101RecordedFacts.Read(JsonSerializer.SerializeToElement(Row(false, false)));
        bool InCombat(Dictionary<string, JsonElement> values, string target = "luke", string game = "wizard101") =>
            hub.PublishFacts(new(game, target, time = time.AddMilliseconds(1), values, "offline")).ContextDomain!.InCombat;
        Assert.False(InCombat(hidden));
        Assert.True(InCombat(shown));
        Assert.True(InCombat(hidden));
        Assert.True(InCombat([]));
        Assert.False(InCombat(new() { ["in_combat"] = JsonSerializer.SerializeToElement(false) }));
        Assert.False(InCombat(hidden));
        Assert.True(InCombat(shown));
        Assert.False(InCombat([], "second-window"));
        Assert.False(InCombat(hidden, "second-window"));
        Assert.True(InCombat(shown, game: "other"));
        Assert.False(InCombat(hidden, game: "other"));
    }

    [Fact]
    public void AHiddenHandKeepsTheSameWizardsBattleAndDropsItOnCharacterChange()
    {
        using var hub = new MaelstromDataHub(seedDefaultW101Packs: false);
        var time = DateTime.UtcNow;
        var wizard = new W101WizardSubject(new string('a', 32), "Luke", "Fire", 1, time.Ticks, new string('b', 64));
        DataBorrow Publish(W101WizardSubject subject, bool shown) => hub.PublishFacts(new("wizard101", "same-window",
            time = time.AddMilliseconds(1), W101RecordedFacts.Read(JsonSerializer.SerializeToElement(Row(shown, shown))), "offline", subject));
        var session = new W101ProgressionSessionState { BattleEndedUtcTicks = time.Ticks };
        var planning = Publish(wizard, true);
        string? Gate(DataBorrow borrow) => W101ProgressionConductorOperation.CheckBattleCredit(session, borrow,
            "same-window", "ExecuteCombatTurn", time.Ticks);
        Assert.Null(Gate(planning));
        var animation = Publish(wizard with { ObservedUtcTicks = time.Ticks }, false);
        Assert.True(animation.ContextDomain!.InCombat);
        Assert.Equal("awaiting-fresh-combat-or-journal", Gate(animation));
        Assert.False(Publish(wizard with { VerifiedCharacterId = new string('c', 64) }, false).ContextDomain!.InCombat);
    }
}
