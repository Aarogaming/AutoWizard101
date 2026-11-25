using ProjectMaelstrom.Utilities;
using Xunit;

namespace ProjectMaelstrom.Tests;

public class W101StartupSelfCheckTests
{
    private const string ReviewedHash = "818dbe66037bcb6913a87ab4c2b5f77b0c4fad8d2d10bed921c9fe36ef7d1114";
    private const string OwnerAcceptedHash = "12fe6958c6b4b993856bdadca1a631263666d57c561d373c748360e43c92b960";

    private static GameWindow Window() => new(1001, 1, 1, "WizardGraphicalClient", "Wizard101");

    private static OperationContext Ctx() => new(
        new OperationRequest("t", "t", "v1", 5, true, "x", new Dictionary<string, string>()), "/tmp/data", null);

    private static readonly ClientSettingsResult GoodSettings = new(true, true, 1, 1, 1, "ok");

    private static FakePerceptionProvider GoodUi() => new(() => Task.FromResult(
        new GamePerceptionResult("w101.ui-tree", new Dictionary<string, string> { ["menu"] = "false" })));

    private static FakePerceptionProvider RejectedUi(string code) => new(() => Task.FromResult(
        new GamePerceptionResult("w101.ui-tree", new Dictionary<string, string>(), code)));

    private static Task<W101StartupReport> Run(
        W101FallbackController controller, string hash = ReviewedHash, FakePerceptionProvider? ui = null,
        Func<IReadOnlyList<GameWindow>>? windows = null, Func<GameWindow, ClientSettingsResult>? settings = null,
        Func<CancellationToken, Task<bool?>>? memory = null, bool observation = true,
        bool hardStop = false, bool cleanup = false) =>
        W101StartupSelfCheck.RunAsync(controller, new FakeIdentityProvider(hash), ui ?? GoodUi(), Ctx(), observation,
            windows ?? (() => [Window()]), settings ?? (_ => GoodSettings), memory, hardStop, cleanup);

    [Fact]
    public async Task EverythingVerified_IsFull()
    {
        var report = await Run(new W101FallbackController(), memory: _ => Task.FromResult<bool?>(true));
        Assert.Empty(report.StepFailures);
        Assert.Equal(W101FallbackTier.Full, report.Decision.Tier);
        Assert.True(report.Build!.Reviewed);
        Assert.True(report.Ui!.Usable);
    }

    [Fact]
    public async Task NoMemoryVerifier_LeavesMemoryUnverified_AndDegraded()
    {
        var report = await Run(new W101FallbackController());
        Assert.Null(report.MemoryVerified);
        Assert.Equal(W101FallbackTier.Degraded, report.Decision.Tier);
        Assert.False(report.Decision.MemoryTelemetryAllowed);
        Assert.Contains("memory-unverified", report.Decision.Reasons);
    }

    [Fact]
    public async Task NoWindow_RecordsFailuresForWindowSteps_AndStillRunsTheRest()
    {
        var report = await Run(new W101FallbackController(), windows: () => [], memory: _ => Task.FromResult<bool?>(true));
        Assert.Null(report.Build);
        Assert.Null(report.Settings);
        Assert.Contains(report.StepFailures, f => f.StartsWith("check-hash:"));
        Assert.Contains(report.StepFailures, f => f.StartsWith("verify-settings:"));
        Assert.True(report.Ui!.Usable);            // the UI step does not need the window list
        Assert.True(report.MemoryVerified);
        Assert.NotEqual(W101FallbackTier.Full, report.Decision.Tier);
    }

    [Fact]
    public async Task TwoWindows_FailsClosed()
    {
        var report = await Run(new W101FallbackController(), windows: () => [Window(), Window()]);
        Assert.Contains(report.StepFailures, f => f.Contains("2 Wizard101 windows"));
        Assert.Null(report.Build);
        Assert.Null(report.Settings);
    }

    [Fact]
    public async Task ThrowingUiStep_BecomesAnUnusableUiResult_NotAnException()
    {
        // W101VerifyUiCommand already converts a failed read into Usable = false with the reason in its message.
        var throwing = new FakePerceptionProvider(() => throw new InvalidOperationException("boom"));
        var report = await Run(new W101FallbackController(), ui: throwing);
        Assert.False(report.Ui!.Usable);
        Assert.Contains("boom", report.Ui.Message);
        Assert.False(report.Decision.UiPerceptionUsable);
        Assert.NotEqual(W101FallbackTier.Full, report.Decision.Tier);
    }

