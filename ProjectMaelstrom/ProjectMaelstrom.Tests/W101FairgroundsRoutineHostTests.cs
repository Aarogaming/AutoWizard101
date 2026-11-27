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

    private sealed record Outcome(OperationState State, int Rounds, List<ModuleAction> Sent, int Resumes, string Message)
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
        bool pixelBlindBoard = false, string? backendLies = null, int[]? awayDuringObserve = null)
    {
        var game = W101FairgroundsGame.SkullRiders;
        Size geometry = new(1280, 720);
        double clock = 0;
        var state = Enum.Parse<Sim>(start);
        var after = Enum.Parse<Sim>(afterRound);
        var sent = new List<ModuleAction>();
        var recordings = 0;
        var resumes = 0;
        var away = false;
        var observes = 0;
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
                return Task.FromResult(8);
            }, Outcome: () => true),
            DelayTransition: (_, _) => Task.CompletedTask,
            SurveyUiTree: (_, _, _) =>
            {
                var scene = backendLies ?? state switch
                {
                    Sim.Sigil => "Sigil", Sim.Selector => "Selector", Sim.PlayPage => "PlayPage", Sim.Board => "Board",
                    Sim.Rewards => "Rewards", _ => "Unknown"
                };
                return Task.FromResult<W101FairgroundsUiScene?>(new(scene, new HashSet<string>(), null, "sim-ui-tree"));
            });
        var visit = W101FairgroundsVisit.Prepare(W101QuestConversationTests.Target, geometry, runtime);
        await using var scheduler = new OperationScheduler(Path.Combine(_root, "runs"), Path.Combine(_root, "locks"));
        var receipt = await scheduler.Submit(visit.Request with { TimeoutSeconds = 600 }, (owner, token) =>
            W101FairgroundsRoutineHost.RunOwnedAsync(owner, geometry, runtime, game, rounds, token)).Completion;
        return new(receipt.State, recordings, sent, resumes, receipt.Message ?? "");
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
}
