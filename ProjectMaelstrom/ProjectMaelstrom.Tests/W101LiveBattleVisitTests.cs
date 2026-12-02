using System.Globalization;
using System.Text.Json;
using ProjectMaelstrom.Utilities;

namespace ProjectMaelstrom.Tests;

[Collection("Windows OCR")]
public sealed class W101LiveBattleVisitTests : IDisposable
{
    private readonly string _root = Path.Combine(Path.GetTempPath(), "w101-live-battle-visit-" + Guid.NewGuid().ToString("N"));

    [Theory]
    [InlineData("Completed", "Completed", "Completed", 3)]
    [InlineData("Unknown", "Completed", "Completed", 3)]
    [InlineData("Failed", "Completed", "Failed", 1)]
    [InlineData("Completed", "Interrupted", "Interrupted", 2)]
    public async Task VisitKeepsOneOwnerAndNeverWalksBeforeObservedVictory(string entry,
        string battle, string expected, int count)
    {
        await using var scheduler = new OperationScheduler(_root, Path.Combine(_root, "locks"));
        var request = new OperationRequest(Guid.NewGuid().ToString("N"), W101LiveBattleVisit.Id, "test", 15,
            true, "inert-window", new Dictionary<string, string>());
        var stages = new List<string>();
        GameInputLease? input = null;
        Task<OperationOutcome> Stage(OperationContext context, string name, OperationState state)
        {
            input ??= context.Input;
            Assert.NotNull(input);
            Assert.Same(input, context.Input);
            Assert.Same(input, GameInputLease.Current);
            Assert.Equal(request.Id, context.Request.Id);
            using var checkpoint = JsonDocument.Parse(File.ReadAllText(Path.Combine(
                Path.GetDirectoryName(context.Directory)!, "twofaces-visit.json")));
            var progress = checkpoint.RootElement;
            var stage = name switch { "sigil" => "entry", "terminal" => "battle", _ => "return" };
            Assert.Equal(stage, progress.GetProperty("stage").GetString());
            Assert.Equal(request.Id, progress.GetProperty("operationId").GetString());
            Assert.False(progress.GetProperty("finished").GetBoolean());
            Assert.Equal(stage == "battle", progress.GetProperty("battleOutcomePending").GetBoolean());
            Assert.True(progress.GetProperty("idleRecoveryPending").GetBoolean());
            Assert.False(progress.GetProperty("nativeIdleVerified").GetBoolean());
            stages.Add(name);
            return Task.FromResult(new OperationOutcome(state, name, []));
        }

        var item = await scheduler.Submit(request, (owner, token) => W101LiveBattleVisit.RunOwnedAsync(owner, new(
            (context, _) => Stage(context, "sigil", Enum.Parse<OperationState>(entry)),
            (context, _) => Stage(context, "terminal", Enum.Parse<OperationState>(battle)),
            (context, _) => Stage(context, "sigil-and-idle", OperationState.Completed)), token)).Completion;

        Assert.Equal(expected, item.State.ToString());
        Assert.Equal(new[] { "sigil", "terminal", "sigil-and-idle" }.Take(count), stages);
        using var report = JsonDocument.Parse(File.ReadAllText(Assert.Single(item.Artifacts)));
        Assert.True(report.RootElement.GetProperty("finished").GetBoolean());
        Assert.Equal(expected == "Completed", report.RootElement.GetProperty("nativeIdleVerified").GetBoolean());
    }

    [Fact]
    public async Task InterruptedEntryRetainsTheSigilReceiptAndPendingCleanup()
    {
        await using var scheduler = new OperationScheduler(_root, Path.Combine(_root, "locks"));
        var request = new OperationRequest(Guid.NewGuid().ToString("N"), W101LiveBattleVisit.Id, "test", 15,
            true, "inert-window", new Dictionary<string, string>());
        var item = await scheduler.Submit(request, (owner, token) => W101LiveBattleVisit.RunOwnedAsync(owner, new(
            (entry, _) =>
            {
                GameExperiments.WriteAtomic(Path.Combine(entry.Directory, "sigil-entry.json"), new { accepted = true });
                return Task.FromResult(new OperationOutcome(OperationState.Interrupted, "entry-approach-interrupted", []));
            },
            (_, _) => throw new InvalidOperationException("Entry did not qualify another dispatch."),
            (_, _) => throw new InvalidOperationException("The outcome is still unknown.")), token)).Completion;

        Assert.Equal(OperationState.Interrupted, item.State);
        using var report = JsonDocument.Parse(File.ReadAllText(Assert.Single(item.Artifacts)));
        Assert.Equal("entry", report.RootElement.GetProperty("stage").GetString());
        Assert.True(report.RootElement.GetProperty("finished").GetBoolean());
        Assert.True(report.RootElement.GetProperty("battleOutcomePending").GetBoolean());
        Assert.True(report.RootElement.GetProperty("idleRecoveryPending").GetBoolean());
    }

