using System.Text.Json;
using ProjectMaelstrom.Utilities;

namespace ProjectMaelstrom.Tests;

public sealed class W101RecordedBattleTurnTests
{
    private static readonly WizwalkerTarget Target = new(1, 2, 3, "Wizard", "inert", new string('a', 64));
    private static readonly W101CombatControl Card = new("one", "spell:123", W101CombatControlRole.Card, new(.2f, .2f, .1f, .1f), true);
    private static readonly W101CombatSnapshot Opening = new("opening", Target, "duel", 2, "720p", 100,
        W101CombatPhase.Planning, [Card], CleanupConfirmed: true, PlayerSubjectId: "caster");

    private static W101RecordedBattleTurn.Review Replay(string variant)
    {
        var plan = new W101CombatTurnPlan("opening", W101CombatPlanKind.Card, Card.SubjectId);
        var action = new W101CombatActionObservation(2, "caster", W101CombatActionOutcome.SpellCast, Card.SubjectId, null, 120);
        var seen = variant switch
        {
            "fizzle" => action with { Outcome = W101CombatActionOutcome.SpellFizzled },
            "ally" => action with { ActorSubjectId = "ally" },
            "tick" => null,
            "earlier-round" => action with { Round = 1 },
            "other-copy" => action with { ControlSubjectId = "spell:124" },
            "before-release" => action with { ObservedUtcTicks = 109 },
            _ => action,
        };
        W101CombatSnapshot[] reads = [Opening,
            Opening with { Id = "animation", Phase = W101CombatPhase.Resolving, ObservedUtcTicks = 125, ActionObserved = seen },
            Opening with { Id = "new-hand", Round = 3, ObservedUtcTicks = 140,
                EncounterId = variant == "foreign-duel" ? "other" : Opening.EncounterId,
                PlayerSubjectId = variant == "swapped" ? "ally" : Opening.PlayerSubjectId,
                ActionObserved = variant == "contradiction" ? action with { Outcome = W101CombatActionOutcome.SpellFizzled } : null }];
        var dispatch = new W101CombatDispatch("proposal", W101CombatTurnOperation.SelectCard, Opening.Id, Opening.GeometryId, Card);
        var receipt = new RoutineReceipt(variant == "other-receipt" ? "foreign" : "proposal", dispatch.ActionId, 500, true, true);
        var events = new List<object>();
        var byName = new Dictionary<string, W101CombatSnapshot>();
        for (int i = 0; i < reads.Length; i++)
        {
            var read = reads[i];
            var file = $"combat-observation-{i + 1:D3}.json";
            byName.Add(file, read);
            events.Add(new { kind = "observation", file, read.Id });
            if (i == 0)
            {
                if (variant == "legacy") events.Add(new { kind = "input-receipt", action = dispatch, receipt });
                else events.Add(new { kind = "input-receipt", action = dispatch, receipt, releaseConfirmedUtcTicks = 110 });
            }
        }
        var turn = JsonSerializer.SerializeToElement(new { schemaVersion = 2, target = Target, plan, openingSnapshotId = Opening.Id, events });
        return W101RecordedBattleTurn.Evaluate(turn, name => byName[name]);
    }

    [Theory]
    [InlineData("cast", "SpellCast")]
    [InlineData("fizzle", "SpellFizzled")]
    public void ObservedAttemptAndNextHandCloseTheTurn(string variant, string outcome)
    {
        var review = Replay(variant);
        Assert.True(review.TurnVerified);
        Assert.Equal(outcome, review.Action);
        Assert.True(review.NextHand);
        Assert.Null(review.Terminal);
    }

    [Theory]
    [InlineData("ally")]
    [InlineData("tick")]
    [InlineData("earlier-round")]
    [InlineData("other-copy")]
    [InlineData("before-release")]
    [InlineData("legacy")]
    [InlineData("other-receipt")]
    [InlineData("foreign-duel")]
    [InlineData("swapped")]
    [InlineData("contradiction")]
    public void AttributionRemainsUnknownWhenEvidenceIsMissingOrConflicts(string variant)
    {
        var review = Replay(variant);
        Assert.False(review.TurnVerified);
        Assert.Null(review.Action);
    }

