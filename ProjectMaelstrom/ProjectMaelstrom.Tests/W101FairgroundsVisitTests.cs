using System.Text.Json;
using ProjectMaelstrom.Utilities;

namespace ProjectMaelstrom.Tests;

public sealed class W101FairgroundsVisitTests : IDisposable
{
    private readonly string _root = Path.Combine(Path.GetTempPath(), "fairgrounds-visit-" + Guid.NewGuid().ToString("N"));

    [Theory]
    [InlineData("success", "Completed", 2, 2, true, true, true)]
    [InlineData("already-open", "Completed", 1, 2, true, true, true)]
    [InlineData("delayed-close", "Completed", 2, 2, true, true, true)]
    [InlineData("still-idle", "Completed", 2, 0, true, true, true)]
    [InlineData("aged-before-open", "Completed", 2, 2, true, true, true)]
    [InlineData("wrong-start", "Failed", 0, 0, false, false, false)]
    [InlineData("pre-disconnect", "Failed", 0, 0, false, false, false)]
    [InlineData("post-disconnect", "Failed", 1, 0, false, false, false)]
    [InlineData("rejected-open", "Failed", 1, 0, false, false, false)]
    [InlineData("stale-open", "Failed", 1, 0, false, false, false)]
    [InlineData("foreign-open", "Failed", 1, 0, false, false, false)]
    [InlineData("no-close-control", "Failed", 1, 0, true, false, false)]
    [InlineData("takeover", "Interrupted", 1, 0, false, false, false)]
    [InlineData("resume", "Completed", 2, 2, true, true, true)]
    [InlineData("notice-denied", "Failed", 1, 0, false, false, false)]
    [InlineData("release-unconfirmed", "CleanupFailed", 2, 0, true, false, false)]
    [InlineData("rejected-close", "Completed", 2, 2, true, true, true)]
    [InlineData("rejected-close-unchanged", "Failed", 2, 0, true, false, false)]
    [InlineData("rejected-close-stale", "Failed", 2, 0, true, false, false)]
    [InlineData("no-dismissal", "Failed", 2, 0, true, false, false)]
    [InlineData("no-idle", "Failed", 2, 2, true, true, false)]
    [InlineData("conjuration", "Completed", 3, 2, true, false, true)]
    [InlineData("conjuration", "Failed", 3, 2, true, false, true, false)]
    [InlineData("conjuration", "Completed", 3, 2, true, false, true, true)]
    [InlineData("conjuration-missing-tile", "Failed", 2, 2, true, true, true, true)]
    [InlineData("conjuration-loading", "Completed", 3, 2, true, false, true)]
    [InlineData("conjuration-loading-stuck", "Interrupted", 2, 0, true, false, false)]
    [InlineData("conjuration-backend-loading-stuck", "Interrupted", 2, 0, true, false, false)]
    [InlineData("conjuration-slow-selector", "Completed", 3, 2, true, false, true)]
    [InlineData("conjuration-selection-rejected", "Failed", 3, 2, true, true, true)]
    [InlineData("conjuration-no-play", "Failed", 2, 0, true, false, false)]
    [InlineData("conjuration-play-rejected", "Failed", 4, 2, true, false, true, false)]
    [InlineData("conjuration-play-rejected-board", "Failed", 4, 2, true, false, true, false)]
    [InlineData("conjuration-play-release-unconfirmed", "CleanupFailed", 3, 0, true, false, false, false)]
    [InlineData("conjuration-close", "Failed", 3, 2, true, false, true)]
    [InlineData("conjuration-board-close", "Completed", 4, 2, true, false, true)]
    [InlineData("conjuration-board-close-rejected", "Completed", 4, 2, true, false, true, true)]
    [InlineData("conjuration-scores-close", "Completed", 5, 2, true, false, true)]
    [InlineData("conjuration-geometry-then-sigil", "Failed", 3, 2, true, false, true, false)]
    [InlineData("conjuration-active-after-recovery", "Failed", 3, 0, true, false, false, false)]
    public async Task SchedulerSeparatesInputReceiptsFromEveryObservedOutcome(string scenario,
        string expected, int actions, int idleAttempts, bool opened, bool dismissed, bool idled, bool? gameplayProof = null)
    {
        Size geometry = new(1280, 720);
        double clock = 0;
        double dispatchedAt = 0;
        var clockChecks = 0;
        var ready = true;
        var idleCalls = 0;
        var dispatched = new List<ModuleAction>();
        var observedStages = new List<string>();
        var collectConjuration = scenario.StartsWith("conjuration", StringComparison.Ordinal);
        var reconcilePlay = scenario is "conjuration-play-rejected" or "conjuration-play-rejected-board";
        var rejectExit = scenario.StartsWith("rejected-close", StringComparison.Ordinal) || scenario == "conjuration-board-close-rejected";
        var captures = 0;
        var loadingReads = 0;
        var loadingStuck = scenario is "conjuration-loading-stuck" or "conjuration-backend-loading-stuck";
        var naturalRecovery = scenario is "conjuration-geometry-then-sigil" or "conjuration-active-after-recovery";
        GameInputLease? lease = null;
        void RequireSameOwner(OperationContext context)
        {
            Assert.NotNull(context.Input);
            lease ??= context.Input;
            Assert.Same(lease, context.Input);
            Assert.Same(lease, GameInputLease.Current);
        }
        Task<ModuleVisualRecognition> Observe(OperationContext context, RoutineBinding binding, string stage, CancellationToken token)
        {
            RequireSameOwner(context);
            observedStages.Add(stage);
            var captured = clock += 100;
            var frame = new ModuleVisualFrame(new('a', 64), captured, geometry, binding, "injected-test-ocr");
            var sigil = W101MenuRecognition.FairgroundsPromptFact;
            var selector = W101FairgroundsSelector.VisibleFact;
            ModuleVisualRecognition Panel() => new(frame, W101FairgroundsSelector.Scene,
                scenario == "conjuration-selection-rejected"
                    ? [new(W101FairgroundsVisit.ConjurationControl, new(810, 328, 85, 22)), new(W101FairgroundsVisit.CloseControl, new(810, 448, 22, 22))] :
                scenario == "conjuration-missing-tile" ? [new(W101FairgroundsVisit.CloseControl, new(810, 448, 22, 22))] :
                collectConjuration ? [new(W101FairgroundsVisit.ConjurationControl, new(810, 328, 85, 22))] :
                scenario == "no-close-control" ? [] : [new(W101FairgroundsVisit.CloseControl, new(810, 448, 22, 22))], [selector], "fixture");
            return Task.FromResult<ModuleVisualRecognition>(stage switch
            {
                "before-open" when scenario == "pre-disconnect" => new(frame, W101DisconnectDialog.Scene, [], [W101DisconnectDialog.VisibleFact], "fixture"),
                "after-open" when scenario == "post-disconnect" => new(frame, W101DisconnectDialog.Scene, [], [W101DisconnectDialog.VisibleFact], "fixture"),
                "before-open" when scenario == "wrong-start" => new(frame, "Unknown", [], [], "fixture"),
                "before-open" when scenario == "already-open" => Panel(),
                "before-open" or "before-open-refresh" => new(frame, "NativeIdle", [], [sigil], "fixture"),
                "after-open" when scenario == "stale-open" => Panel() with { Frame = frame with { CapturedMs = captured - 100 } },
                "after-open" when scenario == "foreign-open" => Panel() with { Frame = frame with { Binding = binding with { TargetId = "another" } } },
                "after-open" => Panel(),
                "selector-recovery" => Panel(),
                "conjuration-instructions" when scenario == "conjuration-no-play" => new(frame, W101ConjurationInstructions.Scene, [], [], "fixture"),
                "conjuration-instructions" when scenario == "conjuration-loading" => new(frame, "Loading", [], [], "fixture"),
                "conjuration-instructions" when scenario == "conjuration-slow-selector" => Panel(),
                "conjuration-instructions" when scenario == "conjuration-close" => new(frame, W101ConjurationInstructions.Scene,
                    [new(W101FairgroundsVisit.ConjurationCloseControl, new(810, 450, 30, 30))], [], "fixture"),
                "conjuration-instructions-4" when scenario == "conjuration-loading" => new(frame with { CapturedMs = captured - 100 },
                    W101ConjurationInstructions.Scene, [new(W101FairgroundsVisit.ConjurationPlayControl, new(590, 420, 100, 20))], [], "pre-clear-fixture"),
                _ when loadingStuck && stage.StartsWith("conjuration-instructions", StringComparison.Ordinal) =>
                    new(frame, scenario == "conjuration-loading-stuck" ? "Loading" : "Unknown", [], [], "fixture"),
                _ when scenario == "conjuration-loading" && stage.StartsWith("conjuration-instructions-", StringComparison.Ordinal) =>
                    new(frame, W101ConjurationInstructions.Scene,
                        [new(W101FairgroundsVisit.ConjurationPlayControl, new(590, 420, 100, 20))], [], "fixture"),
                "conjuration-instructions" or "conjuration-instructions-1" => new(frame, W101ConjurationInstructions.Scene,
                    [new(W101FairgroundsVisit.ConjurationPlayControl, new(590, 420, 100, 20))], [], "fixture"),
                "conjuration-play-reconcile" when reconcilePlay => new(frame,
                    scenario == "conjuration-play-rejected-board" ? W101ConjurationInstructions.BoardScene : W101ConjurationInstructions.Scene,
                    [new(W101FairgroundsVisit.ConjurationCloseControl, new(810, 450, 30, 30))], [], "fixture"),
                "after-conjuration" when scenario is "conjuration-board-close" or "conjuration-board-close-rejected" or
                    "conjuration-scores-close" or "conjuration-active-after-recovery" => new(frame, W101ConjurationInstructions.BoardScene,
                    [new(W101FairgroundsVisit.ConjurationCloseControl, new(810, 450, 30, 30))], [], "fixture"),
                "after-conjuration-close" when scenario == "conjuration-scores-close" => new(frame, W101ConjurationInstructions.ScoresScene,
                    [new(W101FairgroundsVisit.ConjurationCloseControl, new(810, 450, 30, 30))], [], "fixture"),
                "after-conjuration" or "after-conjuration-close" or "after-conjuration-scores-close" => new(frame, "OutsideCandidate", [], [sigil], "fixture"),
                _ when scenario is "no-dismissal" or "rejected-close-unchanged" && stage.StartsWith("after-close", StringComparison.Ordinal) => Panel(),
                _ when scenario == "rejected-close-stale" && stage.StartsWith("after-close", StringComparison.Ordinal) =>
                    new(frame with { CapturedMs = dispatchedAt }, "OutsideCandidate", [], [sigil], "fixture"),
                "after-close" when scenario == "delayed-close" => new(frame, "Unknown", [], [], "fixture"),
                "after-close-1" when scenario == "delayed-close" => new(frame, "OutsideCandidate", [], [sigil], "fixture"),
                "after-close" when scenario == "still-idle" => new(frame, "NativeIdle", [], [sigil], "fixture"),
                "after-close" => new(frame, "OutsideCandidate", [], [sigil], "fixture"),
                "after-idle" when scenario == "no-idle" => new(frame, "NativeIdle", [], [selector], "fixture"),
                "after-idle" => new(frame, "NativeIdle", [], [sigil], "fixture"),
                _ => throw new InvalidOperationException(stage)
            });
        }
        Task<RoutineReceipt> Dispatch(OperationContext context, ModuleDecision decision, ModuleVisualRecognition evidence,
            Func<bool> canDispatch, CancellationToken token)
        {
            RequireSameOwner(context);
            Assert.True(canDispatch());
            Assert.NotNull(decision.Action);
            if (scenario == "conjuration-loading" && decision.Action == W101FairgroundsVisit.PlayConjuration)
            {
                Assert.Equal(2, loadingReads);
                Assert.Equal("conjuration-instructions-5", observedStages[^1]);
            }
            dispatched.Add(decision.Action);
            if (scenario is "takeover" or "resume" or "notice-denied" && dispatched.Count == 1) ready = false;
            if (decision.Action == W101FairgroundsVisit.Close)
                Assert.Single(evidence.Controls, control => control.ControlId == W101FairgroundsVisit.CloseControl);
            var attemptingPlay = decision.Action == W101FairgroundsVisit.PlayConjuration;
            var attemptingExit = decision.Action == W101FairgroundsVisit.Close || decision.Action == W101FairgroundsVisit.CloseConjuration;
            dispatchedAt = ++clock;
            return Task.FromResult(new RoutineReceipt(decision.ProposalId!, decision.ActionId!, dispatchedAt,
                Accepted: scenario != "rejected-open" && !(scenario == "conjuration-selection-rejected" && decision.Action == W101FairgroundsVisit.SelectConjuration)
                    && !(attemptingPlay && reconcilePlay) && !(attemptingExit && rejectExit),
                InputReleased: (scenario != "release-unconfirmed" || dispatched.Count < 2)
                    && !(attemptingPlay && scenario == "conjuration-play-release-unconfirmed")));
        }
        double CheckClock()
        {
            if (scenario == "aged-before-open")
            {
                clockChecks++;
                if (clockChecks == 1) clock += 297;
                if (clockChecks == 2) clock += 4;
            }
            return clock;
        }
        var runtime = new W101FairgroundsVisitRuntime(() => ready, CheckClock, Observe, Dispatch, (owner, _) =>
        {
            RequireSameOwner(owner);
            Assert.Equal(scenario == "delayed-close" ? "after-close-1" :
                scenario == "conjuration-scores-close" ? "after-conjuration-scores-close" :
                reconcilePlay || scenario is "conjuration-close" or "conjuration-board-close" or "conjuration-board-close-rejected" ? "after-conjuration-close" :
                collectConjuration && scenario is not ("conjuration-selection-rejected" or "conjuration-missing-tile")
                    ? "after-conjuration" : "after-close", observedStages[^1]);
            Assert.EndsWith(idleCalls == 0 ? "idle-finalizer" : "idle-finalizer-recheck", owner.Directory);
            idleCalls++;
            return Task.FromResult(OperationOutcome.Completed("synthetic Idle receipt"));
        }, (stage, token) =>
        {
            if (scenario is not ("resume" or "notice-denied")) return Task.FromResult(false);
            Assert.Equal("after-open", stage);
            ready = true;
            return Task.FromResult(scenario == "resume");
        }, collectConjuration ? (owner, after, _) =>
        {
            RequireSameOwner(owner);
            Assert.Equal(clock, after);
            if (naturalRecovery) throw new W101CaptureLayoutChangedException();
            captures++;
            return Task.FromResult(5);
        }
        : null, scenario == "conjuration-loading" || loadingStuck ? (owner, _) =>
        {
            RequireSameOwner(owner);
            Assert.Equal(2, dispatched.Count);
            loadingReads++;
            return Task.FromResult<bool?>(scenario switch
            {
                "conjuration-loading-stuck" => null,
                "conjuration-backend-loading-stuck" => true,
                _ => loadingReads == 1
            });
        }
        : null, VerifyConjurationGameplay: gameplayProof.HasValue ? () => gameplayProof.Value : null,
        DelayTransition: (_, token) =>
        {
            token.ThrowIfCancellationRequested();
            return Task.CompletedTask;
        }, NaturalFinish: naturalRecovery);
        var job = W101FairgroundsVisit.Prepare(W101QuestConversationTests.Target, geometry, runtime);
        await using var scheduler = new OperationScheduler(Path.Combine(_root, "runs"), Path.Combine(_root, "locks"));
        var receipt = await scheduler.Submit(job.Request, job.Execute).Completion;
        Assert.Equal(expected, receipt.State.ToString());
        Assert.Equal(actions, dispatched.Count);
        Assert.Equal(scenario == "aged-before-open", observedStages.Contains("before-open-refresh"));
        Assert.Equal(reconcilePlay, observedStages.Contains("conjuration-play-reconcile"));
        if (actions > 0) Assert.Equal(scenario == "already-open" ? W101FairgroundsVisit.Close : W101FairgroundsVisit.Open, dispatched[0]);
        if (actions > 1) Assert.Equal(collectConjuration && scenario != "conjuration-missing-tile"
            ? W101FairgroundsVisit.SelectConjuration : W101FairgroundsVisit.Close, dispatched[1]);
        if (actions > 2) Assert.Equal(scenario == "conjuration-selection-rejected" ? W101FairgroundsVisit.Close :
            scenario == "conjuration-close" ? W101FairgroundsVisit.CloseConjuration :
            W101FairgroundsVisit.PlayConjuration, dispatched[2]);
        if (actions > 3) Assert.Equal(W101FairgroundsVisit.CloseConjuration, dispatched[3]);
        if (actions > 4) Assert.Equal(W101FairgroundsVisit.CloseConjuration, dispatched[4]);
        Assert.Equal(scenario is "conjuration" or "conjuration-loading" or "conjuration-slow-selector" or "conjuration-board-close" or
            "conjuration-board-close-rejected" or "conjuration-scores-close" ? 1 : 0, captures);
        Assert.Equal(idleAttempts, idleCalls);
        using var report = JsonDocument.Parse(File.ReadAllText(Assert.Single(receipt.Artifacts)));
        Assert.Equal(opened, report.RootElement.GetProperty("selectorVerified").GetBoolean());
        Assert.Equal(dismissed, report.RootElement.GetProperty("selectorDismissed").GetBoolean());
        Assert.Equal(idled, report.RootElement.GetProperty("idleVerified").GetBoolean());
        if (naturalRecovery) Assert.Equal(!idled, report.RootElement.GetProperty("idleRecoveryPending").GetBoolean());
        if (rejectExit)
            Assert.False(report.RootElement.GetProperty("receipts").EnumerateArray().Last().GetProperty(nameof(RoutineReceipt.Accepted)).GetBoolean());
        Assert.Equal(captures * 5, report.RootElement.GetProperty("captureCount").GetInt32());
        Assert.Equal(gameplayProof.HasValue ? "gameplay" : collectConjuration ? "board-capture" : "selector-check",
            report.RootElement.GetProperty("visitMode").GetString());
        var gameOutcome = report.RootElement.GetProperty("gameOutcome");
        if (gameplayProof is { } proof)
            Assert.Equal(proof && dispatched.Contains(W101FairgroundsVisit.PlayConjuration), gameOutcome.GetBoolean());
        else Assert.Equal(JsonValueKind.Null, gameOutcome.ValueKind);
        if (scenario == "conjuration-missing-tile") Assert.Contains("tile was not verified", receipt.Message);
        var sessionOutcome = report.RootElement.GetProperty("sessionOutcome");
        var transitionFailure = report.RootElement.GetProperty("loadingTransitionFailure");
        if (scenario is "pre-disconnect" or "post-disconnect")
        {
            Assert.Contains("inactivity disconnect", receipt.Message);
            Assert.Equal("inactivity-disconnected", sessionOutcome.GetString());
        }
        else if (loadingStuck)
        {
            Assert.Equal("loading-transition-unverified", sessionOutcome.GetString());
            Assert.Contains("leaving loading during conjuration-instructions", receipt.Message);
            Assert.Equal(4, loadingReads);
            Assert.Equal(25, observedStages.Count(stage => stage.StartsWith("conjuration-instructions", StringComparison.Ordinal)));
            Assert.Equal("conjuration-instructions", transitionFailure.GetProperty("Stage").GetString());
            Assert.Equal(24, transitionFailure.GetProperty("Retries").GetInt32());
            Assert.Equal(scenario == "conjuration-loading-stuck", transitionFailure.GetProperty("VisualLoadingObserved").GetBoolean());
            Assert.Equal(scenario == "conjuration-backend-loading-stuck", transitionFailure.GetProperty("BackendLoadingConfirmed").GetBoolean());
            Assert.All(report.RootElement.GetProperty("receipts").EnumerateArray(),
                released => Assert.True(released.GetProperty(nameof(RoutineReceipt.InputReleased)).GetBoolean()));
        }
        else Assert.Equal(JsonValueKind.Null, sessionOutcome.ValueKind);
        if (!loadingStuck) Assert.Equal(JsonValueKind.Null, transitionFailure.ValueKind);
        if (scenario == "stale-open")
        {
            var frame = report.RootElement.GetProperty("frames")[1];
            Assert.Equal(100, frame.GetProperty("ageMs").GetDouble());
            Assert.False(frame.GetProperty("newerThanReceipt").GetBoolean());
        }
    }

