using System.Text.Json;
using ProjectMaelstrom.Utilities;

namespace ProjectMaelstrom.Tests;

public sealed class MaelstromCliTests : IDisposable
{
    [Fact]
    public void ContinuousPoseSamplingRequiresExplicitBoundedObservation()
    {
        var args = CheckArgs(); args[1] = "ui-tree-watch";
        args = [.. args, "--enable-ui-tree", "--include-pose-context"];
        Assert.Equal(3, MaelstromCli.Parse([.. args, "--moving-pose-seconds", "3"], _root).MovingPoseSeconds);
        Assert.Throws<ArgumentException>(() => MaelstromCli.Parse([.. args, "--moving-pose-seconds", "4"], _root));
        Assert.Throws<ArgumentException>(() => MaelstromCli.Parse([.. args.Where(a => a != "--include-pose-context"), "--moving-pose-seconds", "2"], _root));
    }

    [Theory]
    [InlineData("world-gate-inspect")]
    [InlineData("world-gate-close")]
    [InlineData("world-gate-travel-current")]
    public void GateQualificationNeedsExplicitActionAndObservationOptIns(string command)
    {
        var args = CheckArgs(); args[1] = command;
        Assert.Throws<ArgumentException>(() => MaelstromCli.Parse([.. args, "--enable-ui-tree"], _root));
        Assert.Equal(command, MaelstromCli.Parse([.. args, "--enable-ui-tree", "--enable-module-actions"], _root).Command);
    }

    [Fact]
    public void FairgroundsVisitRequiresExactTargetAndExplicitModuleOptIns()
    {
        var args = CheckArgs(); args[1] = "fairgrounds-visit";
        args = [.. args, "--enable-ui-tree", "--enable-module-actions"];
        var parsed = MaelstromCli.Parse(args, _root);
        Assert.Equal("fairgrounds-visit", parsed.Command);
        Assert.Equal(42, parsed.Handle);
        Assert.True(parsed.ModuleActions);
        foreach (var flag in new[] { "--enable-client-observation", "--enable-ui-tree", "--enable-module-actions" })
            Assert.Throws<ArgumentException>(() => MaelstromCli.Parse(args.Where(arg => arg != flag).ToArray(), _root));
        Assert.Throws<ArgumentException>(() => MaelstromCli.Parse([.. args, "--selection", "game.json"], _root));
        Assert.Null(parsed.VisitPolicy);
        Assert.True(MaelstromCli.Parse([.. args, "--activate-when-quiet", "true"], _root).VisitPolicy!.ActivateWhenQuiet);
        Assert.False(MaelstromCli.Parse([.. args, "--activate-when-quiet", "false"], _root).VisitPolicy!.ActivateWhenQuiet);
        Assert.Throws<ArgumentException>(() => MaelstromCli.Parse([.. args, "--activate-when-quiet", "yes"], _root));
    }

    [Fact]
    public void QuickRefillRequiresTheConjurationProfileAndIsSeparateFromFullPlay()
    {
        var args = CheckArgs();
        args[1] = "fairgrounds-visit";
        args = [.. args, "--enable-ui-tree", "--enable-module-actions", "--capture-conjuration"];
        const string quick = "--conjuration-quick-refill", full = "--conjuration-play-all";
        Assert.Throws<ArgumentException>(() => MaelstromCli.Parse([.. args, quick], _root));
        args = [.. args, "--conjuration-match-profile", Path.Combine(_root, "conjuration.json")];
        var quickRefill = MaelstromCli.Parse([.. args, quick], _root);
        Assert.True(quickRefill.ConjurationQuickRefill);
        Assert.False(quickRefill.ConjurationPlayAll);
        Assert.Null(quickRefill.ConjurationStopLevel);
        Assert.True(MaelstromCli.Parse([.. args, full], _root).ConjurationPlayAll);
        Assert.Throws<ArgumentException>(() => MaelstromCli.Parse([.. args, quick, full], _root));
    }

    [Fact]
    public void NoLimitIsAnExplicitOptionForOneFullConjurationGame()
    {
        var args = CheckArgs();
        const string noLimit = "--no-limit", full = "--conjuration-play-all";
        Assert.Throws<ArgumentException>(() => MaelstromCli.Parse([.. args, noLimit], _root));
        args[1] = "fairgrounds-visit";
        args = [.. args, "--enable-ui-tree", "--enable-module-actions", "--capture-conjuration",
            "--conjuration-match-profile", Path.Combine(_root, "conjuration.json")];
        Assert.False(MaelstromCli.Parse([.. args, full], _root).NoLimit);
        Assert.True(MaelstromCli.Parse([.. args, full, noLimit], _root).NoLimit);
        Assert.Throws<ArgumentException>(() => MaelstromCli.Parse([.. args, noLimit], _root));
        Assert.Throws<ArgumentException>(() => MaelstromCli.Parse([.. args, "--conjuration-quick-refill", noLimit], _root));
        Assert.Throws<ArgumentException>(() => MaelstromCli.Parse([.. args, full, noLimit, "--conjuration-stop-level", "5"], _root));
        Assert.Throws<ArgumentException>(() => MaelstromCli.Parse([.. args, full, noLimit, noLimit], _root));
    }

    [Fact]
    public void NoLimitIsAnExplicitOptionForOneFullPotionMotionGame()
    {
        var args = CheckArgs();
        args[1] = "fairgrounds-visit";
        args = [.. args, "--enable-ui-tree", "--enable-module-actions", "--capture-potion-motion"];
        Assert.False(MaelstromCli.Parse([.. args, "--potion-motion-play-all"], _root).NoLimit);
        Assert.True(MaelstromCli.Parse([.. args, "--potion-motion-play-all", "--no-limit"], _root).NoLimit);
        Assert.Throws<ArgumentException>(() => MaelstromCli.Parse([.. args, "--no-limit"], _root));
        Assert.Throws<ArgumentException>(() => MaelstromCli.Parse([.. args, "--potion-motion-one-drag", "--no-limit"], _root));
    }

