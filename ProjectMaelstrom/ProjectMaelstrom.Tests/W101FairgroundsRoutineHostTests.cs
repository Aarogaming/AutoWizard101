using System.Text.Json;
using ProjectMaelstrom.Utilities;
using Xunit;

namespace ProjectMaelstrom.Tests;

/// <summary>The Fairgrounds run through the shared routine graph runner against a simulated minigame
/// (screens change only when actions are dispatched). Every game inherits these before any live run.</summary>
public sealed class W101FairgroundsRoutineHostTests : IDisposable
{
    private readonly string _root = Path.Combine(Path.GetTempPath(), "fairgrounds-routine-" + Guid.NewGuid().ToString("N"));

    public void Dispose()
    {
        try { Directory.Delete(_root, true); } catch (IOException) { } catch (UnauthorizedAccessException) { }
    }

    private enum Sim { Sigil, Selector, PlayPage, Board, Rewards, Elsewhere }

    private sealed record Outcome(OperationState State, int Rounds, List<ModuleAction> Sent, int Resumes, string Message, JsonElement Report, string Directory)
    {
        public override string ToString() => $"{State}: {Message} | rounds {Rounds} | sent {string.Join(",", Sent.Select(a => a.ActionId))}";
    }

    [Fact]
    public void TheThreeFairgroundsGraphsAreValidBuiltIns()
    {
        foreach (var name in W101FairgroundsRoutineHost.Graphs)
            Assert.Equal(name, RoutineGraphs.BuiltIn(name).Id);
    }

    /// <summary>afterRound: what the game shows when a round ends ("Rewards", "PlayPage" or "Sigil").
    /// awayAt: dispatch counts after which the owner steps in (input not owned) until the resume hook runs.</summary>
    private async Task<Outcome> RunAsync(string start, string afterRound, int rounds, int[]? awayAt = null, bool resumeAllowed = true,
        bool pixelBlindBoard = false, string? backendLies = null, int[]? awayDuringObserve = null,
        W101FairgroundsGame? selectedGame = null, (int Frames, bool? Verified)[]? playerResults = null,
        bool hasVerifier = true, bool captureOnly = false, W101PotionSnapshot?[]? stock = null, bool failReturn = false)
    {
        var game = selectedGame ?? W101FairgroundsGame.SkullRiders;
        Size geometry = new(1280, 720);
        double clock = 0;
        var state = Enum.Parse<Sim>(start);
        var after = Enum.Parse<Sim>(afterRound);
        var sent = new List<ModuleAction>();
        var recordings = 0;
        var resumes = 0;
        var away = false;
        var observes = 0;
        var stockReads = 0;
        var runtime = new W101FairgroundsVisitRuntime(() => !away, () => clock, (owner, binding, stage, _) =>
        {
            var frame = new ModuleVisualFrame(new('a', 64), clock += 100, geometry, binding, "injected-test-ocr");
            if (awayDuringObserve?.Contains(++observes) == true) away = true;   // owner steps in while the frame is read
            ModuleVisualControl Control(ModuleAction action) => new(action.ControlId, new(610, 420, 90, 28));
            return Task.FromResult(state switch
            {
                Sim.Sigil => new ModuleVisualRecognition(frame, "NativeIdle", [], [W101MenuRecognition.FairgroundsPromptFact], "sim"),
                Sim.Selector => new(frame, W101FairgroundsSelector.Scene, [Control(game.Select), Control(W101FairgroundsVisit.Close)],
                    [W101FairgroundsSelector.VisibleFact], "sim"),
                Sim.PlayPage => new(frame, game.Instructions, [Control(game.Play), Control(game.Close)], [], "sim"),
                Sim.Board when pixelBlindBoard => new(frame, "Unknown", [], [], "sim"),
                Sim.Board => new(frame, game.Board, [Control(game.Close)], [], "sim"),
                Sim.Rewards => new(frame, game.Rewards, [Control(game.ContinueRewards)], [], "sim"),
                _ => new(frame, "Unknown", [], [], "sim")
            });
        }, (owner, decision, evidence, ready, _) =>
        {
            Assert.True(ready());
            sent.Add(decision.Action!);
            var action = decision.Action!;
            if (failReturn && action == game.ContinueRewards && sent.Count(a => a == game.ContinueRewards) == 1)
                return Task.FromResult(new RoutineReceipt(decision.ProposalId!, decision.ActionId!, ++clock, Accepted: false, InputReleased: true));
            state = action == W101FairgroundsVisit.Open ? Sim.Selector
                : action == game.Select ? Sim.PlayPage
                : action == game.Play ? Sim.Board
                : action == game.ContinueRewards ? Sim.PlayPage
                : action == game.Close || action == W101FairgroundsVisit.Close ? Sim.Sigil
                : state;
            if (awayAt?.Contains(sent.Count) == true) away = true;
            return Task.FromResult(new RoutineReceipt(decision.ProposalId!, decision.ActionId!, ++clock, Accepted: true, InputReleased: true));
        }, (owner, _) => Task.FromResult(OperationOutcome.Completed("synthetic Idle")),
            Resume: (_, _) => { resumes++; if (!resumeAllowed) return Task.FromResult(false); away = false; return Task.FromResult(true); },
            BoardCapture: new(game, (owner, boundary, _) =>
            {
                recordings++;
                state = after;
                Assert.Same(GameInputLease.Current, owner.Input);
                File.WriteAllText(Path.Combine(owner.Directory, "player-proof.txt"), $"{owner.Request.Id}/{recordings}");
                return Task.FromResult(playerResults?[recordings - 1].Frames ?? 8);
            }, Outcome: hasVerifier ? () => playerResults is null ? true : playerResults[recordings - 1].Verified : null),
            DelayTransition: (_, _) => Task.CompletedTask,
            SurveyUiTree: (_, _, _) =>
            {
                var scene = backendLies ?? state switch
                {
                    Sim.Sigil => "Sigil",
                    Sim.Selector => "Selector",
                    Sim.PlayPage => "PlayPage",
                    Sim.Board => "Board",
                    Sim.Rewards => "Rewards",
                    _ => "Unknown"
                };
                return Task.FromResult<W101FairgroundsUiScene?>(new(scene, new HashSet<string>(), null, "sim-ui-tree"));
            });
        var visit = W101FairgroundsVisit.Prepare(W101QuestConversationTests.Target, geometry, runtime);
        await using var scheduler = new OperationScheduler(Path.Combine(_root, "runs"), Path.Combine(_root, "locks"));
        var receipt = await scheduler.Submit(visit.Request with { TimeoutSeconds = 600 }, (owner, token) =>
            W101FairgroundsRoutineHost.RunOwnedAsync(owner, geometry, runtime, game, rounds, token,
                stock is null ? null : (_, _) => Task.FromResult(stock[stockReads++]), captureOnly)).Completion;
        var path = Assert.Single(receipt.Artifacts);
        using var report = JsonDocument.Parse(File.ReadAllText(path));
        var data = report.RootElement.Clone();
        Assert.Equal(receipt.Request.Id, data.GetProperty("visitId").GetString());
        Assert.Equal(receipt.Request.Target, data.GetProperty("target").GetString());
        if (stock is not null) Assert.Equal(stock.Length, stockReads);
        return new(receipt.State, recordings, sent, resumes, receipt.Message ?? "", data, Path.GetDirectoryName(path)!);
    }