    [Theory]
    [InlineData(4, 4, null, "already-full", 0, 1, "Completed", false, null, true)]
    [InlineData(0, 1, 3, "refilled", 5, 2, "Completed", false, null, true)]
    [InlineData(3, 4, 3, "refilled", 5, 2, "Completed", false, null, true)]
    [InlineData(0, 0, 3, "fractional-charge-visible", 5, 4, "Failed", false, null, true)]
    [InlineData(0, 1, 4, "refilled", 6, 2, "Completed", true, null, true)]
    [InlineData(3, 3, 3, "no-usable-increase", 5, 4, "Failed", false, null, true)]
    [InlineData(3, 4, 2, "level-unverified", 5, 2, "Failed", false, null, true)]
    [InlineData(0, 1, 3, "rewards-unverified", 4, 2, "Failed", false, null, true)]
    [InlineData(null, 4, 3, "baseline-unavailable", 0, 1, "Failed", false, null, true)]
    [InlineData(0, 1, 5, "refilled", 5, 2, "Completed", false, 5, true)]
    [InlineData(4, 4, 5, "target-reached", 5, 2, "Completed", false, 5, false)]
    [InlineData(0, 1, 4, "level-unverified", 5, 2, "Failed", false, 5, false)]
    [InlineData(0, 1, 5, "rewards-unverified", 4, 2, "Failed", false, 5, false)]
    public async Task QuickRefillSeparatesRewardReceiptFromUsablePotionAndIdle(int? before, int after, int? stopLevel,
        string status, int expectedActions, int expectedReads, string expectedResult, bool viaScores,
        int? requestedStopLevel, bool requireRefill)
    {
        var target = W101QuestConversationTests.Target;
        bool showRewards = status != "rewards-unverified";
        Size geometry = new(1280, 720);
        double clock = 1000;
        int reads = 0;
        var actions = new List<ModuleAction>();
        var runtime = new W101FairgroundsVisitRuntime(() => true, () => clock, (owner, binding, stage, _) =>
        {
            var frame = new ModuleVisualFrame(new('a', 64), clock += 100, geometry, binding, "injected-test-ocr");
            var sigil = W101MenuRecognition.FairgroundsPromptFact;
            ModuleVisualRecognition At(string scene, string control) =>
                new(frame, scene, [new(control, new(610, 420, 90, 28))], [], "fixture");
            return Task.FromResult(stage switch
            {
                "quick-refill-before-open" when before == 0 => new ModuleVisualRecognition(
                    frame with { CapturedMs = frame.CapturedMs - 304 }, "Unknown", [], [], "fixture"),
                "after-open" when before == 0 => new ModuleVisualRecognition(frame, "NativeIdle", [], [sigil], "fixture"),
                "before-open" or "quick-refill-before-open" or "quick-refill-before-open-1" or "after-idle" => new ModuleVisualRecognition(
                    frame, "NativeIdle", [], [sigil], "fixture"),
                "after-open" or "after-open-1" => At(W101FairgroundsSelector.Scene, W101FairgroundsVisit.ConjurationControl) with
                {
                    VisualFacts = [W101FairgroundsSelector.VisibleFact]
                },
                "conjuration-instructions" => At(W101ConjurationInstructions.Scene, W101FairgroundsVisit.ConjurationPlayControl),
                "after-conjuration" => At(W101ConjurationInstructions.BoardScene, W101FairgroundsVisit.ConjurationCloseControl),
                "after-conjuration-close" when showRewards => At(W101ConjurationInstructions.RewardsScene, W101FairgroundsVisit.ConjurationRewardControl),
                "after-conjuration-close" => new ModuleVisualRecognition(frame, "OutsideCandidate", [], [sigil], "fixture"),
                "after-conjuration-rewards-continue" when viaScores => At(W101ConjurationInstructions.ScoresScene, W101FairgroundsVisit.ConjurationCloseControl),
                "after-conjuration-rewards-continue" or "after-conjuration-scores-close" => new ModuleVisualRecognition(frame, "OutsideCandidate", [], [sigil], "fixture"),
                _ => throw new InvalidOperationException(stage)
            });
        }, (owner, decision, _, canDispatch, _) =>
        {
            Assert.Same(owner.Input, GameInputLease.Current);
            Assert.True(canDispatch());
            actions.Add(decision.Action!);
            return Task.FromResult(new RoutineReceipt(decision.ProposalId!, decision.ActionId!, ++clock, true, true));
        }, (_, _) => Task.FromResult(OperationOutcome.Completed("synthetic native Idle")),
            CaptureConjuration: (_, _, _) => Task.FromResult(10),
            QuickRefill: new((owner, _) =>
            {
                Assert.Same(owner.Input, GameInputLease.Current);
                int? count = ++reads == 1 ? before : after;
                return Task.FromResult(count is { } value ? new W101PotionSnapshot(target, reads, value, 4,
                    PartialChargeVisible: reads > 1 && status == "fractional-charge-visible") : null);
            }, () => actions.Contains(W101FairgroundsVisit.PlayConjuration) && stopLevel is { } level ? new(level, 1800, clock) : null,
                requestedStopLevel, requireRefill));
        var visit = W101FairgroundsVisit.Prepare(target, geometry, runtime);
        await using var scheduler = new OperationScheduler(Path.Combine(_root, "runs"), Path.Combine(_root, "locks"));
        var receipt = await scheduler.Submit(visit.Request, visit.Execute).Completion;
        Assert.Equal(expectedResult, receipt.State.ToString());
        Assert.Equal(expectedReads, reads);
        Assert.Equal(expectedActions, actions.Count);
        if (expectedActions > 0)
            Assert.Equal(new[] { W101FairgroundsVisit.Open, W101FairgroundsVisit.SelectConjuration, W101FairgroundsVisit.PlayConjuration,
                W101FairgroundsVisit.CloseConjuration, W101FairgroundsVisit.ContinueConjurationRewards, W101FairgroundsVisit.CloseConjuration }.Take(expectedActions), actions);
        var path = Assert.Single(receipt.Artifacts, artifact => Path.GetFileName(artifact) == W101ConjurationRefill.ReportName);
        using var report = JsonDocument.Parse(File.ReadAllText(path));
        Assert.Equal(status, report.RootElement.GetProperty("status").GetString());
        if (requestedStopLevel.HasValue)
            Assert.Equal(requestedStopLevel.Value, report.RootElement.GetProperty("requestedStopLevel").GetInt32());
        if (stopLevel.HasValue && expectedActions > 0)
            Assert.Equal(stopLevel.Value, report.RootElement.GetProperty("stop").GetProperty("Level").GetInt32());
        if (before.HasValue)
            Assert.Equal(before.Value, report.RootElement.GetProperty("before").GetProperty("Usable").GetInt32());
        if (expectedReads > 1)
            Assert.Equal(after, report.RootElement.GetProperty("after").GetProperty("Usable").GetInt32());
        Assert.Equal(expectedActions >= 5, report.RootElement.GetProperty("rewardsContinued").GetBoolean());
        Assert.True(report.RootElement.GetProperty("idleVerified").GetBoolean());
    }

