using System.Text.Json;
using ProjectMaelstrom.Utilities;

namespace ProjectMaelstrom.Tests;

public sealed class W101NamedDungeonEntryTests
{
    private const string Luke = "1688849862594384";
    private static W101DungeonEntryCard Card => W101DungeonEntryCard.Load(TestRepository.Root);

    private static W101UiTreeResult Read(string key)
    {
        using var source = JsonDocument.Parse(File.ReadAllText(Path.Combine(AppContext.BaseDirectory,
            "TestData", "Combat", "twofaces-entry.json")));
        return source.RootElement.GetProperty(key).GetProperty("observation").Deserialize<W101UiTreeResult>()!;
    }

    [Theory]
    [InlineData("door", true)]
    [InlineData("neighbor", false)]
    [InlineData("loading", false)]
    public void EntranceUsesTheDestinationPrintedOnTheCard(string sample, bool enter)
    {
        var seen = Read(sample);
        Assert.Equal(enter, Card.AtEntrance(seen.Target, seen.RunId, seen, seen.ObservedUtcTicks));
        var adjacent = Card with { Prompt = "Mini Game Sigil" };
        Assert.Equal(sample == "neighbor", adjacent.AtEntrance(seen.Target, seen.RunId, seen, seen.ObservedUtcTicks));
    }

    [Fact]
    public void InsideOnlyHandsOffWhenTheStreetBattleBinderRecognizesTheSameDuelAndWizard()
    {
        var landing = Read("landing");
        var hand = Read("hand");
        var card = Card;
        var pose = landing.PoseCandidate!;
        var key = W101LiveBattleInterior.CharacterInZone(pose, card.Interior);
        Assert.NotNull(key);
        Assert.False(W101WizardBuildEvidence.MatchesCombatOwner(key, Luke));
        Assert.Null(card.MatchDuel(landing.Target, Luke, landing, landing, pose.ObservedUtcTicks));
        Assert.True(W101BattleRescue.OwnsSoloHand(hand.CombatContext!, Luke));
        Assert.Null(card.MatchDuel(hand.Target, Luke, hand, landing, hand.ObservedUtcTicks));
        Assert.Equal(1, hand.CombatContext!.DuelCandidates!.Round);
        var paired = Read("paired");
        Assert.Equal(key, W101LiveBattleInterior.CharacterInZone(paired.PoseCandidate!, card.Interior));
        var expected = new W101BattleRescue.Encounter(hand.CombatContext.DuelCandidates.DuelId!, Luke);
        long now = Math.Max(paired.ObservedUtcTicks, paired.PoseCandidate!.ObservedUtcTicks);
        Assert.Equal(expected, card.MatchDuel(paired.Target, Luke, paired, null, now));
        Assert.Null(card.MatchDuel(paired.Target, "2", paired, null, now));
        Assert.Null((card with { Interior = "Khrysalis/KR_Z00_Hub" }).MatchDuel(paired.Target, Luke, paired, null, now));
    }

    [Theory]
    [InlineData("absent")]
    [InlineData("stale")]
    [InlineData("other-interior")]
    [InlineData("other-wizard")]
    [InlineData("other-window")]
    [InlineData("loading")]
    public void IncompleteOrConflictingObservationsDoNotStartBattle(string scenario)
    {
        var card = Card;
        W101UiTreeResult? landing = Read("landing");
        var hand = Read("hand");
        long now = hand.ObservedUtcTicks;
        string wizard = Luke;
        switch (scenario)
        {
            case "absent": landing = null; break;
            case "stale": now += TimeSpan.FromMinutes(1).Ticks; break;
            case "other-interior": card = card with { Interior = "Khrysalis/KR_Z00_Hub" }; break;
            case "other-wizard": wizard = "2"; break;
            case "other-window": landing = landing with { Target = landing.Target with { ProcessId = 1 } }; break;
            case "loading": hand = hand with { Loading = true }; break;
        }
        Assert.Null(card.MatchDuel(hand.Target, wizard, hand, landing, now));
    }

    [Fact]
    public void CoObservedPoseStillRequiresASoloPlanningHandWithTheSameOwners()
    {
        var paired = Read("paired");
        var combat = paired.CombatContext!;
        var fields = combat.FieldCandidates!;
        var now = paired.PoseCandidate!.ObservedUtcTicks;
        foreach (var conflicting in new[] {
            combat with { HandVisible = false },
            combat with { FieldCandidates = fields with { Cards = [] } },
            combat with { FieldCandidates = fields with { Participants = fields.Participants.Select(p => p with { IsPlayer = true }).ToArray() } },
            combat with { DuelCandidates = combat.DuelCandidates! with { ParticipantOwnerIds = [Luke] } },
        })
            Assert.Null(Card.MatchDuel(paired.Target, Luke, paired with { CombatContext = conflicting }, null, now));
        Assert.Null(Card.MatchDuel(paired.Target, Luke, paired, null, now + TimeSpan.FromMinutes(1).Ticks));
    }

    [Fact]
    public async Task RecordedPlanningHandEntersTheSharedBattleOperationWithoutInventingACast()
    {
        var paired = Read("paired");
        var context = paired.CombatContext!;
        var duel = context.DuelCandidates!;
        var stamp = paired.StatesObservedUtcTicks;
        var encounter = Card.MatchDuel(paired.Target, Luke, paired, null, paired.PoseCandidate!.ObservedUtcTicks);
        Assert.NotNull(encounter);
        var snapshot = new W101CombatSnapshot(paired.RunId, paired.Target, duel.DuelId, duel.Round, "recorded-hand",
            stamp, W101CombatPhase.Planning, [], CleanupConfirmed: paired.CleanupConfirmed,
            PlayerSubjectId: Assert.Single(context.FieldCandidates!.Participants, p => p.IsPlayer).OwnerId);
        Assert.True(encounter.Contains(snapshot));
        Assert.False(encounter.Contains(snapshot with { EncounterId = "different-duel" }));
        Assert.False(encounter.Contains(snapshot with { PlayerSubjectId = "different-wizard" }));
        var runtime = new W101CombatTurnRuntime(t => t == paired.Target, () => 0, (_, _) => true,
            (_, _, _, _) => Task.FromResult(snapshot), (_, _) => Task.FromResult<W101CombatTurnPlan?>(null),
            (_, _, _, _) => throw new InvalidOperationException("Replay has no input adapter."),
            () => 0, () => stamp, (_, _) => Task.CompletedTask);
        var battle = encounter.PrepareBattle(paired.Target, runtime, new(MaximumTurns: 1, MaximumReads: 2));
        Assert.Equal(W101CombatBattleOperation.Id, battle.Request.Operation);
        var directory = Directory.CreateTempSubdirectory("named-dungeon-replay-");
        try
        {
            await using var scheduler = new OperationScheduler(directory.FullName, Path.Combine(directory.FullName, "locks"));
            var parent = new OperationRequest(Guid.NewGuid().ToString("N"), W101LiveBattleVisit.Id, "offline", 30,
                true, battle.Request.Target, new Dictionary<string, string>());
            var result = await scheduler.Submit(parent, battle.Execute).Completion;
            using var report = JsonDocument.Parse(File.ReadAllText(Assert.Single(result.Artifacts)));
            Assert.Equal(duel.DuelId, report.RootElement.GetProperty("encounterId").GetString());
            Assert.Equal(0, report.RootElement.GetProperty("dispatches").GetInt32());
            Assert.False(report.RootElement.GetProperty("victoryObserved").GetBoolean());
        }
        finally { directory.Delete(recursive: true); }
    }
}
