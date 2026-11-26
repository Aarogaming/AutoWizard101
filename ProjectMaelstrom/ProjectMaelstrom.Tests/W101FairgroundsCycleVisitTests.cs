using ProjectMaelstrom.Utilities;
using Xunit;

namespace ProjectMaelstrom.Tests;

/// <summary>Backend scenarios for the shared wrapper: the real W101FairgroundsVisit drives a simulated
/// minigame (a state machine that changes screen only when actions are dispatched). Every game inherits
/// these; a new game must pass them before any live run.</summary>
public sealed class W101FairgroundsCycleVisitTests : IDisposable
{
    private readonly string _root = Path.Combine(Path.GetTempPath(), "fairgrounds-cycle-" + Guid.NewGuid().ToString("N"));

    public void Dispose()
    {
        try { Directory.Delete(_root, true); } catch (IOException) { } catch (UnauthorizedAccessException) { }
    }

    private enum Sim { Sigil, Selector, PlayPage, Board, Rewards, EndPage }

    private static W101FairgroundsCycle Cycle()
    {
        for (var dir = new DirectoryInfo(AppContext.BaseDirectory); dir is not null; dir = dir.Parent)
        {
            var path = Path.Combine(dir.FullName, "ProjectMaelstrom", "ProjectMaelstrom", "Resources", "Fairgrounds", "cycle.json");
            if (File.Exists(path)) return W101FairgroundsCycle.Load(path);
        }
        throw new FileNotFoundException("cycle.json");
    }

    private sealed record Outcome(OperationState State, int Rounds, List<ModuleAction> Sent, int Resumes, string Message)
    {
        public override string ToString() => $"{State}: {Message} | rounds {Rounds} | sent {string.Join(",", Sent.Select(a => a.ActionId))}";
    }

    /// <summary>afterRound: the screen the game shows when a round ends ("Rewards", "EndPage" or "Sigil").
    /// awayAt: dispatch counts after which the window is briefly "away" (alt-tab) and must be resumed.</summary>
    private async Task<Outcome> RunAsync(string start, string afterRound, int rounds, int[]? awayAt = null)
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
        var runtime = new W101FairgroundsVisitRuntime(() => !away, () => clock, (owner, binding, stage, _) =>
        {
            var frame = new ModuleVisualFrame(new('a', 64), clock += 100, geometry, binding, "injected-test-ocr");
            ModuleVisualControl Control(ModuleAction action) => new(action.ControlId, new(610, 420, 90, 28));
            return Task.FromResult(state switch
            {
                Sim.Sigil => new ModuleVisualRecognition(frame, "NativeIdle", [], [W101MenuRecognition.FairgroundsPromptFact], "sim"),
                Sim.Selector => new(frame, W101FairgroundsSelector.Scene, [Control(game.Select), Control(W101FairgroundsVisit.Close)],
                    [W101FairgroundsSelector.VisibleFact], "sim"),
                Sim.PlayPage or Sim.EndPage => new(frame, game.Instructions, [Control(game.Play), Control(game.Close)], [], "sim"),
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
                : action == game.ContinueRewards ? Sim.EndPage
                : action == game.Close || action == W101FairgroundsVisit.Close ? Sim.Sigil
                : state;
            if (awayAt?.Contains(sent.Count) == true) away = true;
            return Task.FromResult(new RoutineReceipt(decision.ProposalId!, decision.ActionId!, ++clock, Accepted: true, InputReleased: true));
        }, (owner, _) => Task.FromResult(OperationOutcome.Completed("synthetic Idle")),
            Resume: (_, _) => { resumes++; away = false; return Task.FromResult(true); },
            BoardCapture: new(game, (owner, boundary, _) =>
            {
                recordings++;
                state = after;
                return Task.FromResult(8);
            }, Outcome: () => recordings > 0, Rounds: rounds, Cycle: Cycle()),
            DelayTransition: (_, _) => Task.CompletedTask);
        var visit = W101FairgroundsVisit.Prepare(W101QuestConversationTests.Target, geometry, runtime);
        await using var scheduler = new OperationScheduler(Path.Combine(_root, "runs"), Path.Combine(_root, "locks"));
        var receipt = await scheduler.Submit(visit.Request, visit.Execute).Completion;
        return new(receipt.State, recordings, sent, resumes, receipt.Message ?? "");
    }

    [Theory]
    [InlineData("Sigil", "Rewards", 1)]
    [InlineData("Sigil", "Rewards", 3)]
    [InlineData("Sigil", "EndPage", 3)]
    [InlineData("Sigil", "Sigil", 3)]
    [InlineData("PlayPage", "EndPage", 2)]
    [InlineData("EndPage", "Rewards", 2)]
    [InlineData("Rewards", "Rewards", 2)]
    public async Task PlaysTheRequestedRoundsFromAnyStartThenReturnsToIdle(string start, string afterRound, int rounds)
    {
        var outcome = await RunAsync(start, afterRound, rounds);
        Assert.True(outcome.State == OperationState.Completed && outcome.Rounds == rounds, outcome.ToString());
    }

    [Fact]
    public async Task AltTabDuringTheCycleResumesAndStillFinishes()
    {
        var outcome = await RunAsync("Sigil", "Rewards", 2, awayAt: [2, 5]);
        Assert.Equal(OperationState.Completed, outcome.State);
        Assert.Equal(2, outcome.Rounds);
        Assert.True(outcome.Resumes >= 1);
    }
}