    [Fact]
    public void ConjurationStopLevelRequiresMatcherBackedPlayAndAValidTarget()
    {
        var args = CheckArgs();
        args[1] = "fairgrounds-visit";
        args = [.. args, "--enable-ui-tree", "--enable-module-actions", "--capture-conjuration"];
        const string quick = "--conjuration-quick-refill", full = "--conjuration-play-all",
            stop = "--conjuration-stop-level";
        Assert.Throws<ArgumentException>(() => MaelstromCli.Parse([.. args, full, stop, "5"], _root));
        args = [.. args, "--conjuration-match-profile", Path.Combine(_root, "conjuration.json")];
        Assert.Throws<ArgumentException>(() => MaelstromCli.Parse([.. args, stop, "5"], _root));
        Assert.Equal(5, MaelstromCli.Parse([.. args, full, stop, "5"], _root).ConjurationStopLevel);
        Assert.Equal(5, MaelstromCli.Parse([.. args, quick, stop, "5"], _root).ConjurationStopLevel);
        Assert.Throws<ArgumentException>(() => MaelstromCli.Parse([.. args, full, stop], _root));
        Assert.Throws<ArgumentException>(() => MaelstromCli.Parse([.. args, full, stop, "five"], _root));
        Assert.Throws<ArgumentException>(() => MaelstromCli.Parse([.. args, full, stop, "1"], _root));
        Assert.Throws<ArgumentException>(() => MaelstromCli.Parse([.. args, full, stop, "6"], _root));
        Assert.Throws<ArgumentException>(() => MaelstromCli.Parse([.. args, full, stop, "5", stop, "4"], _root));
    }

    [Fact]
    public void PotionMotionRequiresExclusiveFairgroundsCapture()
    {
        var args = CheckArgs();
        args[1] = "fairgrounds-visit";
        args = [.. args, "--enable-ui-tree", "--enable-module-actions", "--capture-potion-motion"];
        Assert.True(MaelstromCli.Parse(args, _root).CapturePotionMotion);
        Assert.True(MaelstromCli.Parse([.. args, "--potion-motion-play-all"], _root).PotionMotionPlayAll);
        Assert.Throws<ArgumentException>(() => MaelstromCli.Parse([.. args, "--potion-motion-one-drag", "--potion-motion-play-all"], _root));
        Assert.Throws<ArgumentException>(() => MaelstromCli.Parse([.. args, "--capture-conjuration"], _root));
    }

    [Fact]
    public void DuelingDiegoCaptureRequiresItsOwnFairgroundsVisit()
    {
        var args = CheckArgs();
        const string diego = "--capture-dueling-diego";
        Assert.Throws<ArgumentException>(() => MaelstromCli.Parse([.. args, diego], _root));
        args[1] = "fairgrounds-visit";
        args = [.. args, "--enable-ui-tree", "--enable-module-actions", diego];
        Assert.True(MaelstromCli.Parse(args, _root).CaptureDuelingDiego);
        foreach (var conflict in new[] { diego, "--capture-potion-motion", "--capture-conjuration", "--potion-motion-one-drag" })
            Assert.Throws<ArgumentException>(() => MaelstromCli.Parse([.. args, conflict], _root));
        Assert.Throws<ArgumentException>(() => MaelstromCli.Parse(args.Where(arg => arg != "--enable-module-actions").ToArray(), _root));
    }

    [Fact]
    public void GuidedDiegoPhasesAreExclusiveAndFinishRequiresAFreshHandoff()
    {
        const string start = "--start-guided-dueling-diego", finish = "--finish-guided-dueling-diego";
        var args = CheckArgs();
        Assert.Throws<ArgumentException>(() => MaelstromCli.Parse([.. args, start], _root));
        args[1] = "fairgrounds-visit";
        args = [.. args, "--enable-ui-tree", "--enable-module-actions"];
        Assert.Equal(FairgroundsGuidedPhase.Start, MaelstromCli.Parse([.. args, start], _root).GuidedDiego);
        Assert.Equal(FairgroundsGuidedPhase.Finish, MaelstromCli.Parse([.. args, finish], _root).GuidedDiego);
        Assert.Throws<ArgumentException>(() => MaelstromCli.Parse([.. args, start, finish], _root));
        Assert.Throws<ArgumentException>(() => MaelstromCli.Parse([.. args, finish, "--capture-dueling-diego"], _root));

        var target = W101QuestConversationTests.Target;
        var request = new OperationRequest(Guid.NewGuid().ToString("N"), W101FairgroundsVisit.Id,
            "dueling-diego-guided-start-v1", 100, true, $"pid-{target.ProcessId}-start-{target.StartedUtcTicks}",
            new Dictionary<string, string>());
        var now = DateTime.UtcNow;
        var handoff = new OperationReceipt(request, OperationState.Completed, now.AddSeconds(-65), "", []);
        Assert.True(MaelstromCli.HasGuidedDiegoHandoff([handoff], target, now));
        Assert.False(MaelstromCli.HasGuidedDiegoHandoff([handoff], target with { StartedUtcTicks = target.StartedUtcTicks + 1 }, now));
        Assert.True(MaelstromCli.HasGuidedDiegoHandoff([handoff], target, now.AddMinutes(15)));
        var closed = handoff with { Request = request with { Version = "dueling-diego-guided-finish-v1" }, UpdatedUtc = now };
        Assert.False(MaelstromCli.HasGuidedDiegoHandoff([handoff, closed], target, now));
        Assert.False(MaelstromCli.HasGuidedDiegoHandoff([handoff with { State = OperationState.CleanupFailed }], target, now));
    }

