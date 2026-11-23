using System.Drawing;
using ProjectMaelstrom.Utilities;

namespace ProjectMaelstrom.Tests;

public sealed class W101SafeHarborFinalizationTests : IDisposable
{
    private const string Target = "w101.fixture";
    private static readonly Size CaptureGeometry = new(1280, 720);
    private static readonly DateTime Now = new(2026, 11, 22, 10, 30, 0, DateTimeKind.Utc);
    private static readonly DateTime Released = Now.AddMilliseconds(-500);
    private static readonly OperationOutcome Body = new(OperationState.Failed, "Original routine receipt", ["body.json"]);
    private static readonly W101SafeHarborState Unsafe = new()
    {
        TargetVerified = true,
        InputOwned = true,
        ReleaseVerified = true,
        Focused = true,
        ObservationFresh = true,
        Loading = false,
        InCombat = false,
        Settled = true,
        Area = W101SafeHarborArea.VerifiedUnsafe,
        PatrolClear = false,
        EscapeQualified = true
    };
    private static readonly W101SafeHarborState Safe = Unsafe with
    {
        Area = W101SafeHarborArea.VerifiedSafe,
        PatrolClear = true,
        EscapeQualified = false
    };
    private readonly string _directory = Path.Combine(Path.GetTempPath(), "w101-safe-harbor-" + Guid.NewGuid().ToString("N"));

    [Fact]
    public void PairedNativeIdleDoesNotQualifyDeparturePoseOrSanctuary()
    {
        using var input = Acquire();
        using var owner = GameInputLease.EnterScope(input);
        var (context, target, sample, binding, control) = ModuleFixture(input);

        var projection = W101SafeHarborFinalization.ProjectModuleObservation(context, target, sample, binding, control, CaptureGeometry, Now, true);

        Assert.NotNull(projection);
        Assert.True(projection.NativeIdleVerified);
        Assert.Equal(binding.TargetId, projection.TargetId);
        Assert.Equal(sample.Sample.Reading.StatesObservedUtcTicks, projection.ObservedUtc.Ticks);
        Assert.False(projection.State.Loading);
        Assert.Null(projection.State.InCombat);
        Assert.False(projection.State.Settled);
        Assert.Equal(W101SafeHarborArea.Unknown, projection.State.Area);
        Assert.Null(projection.State.PatrolClear);
        Assert.False(projection.State.Home.CanUse);
        Assert.False(projection.State.Commons.CanUse);
        Assert.Equal(W101SafeHarborDecision.WaitForObservation, W101SafeHarborPolicy.Decide(projection.State));
    }

    [Fact]
    public void LoadingPollIsPreservedWhenTheWorkerDropsTheTree()
    {
        using var input = Acquire();
        using var owner = GameInputLease.EnterScope(input);
        var (context, target, sample, binding, control) = ModuleFixture(input);
        var reading = sample.Sample.Reading with
        {
            Loading = true,
            TreeSamples = 0,
            StatesObservedUtcTicks = 0,
            States = [],
            StableStates = []
        };
        sample = sample with { Sample = sample.Sample with { Reading = reading } };

        var projection = W101SafeHarborFinalization.ProjectModuleObservation(context, target, sample, binding, control, CaptureGeometry, Now, true);

        Assert.NotNull(projection);
        Assert.True(projection.State.Loading);
        Assert.False(projection.NativeIdleVerified);
        Assert.Equal(reading.ObservedUtcTicks, projection.ObservedUtc.Ticks);
    }

    [Fact]
    public void CaptureBordersDoNotHaveToEqualTheVerifiedClientArea()
    {
        using var input = Acquire();
        using var owner = GameInputLease.EnterScope(input);
        var (context, target, sample, binding, control) = ModuleFixture(input);
        var client = new Size(sample.Geometry.Width - 2, sample.Geometry.Height - 2);
        control = control with { ExpectedGeometry = client, ActualGeometry = client };
        var projection = W101SafeHarborFinalization.ProjectModuleObservation(context, target, sample, binding, control, CaptureGeometry, Now, true);
        Assert.True(projection?.NativeIdleVerified);

        var incorrectFrame = sample.Recognition.Frame with { Geometry = client };
        sample = sample with { Recognition = sample.Recognition with { Frame = incorrectFrame } };
        Assert.Null(W101SafeHarborFinalization.ProjectModuleObservation(context, target, sample, binding, control, CaptureGeometry, Now, true));
    }