    [Theory]
    [InlineData(true)]
    [InlineData(false)]
    public async Task LostOwnerIsAnInterruptionAndPreservesPendingWork(bool lostAtEntry)
    {
        await using var scheduler = new OperationScheduler(_root, Path.Combine(_root, "locks"));
        var request = new OperationRequest(Guid.NewGuid().ToString("N"), W101LiveBattleVisit.Id, "test", 15,
            true, "inert-window", new Dictionary<string, string>());

        var item = await scheduler.Submit(request, (owner, token) => W101LiveBattleVisit.RunOwnedAsync(owner, new(
            (entry, _) =>
            {
                if (lostAtEntry) entry.Input!.Dispose();
                return Task.FromResult(OperationOutcome.Completed("entry"));
            },
            (battle, _) =>
            {
                Assert.False(lostAtEntry);
                battle.Input!.Dispose();
                return Task.FromResult(OperationOutcome.Completed("victory"));
            },
            (_, _) => throw new InvalidOperationException("The walk requires the original owner.")), token)).Completion;

        Assert.Equal(OperationState.Interrupted, item.State);
        using var report = JsonDocument.Parse(File.ReadAllText(Assert.Single(item.Artifacts)));
        Assert.Equal(lostAtEntry, report.RootElement.GetProperty("battleOutcomePending").GetBoolean());
        Assert.True(report.RootElement.GetProperty("idleRecoveryPending").GetBoolean());
        Assert.False(report.RootElement.GetProperty("nativeIdleVerified").GetBoolean());
    }

    [Fact]
    public async Task WorldGateRecoveryKeepsTheLossAndVerifiesIdleUnderTheSameOwner()
    {
        await using var scheduler = new OperationScheduler(_root, Path.Combine(_root, "locks"));
        var request = new OperationRequest(Guid.NewGuid().ToString("N"), W101LiveBattleVisit.Id, "test", 15,
            true, "inert-window", new Dictionary<string, string>());
        GameInputLease? lease = null;
        var item = await scheduler.Submit(request, (owner, token) => W101LiveBattleVisit.RunOwnedAsync(owner, new(
            (entry, _) =>
            {
                lease = entry.Input;
                return Task.FromResult(OperationOutcome.Completed("entry"));
            },
            (_, _) => Task.FromResult(new OperationOutcome(OperationState.Failed, W101LiveBattleVisit.BattleEndedAtGate, [])),
            (_, _) => throw new InvalidOperationException("An ended battle cannot run the victory exit."),
            (recovery, _) =>
            {
                Assert.Same(lease, recovery.Input);
                Assert.Same(lease, GameInputLease.Current);
                return Task.FromResult(OperationOutcome.Completed("gate recovery"));
            }), token)).Completion;
        Assert.Equal(OperationState.Failed, item.State);
        using var report = JsonDocument.Parse(File.ReadAllText(Assert.Single(item.Artifacts)));
        Assert.True(report.RootElement.GetProperty("nativeIdleVerified").GetBoolean());
        Assert.False(report.RootElement.GetProperty("victoryObserved").GetBoolean());
    }

