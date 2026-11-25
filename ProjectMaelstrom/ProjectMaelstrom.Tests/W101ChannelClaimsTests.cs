using ProjectMaelstrom.Utilities;
using Xunit;

namespace ProjectMaelstrom.Tests;

public class W101ChannelClaimsTests
{
    private static W101UiTreeResult Ui(bool? loading, string status = "observed", bool cleanup = true, bool hook = true)
    {
        var now = DateTime.UtcNow.Ticks;
        var states = new Dictionary<string, bool?> { ["nativeIdle"] = false };
        return new W101UiTreeResult(1, "test", W101UiTreeOperation.Version, WizwalkerOperation.SourceSha256,
            W101QuestConversationTests.Target, status, "test", loading, states, now, now, 100, cleanup, hook, 2, 2, 0, new(states));
    }

    private const string Wire =
        "[{\"channel\":\"memory.lifecycle\",\"confidence\":0.8,\"dependencies\":[\"memory.gameclient-state-offset\"]," +
        "\"fact\":\"client.loading\",\"observedAtMs\":1000,\"value\":\"false\"}]";

    [Theory]
    [InlineData(true, "true")]
    [InlineData(false, "false")]
    public void UiTreeReading_BecomesAClaim(bool loading, string expected)
    {
        var claim = W101ChannelClaims.FromUiTree(Ui(loading));
        Assert.NotNull(claim);
        Assert.Equal(expected, claim!.Value);
        Assert.Equal(W101ChannelClaims.LoadingFact, claim.Fact);
        Assert.Equal(W101ChannelClaims.UiChannel, claim.Channel);
    }

    [Fact]
    public void UiTree_StaysSilentWhenItsOwnPreconditionsFail()
    {
        Assert.Null(W101ChannelClaims.FromUiTree(Ui(null)));
        Assert.Null(W101ChannelClaims.FromUiTree(Ui(false, status: "failed")));
        Assert.Null(W101ChannelClaims.FromUiTree(Ui(false, cleanup: false)));
        Assert.Null(W101ChannelClaims.FromUiTree(Ui(false, hook: false)));
    }

    [Fact]
    public void UiTreeTimestamp_IsConvertedToUnixMilliseconds()
    {
        var claim = W101ChannelClaims.FromUiTree(Ui(false))!;
        Assert.InRange(W101ChannelClaims.NowMs() - claim.ObservedAtMs, 0, 5000);
    }

    [Fact]
    public void PythonWireFormat_Parses()
    {
        var claim = Assert.Single(W101ChannelClaims.FromJson(Wire));
        Assert.Equal("memory.lifecycle", claim.Channel);
        Assert.Equal("false", claim.Value);
        Assert.Equal(1000, claim.ObservedAtMs);
        Assert.Equal(["memory.gameclient-state-offset"], claim.Dependencies);
    }

    [Theory]
    [InlineData("{}")]
    [InlineData("[1]")]
    [InlineData("[{\"fact\":\"f\",\"value\":\"v\",\"channel\":\"c\",\"confidence\":\"high\",\"observedAtMs\":1}]")]
    [InlineData("[{\"fact\":\"f\",\"value\":\"v\",\"channel\":\"c\",\"confidence\":0.5,\"observedAtMs\":1.5}]")]
    [InlineData("[{\"fact\":\"\",\"value\":\"v\",\"channel\":\"c\",\"confidence\":0.5,\"observedAtMs\":1}]")]
    [InlineData("[{\"fact\":\"f\",\"value\":\"v\",\"channel\":\"c\",\"confidence\":0.5,\"observedAtMs\":1,\"dependencies\":[3]}]")]
    [InlineData("[{\"fact\":\"f\",\"value\":\"v\",\"channel\":\"c\",\"confidence\":0.5,\"observedAtMs\":1,\"dependencies\":\"x\"}]")]
    public void MalformedClaims_AreRejected_NotSkipped(string json) =>
        Assert.Throws<InvalidDataException>(() => W101ChannelClaims.FromJson(json));

    [Fact]
    public void OversizedOrOverlongLists_AreRejected()
    {
        var one = "{\"fact\":\"f\",\"value\":\"v\",\"channel\":\"c\",\"confidence\":0.5,\"observedAtMs\":1}";
        var tooMany = "[" + string.Join(",", Enumerable.Repeat(one, W101ChannelClaims.MaximumClaims + 1)) + "]";
        Assert.Throws<InvalidDataException>(() => W101ChannelClaims.FromJson(tooMany));
        Assert.Throws<InvalidDataException>(() => W101ChannelClaims.FromJson(new string(' ', W101ChannelClaims.MaximumJsonBytes + 1)));
    }

    [Fact]
    public void RealChannels_Agree_IsCorroborated()
    {
        var now = W101ChannelClaims.NowMs();
        var ui = W101ChannelClaims.FromUiTree(Ui(false))!;
        var memory = W101ChannelClaims.FromJson(Wire.Replace("1000", now.ToString())).Single();
        var verdict = new W101RecognitionChallenger().Evaluate(W101ChannelClaims.LoadingSpec, [ui, memory], now);
        Assert.Equal(RecognitionStatus.Corroborated, verdict.Status);
        Assert.Equal("false", verdict.Value);
    }

    [Fact]
    public void RealChannels_Disagree_IsContested_AndFeedsTheLadder()
    {
        var now = W101ChannelClaims.NowMs();
        var ui = W101ChannelClaims.FromUiTree(Ui(true))!;
        var memory = W101ChannelClaims.FromJson(Wire.Replace("1000", now.ToString())).Single();
        var verdict = new W101RecognitionChallenger().Evaluate(W101ChannelClaims.LoadingSpec, [ui, memory], now);
        Assert.Equal(RecognitionStatus.Contested, verdict.Status);
        Assert.True(verdict.IsFault);
    }

    [Fact]
    public void StaleMemoryReading_DoesNotCorroborateAFreshUiReading()
    {
        var now = W101ChannelClaims.NowMs();
        var ui = W101ChannelClaims.FromUiTree(Ui(false))!;
        var staleMemory = W101ChannelClaims.FromJson(Wire.Replace("1000", (now - 60_000).ToString())).Single();
        var verdict = new W101RecognitionChallenger().Evaluate(W101ChannelClaims.LoadingSpec, [ui, staleMemory], now);
        Assert.Equal(RecognitionStatus.Unverified, verdict.Status);
        Assert.Contains("stale:memory.lifecycle", verdict.Failed);
    }

    [Fact]
    public void SilentMemoryChannel_LeavesTheUiReadingUncorroborated()
    {
        var verdict = new W101RecognitionChallenger().Evaluate(W101ChannelClaims.LoadingSpec,
            [W101ChannelClaims.FromUiTree(Ui(false))!], W101ChannelClaims.NowMs());
        Assert.Equal(RecognitionStatus.Unverified, verdict.Status);
        Assert.Contains("single-independent-source", verdict.Untested);
    }
}