    [Theory]
    [InlineData("Sigil", "Rewards", 1)]
    [InlineData("Sigil", "Rewards", 3)]
    [InlineData("Sigil", "PlayPage", 3)]
    [InlineData("Sigil", "Sigil", 2)]
    [InlineData("PlayPage", "PlayPage", 2)]
    [InlineData("Rewards", "Rewards", 2)]
    [InlineData("Selector", "Rewards", 1)]
    [InlineData("Board", "Rewards", 1)]
    public async Task PlaysTheRoundsFromAnyScreenThenEndsAtVerifiedIdle(string start, string afterRound, int rounds)
    {
        var outcome = await RunAsync(start, afterRound, rounds);
        Assert.True(outcome.State == OperationState.Completed && outcome.Rounds == rounds, outcome.ToString());
        Assert.Contains("Native Idle verified", outcome.Message);
    }

    [Fact]
    public async Task CloseOnlyClaimsRewardsAndClosesToIdle()
    {
        var outcome = await RunAsync("Rewards", "Rewards", 0);
        Assert.True(outcome.State == OperationState.Completed && outcome.Rounds == 0, outcome.ToString());
        Assert.Equal([W101FairgroundsGame.SkullRiders.ContinueRewards, W101FairgroundsGame.SkullRiders.Close], outcome.Sent);
    }

    [Fact]
    public async Task OwnerSteppingInIsTreatedAsGuidanceAndTheRunResumes()
    {
        var outcome = await RunAsync("Sigil", "Rewards", 2, awayAt: [2, 5]);
        Assert.True(outcome.State == OperationState.Completed && outcome.Rounds == 2, outcome.ToString());
        Assert.True(outcome.Resumes >= 2);
    }