    [Fact]
    public void SorceryStonesInspectionRequiresItsOwnFairgroundsVisit()
    {
        var args = CheckArgs();
        const string inspect = "--inspect-sorcery-stones";
        Assert.Throws<ArgumentException>(() => MaelstromCli.Parse([.. args, inspect], _root));
        args[1] = "fairgrounds-visit";
        args = [.. args, "--enable-ui-tree", "--enable-module-actions"];
        Assert.False(MaelstromCli.Parse(args, _root).InspectSorceryStones);
        args = [.. args, inspect];
        Assert.True(MaelstromCli.Parse(args, _root).InspectSorceryStones);
        foreach (var conflict in new[] { inspect, "--capture-conjuration", "--capture-potion-motion", "--capture-dueling-diego" })
            Assert.Throws<ArgumentException>(() => MaelstromCli.Parse([.. args, conflict], _root));
        Assert.Throws<ArgumentException>(() => MaelstromCli.Parse(args.Where(arg => arg != "--enable-module-actions").ToArray(), _root));
    }

    [Fact]
    public void SorceryStonesCaptureRequiresAnExplicitReferenceAndItsOwnVisit()
    {
        var args = CheckArgs();
        const string capture = "--capture-sorcery-stones";
        var reference = Path.Combine(_root, "hud.jpg");
        Assert.Throws<ArgumentException>(() => MaelstromCli.Parse([.. args, capture, reference], _root));
        args[1] = "fairgrounds-visit";
        args = [.. args, "--enable-ui-tree", "--enable-module-actions"];
        Assert.Throws<ArgumentException>(() => MaelstromCli.Parse([.. args, capture], _root));
        var parsed = MaelstromCli.Parse([.. args, capture, reference], _root);
        Assert.Equal(reference, parsed.SorceryHudReference);
        Assert.False(parsed.RecoverSorcery);
        Assert.True(MaelstromCli.Parse([.. args, "--recover-sorcery-stones", reference], _root).RecoverSorcery);
        Assert.Equal(1, MaelstromCli.Parse([.. args, capture, reference, "--sorcery-stones-one-swap"], _root).SorcerySwapCount);
        Assert.Equal(2, MaelstromCli.Parse([.. args, capture, reference, "--sorcery-stones-two-swaps"], _root).SorcerySwapCount);
        Assert.Equal(36, MaelstromCli.Parse([.. args, capture, reference, "--sorcery-stones-swaps", "36"], _root).SorcerySwapCount);
        Assert.Throws<ArgumentException>(() => MaelstromCli.Parse([.. args, capture, reference, "--sorcery-stones-swaps", "37"], _root));
        Assert.Throws<ArgumentException>(() => MaelstromCli.Parse([.. args, capture, reference, "--sorcery-stones-one-swap", "--sorcery-stones-two-swaps"], _root));
        Assert.Throws<ArgumentException>(() => MaelstromCli.Parse([.. args, "--sorcery-stones-one-swap"], _root));
        Assert.Throws<ArgumentException>(() => MaelstromCli.Parse([.. args, "--recover-sorcery-stones", reference, "--sorcery-stones-one-swap"], _root));
        Assert.Throws<ArgumentException>(() => MaelstromCli.Parse([.. args, capture, reference, "--inspect-sorcery-stones"], _root));
        Assert.Throws<ArgumentException>(() => MaelstromCli.Parse([.. args, capture, reference, "--capture-potion-motion"], _root));
    }

    [Theory]
    [InlineData("choo-choo-zoo")]
    [InlineData("doodle-doug")]
    [InlineData("skull-riders")]
    [InlineData("hot-shots")]
    public void NamedInstructionsInspectionRequiresAnExactGameAndNoParallelMode(string id)
    {
        var args = CheckArgs();
        args[1] = "fairgrounds-visit";
        args = [.. args, "--enable-ui-tree", "--enable-module-actions", "--inspect-fairgrounds-game", id];
        Assert.Equal(id, MaelstromCli.Parse(args, _root).InspectedFairgroundsGame?.Id);
        Assert.Throws<ArgumentException>(() => MaelstromCli.Parse([.. args, "--capture-conjuration"], _root));
        args[^1] = "unknown-game";
        Assert.Throws<ArgumentException>(() => MaelstromCli.Parse(args, _root));
    }

    [Fact]
    public void TravelCardRequiresSelectionAndActionOptIns()
    {
        var args = CheckArgs(); args[1] = "travel-card";
        Assert.Throws<ArgumentException>(() => MaelstromCli.Parse(args, _root));
        var ready = args.Concat(new[] { "--enable-ui-tree", "--enable-module-actions", "--selection", Path.Combine(_root, "travel.json") }).ToArray();
        Assert.Equal("travel-card", MaelstromCli.Parse(ready, _root).Command);
        Assert.Throws<ArgumentException>(() => MaelstromCli.Parse(ready.Where(a => a != "--enable-module-actions").ToArray(), _root));
    }

    [Theory]
    [InlineData("HOME")]
    [InlineData("END")]
    public void HomeCalibrationRequiresMeasuredVisitAndSinglePulse(string key)
    {
        var args = CheckArgs(); args[1] = "navigation-visit";
        args = [.. args, "--enable-ui-tree", "--enable-module-actions", "--key", key, "--pulse-ms", "40"];
        Assert.Throws<ArgumentException>(() => MaelstromCli.Parse(args, _root));
        Assert.Equal(key, MaelstromCli.Parse([.. args, "--include-pose-context"], _root).NavigationKey);
    }

    [Fact]
    public void NamedPromptAcceptsBoundedReverseApproach()
    {
        var args = CheckArgs(); args[1] = "navigation-visit";
        args = [.. args, "--enable-ui-tree", "--enable-module-actions", "--key", "S", "--pulse-ms", "2000", "--include-pose-context", "--assisted-hold", "true", "--until-interaction", "World Gate"];
        Assert.Equal("World Gate", MaelstromCli.Parse(args, _root).UntilInteraction);
        args[Array.IndexOf(args, "2000")] = "0";
        Assert.Equal(0, MaelstromCli.Parse(args, _root).PulseMs);
        Assert.Throws<ArgumentException>(() => MaelstromCli.Parse([.. args, "--walk-until-loading", "true"], _root));
    }

