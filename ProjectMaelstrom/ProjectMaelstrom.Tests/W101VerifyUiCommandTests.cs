using ProjectMaelstrom.Utilities;
using Xunit;

namespace ProjectMaelstrom.Tests;

internal sealed class FakePerceptionProvider(Func<Task<GamePerceptionResult>> read) : IGamePerceptionProvider
{
    public GameTargetIdentity Identity { get; } =
        new(1, 1, 1, "WizardGraphicalClient", "C:/fake.exe", "fake-hash");
    public Task<GamePerceptionResult> ReadAsync(OperationContext context, CancellationToken cancellation) => read();
}

public class W101VerifyUiCommandTests
{
    private static OperationContext Ctx() => new(
        new OperationRequest("t", "t", "v1", 5, true, "x", new Dictionary<string, string>()), "/tmp/data", null);

    [Fact]
    public async Task UsableFactsReportSuccess()
    {
        var facts = new Dictionary<string, string> { ["nativeIdle"] = "True" };
        var provider = new FakePerceptionProvider(
            () => Task.FromResult(new GamePerceptionResult("w101.ui-tree", facts, RejectedReason: null)));
        var result = await W101VerifyUiCommand.RunOutboundAsync(provider, Ctx());
        Assert.True(result.Usable);
        Assert.Equal(1, result.FactCount);
        Assert.Null(result.RejectedReason);
        Assert.Contains("succeeded", result.Message);
    }

    [Fact]
    public async Task AStructuredRejectionIsReportedNotUsable()
    {
        var provider = new FakePerceptionProvider(() => Task.FromResult(
            new GamePerceptionResult("w101.ui-tree", new Dictionary<string, string>(),
                RejectedReason: "client-build-unreviewed")));
        var result = await W101VerifyUiCommand.RunOutboundAsync(provider, Ctx());
        Assert.False(result.Usable);
        Assert.Equal("client-build-unreviewed", result.RejectedReason);
        Assert.Contains("client-build-unreviewed", result.Message);
    }

    [Fact]
    public async Task AThrownIdentityFailureIsCaughtAndReportedNotUsable()
    {
        var provider = new FakePerceptionProvider(
            () => throw new InvalidOperationException("The W101 perception target is no longer current."));
        var result = await W101VerifyUiCommand.RunOutboundAsync(provider, Ctx());
        Assert.False(result.Usable);
        Assert.Contains("Live UI read failed", result.Message);
        Assert.Contains("no longer current", result.Message);
    }

    [Fact]
    public async Task CancellationPropagates()
    {
        using var cts = new CancellationTokenSource();
        cts.Cancel();
        var provider = new FakePerceptionProvider(() =>
            throw new OperationCanceledException());
        await Assert.ThrowsAsync<OperationCanceledException>(
            () => W101VerifyUiCommand.RunOutboundAsync(provider, Ctx(), cts.Token));
    }
}