    [Fact]
    public async Task ARefusedResumeEndsWithoutFurtherInput()
    {
        var outcome = await RunAsync("Sigil", "Rewards", 2, awayAt: [1], resumeAllowed: false);
        Assert.NotEqual(OperationState.Completed, outcome.State);
        Assert.Single(outcome.Sent);   // only the action sent before the owner took over
    }

    [Fact]
    public async Task TheBackendPlacesAScreenThePixelsCannot()
    {
        // Pixels cannot read the board at all; the client UI tree says Board, so the round starts and finishes.
        var outcome = await RunAsync("Sigil", "Rewards", 1, pixelBlindBoard: true);
        Assert.True(outcome.State == OperationState.Completed && outcome.Rounds == 1, outcome.ToString());
    }

    [Fact]
    public async Task BackendAndPixelsDisagreeingSendsNothing()
    {
        // The backend insists on a different screen than the pixels show: hold every input.
        var outcome = await RunAsync("PlayPage", "Rewards", 1, backendLies: "Rewards");
        Assert.Empty(outcome.Sent);
        Assert.NotEqual(OperationState.Completed, outcome.State);
    }

    [Fact]
    public async Task ReadinessDroppingDuringAFrameReadResumesInsteadOfStopping()
    {
        var outcome = await RunAsync("Sigil", "Rewards", 1, awayDuringObserve: [2, 6]);
        Assert.True(outcome.State == OperationState.Completed && outcome.Rounds == 1, outcome.ToString());
        Assert.True(outcome.Resumes >= 2);
    }

    [Fact]
    public async Task AwayFromTheFairgroundsNothingIsSent()
    {
        var outcome = await RunAsync("Elsewhere", "Rewards", 2);
        Assert.Empty(outcome.Sent);
        Assert.Equal(0, outcome.Rounds);
        Assert.NotEqual(OperationState.Completed, outcome.State);
    }

    [Theory]
    [InlineData(2239, 142, 142, "PotionMotionRewards", true)]
    [InlineData(3199, 217, 217, "PotionMotionRewards", true)]
    [InlineData(2010, 129, 129, "PotionMotionRewards", true)]
    [InlineData(335, 20, 21, null, false)]
    public async Task SavedPotionMotionRoundRequiresItsPlayerResultEvenWithVerifiedIdle(
        int frames, int slides, int attempts, string? resultScene, bool expected)
    {
        var verified = W101PotionMotionTrial.OutcomeVerified(true, slides, attempts, resultScene);
        var run = await RunAsync("Sigil", resultScene is null ? "Board" : "Rewards", 1,
            selectedGame: W101FairgroundsGame.PotionMotion, playerResults: [(frames, verified)]);
        Assert.True(run.Report.GetProperty("idleVerified").GetBoolean());
        Assert.Equal(expected ? OperationState.Completed : OperationState.Failed, run.State);
        Assert.Equal(expected ? 1 : 0, run.Report.GetProperty("roundsVerified").GetInt32());
    }

    [Fact]
    public async Task BackToBackGamesRetainEachPlayersEvidenceAndMeasureStockOnlyAtVisitBoundaries()
    {
        var first = new W101PotionSnapshot(W101QuestConversationTests.Target, 10, 2, 4);
        var run = await RunAsync("Sigil", "Rewards", 2, selectedGame: W101FairgroundsGame.PotionMotion,
            playerResults: [(2239, true), (3199, true)], stock: [first, first with { ObservedUtcTicks = 20, Charge = 4 }]);
        Assert.Equal(OperationState.Completed, run.State);
        Assert.Equal(2, run.Report.GetProperty("roundsVerified").GetInt32());
        Assert.Equal(2, run.Report.GetProperty("potionStock").GetProperty("usableDelta").GetInt32());
        var ends = run.Report.GetProperty("events").EnumerateArray().Where(e => e.GetProperty("kind").GetString() == "round-end").ToArray();
        Assert.Equal(2, ends.Length);
        var visitId = run.Report.GetProperty("visitId").GetString();
        for (var n = 1; n <= ends.Length; n++)
        {
            var relative = ends[n - 1].GetProperty("evidenceDirectory").GetString();
            Assert.Equal($"round-{n:D2}", relative);
            Assert.Equal($"{visitId}/{n}", File.ReadAllText(Path.Combine(run.Directory, relative!, "player-proof.txt")));
        }
        Assert.Single(run.Sent, a => a == W101FairgroundsGame.PotionMotion.Close);
        Assert.Single(run.Sent, a => a == W101FairgroundsVisit.Open);
    }