    [Fact]
    public void LoadingWalkNeedsExplicitMeasuredForwardVisit()
    {
        var args = CheckArgs(); args[1] = "navigation-visit";
        args = [.. args, "--enable-ui-tree", "--enable-module-actions", "--key", "W", "--pulse-ms", "15000", "--include-pose-context", "--assisted-hold", "true"];
        Assert.Throws<ArgumentException>(() => MaelstromCli.Parse(args, _root));
        Assert.True(MaelstromCli.Parse([.. args, "--walk-until-loading", "true"], _root).WalkUntilLoading);
        args[Array.IndexOf(args, "W")] = "A";
        Assert.Throws<ArgumentException>(() => MaelstromCli.Parse([.. args, "--walk-until-loading", "true"], _root));
    }

    [Fact]
    public void IdleOnlyRecoveryCanOptIntoQuietActivation()
    {
        var args = CheckArgs(); args[1] = "idle-cycle";
        args = [.. args, "--enable-ui-tree", "--enable-module-actions", "--cycle-mode", "idle"];
        Assert.False(MaelstromCli.Parse(args, _root).VisitPolicy?.ActivateWhenQuiet ?? false);
        Assert.True(MaelstromCli.Parse([.. args, "--activate-when-quiet", "true"], _root).VisitPolicy!.ActivateWhenQuiet);
        Assert.Throws<ArgumentException>(() => MaelstromCli.Parse([.. CheckArgs(), "--activate-when-quiet", "true"], _root));
    }

    [Fact]
    public void NearbyWaypointNeedsMeasuredForwardVisitAndBoundedDistance()
    {
        var args = CheckArgs(); args[1] = "navigation-visit";
        args = [.. args, "--enable-ui-tree", "--enable-module-actions", "--key", "W", "--pulse-ms", "100"];
        Assert.Throws<ArgumentException>(() => MaelstromCli.Parse([.. args, "--waypoint-distance", "40"], _root));
        args = [.. args, "--include-pose-context"];
        Assert.Equal(40, MaelstromCli.Parse([.. args, "--waypoint-distance", "40"], _root).WaypointDistance);
        Assert.Throws<ArgumentException>(() => MaelstromCli.Parse([.. args, "--waypoint-distance", "101"], _root));
        args[Array.IndexOf(args, "W")] = "A";
        Assert.Throws<ArgumentException>(() => MaelstromCli.Parse([.. args, "--waypoint-distance", "40"], _root));
    }

    [Fact]
    public void PoseObservationRequiresSeparateObserverOptIn()
    {
        var args = CheckArgs(); args[1] = "ui-tree-watch";
        args = [.. args, "--enable-ui-tree"];
        Assert.False(MaelstromCli.Parse(args, _root).IncludePoseContext);
        Assert.True(MaelstromCli.Parse([.. args, "--include-pose-context"], _root).IncludePoseContext);
        Assert.Throws<ArgumentException>(() => MaelstromCli.Parse([.. args, "--include-pose-context", "--include-pose-context"], _root));
        Assert.Throws<ArgumentException>(() => MaelstromCli.Parse([.. CheckArgs(), "--include-pose-context"], _root));
    }

    [Fact]
    public void VisitRecoveryOptionsAreExplicitBoundedAndUnavailableToObservers()
    {
        var args = CheckArgs(); args[1] = "navigation-visit";
        args = [.. args, "--enable-ui-tree", "--enable-module-actions", "--key", "A", "--pulse-ms", "150"];
        Assert.Equal(new W101VisitPolicy(), MaelstromCli.Parse(args, _root).VisitPolicy);
        var configured = MaelstromCli.Parse([.. args, "--resume-after-quiet", "true", "--quiet-seconds", "3", "--idle-retries", "1"], _root);
        Assert.Equal(new W101VisitPolicy(1, true, 3), configured.VisitPolicy);
        Assert.Throws<ArgumentException>(() => MaelstromCli.Parse([.. args, "--idle-retries", "3"], _root));
        Assert.Throws<ArgumentException>(() => MaelstromCli.Parse([.. args, "--resume-after-quiet", "yes"], _root));
        Assert.Throws<ArgumentException>(() => MaelstromCli.Parse([.. args, "--quiet-seconds", "0"], _root));
        Assert.Throws<ArgumentException>(() => MaelstromCli.Parse([.. CheckArgs(), "--resume-after-quiet", "true"], _root));
    }
    [Theory]
    [InlineData("navigation-probe")]
    [InlineData("navigation-visit")]
    public void NavigationTeachingRequiresExplicitBoundedPulse(string command)
    {
        var args = CheckArgs(); args[1] = command;
        args = [.. args, "--enable-ui-tree", "--enable-module-actions"];
        Assert.Throws<ArgumentException>(() => MaelstromCli.Parse(args, _root));
        var parsed = MaelstromCli.Parse([.. args, "--key", "W", "--pulse-ms", "150"], _root);
        Assert.Equal("W", parsed.NavigationKey); Assert.Equal(150, parsed.PulseMs);
        Assert.Throws<ArgumentException>(() => MaelstromCli.Parse([.. args, "--key", "X", "--pulse-ms", "150"], _root));
        Assert.Throws<ArgumentException>(() => MaelstromCli.Parse([.. args, "--key", "W", "--pulse-ms", "301"], _root));
        var read = CheckArgs(); read[1] = "module-observe";
        Assert.Throws<ArgumentException>(() => MaelstromCli.Parse([.. read, "--enable-ui-tree", "--key", "W", "--pulse-ms", "10"], _root));
    }