    [Theory]
    [InlineData("other-run")]
    [InlineData("other-window")]
    [InlineData("other-frame")]
    [InlineData("source")]
    [InlineData("stale")]
    [InlineData("cleanup")]
    [InlineData("other-owner")]
    public void OwnershipIdentityFreshnessAndCleanupMustMatch(string scenario)
    {
        using var input = Acquire();
        using var owner = GameInputLease.EnterScope(scenario == "other-owner" ? null : input);
        var (context, target, sample, binding, control) = ModuleFixture(input);
        var reading = sample.Sample.Reading;
        reading = scenario switch
        {
            "other-run" => reading with { RunId = "old-run" },
            "other-window" => reading with { Target = target with { Handle = 53 } },
            "source" => reading with { SourceSha256 = "unknown-helper" },
            "stale" => reading with { StatesObservedUtcTicks = Now.AddSeconds(-3).Ticks },
            "cleanup" => reading with { HookRestored = false },
            _ => reading
        };
        sample = sample with { Sample = sample.Sample with { Reading = reading } };
        if (scenario == "other-frame") binding = binding with { ContextId = "other-routine" };

        Assert.Null(W101SafeHarborFinalization.ProjectModuleObservation(context, target, sample, binding, control, CaptureGeometry, Now, true));
    }

    [Theory]
    [InlineData("no-visual-proof")]
    [InlineData("focus-lost")]
    [InlineData("takeover")]
    public void NativeIdleIsWithheldWhenTheVisualOrControlReadingCannotVerifyIt(string scenario)
    {
        using var input = Acquire();
        using var owner = GameInputLease.EnterScope(input);
        var (context, target, sample, binding, control) = ModuleFixture(input);
        if (scenario == "no-visual-proof") sample = sample with
        {
            Recognition = sample.Recognition with { Frame = sample.Recognition.Frame with { TextOrigin = "saved-ocr" } }
        };
        if (scenario == "focus-lost") control = control with { ForegroundHandle = 99 };
        if (scenario == "takeover") control = control with { EscapeRequested = true };

        var projection = W101SafeHarborFinalization.ProjectModuleObservation(context, target, sample, binding, control, CaptureGeometry, Now, true);

        Assert.NotNull(projection);
        Assert.False(projection.NativeIdleVerified);
        Assert.Equal(scenario == "takeover", projection.State.UserTakeover);
        Assert.Equal(scenario == "no-visual-proof", projection.State.Focused);
    }

    [Fact]
    public async Task VerifiedSanctuaryAfterRetreatAuthorizesIdleWithOriginalOwnerAndReceipt()
    {
        using var input = Acquire();
        using var owner = GameInputLease.EnterScope(input);
        var context = Context(input);
        int reads = 0, maneuvers = 0;
        var runtime = Runtime((actual, _) =>
        {
            Assert.Same(context, actual);
            Assert.Same(input, GameInputLease.Current);
            return Read(++reads == 1 ? Unsafe : Safe, reads == 1 ? Now.AddSeconds(-1) : Now);
        }, (actual, maneuver, ready, _) =>
        {
            maneuvers++;
            Assert.Same(context, actual);
            Assert.Same(input, actual.Input);
            Assert.Same(input, GameInputLease.Current);
            Assert.Equal(W101SafeHarborDecision.Escape, maneuver);
            Assert.True(ready());
            return Task.FromResult(Arrived());
        });

        var result = await W101SafeHarborFinalization.RunAsync(context, Body, true, runtime, default);

        Assert.True(result.IdleAuthorized);
        Assert.Same(Body, result.Body);
        Assert.Equal(Body.State, result.Outcome.State);
        Assert.Equal(new[] { "body.json", "retreat.json" }, result.Outcome.Artifacts);
        Assert.Equal(2, reads);
        Assert.Equal(1, maneuvers);
    }