    [Theory]
    [InlineData("potion-motion", true, false, false, false)]
    [InlineData("sorcery-stones", true, false, false, false)]
    [InlineData("sorcery-stones", true, false, false, false, 0, true)]
    [InlineData("sorcery-stones", true, false, false, false, 0, false, true)]
    [InlineData("sorcery-stones", true, false, false, false, 0, false, false, true)]
    [InlineData("sorcery-stones", false, false, false, false)]
    [InlineData("sorcery-stones", true, false, true, false)]
    [InlineData("sorcery-stones", true, false, true, true)]
    [InlineData("sorcery-stones", false, false, true, false)]
    [InlineData("choo-choo-zoo", true, false, false, false)]
    [InlineData("choo-choo-zoo", false, false, false, false)]
    [InlineData("choo-choo-zoo", true, false, true, false)]
    [InlineData("doodle-doug", true, false, true, false)]
    [InlineData("skull-riders", true, false, true, false)]
    [InlineData("hot-shots", true, false, true, false)]
    [InlineData("dueling-diego", true, false, false, false)]
    [InlineData("dueling-diego", false, false, false, false)]
    [InlineData("dueling-diego", true, true, false, false)]
    [InlineData("dueling-diego", true, false, false, false, 0, false, false, false, "Start")]
    [InlineData("dueling-diego", true, true, false, false, 0, false, false, false, "Finish")]
    [InlineData("dueling-diego", true, false, false, false, 0, false, false, false, "Finish")]
    [InlineData("potion-motion", true, false, false, false, 1)]
    [InlineData("potion-motion", true, false, false, false, 2)]
    public async Task NamedCaptureUsesTheSameOwnerFromSelectionThroughIdle(string gameId, bool verifiedExit, bool showsRewards,
        bool inspectionOnly, bool loadingClears, int openReconcile = 0, bool playMoves = false, bool recoveryOnly = false,
        bool startsPaused = false, string guidedPhase = "None")
    {
        var guided = Enum.Parse<FairgroundsGuidedPhase>(guidedPhase);
        var game = gameId switch
        {
            "potion-motion" => W101FairgroundsGame.PotionMotion,
            "sorcery-stones" => W101FairgroundsGame.SorceryStones,
            "choo-choo-zoo" => W101FairgroundsGame.ChooChooZoo,
            "dueling-diego" => W101FairgroundsGame.DuelingDiego,
            _ => W101FairgroundsGame.ForInspection(gameId) ?? throw new ArgumentOutOfRangeException(nameof(gameId))
        };
        Size geometry = new(1280, 720);
        double clock = 0;
        int recordings = 0;
        var sent = new List<ModuleAction>();
        var runtime = new W101FairgroundsVisitRuntime(() => true, () => clock, (owner, binding, stage, _) =>
        {
            Assert.Same(owner.Input, GameInputLease.Current);
            var frame = new ModuleVisualFrame(new('a', 64), clock += 100, geometry, binding, "injected-test-ocr");
            ModuleVisualControl Control(ModuleAction action) => new(action.ControlId, new(610, 420, 90, 28));
            return Task.FromResult(stage switch
            {
                "before-open" when guided == FairgroundsGuidedPhase.Finish && showsRewards =>
                    new(frame, game.Rewards, [Control(game.ContinueRewards)], [W101DuelingDiegoPanels.FinalScoreFact], "fixture"),
                "before-open" when guided == FairgroundsGuidedPhase.Finish =>
                    new(frame, game.Board, [Control(game.Close)], [], "fixture"),
                "before-open" when recoveryOnly => new(frame, game.Board, [Control(game.Close)], [], "fixture"),
                "before-open" or "after-idle" => new ModuleVisualRecognition(frame, "NativeIdle", [],
                    [W101MenuRecognition.FairgroundsPromptFact], "fixture"),
                "after-open" or "before-open-recheck" when stage == "after-open" || openReconcile == 1 =>
                    new(frame, W101FairgroundsSelector.Scene, [Control(game.Select), Control(W101FairgroundsVisit.Close)],
                    [W101FairgroundsSelector.VisibleFact], "fixture"),
                _ when openReconcile == 2 && stage.StartsWith("before-open-recheck", StringComparison.Ordinal) =>
                    new(frame, "NativeIdle", [], [W101MenuRecognition.FairgroundsPromptFact], "fixture"),
                "sorcery-stones-instructions" when loadingClears => new(frame with { TextOrigin = ModuleRecognition.LoadingVisionOrigin },
                    "Loading", [], [], "fixture"),
                "sorcery-stones-instructions-1" when loadingClears => new(frame, game.Instructions,
                    [Control(game.Close)], [], "fixture"),
                _ when stage == game.Id + "-instructions" => new(frame, game.Instructions,
                    verifiedExit ? [Control(game.Play), Control(game.Close)] : [Control(game.Play)], [], "fixture"),
                "sorcery-stones-play-confirmation" when playMoves => new(frame, game.Instructions,
                    [new(game.Play.ControlId, new(720, 420, 90, 28)), Control(game.Close)], [], "fixture"),
                "sorcery-stones-play-confirmation" => new(frame, game.Instructions, [Control(game.Play), Control(game.Close)], [], "fixture"),
                _ when startsPaused && stage.StartsWith("sorcery-stones-before-recording", StringComparison.Ordinal) => new(frame, SorceryStonesVision.PausedScene,
                    [Control(game.Close)], [SorceryStonesVision.PauseFact], "fixture"),
                "sorcery-stones-before-recording" => new(frame, game.Board, [], [], "fixture"),
                "sorcery-stones-before-recording-1" => new(frame, game.Board, [Control(game.Close)], [], "fixture"),
                "sorcery-stones-after-resume" => new(frame, game.Board, [Control(game.Close)], [], "fixture"),
                "dueling-diego-before-recording" => new(frame, "Unknown", [], [], "diego-arena-low-visibility"),
                "dueling-diego-before-recording-1" => new(frame, game.Board, [Control(game.Close)], [], "fixture"),
                _ when stage == "after-" + game.Id => new(frame, game.Board, [Control(game.Close)], [], "fixture"),
                "after-dueling-diego-close" when showsRewards => new(frame, "Unknown", [], [], "diego-rewards-awaiting-score"),
                "after-dueling-diego-close-1" when showsRewards => new(frame, game.Rewards, [Control(game.ContinueRewards)],
                    [W101DuelingDiegoPanels.FinalScoreFact], "fixture"),
                "after-dueling-diego-rewards-continue" when showsRewards => new(frame, game.Scores, [Control(game.Close)], [], "fixture"),
                _ when (inspectionOnly || playMoves) && stage == "after-" + game.Id + "-close" => new(frame, "OutsideCandidate", [],
                    [W101MenuRecognition.FairgroundsPromptFact], "fixture"),
                _ when stage == "after-" + game.Id + "-close" => new(frame, game.Scores, [Control(game.Close)], [], "fixture"),
                _ when stage == "after-" + game.Id + "-scores-close" => new(frame, "OutsideCandidate", [],
                    [W101MenuRecognition.FairgroundsPromptFact], "fixture"),
                _ => throw new InvalidOperationException(stage)
            });
        }, (owner, decision, evidence, ready, _) =>
        {
            Assert.Same(owner.Input, GameInputLease.Current);
            Assert.True(ready());
            if (decision.Action != W101FairgroundsVisit.Open)
                Assert.NotNull(W101FairgroundsRuntime.NamedGamePlan(game, decision.Action, evidence));
            sent.Add(decision.Action!);
            return Task.FromResult(new RoutineReceipt(decision.ProposalId!, decision.ActionId!, ++clock,
                Accepted: sent.Count != 1 || openReconcile == 0, InputReleased: true));
        }, (owner, _) =>
        {
            Assert.Same(owner.Input, GameInputLease.Current);
            return Task.FromResult(OperationOutcome.Completed("synthetic Idle"));
        }, ReadLoading: loadingClears ? (_, _) => Task.FromResult<bool?>(false) : null,
            BoardCapture: new(game, inspectionOnly ? null : (owner, boundary, _) =>
        {
            Assert.Same(owner.Input, GameInputLease.Current);
            Assert.Equal(clock, boundary);
            Assert.Equal(startsPaused ? W101FairgroundsVisit.ResumeSorcery : game.Play, sent[^1]);
            recordings++;
            return Task.FromResult(8);
        }, WaitForBoard: game == W101FairgroundsGame.DuelingDiego, RecoveryOnly: recoveryOnly, Guided: guided));
        var visit = W101FairgroundsVisit.Prepare(W101QuestConversationTests.Target, geometry, runtime);
        await using var scheduler = new OperationScheduler(Path.Combine(_root, "runs"), Path.Combine(_root, "locks"));
        var receipt = await scheduler.Submit(visit.Request, visit.Execute).Completion;
        if (guided != FairgroundsGuidedPhase.None)
        {
            var handedOff = guided == FairgroundsGuidedPhase.Start;
            var finished = guided == FairgroundsGuidedPhase.Finish && showsRewards;
            Assert.Equal(handedOff || finished ? OperationState.Completed : OperationState.Failed, receipt.State);
            Assert.Equal(0, recordings);
            ModuleAction[] guidedActions = handedOff ? [W101FairgroundsVisit.Open, game.Select, game.Play]
                : finished ? [game.ContinueRewards, game.Close] : [];
            Assert.Equal(guidedActions, sent);
            using var guidedReport = JsonDocument.Parse(File.ReadAllText(Assert.Single(receipt.Artifacts)));
            Assert.Equal(handedOff, guidedReport.RootElement.GetProperty("handoff").GetBoolean());
            Assert.Equal(finished, guidedReport.RootElement.GetProperty("idleVerified").GetBoolean());
            return;
        }
        Assert.Equal(verifiedExit && !playMoves ? OperationState.Completed : OperationState.Failed, receipt.State);
        Assert.Equal(verifiedExit && !inspectionOnly && !playMoves && !recoveryOnly ? 1 : 0, recordings);
        ModuleAction[] expected = recoveryOnly ? [game.Close, game.Close] :
            (inspectionOnly || playMoves) && verifiedExit ? [W101FairgroundsVisit.Open, game.Select, game.Close] :
            showsRewards ? [W101FairgroundsVisit.Open, game.Select, game.Play, game.Close, game.ContinueRewards, game.Close] :
            startsPaused ? [W101FairgroundsVisit.Open, game.Select, game.Play, W101FairgroundsVisit.ResumeSorcery, game.Close, game.Close] :
            verifiedExit ? [W101FairgroundsVisit.Open, game.Select, game.Play, game.Close, game.Close] :
            [W101FairgroundsVisit.Open, game.Select];
        Assert.Equal(openReconcile == 2 ? [W101FairgroundsVisit.Open, .. expected] : expected, sent);
        using var report = JsonDocument.Parse(File.ReadAllText(Assert.Single(receipt.Artifacts)));
        Assert.Equal(game.Id, report.RootElement.GetProperty("game").GetString());
        Assert.Equal(recoveryOnly ? "recovery-only" : inspectionOnly ? "instructions-capture" : "board-capture",
            report.RootElement.GetProperty("visitMode").GetString());
        Assert.Equal(JsonValueKind.Null, report.RootElement.GetProperty("gameOutcome").ValueKind);
        Assert.Equal(verifiedExit && !inspectionOnly && !playMoves, report.RootElement.GetProperty("boardVerified").GetBoolean());
        Assert.Equal(verifiedExit && !recoveryOnly, report.RootElement.GetProperty("instructionsVerified").GetBoolean());
        Assert.Equal(verifiedExit, report.RootElement.GetProperty("idleVerified").GetBoolean());
        if (loadingClears)
            Assert.Contains(report.RootElement.GetProperty("frames").EnumerateArray(), frame =>
                frame.TryGetProperty("refreshImmediately", out var refresh) && refresh.GetBoolean());
    }

