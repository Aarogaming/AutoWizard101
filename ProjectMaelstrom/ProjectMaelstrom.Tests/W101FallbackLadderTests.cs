using ProjectMaelstrom.Utilities;
using Xunit;

namespace ProjectMaelstrom.Tests;

public class W101FallbackLadderTests
{
    private static readonly BuildReviewResult Reviewed = new(true, "h", "r13-current", "ok");
    private static readonly BuildReviewResult Unreviewed = new(false, "h", null, "no");
    private static readonly ClientSettingsResult GoodSettings = new(true, true, 1, 1, 1, "ok");
    private static readonly UiVerificationResult GoodUi = new(true, 10, null, "ok");
    private static readonly UiVerificationResult BadUi = new(false, 0, "client-build-unreviewed", "no");

    private static W101FallbackSignals Healthy() => new(Reviewed, true, true, GoodSettings, GoodUi);

    [Fact]
    public void EverythingVerifiedIsFull()
    {
        var decision = new W101FallbackController().Evaluate(Healthy());
        Assert.Equal(W101FallbackTier.Full, decision.Tier);
        Assert.True(decision.MemoryTelemetryAllowed);
        Assert.True(decision.DispatchAllowed);
        Assert.Empty(decision.Reasons);
    }

    [Fact]
    public void NothingChecked_IsSafeHalt_NotHealthy()
    {
        var decision = new W101FallbackController().Evaluate(new(null, false, null, null, null));
        Assert.Equal(W101FallbackTier.SafeHalt, decision.Tier);
        Assert.False(decision.DispatchAllowed);
        Assert.Contains("no-verified-perception", decision.Reasons);
        Assert.Contains("build-unchecked", decision.Reasons);
    }

    [Fact]
    public void UnreviewedBuild_FallsBackToUiOnly_WithMemoryOff()
    {
        var decision = new W101FallbackController().Evaluate(Healthy() with { Build = Unreviewed });
        Assert.Equal(W101FallbackTier.Degraded, decision.Tier);
        Assert.False(decision.MemoryTelemetryAllowed);
        Assert.True(decision.DispatchAllowed);
        Assert.Contains("build-unreviewed", decision.Reasons);
    }

    [Fact]
    public void ReviewedHashAloneDoesNotMeanVerifiedMemory()
    {
        var decision = new W101FallbackController().Evaluate(Healthy() with { MemoryVerified = null });
        Assert.Equal(W101FallbackTier.Degraded, decision.Tier);
        Assert.False(decision.MemoryTelemetryAllowed);
        Assert.Contains("memory-unverified", decision.Reasons);
    }

    [Fact]
    public void PolicyDisabled_KeepsMemoryOff()
    {
        var decision = new W101FallbackController().Evaluate(Healthy() with { ProcessObservationAllowed = false });
        Assert.Equal(W101FallbackTier.Degraded, decision.Tier);
        Assert.False(decision.MemoryTelemetryAllowed);
    }

    [Fact]
    public void UiUnusableButMemoryVerified_IsDegradedWithoutDispatch()
    {
        var decision = new W101FallbackController().Evaluate(Healthy() with { Ui = BadUi });
        Assert.Equal(W101FallbackTier.Degraded, decision.Tier);
        Assert.False(decision.UiPerceptionUsable);
        Assert.False(decision.DispatchAllowed);
        Assert.True(decision.MemoryTelemetryAllowed);
        Assert.Contains("ui-unusable:client-build-unreviewed", decision.Reasons);
    }

    [Fact]
    public void MinimizedClient_MakesUiUnusableEvenIfUiCheckPassed()
    {
        var minimized = new ClientSettingsResult(false, false, 0, 0, 1, "minimized");
        var decision = new W101FallbackController().Evaluate(Healthy() with { Settings = minimized });
        Assert.False(decision.UiPerceptionUsable);
        Assert.NotEqual(W101FallbackTier.Full, decision.Tier);
    }

    [Fact]
    public void NoVerifiedPerceptionChannel_IsSafeHalt()
    {
        var signals = Healthy() with { Build = Unreviewed, Ui = BadUi };
        var decision = new W101FallbackController().Evaluate(signals);
        Assert.Equal(W101FallbackTier.SafeHalt, decision.Tier);
        Assert.False(decision.DispatchAllowed);
        Assert.False(decision.MemoryTelemetryAllowed);
    }

