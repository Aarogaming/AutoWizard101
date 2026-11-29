using System.Text.Json;
using System.Text.Json.Nodes;
using ProjectMaelstrom.Data;
using ProjectMaelstrom.Utilities;

namespace ProjectMaelstrom.Tests;

public sealed class W101BattleCycleJournalTests
{
    private const string Wizard = "1688849862594384", Duel = "2428566099064065624";
    private static JsonNode Fixture() => JsonNode.Parse(File.ReadAllText(Path.Combine(AppContext.BaseDirectory,
        "TestData", "Combat", "twoface-utility-hand.json")))!;

    private static W101CombatCardCandidate? Review(JsonNode sample) => W101BattleCardReplay.ReviewDuplicate(
        JsonSerializer.SerializeToElement(sample["forecast"]), JsonSerializer.SerializeToElement(sample["hand"]),
        Wizard, Duel, 7, (long)sample["source"]!["treeTicks"]!);

    [Fact]
    public void RecordedPartialHandKeepsACopyAndIgnoresTheOrderOfItsSlots()
    {
        var sample = Fixture();
        var fields = sample["hand"]!["fieldCandidates"]!;
        Assert.Equal(2, fields["rejected"]!.AsArray().Count);
        var first = Assert.IsType<W101CombatCardCandidate>(Review(sample));
        Assert.Equal(4207537U, first.SpellId);
        Assert.Equal("Primordial", first.TemplateName);
        var cards = fields["cards"]!.AsArray();
        fields["cards"] = new JsonArray(cards.Reverse().Select(c => c!.DeepClone()).ToArray());
        Assert.Equal(first.SpellId, Review(sample)?.SpellId);
        var hand = sample["hand"].Deserialize<W101CombatUiContext>(WizwalkerOperation.Json)!;
        // Only one copy of each utility card could be placed on screen.
        Assert.Null(W101LiveBattlePlanning.DuplicateUtility(hand, Wizard, id => id is 4207537 or 4207545));
    }

    [Theory]
    [InlineData("health")]
    [InlineData("foreign-hand")]
    [InlineData("earlier-frame")]
    [InlineData("selected")]
    [InlineData("no-ordinary-pair")]
    [InlineData("unread-variant")]
    [InlineData("identity-collision")]
    [InlineData("cast-available")]
    [InlineData("other-wait")]
    public void RecoveryRequiresBoundEvidenceForTheTwoCopies(string change)
    {
        var sample = Fixture();
        var fields = sample["hand"]!["fieldCandidates"]!;
        var cards = fields["cards"]!.AsArray();
        var forecast = sample["forecast"]!;
        switch (change)
        {
            case "health":
                fields["participants"]!.AsArray().Single(p => (bool)p!["isPlayer"]!)!["health"] = 100;
                break;
            case "foreign-hand": forecast["basis"]!["wizard"] = "another"; break;
            case "earlier-frame": forecast["basis"]!["observedUtcTicks"] = "1"; break;
            case "selected": cards[0]!["checkedCandidate"] = true; break;
            case "unread-variant": cards[0]!.AsObject().Remove("treasure"); break;
            case "no-ordinary-pair":
                cards[0]!["treasure"] = true;
                cards[2]!["enchantmentId"] = 3;
                break;
            case "identity-collision": cards[0]!["spellId"] = (long)cards[3]!["spellId"]!; break;
            case "cast-available": forecast["proposal"] = new JsonObject(); break;
            case "other-wait": forecast["reason"] = "party-owner-unconfirmed"; break;
        }
        Assert.Null(Review(sample));
    }

    [Fact]
    public void DelayedJournalCannotReopenAFightAfterTheTalkObjectiveAppears()
    {
        long now = DateTime.UtcNow.Ticks;
        const string hunt = "Defeat Lost Souls in Haunted Tower (1 of 3)";
        const string talk = "Talk To Penny in Haunted Tower";
        var session = new W101ProgressionSessionState();
        string? Check(string? objective, int offset, string action)
        {
            var values = new Dictionary<string, JsonElement>();
            if (objective is not null) values["quest.objective"] = JsonSerializer.SerializeToElement(objective);
            var facts = new JobFacts("wizard101", "session", new DateTime(now + offset, DateTimeKind.Utc),
                values, "test");
            var borrow = new DataBorrow(1, 2, now + 10, 2000, false, true, "Haunted Tower", [], null, facts, LatestFactsEpoch: 2);
            return W101ProgressionConductorOperation.CheckBattleCredit(session, borrow, "session", action, now + 10);
        }
        Assert.Null(Check(hunt, -1, "EngageQuestMobs"));
        session.ObjectiveAtBattleEnd = session.LastTrackedObjective;
        session.BattleEndedUtcTicks = now;
        Assert.Null(Check(talk, 5, "NavigateAndInteract"));
        Assert.Equal("awaiting-ordered-post-battle-journal", Check(hunt, 2, "EngageQuestMobs"));
        Assert.Equal("awaiting-ordered-post-battle-journal", Check(hunt, 5, "EngageQuestMobs"));
        Assert.Equal("awaiting-post-battle-journal", Check("", 2, "IdleAwaitQuest"));
        Assert.Equal("awaiting-post-battle-journal", Check(null, 6, "IdleAwaitQuest"));
        Assert.Equal("awaiting-post-battle-journal", Check("Unreadable quest text", 6, "IdleAwaitQuest"));
        Assert.Equal(W101QuestIntentAction.Talk, session.LastTrackedObjective!.Action);
        Assert.Null(Check(talk, 5, "NavigateAndInteract"));
        Assert.Null(Check("Defeat Nightshade in Haunted Tower", 6, "EngageQuestMobs"));
    }
}