    [Fact]
    public void DiegoCaptureDispatchRequiresTheCurrentSceneAndIndependentExitControls()
    {
        var game = W101FairgroundsGame.DuelingDiego;
        var frame = new ModuleVisualFrame(new('a', 64), 100, new(1280, 720), new("target", "geometry", "visit"), "saved-ocr");
        ModuleVisualControl Control(ModuleAction action) => new(action.ControlId, new(610, 420, 90, 28));
        var selector = new ModuleVisualRecognition(frame, W101FairgroundsSelector.Scene, [Control(game.Select)],
            [W101FairgroundsSelector.VisibleFact], "fixture");
        Assert.Null(W101FairgroundsRuntime.NamedGamePlan(game, game.Select, selector));
        Assert.NotNull(W101FairgroundsRuntime.NamedGamePlan(game, game.Select,
            selector with { Controls = [Control(game.Select), Control(W101FairgroundsVisit.Close)] }));
        var instructions = new ModuleVisualRecognition(frame, game.Instructions, [Control(game.Play)], [], "fixture");
        Assert.Null(W101FairgroundsRuntime.NamedGamePlan(game, game.Play, instructions));
        var rewards = new ModuleVisualRecognition(frame, game.Rewards, [Control(game.ContinueRewards)], [], "fixture");
        Assert.Null(W101FairgroundsRuntime.NamedGamePlan(game, game.ContinueRewards, rewards));
        Assert.NotNull(W101FairgroundsRuntime.NamedGamePlan(game, game.ContinueRewards,
            rewards with { VisualFacts = [W101DuelingDiegoPanels.FinalScoreFact] }));
        Assert.Null(W101FairgroundsRuntime.NamedGamePlan(game, game.ContinueRewards,
            rewards with { Scene = W101FairgroundsGame.PotionMotion.Rewards, VisualFacts = [W101DuelingDiegoPanels.FinalScoreFact] }));
    }

