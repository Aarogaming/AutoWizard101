using System.Text.Json;
using ProjectMaelstrom.Utilities;

namespace ProjectMaelstrom.Tests;

public sealed class W101PartyReviewCardTests
{
    private static readonly JobRoutine Review = JobDeckRoutines.Create().Single(r => r.Info.Id == "review.combat");

    [Theory]
    [InlineData(null)]
    [InlineData("turn")]
    [InlineData("party-hand")]
    public void SavedCardsUseTheOfflineReviewWithOnlyTheirOwnEvidence(string? mode)
    {
        var card = JobDeckRoutines.NewCard(Review.Info) with { InDeck = true };
        card.Settings!.Clear();
        card.Settings["workspace"] = "saved";
        if (mode != null) card.Settings["mode"] = mode;
        string[] files = mode == "party-hand" ? ["handFile", "bindingFile", "globeFile"] : ["castFile", "openingFile"];
        foreach (var file in files) card.Settings[file] = file + ".json";

        var document = new JobDeckDocument("Review", "wizard101", [card]);
        var routines = new Dictionary<string, JobRoutine> { [Review.Info.Id] = Review };
        JobDeckRules.Validate(document, routines);
        Assert.False(Review.WritesGame(card));

        foreach (var file in files)
        {
            card.Settings.Remove(file);
            Assert.Contains(file, Assert.Throws<InvalidDataException>(() => JobDeckRules.Validate(document, routines)).Message);
            card.Settings[file] = file + ".json";
        }
    }

    [Theory]
    [InlineData("""{"support":"waiting","proposal":null,"reason":"frame mismatch","dispatchAuthorized":false}""", "frame mismatch")]
    [InlineData("""{"support":"party-replay-advisory","proposal":{"instanceId":17,"name":"Satyr","target":{"kind":"ally","subject":"31"}},"dispatchAuthorized":false}""", "Satyr")]
    public void ReceiptExplainsAWaitOrNamesTheSuggestedCard(string json, string expected)
    {
        using var report = JsonDocument.Parse(json);
        Assert.Contains(expected, W101CombatLogReplay.PartyResultMessage(report.RootElement));
    }

    [Theory]
    [InlineData("""{"support":"waiting","proposal":null,"reason":"frame mismatch","dispatchAuthorized":true}""")]
    [InlineData("""{"support":"waiting","proposal":null,"reason":"frame mismatch"}""")]
    [InlineData("""{"support":"waiting","proposal":null,"reason":"","dispatchAuthorized":false}""")]
    [InlineData("""{"support":"waiting","proposal":{},"reason":"frame mismatch","dispatchAuthorized":false}""")]
    [InlineData("""{"support":"party-replay-advisory","proposal":null,"dispatchAuthorized":false}""")]
    [InlineData("""{"support":"party-replay-advisory","proposal":{"name":"Satyr"},"dispatchAuthorized":false}""")]
    [InlineData("""{"support":"base-model-advisory","proposal":{},"dispatchAuthorized":false}""")]
    public void ReviewRejectsUnexpectedAuthorityOrContradictoryEvidence(string json)
    {
        using var report = JsonDocument.Parse(json);
        Assert.Throws<InvalidDataException>(() => W101CombatLogReplay.PartyResultMessage(report.RootElement));
    }
}
