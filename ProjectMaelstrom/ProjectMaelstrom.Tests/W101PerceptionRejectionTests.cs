using ProjectMaelstrom.Utilities;
using Xunit;

namespace ProjectMaelstrom.Tests;

public class W101PerceptionRejectionTests
{
    private static W101UiTreeResult Observed()
    {
        var now = DateTime.UtcNow.Ticks;
        var states = new Dictionary<string, bool?> { ["menu"] = true };
        return new W101UiTreeResult(1, "test", W101UiTreeOperation.Version, WizwalkerOperation.SourceSha256,
            W101QuestConversationTests.Target, "observed", "ok", false, states, now, now, 100, true, true, 2, 2, 0, new(states));
    }

    [Theory]
    [InlineData("client-build-unreviewed")]
    [InlineData("root-signature-unavailable")]
    [InlineData("root-instruction-changed")]
    [InlineData("scratch-signature-unavailable")]
    [InlineData("dependency-unavailable")]
    [InlineData("ui-observation-unavailable")]
    public async Task KnownCompatibilityCodes_BecomeARejectedResult_NotAnException(string code)
    {
        var result = await W101PerceptionProvider.ReadFromAsync(
            _ => throw new InvalidOperationException(code), default);
        Assert.Equal(code, result.RejectedReason);
        Assert.Empty(result.Facts);
        Assert.Equal("w101.ui-tree", result.Source);
    }

    [Theory]
    [InlineData("Facts observation stopped: timeout")]
    [InlineData("Facts observation hook restoration is unconfirmed.")]
    [InlineData("")]
    public async Task OtherInvalidOperationExceptions_StillPropagate(string message) =>
        await Assert.ThrowsAsync<InvalidOperationException>(() => W101PerceptionProvider.ReadFromAsync(
            _ => throw new InvalidOperationException(message), default));

    [Fact]
    public async Task NonInvalidOperationExceptions_StillPropagate() =>
        await Assert.ThrowsAsync<InvalidDataException>(() => W101PerceptionProvider.ReadFromAsync(
            _ => throw new InvalidDataException("client-build-unreviewed"), default));

    [Fact]
    public async Task Cancellation_StillPropagates() =>
        await Assert.ThrowsAnyAsync<OperationCanceledException>(() => W101PerceptionProvider.ReadFromAsync(
            _ => throw new OperationCanceledException(), default));

    [Fact]
    public async Task ObservedStates_BecomeFacts()
    {
        var result = await W101PerceptionProvider.ReadFromAsync(_ => Task.FromResult<W101UiTreeResult?>(Observed()), default);
        Assert.Equal("true", result.Facts["menu"], ignoreCase: true);
        Assert.Equal("true", result.Facts["stable.menu"], ignoreCase: true);
    }

    [Fact]
    public async Task NullObservation_YieldsNoFacts_AndNoInventedReason()
    {
        var result = await W101PerceptionProvider.ReadFromAsync(_ => Task.FromResult<W101UiTreeResult?>(null), default);
        Assert.Empty(result.Facts);
        Assert.Null(result.RejectedReason);
    }

    [Fact]
    public async Task RejectedPerception_MakesVerifyUiUnusable_WithTheReason()
    {
        var rejected = await W101PerceptionProvider.ReadFromAsync(
            _ => throw new InvalidOperationException("client-build-unreviewed"), default);
        var provider = new FakePerceptionProvider(() => Task.FromResult(rejected));
        var ctx = new OperationContext(
            new OperationRequest("t", "t", "v1", 5, true, "x", new Dictionary<string, string>()), "/tmp/data", null);
        var verdict = await W101VerifyUiCommand.RunOutboundAsync(provider, ctx, default);
        Assert.False(verdict.Usable);
        Assert.Equal("client-build-unreviewed", verdict.RejectedReason);
    }
}