    [Fact]
    public void ConjurationBurstSamplesFreshFramesAtTheTargetCadence()
    {
        Assert.True(W101ConjurationBurst.IsSampleDue(1084, 1000, 900, 1090));
        Assert.False(W101ConjurationBurst.IsSampleDue(1080, 1000, 900, 1090));
        Assert.False(W101ConjurationBurst.IsSampleDue(1000, 1000, 900, 1090));
        Assert.False(W101ConjurationBurst.IsSampleDue(899, double.NegativeInfinity, 900, 950));
        Assert.False(W101ConjurationBurst.IsSampleDue(1084, 1000, 900, 1600));
        Assert.False(W101ConjurationBurst.IsSampleDue(1084, 1000, 900, 1080));
    }

    [Fact]
    public void DiegoBurstCanStartAtTheFirstFreshFrameAfterTheBoardConfirmation()
    {
        const double confirmedBoardMs = 500_000;
        const double nextFrameMs = confirmedBoardMs + 1000d / 60;
        const int rate = W101ConjurationBurst.ActionCaptureFramesPerSecond;
        Assert.False(W101ConjurationBurst.IsSampleDue(confirmedBoardMs, double.NegativeInfinity, confirmedBoardMs, nextFrameMs, rate));
        Assert.True(W101ConjurationBurst.IsSampleDue(nextFrameMs, double.NegativeInfinity, confirmedBoardMs, nextFrameMs + 6, rate));
        Assert.False(W101ConjurationBurst.IsSampleDue(nextFrameMs, nextFrameMs, confirmedBoardMs, nextFrameMs + 12, rate));
    }