    [Fact]
    public void IdleCycleHasSeparateActionOptIn()
    {
        var args = CheckArgs(); args[1] = "idle-cycle";
        Assert.Throws<ArgumentException>(() => MaelstromCli.Parse([.. args, "--enable-ui-tree"], _root));
        Assert.True(MaelstromCli.Parse([.. args, "--enable-ui-tree", "--enable-module-actions"], _root).ModuleActions);
        args[1] = "module-observe";
        Assert.Throws<ArgumentException>(() => MaelstromCli.Parse([.. args, "--enable-ui-tree", "--enable-module-actions"], _root));
    }
    private readonly string _root = Path.Combine(Path.GetTempPath(), "maelstrom-cli-" + Guid.NewGuid().ToString("N"));
    public MaelstromCliTests() => Directory.CreateDirectory(_root);
    private string Report => Path.Combine(_root, "report.json");
    private string[] Args(string command) => ["--cli", command, "--output", Report];
    [Fact]
    public void FactsWatchRequiresExplicitObservationOptInsAndBoundedDuration()
    {
        var args = CheckArgs().Concat(["--enable-ui-tree"]).ToArray(); args[1] = "facts-watch";
        Assert.Equal("facts-watch", MaelstromCli.Parse(args, _root).Command);
        Assert.Throws<ArgumentException>(() => MaelstromCli.Parse([.. args.Where(a => a != "--enable-ui-tree")], _root));
        Assert.Throws<ArgumentException>(() => MaelstromCli.Parse([.. args.Where(a => a != "--enable-client-observation")], _root));
        Assert.Equal(45, MaelstromCli.Parse([.. args, "--duration-seconds", "45"], _root).DurationSeconds);
        Assert.Throws<ArgumentException>(() => MaelstromCli.Parse([.. args, "--duration-seconds", "61"], _root));
    }

    [Fact]
    public void ManualCaptureIsNormalByDefaultAndSafeIsExplicit()
    {
        var args = CheckArgs(); args[1] = "manual-capture";
        Assert.False(MaelstromCli.Parse(args, _root).SafeMode);
        Assert.True(MaelstromCli.Parse([.. args, "--safe-mode"], _root).SafeMode);
        Assert.Throws<ArgumentException>(() => MaelstromCli.Parse([.. CheckArgs(), "--safe-mode"], _root));
    }

    [Fact]
    public void ManualCaptureDurationIsBoundedAndUsesExactIdentity()
    {
        var args = CheckArgs(); args[1] = "manual-capture";
        Assert.Equal(30, MaelstromCli.Parse([.. args, "--duration-seconds", "30"], _root).DurationSeconds);
        Assert.Throws<ArgumentException>(() => MaelstromCli.Parse([.. args, "--duration-seconds", "61"], _root));
        Assert.Throws<ArgumentException>(() => MaelstromCli.Parse([.. args.Where(a => a != "--started-utc-ticks")], _root));
    }

    private string[] CheckArgs() => [.. Args("wizwalker-check"), "--workspace", _root, "--window", "42", "--process-id", "123", "--started-utc-ticks", "456", "--enable-client-observation"];
    private static OperationReceipt Receipt(OperationState state) => new(new(new string('a', 32), WizwalkerOperation.Id, WizwalkerOperation.Version,
        25, true, "inert fixture", new Dictionary<string, string>()), state, DateTime.UtcNow, "fixture", []);
    private static MaelstromCliRuntime Never() => new(() => throw new Exception("window discovery was not expected"), (_, _) => throw new Exception("client access was not expected"));

    [Fact]
    public void ModuleObservationRequiresBothOptInsAndCannotEnableActions()
    {
        var args = CheckArgs(); args[1] = "module-observe";
        Assert.Throws<ArgumentException>(() => MaelstromCli.Parse(args, _root));
        var parsed = MaelstromCli.Parse([.. args, "--enable-ui-tree"], _root);
        Assert.Equal("module-observe", parsed.Command); Assert.False(parsed.QuestActions);
        Assert.Throws<ArgumentException>(() => MaelstromCli.Parse([.. args, "--enable-ui-tree", "--enable-quest-actions"], _root));
        Assert.Throws<ArgumentException>(() => MaelstromCli.Parse([.. args, "--enable-ui-tree", "--duration-seconds", "60"], _root));
    }

    [Fact]
    public void ConversationNeedsSelectionAndSeparateActionOptIn()
    {
        var args = CheckArgs(); args[1] = "quest-conversation";
        args = [.. args, "--enable-ui-tree", "--include-quest-context", "--selection", Path.Combine(_root, "selected.json")];
        Assert.Throws<ArgumentException>(() => MaelstromCli.Parse(args, _root));
        var parsed = MaelstromCli.Parse([.. args, "--enable-quest-actions"], _root);
        Assert.True(parsed.QuestActions); Assert.NotNull(parsed.SelectionPath);
        Assert.Throws<ArgumentException>(() => MaelstromCli.Parse([.. CheckArgs(), "--enable-quest-actions"], _root));
        Assert.Throws<ArgumentException>(() => MaelstromCli.Parse([.. args, "--enable-quest-actions", "--enable-quest-actions"], _root));
    }

    [Fact]
    public void QuestContextIsOptionalAndOnlyAvailableInExplicitUiObservation()
    {
        var args = CheckArgs(); args[1] = "ui-tree-watch";
        args = [.. args, "--enable-ui-tree"];
        Assert.False(MaelstromCli.Parse(args, _root).IncludeQuestContext);
        Assert.True(MaelstromCli.Parse([.. args, "--include-quest-context"], _root).IncludeQuestContext);
        Assert.Throws<ArgumentException>(() => MaelstromCli.Parse([.. args, "--include-quest-context", "--include-quest-context"], _root));
        Assert.Throws<ArgumentException>(() => MaelstromCli.Parse([.. CheckArgs(), "--include-quest-context"], _root));
        Assert.Throws<ArgumentException>(() => MaelstromCli.Parse([.. Args("status"), "--include-quest-context"], _root));
    }