    [Theory]
    [InlineData(8, false)]
    [InlineData(0, true)]
    [InlineData(8, null)]
    public async Task FailedSecondGameKeepsFirstOutcomeAndWithholdsThird(int frames, bool? verified)
    {
        var run = await RunAsync("Sigil", "Rewards", 3, selectedGame: W101FairgroundsGame.PotionMotion,
            playerResults: [(8, true), (frames, verified)]);
        Assert.Equal(OperationState.Failed, run.State);
        Assert.True(run.Report.GetProperty("idleVerified").GetBoolean());
        Assert.Equal(2, run.Rounds);
        Assert.Equal(1, run.Report.GetProperty("roundsVerified").GetInt32());
        Assert.Equal("round-outcome-unverified", run.Report.GetProperty("reason").GetString());
    }

    [Fact]
    public async Task FinalCleanupDoesNotMaskFailedReturnFromTheRound()
    {
        var run = await RunAsync("Sigil", "Rewards", 1, failReturn: true);
        Assert.True(run.Report.GetProperty("idleVerified").GetBoolean());
        Assert.Equal(1, run.Report.GetProperty("roundsVerified").GetInt32());
        Assert.Equal(0, run.Report.GetProperty("returnedFromRounds").GetInt32());
        Assert.Equal(OperationState.Failed, run.State);
    }

    [Fact]
    public async Task CaptureOnlyCanCompleteWithoutQualifyingGameplay()
    {
        var captured = await RunAsync("Sigil", "Rewards", 1, hasVerifier: false, captureOnly: true);
        Assert.Equal(OperationState.Completed, captured.State);
        Assert.True(captured.Report.GetProperty("boardCaptureOnly").GetBoolean());
        Assert.Equal(0, captured.Report.GetProperty("roundsVerified").GetInt32());
        var play = await RunAsync("Sigil", "Rewards", 1, hasVerifier: false);
        Assert.Equal(OperationState.Failed, play.State);
        Assert.Equal(0, play.Rounds);
        Assert.Empty(play.Sent);
    }

    [Fact]
    public async Task JoiningAtTheBoardReadsOnlyFinalStock()
    {
        var run = await RunAsync("Board", "Rewards", 1, selectedGame: W101FairgroundsGame.PotionMotion,
            stock: [new W101PotionSnapshot(W101QuestConversationTests.Target, 20, 4, 4)]);
        var stock = run.Report.GetProperty("potionStock");
        Assert.Equal(JsonValueKind.Null, stock.GetProperty("before").ValueKind);
        Assert.Equal(4, stock.GetProperty("after").GetProperty("Usable").GetInt32());
        Assert.Equal(JsonValueKind.Null, stock.GetProperty("usableDelta").ValueKind);
    }

    [Fact]
    public async Task AnonymousHudCountsAcrossAGuidedResumeDoNotProveARefill()
    {
        var first = new W101PotionSnapshot(W101QuestConversationTests.Target, 10, 2, 4);
        var run = await RunAsync("Sigil", "Rewards", 1, awayAt: [2], selectedGame: W101FairgroundsGame.PotionMotion,
            stock: [first, first with { ObservedUtcTicks = 20, Charge = 3 }]);
        Assert.Equal(OperationState.Completed, run.State);
        Assert.Equal(JsonValueKind.Null, run.Report.GetProperty("potionStock").GetProperty("usableDelta").ValueKind);
    }

    [Theory]
    [InlineData("same", 0)]
    [InlineData("wrong-visit", null)]
    [InlineData("wrong-wizard", null)]
    [InlineData("wrong-process", null)]
    [InlineData("inexact", null)]
    [InlineData("stale", null)]
    [InlineData("unavailable", null)]
    public async Task OnlyComparableExactBalancesEstablishAStockChange(string variant, int? expected)
    {
        var first = new W101PotionSnapshot(W101QuestConversationTests.Target, 10, 2, 4, WizardId: new string('a', 64));
        var last = first with { ObservedUtcTicks = 20 };
        var run = await RunAsync("Sigil", "Rewards", 1, selectedGame: W101FairgroundsGame.PotionMotion,
            stock: [first, variant switch
            {
                "wrong-visit" => last with { VisitId = "another" },
                "wrong-wizard" => last with { WizardId = new string('b', 64) },
                "wrong-process" => last with { Target = last.Target with { ProcessId = last.Target.ProcessId + 1 } },
                "inexact" => last with { Exact = false },
                "stale" => first,
                "unavailable" => null,
                _ => last
            }]);
        Assert.Equal(OperationState.Completed, run.State);
        Assert.Equal(expected, run.Report.GetProperty("potionStock").GetProperty("usableDelta").Deserialize<int?>());
    }
}