    [Fact]
    public void SavedSoloHandBindsRealCardAndPassToClientPixels()
    {
        var directory = Environment.GetEnvironmentVariable("MAELSTROM_LIVE_BATTLE_REPLAY");
        if (string.IsNullOrWhiteSpace(directory)) return;
        var target = new WizwalkerTarget(12, 34, 56, "WizardGraphicalClient", "inert", new string('a', 64));
        const string owner = "1688849862594384";
        using var wizardTree = JsonDocument.Parse(File.ReadAllText(Path.Combine(directory, "tree-01.json")));
        using var pairs = JsonDocument.Parse(File.ReadAllText(Path.Combine(directory, "pairs.json")));
        var treeTicks = wizardTree.RootElement.GetProperty("statesObservedUtcTicks").GetInt64();
        var frameTicks = long.Parse(pairs.RootElement[0].GetProperty("ticks").GetString()!, CultureInfo.InvariantCulture);
        var combat = wizardTree.RootElement.GetProperty("combatContext").Deserialize<W101CombatUiContext>(WizwalkerOperation.Json)!;
        using var image = new Bitmap(Path.Combine(directory, "frame-01.png"));
        var hand = W101CombatHandPlacement.Read(image);
        var client = new Rectangle(Point.Empty, image.Size);
        var read = W101LiveBattleReading.BindPlanning(target, "capture", owner, combat, hand, image.Size, client, treeTicks, frameTicks);

        Assert.NotNull(read);
        Assert.False(read.CleanupConfirmed);
        Assert.Equal(owner, read.PlayerSubjectId);
        Assert.NotNull(W101LiveBattlePlanning.Plan(read with { CleanupConfirmed = true }, combat));
        Assert.Contains(read.Controls, control => control.Role == W101CombatControlRole.Pass && control.Enabled);
        Assert.Contains(read.Controls, control => control.Role == W101CombatControlRole.Flee && control.Enabled);
        Assert.Null(W101LiveBattleReading.BindPlanning(target, "capture", "2", combat, hand, image.Size, client, treeTicks, frameTicks));
        Assert.Null(W101LiveBattleReading.BindPlanning(target, "capture", owner, combat, hand, image.Size, client,
            treeTicks, frameTicks + TimeSpan.TicksPerSecond));
    }

    [Fact]
    public async Task ReadsVictoryPixelsAndRejectsHandlessCombatAndQuestCompletion()
    {
        var directory = Environment.GetEnvironmentVariable("MAELSTROM_LIVE_BATTLE_RESULTS");
        if (string.IsNullOrWhiteSpace(directory)) return;
        var ocr = new PetDanceMenuOcr();
        using var cancel = new CancellationTokenSource(TimeSpan.FromSeconds(15));
        foreach (var (image, expected) in new (string, W101CombatPhase?)[]
                 { ("review-98.jpg", W101CombatPhase.Victory), ("review-84.jpg", null), ("review-101.jpg", null) })
        {
            using var bitmap = new Bitmap(Path.Combine(directory, image));
            Assert.Equal(expected, await W101LiveBattleResult.ReadAsync(bitmap, ocr, cancel.Token));
        }
    }

    [Fact]
    public void DefeatRecoveryAdmitsOnlyTheObservedLandingPad()
    {
        Assert.True(W101LiveBattleReturn.IsDefeatLanding(new(-260, -7560, 0)));
        Assert.True(W101LiveBattleReturn.IsDefeatLanding(new(-252, -7568, -5)));
        Assert.False(W101LiveBattleReturn.IsDefeatLanding(new(-240, -7560, 0)));
        Assert.False(W101LiveBattleReturn.IsDefeatLanding(new(-260, -7560, -9)));
        Assert.False(W101LiveBattleReturn.IsDefeatLanding(new(440, -7048, -44)));
    }

    [Fact]
    public void DefeatRouteResumesAtTheFreshRampCheckpoint()
    {
        Assert.Equal(1, W101LiveBattleReturn.DefeatRouteLeg(new(-260, -7560, 0)));
        Assert.Equal(3, W101LiveBattleReturn.DefeatRouteLeg(new(63.73269, -7226.81299, 0)));
        Assert.Null(W101LiveBattleReturn.DefeatRouteLeg(new(105, -7226.81299, 0)));
        Assert.Null(W101LiveBattleReturn.DefeatRouteLeg(new(63.73269, -7226.81299, 75)));
    }

    [Fact]
    public async Task ReadsRecordedFleeConfirmationAndRejectsThePlanningHand()
    {
        var path = Environment.GetEnvironmentVariable("MAELSTROM_FLEE_MODAL_REPLAY");
        if (string.IsNullOrWhiteSpace(path)) return;
        var planning = Environment.GetEnvironmentVariable("MAELSTROM_TWO_FACES_SMALL_REPLAY")!;
        var ocr = new PetDanceMenuOcr();
        using var cancel = new CancellationTokenSource(TimeSpan.FromSeconds(15));
        using var modal = new Bitmap(path);
        var bounds = await W101LiveBattleResult.FleeConfirmationAsync(modal, ocr, cancel.Token);
        Assert.NotNull(bounds);
        Assert.InRange(bounds.Value.Left, 626, 659);
        Assert.InRange(bounds.Value.Top, 477, 509);
        using var hand = new Bitmap(Path.Combine(planning, "paired.png"));
        Assert.Null(await W101LiveBattleResult.FleeConfirmationAsync(hand, ocr, cancel.Token));
        var tree = JsonSerializer.Deserialize<W101UiTreeResult>(
            File.ReadAllText(Path.Combine(Path.GetDirectoryName(path)!, "ui-result.json")), WizwalkerOperation.Json)!;
        const string owner = "1688849862594384";
        Assert.True(W101LiveBattleReading.CanConfirmFleeFor(tree.CombatContext!, owner, tree.CombatContext!.DuelCandidates!.DuelId));
        Assert.False(W101LiveBattleReading.CanConfirmFleeFor(tree.CombatContext!, owner, "987"));
        Assert.False(W101LiveBattleReading.CanConfirmFleeFor(tree.CombatContext!, "10", null));
    }