    [Fact]
    public void UiTreeNeedsItsOwnExplicitOptInAndKeepsIdentityAndDurationBounds()
    {
        var args = CheckArgs(); args[1] = "ui-tree-watch";
        Assert.Throws<ArgumentException>(() => MaelstromCli.Parse(args, _root));
        Assert.Throws<ArgumentException>(() => MaelstromCli.Parse([.. CheckArgs(), "--enable-ui-tree"], _root));
        var parsed = MaelstromCli.Parse([.. args, "--enable-ui-tree", "--duration-seconds", "60"], _root);
        Assert.Equal("ui-tree-watch", parsed.Command); Assert.Equal(60, parsed.DurationSeconds); Assert.Equal(123, parsed.ProcessId);
        Assert.Throws<ArgumentException>(() => MaelstromCli.Parse([.. args, "--enable-ui-tree", "--enable-ui-tree"], _root));
        Assert.Throws<ArgumentException>(() => MaelstromCli.Parse([.. args, "--enable-ui-tree", "--duration-seconds", "61"], _root));
    }

    [Fact]
    public void CombatContextRequiresItsOwnObservationOnlyOptIn()
    {
        var args = CheckArgs(); args[1] = "ui-tree-watch";
        args = [.. args, "--enable-ui-tree"];
        Assert.False(MaelstromCli.Parse(args, _root).IncludeCombatContext);
        Assert.True(MaelstromCli.Parse([.. args, "--include-combat-context"], _root).IncludeCombatContext);
        Assert.Throws<ArgumentException>(() => MaelstromCli.Parse([.. args, "--include-combat-context", "--include-combat-context"], _root));
        Assert.Throws<ArgumentException>(() => MaelstromCli.Parse([.. CheckArgs(), "--include-combat-context"], _root));
        Assert.Throws<ArgumentException>(() => MaelstromCli.Parse([.. Args("status"), "--include-combat-context"], _root));
        var conversation = CheckArgs(); conversation[1] = "quest-conversation";
        Assert.Throws<ArgumentException>(() => MaelstromCli.Parse([.. conversation, "--enable-ui-tree", "--include-quest-context",
            "--enable-quest-actions", "--selection", Path.Combine(_root, "selection.json"), "--include-combat-context"], _root));
    }

    [Fact]
    public async Task HelpDoesNotDiscoverOrAttachAndWritesVersionedJson()
    {
        Assert.Equal(0, await MaelstromCli.RunAsync(Args("help"), TextWriter.Null, runtime: Never(), defaultDataRoot: _root));
        using var json = JsonDocument.Parse(File.ReadAllText(Report));
        Assert.Equal(1, json.RootElement.GetProperty("schemaVersion").GetInt32());
        Assert.Contains("wizwalker-check", json.RootElement.GetProperty("commands").ToString());
        Assert.False(Directory.Exists(Path.Combine(_root, "operations")));
    }

    [Theory]
    [InlineData(42, 42, true)]
    [InlineData(43, 43, false)]
    [InlineData(42, 43, null)]
    [InlineData(0, 42, null)]
    public async Task WindowsReportsStableIdentityWithoutOpeningAClient(int focusBefore, int focusAfter, bool? foreground)
    {
        const long ticks = 639308716421194151;
        var focus = new Queue<nint>([(nint)focusBefore, (nint)focusAfter]);
        var runtime = Never() with
        {
            Windows = () => [new((nint)42, 123, ticks, "WizardGraphicalClient", "Wizard101")],
            ForegroundHandle = focus.Dequeue
        };
        Assert.Equal(0, await MaelstromCli.RunAsync(Args("windows"), TextWriter.Null, runtime: runtime, defaultDataRoot: _root));
        using var json = JsonDocument.Parse(File.ReadAllText(Report));
        var window = json.RootElement.GetProperty("windows")[0];
        Assert.Equal(42, window.GetProperty("handle").GetInt64());
        Assert.Equal(ticks, window.GetProperty("startedUtcTicks").GetInt64());
        Assert.Equal("639308716421194151", window.GetProperty("startedUtcTicksText").GetString());
        Assert.Equal(foreground, window.GetProperty("foreground").Deserialize<bool?>());
    }

    private string[] AutoAttachArgs(string command = "idle-cycle") => [.. Args(command), "--workspace", _root,
        "--auto-attach-w101", "--enable-client-observation", "--enable-ui-tree", "--enable-module-actions"];

    [Fact]
    public async Task PlanningObserverDefaultsToDesktopRefreshAndReportsAnUnverifiedDesktop()
    {
        var searches = 0;
        var runtime = Never() with { Windows = () => { searches++; return []; } };
        string[] args = [.. Args("ui-tree-watch"), "--workspace", _root,
            "--enable-client-observation", "--enable-ui-tree", "--include-combat-context"];
        Assert.True(MaelstromCli.Parse(args, _root).AutoAttachW101);
        Assert.Throws<ArgumentException>(() => MaelstromCli.Parse([.. args, "--process-id", "123"], _root));
        Assert.Equal(2, await MaelstromCli.RunAsync(args, TextWriter.Null, runtime: runtime, defaultDataRoot: _root));
        Assert.Equal(2, searches);
        using var report = JsonDocument.Parse(File.ReadAllText(Report));
        Assert.Equal("interactive-desktop-unverified", report.RootElement.GetProperty("desktopStatus").GetString());
    }