    [Theory]
    [InlineData(true, false)]
    [InlineData(false, true)]
    public void HardStopAndUncertainCleanup_LatchUntilOperatorRelease(bool hardStop, bool cleanup)
    {
        var controller = new W101FallbackController();
        var asserted = controller.Evaluate(Healthy() with { HardStopLatched = hardStop, CleanupUncertain = cleanup });
        Assert.Equal(W101FallbackTier.SafeHalt, asserted.Tier);

        for (var i = 0; i < 10; i++)
            Assert.Equal(W101FallbackTier.SafeHalt, controller.Evaluate(Healthy()).Tier);

        controller.OperatorRelease();
        Assert.Equal(W101FallbackTier.Full, controller.Evaluate(Healthy()).Tier);
    }

    [Fact]
    public void OperatorRelease_CannotClearAStillAssertedHardStop()
    {
        var controller = new W101FallbackController();
        controller.Evaluate(Healthy() with { HardStopLatched = true });
        controller.OperatorRelease();
        Assert.Equal(W101FallbackTier.SafeHalt,
            controller.Evaluate(Healthy() with { HardStopLatched = true }).Tier);
    }

    [Fact]
    public void DriftFaults_FirstDegradesSecondHaltsAndLatches()
    {
        var controller = new W101FallbackController();
        controller.RecordDrift(15, 5);
        Assert.Equal(W101FallbackTier.Degraded, controller.Evaluate(Healthy()).Tier);

        controller.RecordDrift(18, 5);
        var halted = controller.Evaluate(Healthy());
        Assert.Equal(W101FallbackTier.SafeHalt, halted.Tier);

        controller.RecordDrift(0, 5); // clean read must not un-latch a halt
        Assert.Equal(W101FallbackTier.SafeHalt, controller.Evaluate(Healthy()).Tier);
        Assert.Contains("drift-fault-limit", controller.Latches);
    }

    [Theory]
    [InlineData(double.NaN, 5.0)]
    [InlineData(1.0, double.NaN)]
    [InlineData(double.PositiveInfinity, 5.0)]
    [InlineData(1.0, -1.0)]
    public void NonFiniteOrInvalidDrift_IsAFault_NotACleanRead(double drift, double tolerance)
    {
        var controller = new W101FallbackController();
        controller.RecordDrift(drift, tolerance);
        Assert.Equal(1, controller.ConsecutiveDriftFaults);
        Assert.Equal(W101FallbackTier.Degraded, controller.Evaluate(Healthy()).Tier);
    }

    [Fact]
    public void Recovery_NeedsConsecutiveBetterEvaluations()
    {
        var controller = new W101FallbackController();
        Assert.Equal(W101FallbackTier.Degraded, controller.Evaluate(Healthy() with { Build = Unreviewed }).Tier);

        var first = controller.Evaluate(Healthy());
        var second = controller.Evaluate(Healthy());
        Assert.Equal(W101FallbackTier.Degraded, first.Tier);
        Assert.Equal(W101FallbackTier.Full, first.RawTier);
        Assert.Contains("recovering:1/3", first.Reasons);
        Assert.Equal(W101FallbackTier.Degraded, second.Tier);
        Assert.Equal(W101FallbackTier.Full, controller.Evaluate(Healthy()).Tier);
    }

    [Fact]
    public void OneRelapseDuringRecovery_RestartsTheCount()
    {
        var controller = new W101FallbackController();
        controller.Evaluate(Healthy() with { Build = Unreviewed });
        controller.Evaluate(Healthy());
        controller.Evaluate(Healthy());
        controller.Evaluate(Healthy() with { Build = Unreviewed });
        Assert.Equal(W101FallbackTier.Degraded, controller.Evaluate(Healthy()).Tier);
        Assert.Equal(W101FallbackTier.Degraded, controller.Evaluate(Healthy()).Tier);
        Assert.Equal(W101FallbackTier.Full, controller.Evaluate(Healthy()).Tier);
    }

    [Fact]
    public void Worsening_AppliesImmediately()
    {
        var controller = new W101FallbackController();
        Assert.Equal(W101FallbackTier.Full, controller.Evaluate(Healthy()).Tier);
        Assert.Equal(W101FallbackTier.Degraded, controller.Evaluate(Healthy() with { MemoryVerified = false }).Tier);
    }

    [Fact]
    public void RecoveryLandsOnTheWorstOfTheWindow_NotTheLastReading()
    {
        var controller = new W101FallbackController();
        controller.Evaluate(Healthy() with { Build = Unreviewed, Ui = BadUi }); // SafeHalt, not latched
        controller.Evaluate(Healthy() with { Build = Unreviewed });              // Degraded raw
        controller.Evaluate(Healthy());                                           // Full raw
        var landed = controller.Evaluate(Healthy());
        Assert.Equal(W101FallbackTier.Degraded, landed.Tier);
    }

    [Fact]
    public void NullSignalsAreRejected() =>
        Assert.Throws<ArgumentNullException>(() => new W101FallbackController().Evaluate(null!));
}