    [Fact]
    public void MeasuredInteriorStartAdmitsAlongLanePulseOnly()
    {
        var start = new W101PosePoint(13.6763, 565.3303, .2036);
        Assert.Equal(220, W101LiveBattleInterior.ForwardMilliseconds(start, 3.151628));
        Assert.Equal(0, W101LiveBattleInterior.ForwardMilliseconds(start, 0));
        Assert.Equal(0, W101LiveBattleInterior.ForwardMilliseconds(start with { X = 90 }, 3.151628));
        Assert.Equal(0, W101LiveBattleInterior.ForwardMilliseconds(start with { Y = 2900 }, 3.151628));
    }

    [Fact]
    public void MinigameArrivalAdmitsTheMeasuredPromptOnTheWorldGateApproach()
    {
        var prompt = new W101PosePoint(18.39745, -1870.82935, -227.89850);
        Assert.True(W101LiveBattleReturn.IsNearMinigameApproach(prompt));
        Assert.False(W101LiveBattleReturn.IsNearMinigameApproach(prompt with { X = 90 }));
        Assert.False(W101LiveBattleReturn.IsNearMinigameApproach(prompt with { Y = -1950 }));
        Assert.False(W101LiveBattleReturn.IsNearMinigameApproach(prompt with { Z = -250 }));
        var outbound = W101LiveBattleReturn.OutboundSigilConnector(prompt);
        Assert.NotNull(outbound);
        Assert.Equal(prompt, outbound[0]);
        Assert.InRange(outbound[1].Y, -1817, -1816);
        Assert.Null(W101LiveBattleReturn.OutboundSigilConnector(prompt with { X = 90 }));
    }

    [Fact]
    public void StaleMinigamePictureNeedsAnIndependentForegroundMenuRead()
    {
        var path = Environment.GetEnvironmentVariable("MAELSTROM_STALE_IDLE_REPLAY");
        if (string.IsNullOrWhiteSpace(path)) return;
        using var report = JsonDocument.Parse(File.ReadAllText(path));
        var options = report.RootElement.GetProperty("events").EnumerateArray()
            .Where(e => e.GetProperty("kind").GetString() == "observation")
            .Select(e => e.GetProperty("sample").Deserialize<W101ModuleObservation>()!).Skip(1).First();
        Assert.Equal("OutsideCandidate", options.Recognition.Scene);
        Assert.Equal("MenuObserved", W101IdleCycleOperation.ForegroundRecoveryScene(options));
        Assert.Null(W101IdleCycleOperation.ForegroundRecoveryScene(options with
        {
            Sample = options.Sample with { Reading = options.Sample.Reading with { Loading = true } }
        }));
    }

    [Fact]
    public async Task ReadsTheRecordedBorderlessIdleBannerAtTheMinigameSigil()
    {
        var path = Environment.GetEnvironmentVariable("MAELSTROM_BORDERLESS_IDLE_REPLAY");
        if (string.IsNullOrWhiteSpace(path)) return;
        using var bitmap = new Bitmap(path);
        var frame = new ModuleVisualFrame(new string('a', 64), 100, bitmap.Size, new("wizard", "borderless", "replay"), "local-windows-ocr");
        using var cancel = new CancellationTokenSource(TimeSpan.FromSeconds(15));
        var result = await W101MenuRecognition.ReadNativeIdleBannerAsync(bitmap, frame, cancel.Token);
        Assert.Equal("NativeIdle", result.Scene);
    }