    [Fact]
    public async Task AutoAttachRefreshesEmptySearchAndPinsExactIdentityBeforeScheduler()
    {
        const long ticks = 639308716421194151;
        var searches = 0;
        var runtime = new MaelstromCliRuntime(
            () => ++searches == 1 ? [] : [new((nint)81, 234, ticks, "WizardGraphicalClient", "Wizard101")],
            (options, _) =>
            {
                Assert.Equal(81, options.Handle);
                Assert.Equal(234, options.ProcessId);
                Assert.Equal(ticks, options.StartedUtcTicks);
                return Task.FromResult(Receipt(OperationState.Completed));
            });
        Assert.Equal(0, await MaelstromCli.RunAsync(AutoAttachArgs(), TextWriter.Null, runtime: runtime, defaultDataRoot: _root));
        Assert.Equal(2, searches);
        using var json = JsonDocument.Parse(File.ReadAllText(Report));
        Assert.Equal("639308716421194151", json.RootElement.GetProperty("attachment").GetProperty("startedUtcTicksText").GetString());
    }

    [Theory]
    [InlineData(0, "waiting-for-window", 2)]
    [InlineData(2, "ambiguous-window", 1)]
    public async Task AutoAttachWaitsIfThereIsNoUniqueWindow(int matches, string reason, int expectedSearches)
    {
        var candidates = Enumerable.Range(1, matches).Select(i => new GameWindow(i, i, i, "WizardGraphicalClient", "Wizard101")).ToArray();
        var searches = 0;
        var runtime = Never() with { Windows = () => { searches++; return candidates; } };
        Assert.Equal(2, await MaelstromCli.RunAsync(AutoAttachArgs(), TextWriter.Null, runtime: runtime, defaultDataRoot: _root));
        Assert.Equal(expectedSearches, searches);
        Assert.Contains(reason, File.ReadAllText(Report));
    }

    [Theory]
    [InlineData("--window", "42")]
    [InlineData("--process-id", "123")]
    [InlineData("--started-utc-ticks", "456")]
    [InlineData("--activate-when-quiet", "true")]
    public void AutoAttachRejectsManualIdentityAndForegroundRequests(string flag, string value)
    {
        Assert.Throws<ArgumentException>(() => MaelstromCli.Parse([.. AutoAttachArgs(), flag, value], _root));
    }

    [Fact]
    public void RefreshUsesSameProcessWindowAndRejectsReusedProcessIdentity()
    {
        var replacement = new GameWindow(53, 123, 456, "WizardGraphicalClient", "Wizard101");
        var reused = replacement with { Handle = 42, StartedUtcTicks = 789 };
        var found = GameWindows.RefreshW101Attachment(42, 123, 456,
            handle => handle == 42 ? reused : replacement, () => [reused, replacement]);
        Assert.Equal(replacement, found);
        Assert.Null(GameWindows.RefreshW101Attachment(42, 123, 456, _ => reused, () => [reused]));
        Assert.Null(GameWindows.RefreshW101Attachment(42, 123, 456, _ => reused, () => [replacement, replacement with { Handle = 54 }]));
        Assert.Null(GameWindows.RefreshW101Attachment(42, 123, 456, _ => reused, () => [replacement]));
    }

    [Fact]
    public void RefreshChecksThePinnedHandleAgainBeforeEnumerating()
    {
        var pinned = new GameWindow(42, 123, 456, "WizardGraphicalClient", "Wizard101");
        var reads = 0;
        Assert.Equal(pinned, GameWindows.RefreshW101Attachment(42, 123, 456,
            _ => ++reads == 1 ? null : pinned, () => throw new InvalidOperationException("The pinned window returned.")));
        Assert.Equal(2, reads);
    }

    [Fact]
    public async Task CaptureTimeoutRefreshesTheTargetAndReacquiresOnce()
    {
        var attempts = 0;
        var checks = 0;
        var value = await W101ModuleObserver.RetryFreshFrameAsync<int>(_ =>
        {
            if (++attempts == 1) throw new W101FrameUnavailableException();
            Assert.Equal(2, checks);
            return Task.FromResult(42);
        }, () => checks++, CancellationToken.None);
        Assert.Equal(42, value);
        Assert.Equal(2, attempts);
    }

    [Fact]
    public async Task CaptureRetryStopsIfTheTargetChangesOrTheSecondReadFails()
    {
        var attempts = 0;
        Task<int> NoFrame(CancellationToken _) { attempts++; throw new W101FrameUnavailableException(); }
        await Assert.ThrowsAsync<InvalidOperationException>(() => W101ModuleObserver.RetryFreshFrameAsync<int>(
            NoFrame, () => throw new InvalidOperationException("Target changed"), CancellationToken.None));
        Assert.Equal(1, attempts);
        await Assert.ThrowsAsync<W101FrameUnavailableException>(() => W101ModuleObserver.RetryFreshFrameAsync<int>(
            NoFrame, () => { }, CancellationToken.None));
        Assert.Equal(3, attempts);
    }

    [Fact]
    public async Task StatusDoesNotAcquireSchedulerOrCreateAControlLock()
    {
        Assert.Equal(0, await MaelstromCli.RunAsync(Args("status"), TextWriter.Null, runtime: Never(), defaultDataRoot: _root));
        Assert.False(Directory.Exists(Path.Combine(_root, "operations")));
        Assert.False(Directory.Exists(Path.Combine(_root, "session-locks")));
    }

    [Fact]
    public async Task McpReportsProtocolAndToolsWithoutClientAttachment()
    {
        Assert.Equal(0, await MaelstromCli.RunAsync(Args("mcp"), TextWriter.Null, runtime: Never(), defaultDataRoot: _root));
        using var json = JsonDocument.Parse(File.ReadAllText(Report));
        Assert.Equal(1, json.RootElement.GetProperty("schemaVersion").GetInt32());
        Assert.Equal("mcp", json.RootElement.GetProperty("command").GetString());
        Assert.Equal("JSON-RPC 2.0", json.RootElement.GetProperty("protocol").GetString());
        Assert.Equal("tools/maelstrom_mcp_server.py", json.RootElement.GetProperty("serverScript").GetString());
        var tools = json.RootElement.GetProperty("tools").ToString();
        Assert.Contains("plan_combat_turn", tools);
        Assert.Contains("solve_potion_motion_grid", tools);
        Assert.Contains("maelstrom_deck_command", tools);
        Assert.Contains("maelstrom_step_deck_loop", tools);
    }