    [Fact]
    public async Task ThrowingMemoryStep_IsRecorded_AndLeavesMemoryUnverified()
    {
        var report = await Run(new W101FallbackController(), memory: _ => throw new IOException("read failed"));
        Assert.Null(report.MemoryVerified);
        Assert.Contains("verify-memory: read failed", report.StepFailures);
    }

    [Fact]
    public async Task UnreviewedBuildWithWorkingUi_IsDegradedWithMemoryOff()
    {
        var report = await Run(new W101FallbackController(), hash: "ff" + new string('0', 62),
            memory: _ => Task.FromResult<bool?>(true));
        Assert.False(report.Build!.Reviewed);
        Assert.Equal(W101FallbackTier.Degraded, report.Decision.Tier);
        Assert.False(report.Decision.MemoryTelemetryAllowed);
        Assert.True(report.Decision.DispatchAllowed);
    }

    [Fact]
    public async Task OwnerAcceptedBuild_IsDegraded_NeverFull()
    {
        var report = await Run(new W101FallbackController(), hash: OwnerAcceptedHash,
            memory: _ => Task.FromResult<bool?>(true));
        Assert.True(report.Build!.OwnerAccepted);
        Assert.Equal(W101FallbackTier.Degraded, report.Decision.Tier);
    }

    [Fact]
    public async Task UnreviewedBuildAndRejectedUi_IsSafeHalt_WithTheReasonVisible()
    {
        var report = await Run(new W101FallbackController(), hash: "ff" + new string('0', 62),
            ui: RejectedUi("client-build-unreviewed"));
        Assert.Equal(W101FallbackTier.SafeHalt, report.Decision.Tier);
        Assert.False(report.Decision.DispatchAllowed);
        Assert.Contains("ui-unusable:client-build-unreviewed", report.Decision.Reasons);
    }

    [Fact]
    public async Task MinimizedWindow_MakesUiUnusable()
    {
        var report = await Run(new W101FallbackController(),
            settings: _ => new ClientSettingsResult(false, false, 0, 0, 1, "minimized"));
        Assert.False(report.Decision.UiPerceptionUsable);
        Assert.NotEqual(W101FallbackTier.Full, report.Decision.Tier);
    }

    [Fact]
    public async Task HardStopAndCleanupUncertainty_LatchTheController()
    {
        var controller = new W101FallbackController();
        var report = await Run(controller, memory: _ => Task.FromResult<bool?>(true), hardStop: true);
        Assert.Equal(W101FallbackTier.SafeHalt, report.Decision.Tier);
        var later = await Run(controller, memory: _ => Task.FromResult<bool?>(true));
        Assert.Equal(W101FallbackTier.SafeHalt, later.Decision.Tier);
        controller.OperatorRelease();
        Assert.Equal(W101FallbackTier.Full,
            (await Run(controller, memory: _ => Task.FromResult<bool?>(true))).Decision.Tier);
        var cleanup = await Run(new W101FallbackController(), memory: _ => Task.FromResult<bool?>(true), cleanup: true);
        Assert.Equal(W101FallbackTier.SafeHalt, cleanup.Decision.Tier);
    }

    [Fact]
    public async Task ObservationPolicyOff_KeepsMemoryOff()
    {
        var report = await Run(new W101FallbackController(), memory: _ => Task.FromResult<bool?>(true), observation: false);
        Assert.False(report.Decision.MemoryTelemetryAllowed);
        Assert.Contains("process-observation-not-enabled", report.Decision.Reasons);
    }

    [Fact]
    public async Task Cancellation_Propagates()
    {
        using var cts = new CancellationTokenSource();
        await cts.CancelAsync();
        await Assert.ThrowsAnyAsync<OperationCanceledException>(() => W101StartupSelfCheck.RunAsync(
            new W101FallbackController(), new FakeIdentityProvider(ReviewedHash), GoodUi(), Ctx(), true,
            () => [Window()], _ => GoodSettings, ct => Task.FromCanceled<bool?>(ct), cancellation: cts.Token));
    }

    [Fact]
    public async Task NullArgumentsAreRejected()
    {
        await Assert.ThrowsAsync<ArgumentNullException>(() => W101StartupSelfCheck.RunAsync(
            null!, new FakeIdentityProvider(ReviewedHash), GoodUi(), Ctx(), true));
        await Assert.ThrowsAsync<ArgumentNullException>(() => W101StartupSelfCheck.RunAsync(
            new W101FallbackController(), null!, GoodUi(), Ctx(), true));
        await Assert.ThrowsAsync<ArgumentNullException>(() => W101StartupSelfCheck.RunAsync(
            new W101FallbackController(), new FakeIdentityProvider(ReviewedHash), null!, Ctx(), true));
    }
}