    [Fact]
    public async Task AlreadySafeNeedsNoManeuver()
    {
        using var input = Acquire();
        using var owner = GameInputLease.EnterScope(input);
        var runtime = Runtime((_, _) => Read(Safe, Now), (_, _, _, _) => throw new InvalidOperationException("Unexpected maneuver"));

        var result = await W101SafeHarborFinalization.RunAsync(Context(input), Body, true, runtime, default);

        Assert.True(result.IdleAuthorized);
        Assert.Null(result.Maneuver);
        Assert.Same(Body, result.Outcome);
    }

    [Fact]
    public async Task CancelledRoutineDoesNotObserveOrMove()
    {
        using var input = Acquire();
        using var owner = GameInputLease.EnterScope(input);
        var body = Body with { State = OperationState.Cancelled };
        var runtime = Runtime((_, _) => throw new InvalidOperationException("Unexpected observation"),
            (_, _, _, _) => throw new InvalidOperationException("Unexpected maneuver"));

        var result = await W101SafeHarborFinalization.RunAsync(Context(input), body, true, runtime, default);

        Assert.False(result.IdleAuthorized);
        Assert.Null(result.Maneuver);
        Assert.Equal(OperationState.Cancelled, result.Outcome.State);
        Assert.Same(body, result.Body);
        Assert.False(input.RecoveryRequired);
    }

    [Theory]
    [InlineData("wrong-target")]
    [InlineData("old-observation")]
    [InlineData("future-observation")]
    [InlineData("stale")]
    [InlineData("focus")]
    [InlineData("loading")]
    [InlineData("takeover")]
    [InlineData("owner")]
    public async Task UnavailableRecoveryEvidenceInterruptsWithoutMoving(string scenario)
    {
        using var input = Acquire();
        using var owner = GameInputLease.EnterScope(scenario == "owner" ? null : input);
        var state = scenario switch
        {
            "stale" => Unsafe with { ObservationFresh = false },
            "focus" => Unsafe with { Focused = false },
            "loading" => Unsafe with { Loading = true },
            "takeover" => Unsafe with { UserTakeover = true },
            _ => Unsafe
        };
        var stamp = scenario switch
        {
            "old-observation" => Now.AddSeconds(-3),
            "future-observation" => Now.AddSeconds(1),
            _ => Now
        };
        var runtime = Runtime((_, _) => Read(state, stamp, scenario == "wrong-target" ? "replacement-window" : Target),
            (_, _, _, _) => throw new InvalidOperationException("Unexpected maneuver"));

        var result = await W101SafeHarborFinalization.RunAsync(Context(input), Body, true, runtime, default);

        Assert.False(result.IdleAuthorized);
        Assert.Null(result.Maneuver);
        Assert.Equal(OperationState.Interrupted, result.Outcome.State);
        Assert.Same(Body, result.Body);
        Assert.False(input.RecoveryRequired);
    }

    [Theory]
    [InlineData("ambiguous")]
    [InlineData("release-timestamp")]
    [InlineData("reused-frame")]
    [InlineData("wrong-arrival-target")]
    [InlineData("patrol")]
    [InlineData("takeover")]
    [InlineData("activity-during-action")]
    public async Task RecoveryDoesNotRepeatOrAuthorizeIdleWithoutFreshVerifiedArrival(string scenario)
    {
        using var input = Acquire();
        using var owner = GameInputLease.EnterScope(input);
        int reads = 0, maneuvers = 0;
        bool focused = true;
        var runtime = Runtime((_, _) =>
        {
            if (++reads == 1) return Read(Unsafe, Now.AddSeconds(-1));
            var state = scenario switch
            {
                "patrol" => Safe with { PatrolClear = false, EscapeQualified = true },
                "takeover" => Safe with { UserTakeover = true },
                _ => Safe
            };
            return Read(state, scenario == "reused-frame" ? Released : Now,
                scenario == "wrong-arrival-target" ? "replacement-window" : Target);
        }, (_, _, guard, _) =>
        {
            maneuvers++;
            Assert.True(guard());
            if (scenario == "activity-during-action")
            {
                focused = false;
                Assert.False(guard());
            }
            return Task.FromResult(scenario switch
            {
                "ambiguous" => Arrived() with { ArrivalVerified = false },
                "release-timestamp" => Arrived() with { ReleasedUtc = Now.AddSeconds(1) },
                _ => Arrived()
            });
        }) with
        { Ready = () => focused };

        var result = await W101SafeHarborFinalization.RunAsync(Context(input), Body, true, runtime, default);

        Assert.False(result.IdleAuthorized);
        Assert.Equal(1, maneuvers);
        Assert.Equal(OperationState.Interrupted, result.Outcome.State);
        Assert.Same(Body, result.Body);
        Assert.Equal(new[] { "body.json", "retreat.json" }, result.Outcome.Artifacts);
        Assert.False(input.RecoveryRequired);
    }