    [Theory]
    [InlineData(30, 30, 12)]
    [InlineData(60, 60, 12)]
    public void FastSamplingAndDiagnosticSavingHaveIndependentCadences(int rate, int samples, int evidence)
    {
        double lastSample = 0, lastEvidence = 0;
        var sampleCount = 0;
        var evidenceCount = 0;
        for (var next = 1; next <= 60; next++)
        {
            var stamp = next * (1000d / 60);
            if (!W101ConjurationBurst.IsSampleDue(stamp, lastSample, 0, stamp + 1, rate)) continue;
            lastSample = stamp;
            sampleCount++;
            if (W101ConjurationBurst.IsSampleDue(stamp, lastEvidence, 0, stamp + 1))
            {
                lastEvidence = stamp;
                evidenceCount++;
            }
        }
        Assert.Equal(samples, sampleCount);
        Assert.InRange(evidenceCount, 1, evidence);
    }

    [Fact]
    public void OwnedRuntimeRequiresASecondFreshMatchingCloseBeforeMouseUse()
    {
        var frame = new ModuleVisualFrame(new('a', 64), 100, new(1280, 720), new("target", "geometry", "visit"), "saved-ocr");
        ModuleVisualRecognition At(double time, params ModuleVisualControl[] controls) => new(frame with { CapturedMs = time },
            W101FairgroundsSelector.Scene, controls, [W101FairgroundsSelector.VisibleFact], "fixture");
        var button = new ModuleVisualControl(W101FairgroundsVisit.CloseControl, new(800, 438, 29, 29));
        var first = At(100, button);
        Assert.True(W101FairgroundsRuntime.StableClose(first, At(500, button)));
        Assert.False(W101FairgroundsRuntime.StableClose(first, first));
        Assert.False(W101FairgroundsRuntime.StableClose(first, At(3100, button)));
        Assert.False(W101FairgroundsRuntime.StableClose(first, At(500)));
        Assert.False(W101FairgroundsRuntime.StableClose(first, At(500, button, button)));
        Assert.False(W101FairgroundsRuntime.StableClose(first, At(500, button with { Bounds = new(850, 438, 29, 29) })));
        Assert.False(W101FairgroundsRuntime.StableClose(first, At(500, button) with { VisualFacts = [] }));
    }

    [Theory]
    [InlineData("after-conjuration")]
    [InlineData("after-conjuration-rewards-continue")]
    [InlineData("after-conjuration-rewards-continue-1")]
    [InlineData("after-conjuration-scores-close")]
    public void EveryReturnToTheSelectorRequiresIndependentConfirmation(string stage)
    {
        var frame = new ModuleVisualFrame(new('a', 64), 100, new(1280, 720), new("target", "geometry", "visit"), "saved-ocr");
        var selector = new ModuleVisualRecognition(frame, W101FairgroundsSelector.Scene,
            [new(W101FairgroundsVisit.CloseControl, new(800, 438, 29, 29))], [W101FairgroundsSelector.VisibleFact], "fixture");
        Assert.True(W101FairgroundsRuntime.NeedsSelectorConfirmation(stage, selector));
        var outside = new ModuleVisualRecognition(frame, "OutsideCandidate", [], [W101MenuRecognition.FairgroundsPromptFact], "fixture");
        Assert.False(W101FairgroundsRuntime.NeedsSelectorConfirmation(stage, outside));
    }

    public void Dispose()
    {
        if (Directory.Exists(_root)) Directory.Delete(_root, true);
    }
}
