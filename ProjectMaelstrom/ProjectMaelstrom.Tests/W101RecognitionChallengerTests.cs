using ProjectMaelstrom.Utilities;
using Xunit;

namespace ProjectMaelstrom.Tests;

public class W101RecognitionChallengerTests
{
    private const long Now = 100_000;

    private static FactSpec Spec(
        Func<string, bool>? plausible = null, Func<string, string, bool>? transition = null,
        IReadOnlyList<ImpliedCheck>? implications = null) =>
        new("in-battle", MaxAgeMs: 3000, ReverifyAfterMs: 10_000, plausible, transition, implications);

    private static RecognitionClaim Claim(string channel, string value, double confidence = 0.8,
        long at = Now - 100, params string[] deps) => new("in-battle", value, channel, confidence, at, deps);

    [Fact]
    public void TwoIndependentChannelsAgreeing_IsCorroborated_WithCappedConfidence()
    {
        var verdict = new W101RecognitionChallenger().Evaluate(Spec(),
            [Claim("memory", "true", 0.9, Now - 50, "build"), Claim("ui-tree", "true", 0.9, Now - 50, "layout")], Now);
        Assert.Equal(RecognitionStatus.Corroborated, verdict.Status);
        Assert.Equal("true", verdict.Value);
        Assert.InRange(verdict.Confidence, 0.9, W101RecognitionChallenger.ConfidenceCeiling);
        Assert.Contains("independent-corroboration:2", verdict.Survived);
    }

    [Fact]
    public void ConfidenceNeverReachesCertainty()
    {
        var verdict = new W101RecognitionChallenger().Evaluate(Spec(),
            [Claim("a", "true", 1.0), Claim("b", "true", 1.0), Claim("c", "true", 1.0)], Now);
        Assert.Equal(W101RecognitionChallenger.ConfidenceCeiling, verdict.Confidence);
    }

    [Fact]
    public void ChannelsSharingADependency_AreNotIndependentCorroboration()
    {
        var verdict = new W101RecognitionChallenger().Evaluate(Spec(),
            [Claim("memory", "true", 0.9, Now - 50, "layout-profile"), Claim("ui-tree", "true", 0.9, Now - 50, "layout-profile")], Now);
        Assert.Equal(RecognitionStatus.Unverified, verdict.Status);
        Assert.Contains("single-independent-source", verdict.Untested);
        Assert.True(verdict.Confidence <= 0.5);
    }

    [Fact]
    public void OneChannelReportingTwice_IsNotCorroboration()
    {
        var verdict = new W101RecognitionChallenger().Evaluate(Spec(),
            [Claim("memory", "true"), Claim("memory", "true")], Now);
        Assert.Equal(RecognitionStatus.Unverified, verdict.Status);
    }

    [Fact]
    public void AnyDisagreement_IsContested_AndNoValueIsPicked()
    {
        var verdict = new W101RecognitionChallenger().Evaluate(Spec(),
            [Claim("memory", "true", 0.99), Claim("ui-tree", "false", 0.3)], Now);
        Assert.Equal(RecognitionStatus.Contested, verdict.Status);
        Assert.Null(verdict.Value);
        Assert.Equal(0, verdict.Confidence);
        Assert.True(verdict.IsFault);
        Assert.Contains(verdict.Failed, f => f.StartsWith("channel-disagreement:"));
    }

    [Fact]
    public void StaleAndFutureDatedReadings_AreDiscardedAndReported()
    {
        var verdict = new W101RecognitionChallenger().Evaluate(Spec(),
            [Claim("memory", "true", 0.9, Now - 5000), Claim("ui-tree", "true", 0.9, Now + 60_000)], Now);
        Assert.Equal(RecognitionStatus.Unverified, verdict.Status);
        Assert.Contains("stale:memory", verdict.Failed);
        Assert.Contains("future-timestamp:ui-tree", verdict.Failed);
    }

    [Theory]
    [InlineData(double.NaN)]
    [InlineData(0.0)]
    [InlineData(1.5)]
    [InlineData(-0.1)]
    public void InvalidConfidenceIsRejected(double confidence)
    {
        var verdict = new W101RecognitionChallenger().Evaluate(Spec(),
            [Claim("memory", "true", confidence), Claim("ui-tree", "true", confidence)], Now);
        Assert.Equal(RecognitionStatus.Unverified, verdict.Status);
        Assert.Contains("invalid-confidence:memory", verdict.Failed);
    }

    [Fact]
    public void ImplausibleValue_IsDropped_AndAllImplausibleIsRefuted()
    {
        var spec = Spec(plausible: v => v is "true" or "false");
        var mixed = new W101RecognitionChallenger().Evaluate(spec,
            [Claim("memory", "banana"), Claim("ui-tree", "true"), Claim("ocr", "true")], Now);
        Assert.Equal(RecognitionStatus.Corroborated, mixed.Status);
        Assert.Contains("implausible:memory=banana", mixed.Failed);

        var refuted = new W101RecognitionChallenger().Evaluate(spec, [Claim("memory", "banana"), Claim("ui-tree", "42")], Now);
        Assert.Equal(RecognitionStatus.Refuted, refuted.Status);
        Assert.True(refuted.IsFault);
    }

    [Fact]
    public void FalseImpliedConsequence_RefutesEvenWhenChannelsAgree()
    {
        var spec = Spec(implications: [new ImpliedCheck("spellbook-visible", v => v == "true" ? false : true)]);
        var verdict = new W101RecognitionChallenger().Evaluate(spec, [Claim("memory", "true"), Claim("ui-tree", "true")], Now);
        Assert.Equal(RecognitionStatus.Refuted, verdict.Status);
        Assert.Contains("implication-false:spellbook-visible", verdict.Failed);
    }