    [Fact]
    public void ReadsDiscardOnlyFromTheRecordedPlanningCue()
    {
        var path = Environment.GetEnvironmentVariable("MAELSTROM_TWO_FACES_DISCARD_REPLAY");
        if (string.IsNullOrWhiteSpace(path)) return;
        var targeting = Environment.GetEnvironmentVariable("MAELSTROM_TWO_FACES_TARGET_REPLAY")!;
        using var planning = new Bitmap(path);
        var hand = W101CombatHandPlacement.Read(planning);
        Assert.Equal("aligned", hand.State);
        Assert.True(W101LiveBattleReading.VisibleDiscardCue(planning, new(0, 38, 1282, 721), hand.Cards.First().Bounds));
        using var targetMode = new Bitmap(Path.Combine(targeting, "replay-39350.jpg"));
        Assert.False(W101LiveBattleReading.VisibleDiscardCue(targetMode, new(0, 20, 1280, 670), new(577, 321, 42, 66)));
    }

    [Fact]
    public void VisitUsesTheSameTargetBindingAsItsControlScope()
    {
        var target = new WizwalkerTarget(12, 34, 56, "WizardGraphicalClient", "inert", new string('a', 64));
        var request = new OperationRequest("visit", W101LiveBattleVisit.Id, "test", 15, true,
            ModuleOwnedInput.TargetId(target.Window), new Dictionary<string, string>());
        Assert.True(W101CombatInput.MatchesOwnerTarget(request, target));
        Assert.False(W101CombatInput.MatchesOwnerTarget(request, target with { StartedUtcTicks = 57 }));
        Assert.False(W101CombatInput.MatchesOwnerTarget(request with { Operation = "test.other" }, target));
    }

    [Fact]
    public void LiveReceiptCanWriteASnapshotWithoutPlannerInput()
    {
        var snapshot = new W101CombatSnapshot("receipt", W101QuestConversationTests.Target, "70", 4, "test-client", 50,
            W101CombatPhase.Planning, [], CleanupConfirmed: true, PlayerSubjectId: "17");
        using var recorded = JsonDocument.Parse(JsonSerializer.SerializeToUtf8Bytes(W101LiveBattleVisit.ReceiptSnapshot(snapshot)));
        Assert.Equal(JsonValueKind.Null, recorded.RootElement.GetProperty("PlannerInput").ValueKind);
        Assert.Equal(4, recorded.RootElement.GetProperty("Round").GetInt32());
    }

    [Fact]
    public void ReplaysSmallWindowPlanningCueAndPassFromTheLiveCapture()
    {
        var directory = Environment.GetEnvironmentVariable("MAELSTROM_TWO_FACES_SMALL_REPLAY");
        if (string.IsNullOrWhiteSpace(directory)) return;
        using var image = new Bitmap(Path.Combine(directory, "paired.png"));
        var hand = W101CombatHandPlacement.Read(image);
        Assert.Equal("aligned", hand.State);
        Assert.Equal(7, hand.ExpectedCards);
        Assert.NotNull(hand.Pass);
        Assert.InRange(hand.Pass.Value.Left, 480, 510);
        var tree = JsonSerializer.Deserialize<W101UiTreeResult>(File.ReadAllText(Path.Combine(directory, "ui-result.json")), WizwalkerOperation.Json)!;
        var target = new WizwalkerTarget(12, 34, 56, "WizardGraphicalClient", "inert", new string('a', 64));
        var planning = W101LiveBattleReading.BindPlanning(target, "capture", "1688849862594384", tree.CombatContext!,
            hand, image.Size, new Rectangle(Point.Empty, image.Size), tree.StatesObservedUtcTicks, tree.StatesObservedUtcTicks);
        Assert.NotNull(planning);
        Assert.Contains(planning.Controls, control => control.Role == W101CombatControlRole.Pass);
        Assert.NotNull(W101LiveBattlePlanning.Plan(planning with { CleanupConfirmed = true }, tree.CombatContext!));
    }

    [Fact]
    public void ReplaysWhiteHoveredPassFromTheLiveCapture()
    {
        var path = Environment.GetEnvironmentVariable("MAELSTROM_HOVERED_BATTLE_REPLAY");
        if (string.IsNullOrWhiteSpace(path)) return;
        using var image = new Bitmap(path);
        var hand = W101CombatHandPlacement.Read(image);
        Assert.NotNull(hand.Pass);
        Assert.InRange(hand.Pass.Value.Left, 480, 510);
    }

    public void Dispose() { if (Directory.Exists(_root)) Directory.Delete(_root, recursive: true); }
}
