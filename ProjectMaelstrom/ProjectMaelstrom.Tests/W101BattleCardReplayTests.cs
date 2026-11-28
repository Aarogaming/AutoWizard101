using ProjectMaelstrom.Utilities;
using System.Text.Json;
using System.Text.Json.Nodes;

namespace ProjectMaelstrom.Tests;

public sealed class W101BattleCardReplayTests
{
    [Theory]
    [InlineData(null, null, "reviewer-unavailable")]
    [InlineData("""{"support":"waiting","reason":"no-supported-observed-castable-play"}""", null, "no-supported-observed-castable-play")]
    [InlineData("""{"support":"waiting","reason":null}""", null, "forecast-binding-unconfirmed")]
    [InlineData("""{"support":"base-model-advisory"}""", null, "forecast-binding-unconfirmed")]
    [InlineData("""{"support":"base-model-advisory"}""", "base-model-advisory", null)]
    public void ReplayExplainsWhyItWithheldTheRecommendation(string? json, string? advisory, string? expected)
    {
        using var report = json is null ? null : JsonDocument.Parse(json);
        Assert.Equal(expected, W101BattleCardReplay.WithheldReason(report?.RootElement, advisory));
    }

    [Theory]
    [InlineData("rust-replay", false)]
    [InlineData("mcts", true)]
    [InlineData("pass", true)]
    public void OnlySavedBattleModeReleasesInputRequirement(string mode, bool writes)
    {
        var battle = JobDeckRoutines.Create().Single(r => r.Info.Id == "w101.battle");
        var card = JobDeckRoutines.NewCard(battle.Info);
        card.Settings!["planMode"] = mode;
        Assert.Equal(writes, battle.WritesGame(card));
        if (!writes) Assert.Throws<InvalidDataException>(() => battle.Validate(card));
    }

    [Theory]
    [InlineData("{}", "roster-missing")]
    [InlineData("""{"fieldCandidates":{"participants":[]}}""", "no-player-observed")]
    [InlineData("""{"fieldCandidates":{"participants":[{"isPlayer":true}]}}""", "player-owner-id-missing")]
    [InlineData("""{"fieldCandidates":{"participants":[{"isPlayer":true,"ownerId":17}]}}""", "player-owner-id-missing")]
    [InlineData("""{"fieldCandidates":{"participants":[{"isPlayer":true,"ownerId":"17"},{}]}}""", "player-flag-unknown")]
    public void IncompleteRostersGiveTheRecorderAReasonToWithhold(string context, string reason)
    {
        using var observed = JsonDocument.Parse(context);
        Assert.Equal(((string?)null, reason), W101BattleCardReplay.ReadSoloOwner(observed.RootElement));
    }

    [Theory]
    [InlineData(false)]
    [InlineData(true)]
    public void LocalOwnerBindingIsIndependentOfRosterOrder(bool reversed)
    {
        var subjects = new[] { new { isPlayer = true, ownerId = "31" }, new { isPlayer = false, ownerId = "32" } };
        var roster = reversed ? subjects.Reverse().ToArray() : subjects;
        var solo = JsonSerializer.SerializeToElement(new { fieldCandidates = new { participants = roster } });
        Assert.Equal(("31", (string?)null), W101BattleCardReplay.ReadSoloOwner(solo));

        var ally = new { isPlayer = true, ownerId = "33" };
        var party = JsonSerializer.SerializeToElement(new { fieldCandidates = new { participants = reversed ? roster.Prepend(ally) : roster.Append(ally) } });
        Assert.Equal(((string?)null, "multiple-players-without-local-binding"), W101BattleCardReplay.ReadSoloOwner(party));
    }

    [Theory]
    [InlineData("{}", true, null)]
    [InlineData("""{"round":null}""", true, null)]
    [InlineData("""{"round":5}""", true, 5)]
    [InlineData("""{"round":0}""", false, null)]
    [InlineData("""{"round":-1}""", false, null)]
    [InlineData("""{"round":"1"}""", false, null)]
    [InlineData("null", false, null)]
    public void OnlyAnAbsentOrNullRoundInADuelIsUnnumbered(string json, bool valid, int? number)
    {
        using var duel = JsonDocument.Parse(json);
        Assert.Equal(valid, W101BattleCardReplay.TryReadRound(duel.RootElement, out var actual));
        Assert.Equal(number, actual);
    }