    [Fact]
    public void UncheckableConsequence_IsReportedUntested_NotSurvived()
    {
        var spec = Spec(implications: [new ImpliedCheck("spellbook-visible", _ => null)]);
        var verdict = new W101RecognitionChallenger().Evaluate(spec, [Claim("memory", "true"), Claim("ui-tree", "true")], Now);
        Assert.Equal(RecognitionStatus.Corroborated, verdict.Status);
        Assert.Contains("implication:spellbook-visible", verdict.Untested);
        Assert.DoesNotContain(verdict.Survived, s => s.Contains("spellbook"));
    }

    [Fact]
    public void HoldingConsequence_IsRecordedAsSurvived()
    {
        var spec = Spec(implications: [new ImpliedCheck("spellbook-visible", _ => true)]);
        var verdict = new W101RecognitionChallenger().Evaluate(spec, [Claim("memory", "true"), Claim("ui-tree", "true")], Now);
        Assert.Contains("implication-holds:spellbook-visible", verdict.Survived);
    }

    [Fact]
    public void IllegalTransition_FromLastCorroboratedValue_IsContested()
    {
        var challenger = new W101RecognitionChallenger();
        var spec = Spec(transition: (from, to) => from != "in-zone" || to != "in-battle-won");
        var first = challenger.Evaluate(spec, [Claim("a", "in-zone"), Claim("b", "in-zone")], Now);
        Assert.Equal(RecognitionStatus.Corroborated, first.Status);

        var second = challenger.Evaluate(spec, [Claim("a", "in-battle-won", 0.8, Now + 400), Claim("b", "in-battle-won", 0.8, Now + 400)], Now + 500);
        Assert.Equal(RecognitionStatus.Contested, second.Status);
        Assert.Contains("illegal-transition:in-zone->in-battle-won", second.Failed);
    }

    [Fact]
    public void LegalTransition_IsRecordedAsSurvived()
    {
        var challenger = new W101RecognitionChallenger();
        var spec = Spec(transition: (_, _) => true);
        challenger.Evaluate(spec, [Claim("a", "false"), Claim("b", "false")], Now);
        var next = challenger.Evaluate(spec, [Claim("a", "true", 0.8, Now + 900), Claim("b", "true", 0.8, Now + 900)], Now + 1000);
        Assert.Contains("transition-legal", next.Survived);
    }

    [Fact]
    public void TrustExpires_UntilReCorroborated()
    {
        var challenger = new W101RecognitionChallenger();
        var spec = Spec();
        challenger.Evaluate(spec, [Claim("a", "true"), Claim("b", "true")], Now);
        Assert.Equal("true", challenger.TrustedValue(spec, Now + 5000));
        Assert.Null(challenger.TrustedValue(spec, Now + 10_001));

        challenger.Evaluate(spec, [Claim("a", "true", 0.8, Now + 19_900), Claim("b", "true", 0.8, Now + 19_900)], Now + 20_000);
        Assert.Equal("true", challenger.TrustedValue(spec, Now + 20_500));
    }

    [Fact]
    public void ContestedOrUnverifiedEvaluation_DoesNotRefreshTrust()
    {
        var challenger = new W101RecognitionChallenger();
        var spec = Spec();
        challenger.Evaluate(spec, [Claim("a", "true"), Claim("b", "true")], Now);
        challenger.Evaluate(spec, [Claim("a", "true", 0.8, Now + 7900)], Now + 8000);
        Assert.Null(challenger.TrustedValue(spec, Now + 10_500));
    }

    [Fact]
    public void ClaimsForOtherFactsAreIgnored()
    {
        var other = new RecognitionClaim("pips", "7", "memory", 0.9, Now);
        var verdict = new W101RecognitionChallenger().Evaluate(Spec(), [other], Now);
        Assert.Equal(RecognitionStatus.Unverified, verdict.Status);
    }

    [Fact]
    public void ReEvaluationHasNoMemoryOfPastSuccess_ContradictionAfterCorroborationIsStillCaught()
    {
        var challenger = new W101RecognitionChallenger();
        var spec = Spec();
        Assert.Equal(RecognitionStatus.Corroborated,
            challenger.Evaluate(spec, [Claim("a", "true"), Claim("b", "true")], Now).Status);
        Assert.Equal(RecognitionStatus.Contested,
            challenger.Evaluate(spec, [Claim("a", "true", 0.8, Now + 900), Claim("b", "false", 0.8, Now + 900)], Now + 1000).Status);
    }

    [Fact]
    public void ContestedRecognition_FeedsTheFallbackLadder()
    {
        var challenger = new W101RecognitionChallenger();
        var controller = new W101FallbackController();
        var healthy = new W101FallbackSignals(
            new BuildReviewResult(true, "h", "r13-current", "ok"), true, true,
            new ClientSettingsResult(true, true, 1, 1, 1, "ok"), new UiVerificationResult(true, 1, null, "ok"));
        Assert.Equal(W101FallbackTier.Full, controller.Evaluate(healthy).Tier);

        var verdict = challenger.Evaluate(Spec(), [Claim("a", "true"), Claim("b", "false")], Now);
        Assert.True(verdict.IsFault);
        controller.RecordFault();
        Assert.Equal(W101FallbackTier.Degraded, controller.Evaluate(healthy).Tier);

        controller.RecordFault();
        Assert.Equal(W101FallbackTier.SafeHalt, controller.Evaluate(healthy).Tier);
    }

    [Fact]
    public void NullArgumentsAreRejected()
    {
        var challenger = new W101RecognitionChallenger();
        Assert.Throws<ArgumentNullException>(() => challenger.Evaluate(null!, [], Now));
        Assert.Throws<ArgumentNullException>(() => challenger.Evaluate(Spec(), null!, Now));
    }
}