    [Theory]
    [InlineData("--command", "teleport")]
    [InlineData("--network", "true")]
    [InlineData("--lease-directory", "other-lock")]
    [InlineData("--output", "duplicate.json")]
    public async Task UnknownOrDuplicateOptionsFailBeforeClientAccess(string name, string value)
    {
        Assert.Equal(1, await MaelstromCli.RunAsync([.. CheckArgs(), name, value], TextWriter.Null, runtime: Never(), defaultDataRoot: _root));
        Assert.False(File.Exists(Report));
    }

    [Theory]
    [InlineData("--enable-client-observation")]
    [InlineData("--window")]
    [InlineData("--process-id")]
    [InlineData("--started-utc-ticks")]
    [InlineData("--workspace")]
    public void AllLiveIdentityAndOptInFieldsAreRequired(string remove)
    {
        var args = CheckArgs().ToList(); var index = args.IndexOf(remove);
        args.RemoveRange(index, remove == "--enable-client-observation" ? 1 : 2);
        Assert.Throws<ArgumentException>(() => MaelstromCli.Parse(args.ToArray(), _root));
    }

    [Theory]
    [InlineData("0")]
    [InlineData("-1")]
    [InlineData("1e4")]
    [InlineData("9223372036854775808")]
    public void InvalidIdentityIsRejected(string value)
    {
        var args = CheckArgs(); args[Array.IndexOf(args, "--window") + 1] = value;
        Assert.Throws<ArgumentException>(() => MaelstromCli.Parse(args, _root));
    }

    [Fact]
    public async Task ExistingReportIsNeverOverwrittenAndNoCheckStarts()
    {
        File.WriteAllText(Report, "preserved");
        Assert.Equal(1, await MaelstromCli.RunAsync(CheckArgs(), TextWriter.Null, runtime: Never(), defaultDataRoot: _root));
        Assert.Equal("preserved", File.ReadAllText(Report));
    }

    [Fact]
    public async Task ExistingStopRequestPreventsClientAccess()
    {
        var stop = Path.Combine(_root, "stop.request"); File.WriteAllText(stop, "stop");
        Assert.Equal(3, await MaelstromCli.RunAsync([.. CheckArgs(), "--stop-file", stop], TextWriter.Null, runtime: Never(), defaultDataRoot: _root));
        Assert.Contains("cancelled", File.ReadAllText(Report));
    }

    [Fact]
    public async Task CancellationBeforeStartPreventsClientAccess()
    {
        Assert.Equal(3, await MaelstromCli.RunAsync(CheckArgs(), TextWriter.Null, new CancellationToken(true), Never(), _root));
    }

    [Theory]
    [InlineData("Completed", 0)]
    [InlineData("Failed", 2)]
    [InlineData("CleanupFailed", 2)]
    [InlineData("Cancelled", 3)]
    [InlineData("TimedOut", 2)]
    public async Task ResultAndExitCodeReflectTheActualReceipt(string stateName, int expected)
    {
        var state = Enum.Parse<OperationState>(stateName);
        var runtime = Never() with
        {
            Check = (options, _) =>
        {
            Assert.Equal(42, options.Handle); Assert.Equal(123, options.ProcessId); Assert.Equal(456, options.StartedUtcTicks);
            Assert.Equal(_root, options.Workspace); return Task.FromResult(Receipt(state));
        }
        };
        Assert.Equal(expected, await MaelstromCli.RunAsync(CheckArgs(), TextWriter.Null, runtime: runtime, defaultDataRoot: _root));
        Assert.Contains(state.ToString(), File.ReadAllText(Report));
    }

    [Fact]
    public void ReadOnlyCommandsRejectLiveOptions() => Assert.Throws<ArgumentException>(() =>
        MaelstromCli.Parse([.. Args("status"), "--enable-client-observation"], _root));

    [Fact]
    public async Task WatchUsesTheSameExplicitIdentityAndOptInContract()
    {
        var args = CheckArgs(); args[1] = "wizwalker-watch";
        var runtime = Never() with
        {
            Check = (options, _) =>
        {
            Assert.Equal("wizwalker-watch", options.Command); Assert.Equal(123, options.ProcessId);
            return Task.FromResult(Receipt(OperationState.Completed));
        }
        };
        Assert.Equal(0, await MaelstromCli.RunAsync(args, TextWriter.Null, runtime: runtime, defaultDataRoot: _root));
        Assert.Throws<ArgumentException>(() => MaelstromCli.Parse(args.Where(a => a != "--enable-client-observation").ToArray(), _root));
    }

    [Theory]
    [InlineData("0")]
    [InlineData("61")]
    [InlineData("-1")]
    [InlineData("1.5")]
    [InlineData("NaN")]
    public void InvalidWatchDurationIsRejected(string duration)
    {
        var args = CheckArgs(); args[1] = "wizwalker-watch";
        Assert.Throws<ArgumentException>(() => MaelstromCli.Parse([.. args, "--duration-seconds", duration], _root));
    }

    [Fact]
    public void OnlyWatchAllowsBoundedDuration()
    {
        Assert.Throws<ArgumentException>(() => MaelstromCli.Parse([.. CheckArgs(), "--duration-seconds", "60"], _root));
        var args = CheckArgs(); args[1] = "wizwalker-watch";
        Assert.Equal(15, MaelstromCli.Parse(args, _root).DurationSeconds);
        Assert.Equal(60, MaelstromCli.Parse([.. args, "--duration-seconds", "60"], _root).DurationSeconds);
    }

    [Fact]
    public void StopFileCannotOverwriteResult() => Assert.Throws<ArgumentException>(() =>
        MaelstromCli.Parse([.. CheckArgs(), "--stop-file", Report], _root));

    public void Dispose() { if (Directory.Exists(_root)) Directory.Delete(_root, true); }
}