    private static JsonNode SavedHand() => JsonNode.Parse("""
        {"planningVisible":true,"handVisible":true,
         "controls":[{"index":7,"kind":"hand-descendant","name":"Card1","visible":true,"enabled":true}],
         "duelCandidates":{"status":"matched","phase":"planning","duelId":"92","participantOwnerIds":["17","18"]},
         "fieldCandidates":{"rejected":[],
          "cards":[{"spellId":42,"controlIndex":7,"castableCandidate":true,"grayedCandidate":false,"checkedCandidate":false}],
          "participants":[{"ownerId":"17","isPlayer":true,"teamId":0,"health":110,"healthHidden":false},
                          {"ownerId":"18","isPlayer":false,"teamId":1,"health":60,"healthHidden":false}]}}
        """)!;

    private static JsonNode Forecast() => JsonNode.Parse("""
        {"support":"base-model-advisory",
         "basis":{"wizard":"17","duelId":"92","round":null,"observedUtcTicks":"40000003"},
         "coach":{"context":{"encounter_id":"92","wizard_id":"17","snapshot_id":"92-40000003","round":null,"observed_ms":4000},
                  "actorSubjectId":"17","cardSubjectId":"spell:42"},
         "proposal":{"instanceId":42,"target":{"kind":"enemy","subject":"18"}}}
        """)!;

    private static string? Bind(JsonNode forecast, JsonNode source, int? round = null) =>
        W101BattleCardReplay.BindSavedForecast(JsonSerializer.SerializeToElement(forecast), JsonSerializer.SerializeToElement(source),
            "17", "92", round, 40000003);

    [Theory]
    [InlineData("""{"kind":"enemy","subject":"18"}""")]
    [InlineData("""{"kind":"self","subject":"17"}""")]
    [InlineData("""{"kind":"all-enemies","subjects":["18"]}""")]
    public void SavedHandBindsObservedTargetsWithoutATurnNumber(string target)
    {
        var source = SavedHand();
        var forecast = Forecast();
        forecast["proposal"]!["target"] = JsonNode.Parse(target);
        Assert.Equal("unnumbered-hand-advisory", Bind(forecast, source));
        Assert.Null(Bind(forecast, source, 5));
        source["duelCandidates"]!["round"] = 5;
        forecast["basis"]!["round"] = 5;
        forecast["coach"]!["context"]!["round"] = 5;
        Assert.Equal("base-model-advisory", Bind(forecast, source, 5));
    }

    [Theory]
    [InlineData("basis-round")]
    [InlineData("coach-round")]
    [InlineData("omitted-round")]
    [InlineData("ticks")]
    [InlineData("foreign-wizard")]
    [InlineData("foreign-duel")]
    [InlineData("unobserved-instance")]
    [InlineData("rejected")]
    [InlineData("duplicate-instance")]
    [InlineData("duplicate-control")]
    [InlineData("disabled")]
    [InlineData("selected")]
    [InlineData("unknown-castability")]
    [InlineData("stale-target")]
    [InlineData("fainted-target")]
    [InlineData("incomplete-enemies")]
    [InlineData("wrong-team")]
    public void SavedUnnumberedPlayWithholdsWhenEvidenceDisagrees(string change)
    {
        var source = SavedHand();
        var forecast = Forecast();
        var fields = source["fieldCandidates"]!;
        var cards = fields["cards"]!.AsArray();
        var controls = source["controls"]!.AsArray();
        var enemy = fields["participants"]![1]!;
        var proposal = forecast["proposal"]!;
        switch (change)
        {
            case "basis-round": forecast["basis"]!["round"] = 1; break;
            case "coach-round": forecast["coach"]!["context"]!["round"] = 1; break;
            case "omitted-round": forecast["basis"]!.AsObject().Remove("round"); break;
            case "ticks": forecast["basis"]!["observedUtcTicks"] = "40000004"; break;
            case "foreign-wizard": forecast["basis"]!["wizard"] = "18"; break;
            case "foreign-duel": source["duelCandidates"]!["duelId"] = "93"; break;
            case "unobserved-instance": cards[0]!["spellId"] = 41; break;
            case "rejected": fields["rejected"]!.AsArray().Add(new JsonObject()); break;
            case "duplicate-instance": cards.Add(cards[0]!.DeepClone()); break;
            case "duplicate-control": controls.Add(controls[0]!.DeepClone()); break;
            case "disabled": controls[0]!["enabled"] = false; break;
            case "selected": cards[0]!["checkedCandidate"] = true; break;
            case "unknown-castability": cards[0]!.AsObject().Remove("castableCandidate"); break;
            case "stale-target": proposal["target"]!["subject"] = "19"; break;
            case "fainted-target": enemy["health"] = 0; break;
            case "incomplete-enemies": proposal["target"] = JsonNode.Parse("""{"kind":"all-enemies","subjects":["19"]}"""); break;
            case "wrong-team": enemy["teamId"] = 0; break;
        }
        Assert.Null(Bind(forecast, source));
    }
}