    [Theory]
    [InlineData(false)]
    [InlineData(true)]
    public async Task UnverifiedBodyOrManeuverReleaseLatchesInputRecovery(bool bodyReleased)
    {
        using var input = Acquire();
        using var owner = GameInputLease.EnterScope(input);
        int maneuvers = 0;
        var runtime = Runtime((_, _) => Read(Unsafe, Now.AddSeconds(-1)), (_, _, _, _) =>
        {
            maneuvers++;
            return Task.FromResult(Arrived() with { ReleaseVerified = false });
        });

        var result = await W101SafeHarborFinalization.RunAsync(Context(input), Body, bodyReleased, runtime, default);

        Assert.False(result.IdleAuthorized);
        Assert.Equal(bodyReleased ? 1 : 0, maneuvers);
        Assert.Equal(OperationState.CleanupFailed, result.Outcome.State);
        Assert.True(input.RecoveryRequired);
    }

    private GameInputLease Acquire() => GameInputLease.AcquireForTesting("safe-harbor-fixture", _directory);
    private OperationContext Context(GameInputLease input) => new(new(Guid.NewGuid().ToString("N"),
        "safe-harbor-fixture", "1", 5, true, Target, new Dictionary<string, string>()), _directory, input);
    private (OperationContext Context, WizwalkerTarget Target, W101ModuleObservation Sample, RoutineBinding Binding,
        W101ControlReadiness Control) ModuleFixture(GameInputLease input)
    {
        var target = new WizwalkerTarget(7, 42, 100, "WizardGraphicalClient", "inert", new('a', 64));
        var context = Context(input);
        context = context with { Request = context.Request with { Target = "pid-42-start-100" } };
        var binding = new RoutineBinding(context.Request.Target, "capture-1280x720", "safe-harbor-fixture");
        Dictionary<string, bool?> states = new() { ["nativeIdle"] = true, ["menu"] = false, ["dialogue"] = false };
        var reading = new W101UiTreeResult(1, context.Request.Id, W101UiTreeOperation.Version, WizwalkerOperation.SourceSha256,
            target, "observed", "fixture", false, states, Now.Ticks, Now.AddMilliseconds(-150).Ticks, 2, true, true, 2, 2, 0, new(states),
            CombatContext: new(1, "source-layout-only", "unqualified", false, false, false, false, []),
            PoseCandidate: new("candidate", "observed", true, false, new(10, 20, 30), 0, Now.Ticks, 1, 1));
        var geometry = CaptureGeometry;
        var frame = new ModuleVisualFrame(new('b', 64), 900, geometry, binding, "local-windows-ocr");
        var sample = new W101ModuleObservation(new(reading, new()), new(frame, "NativeIdle", [], [], "fixture"));
        var control = new W101ControlReadiness(null, true, false, target.Handle, target.Handle, geometry,
            geometry, true, false, false, false, 1, 1, 1000, 900);
        return (context, target, sample, binding, control);
    }
    private static Task<W101SafeHarborObservation?> Read(W101SafeHarborState state, DateTime stamp, string target = Target) =>
        Task.FromResult<W101SafeHarborObservation?>(new(target, stamp, state));
    private static W101SafeHarborManeuverReceipt Arrived() => new(OperationOutcome.Completed("Synthetic arrival", "retreat.json"),
        true, Released, true);
    private static W101SafeHarborFinalizationRuntime Runtime(
        Func<OperationContext, CancellationToken, Task<W101SafeHarborObservation?>> read,
        Func<OperationContext, W101SafeHarborDecision, Func<bool>, CancellationToken, Task<W101SafeHarborManeuverReceipt>> maneuver) =>
        new(() => true, read, maneuver, () => Now);

    public void Dispose() { if (Directory.Exists(_directory)) Directory.Delete(_directory, true); }
}