    [Theory]
    [InlineData(false)]
    [InlineData(true)]
    public async Task SavedFireDragonUsesTheBattleCardAndBothTreesMustMatchTheirSnapshot(bool shiftAfter)
    {
        var folder = Directory.CreateTempSubdirectory("battle-card-");
        try
        {
            using var fixture = JsonDocument.Parse(File.ReadAllBytes(Path.Combine(AppContext.BaseDirectory,
                "TestData", "Combat", "fire-dragon-turn-review.json")));
            foreach (var file in fixture.RootElement.GetProperty("files").EnumerateObject())
            {
                var path = Path.Combine(folder.FullName, file.Name);
                Directory.CreateDirectory(Path.GetDirectoryName(path)!);
                var data = file.Value.GetProperty("excerpt");
                if (shiftAfter && file.Name == "live-combat-read-026/ui-result.json")
                {
                    var altered = System.Text.Json.Nodes.JsonNode.Parse(data.GetRawText())!;
                    altered["StatesObservedUtcTicks"] = data.GetProperty("StatesObservedUtcTicks").GetInt64() + 1;
                    File.WriteAllText(path, altered.ToJsonString());
                }
                else File.WriteAllText(path, data.GetRawText());
            }
            // Long animations add observer windows even when they never yield a hand.
            for (var index = 30; index < 50; index++)
            {
                var window = Directory.CreateDirectory(Path.Combine(folder.FullName, $"live-combat-read-{index:D3}"));
                File.WriteAllText(Path.Combine(window.FullName, "ui-result.json"), """{"StatesObservedUtcTicks":1}""");
            }
            var battle = JobDeckRoutines.Create().Single(r => r.Info.Id == "w101.battle");
            var card = JobDeckRoutines.NewCard(battle.Info);
            card.Settings!["planMode"] = "rust-replay";
            card.Settings["recording"] = folder.FullName;
            Assert.False(battle.WritesGame(card));
            var operation = W101BattleCardReplay.Prepare(card);
            Assert.False(operation.Request.WritesGame);
            await using var scheduler = new OperationScheduler(folder.FullName, Path.Combine(folder.FullName, "locks"));
            var receipt = await scheduler.Submit(operation.Request, operation.Execute).Completion;
            Assert.Equal(OperationState.Completed, receipt.State);
            using var result = JsonDocument.Parse(File.ReadAllBytes(Assert.Single(receipt.Artifacts)));
            var replay = result.RootElement.GetProperty("recordedTurn");
            Assert.True(replay.GetProperty("Released").GetBoolean());
            Assert.True(replay.GetProperty("NextHand").GetBoolean());
            Assert.False(replay.GetProperty("TurnVerified").GetBoolean());
            Assert.Equal(0, result.RootElement.GetProperty("dispatches").GetInt32());
            var comparison = result.RootElement.GetProperty("handComparison");
            Assert.True(result.RootElement.GetProperty("sources").EnumerateObject().Count() > 32);
            if (shiftAfter) Assert.Equal(JsonValueKind.Null, comparison.ValueKind);
            else
            {
                Assert.Equal("Fire Dragon", comparison.GetProperty("TemplateName").GetString());
                Assert.Equal(4207582, comparison.GetProperty("SpellId").GetInt32());
                Assert.Equal(JsonValueKind.Null, comparison.GetProperty("instanceInNextHand").ValueKind);
                Assert.Equal(2, comparison.GetProperty("unreadCardControls").GetInt32());
                var changes = comparison.GetProperty("health").EnumerateArray().ToDictionary(
                    p => p.GetProperty("OwnerId").GetString()!, p => p.GetProperty("before").GetInt32() - p.GetProperty("after").GetInt32());
                Assert.Equal(1690, changes["2428566099064065734"]);
                Assert.Equal(3401, changes["2428566099064065740"]);
                Assert.Equal(JsonValueKind.Null, comparison.GetProperty("healthChangeAttribution").ValueKind);
            }
        }
        finally { folder.Delete(true); }
    }
}
