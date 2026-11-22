using System.Text.Json;
using ProjectMaelstrom.Utilities;

namespace ProjectMaelstrom.Tests;

public sealed class WizwalkerCombatReadOperationTests : IDisposable
{
    private readonly string _root = Path.Combine(Path.GetTempPath(), "maelstrom-wizwalker-combat-" + Guid.NewGuid().ToString("N"));
    private string Locks => Path.Combine(_root, "locks");
    private readonly WizwalkerLaunch _launch;
    private readonly WizwalkerTarget _target;

    public WizwalkerCombatReadOperationTests()
    {
        Directory.CreateDirectory(_root);
        string FileAt(string name) { var path = Path.Combine(_root, name); File.WriteAllText(path, "inert fixture"); return path; }
        _launch = new(FileAt("python.exe"), FileAt("worker.py"), _root);
        var image = FileAt("WizardGraphicalClient.exe");
        _target = new(42, 123, 100, "WizardGraphicalClient", image, GameExperiments.Digest(image));
    }

    private static readonly WizwalkerHandCard SampleCard = new("Fireblade", "Charm", 1, 2, 100, false, false);
    private static readonly WizwalkerCombatMember SampleMember = new("Wizard", true, false, false, false, false, false,
        3, 4, 1, 0, 100, 100, 50, 50, 10);

    private WizwalkerCombatReadResult NotInBattle(WizwalkerRequest request) => new(1, request.RunId, request.Operation,
        request.SourceSha256, request.Target, "observed", "combat-state-observed", null, false, null, null, null, DateTime.UtcNow.Ticks, 1, true);
    private WizwalkerCombatReadResult InBattle(WizwalkerRequest request) => new(1, request.RunId, request.Operation,
        request.SourceSha256, request.Target, "observed", "combat-state-observed", null, true, 1, [SampleCard], [SampleMember],
        DateTime.UtcNow.Ticks, 1, true);

    private WizwalkerCombatReadRuntime Runtime(Func<WizwalkerRequest, WizwalkerCombatReadResult>? result = null) => new(_ => true,
        (_, request, context, _) =>
        {
            Assert.True(context.Input!.CanDispatch);
            Assert.Same(context.Input, GameInputLease.Current);
            Assert.Throws<InvalidOperationException>(() => GameInputLease.Acquire("competitor", Locks));
            return Task.FromResult((result ?? NotInBattle)(request));
        });

    [Fact]
    public async Task DefaultOffRejectsWithoutSchedulingOrCallingWorker()
    {
        await using var scheduler = new OperationScheduler(_root, Locks);
        Assert.Throws<InvalidOperationException>(() => WizwalkerCombatReadOperation.Submit(scheduler, new(_target), _launch, Runtime()));
        Assert.Empty(OperationScheduler.History(_root));
        Assert.False(File.Exists(Path.Combine(Locks, "game-input.lock")));
    }

    [Fact]
    public async Task ProductionAdmissionRejectsUnreviewedWorkerBeforeTargetOrProcessAccess()
    {
        await using var scheduler = new OperationScheduler(_root, Locks);
        var error = Assert.Throws<InvalidOperationException>(() => WizwalkerCombatReadOperation.Submit(scheduler, new(_target, true), _launch));
        Assert.Contains("reviewed client adapter changed", error.Message);
        Assert.Empty(OperationScheduler.History(_root));
    }

    [Fact]
    public async Task NotInBattleCompletesWithNoHandOrMembersAndReleases()
    {
        await using var scheduler = new OperationScheduler(_root, Locks);
        var ticket = WizwalkerCombatReadOperation.Submit(scheduler, new(_target, true), _launch, Runtime());
        var receipt = await ticket.Completion.WaitAsync(TimeSpan.FromSeconds(4));
        Assert.Equal(OperationState.Completed, receipt.State);
        Assert.True(ticket.Request.WritesGame); Assert.False(ticket.Request.DelegatedInput);
        Assert.Equal(2, receipt.Artifacts.Length);
        Assert.All(receipt.Artifacts, path => Assert.True(File.Exists(path)));
        Assert.Contains("not in battle", receipt.Message);
        using var next = GameInputLease.Acquire("next", Locks);
        Assert.True(next.CanDispatch);
    }

    [Fact]
    public async Task InBattleReportsHandAndMemberCountsAndReleases()
    {
        await using var scheduler = new OperationScheduler(_root, Locks);
        var ticket = WizwalkerCombatReadOperation.Submit(scheduler, new(_target, true), _launch, Runtime(InBattle));
        var receipt = await ticket.Completion.WaitAsync(TimeSpan.FromSeconds(4));
        Assert.Equal(OperationState.Completed, receipt.State);
        Assert.Contains("in battle, round 1", receipt.Message);
        Assert.Contains("1 hand card(s)", receipt.Message);
        Assert.Contains("1 member(s)", receipt.Message);
        var result = JsonSerializer.Deserialize<WizwalkerCombatReadResult>(File.ReadAllText(receipt.Artifacts[1]));
        Assert.Equal("Fireblade", result!.Hand![0].Name);
        Assert.Equal("Wizard", result.Members![0].Name);
        using var next = GameInputLease.Acquire("next", Locks);
        Assert.True(next.CanDispatch);
    }

    [Fact]
    public async Task InBattleWithoutHandOrMembersNeverCompletes()
    {
        await using var scheduler = new OperationScheduler(_root, Locks);
        var runtime = Runtime(request => InBattle(request) with { Hand = null });
        var receipt = await WizwalkerCombatReadOperation.Submit(scheduler, new(_target, true), _launch, runtime).Completion;
        Assert.Equal(OperationState.Failed, receipt.State);
    }

    [Fact]
    public async Task AnotherControllerPreventsConnection()
    {
        using var owner = GameInputLease.Acquire("other", Locks);
        await using var scheduler = new OperationScheduler(_root, Locks);
        int called = 0;
        var runtime = new WizwalkerCombatReadRuntime(_ => true, (_, request, _, _) => { called++; return Task.FromResult(NotInBattle(request)); });
        var ticket = WizwalkerCombatReadOperation.Submit(scheduler, new(_target, true), _launch, runtime);
        Assert.Equal(OperationState.Failed, (await ticket.Completion).State);
        Assert.Equal(0, called);
    }

    [Fact]
    public async Task MissingDependencyExplainsRepairWithoutBlockingTheNextOwner()
    {
        await using var scheduler = new OperationScheduler(_root, Locks);
        var runtime = Runtime(request => NotInBattle(request) with { Status = "unavailable", Code = "dependency-unavailable", InBattle = null });
        var receipt = await WizwalkerCombatReadOperation.Submit(scheduler, new(_target, true), _launch, runtime).Completion;
        Assert.Equal(OperationState.Failed, receipt.State);
        Assert.Contains("dependencies", receipt.Message);
        Assert.Contains("No client was opened", receipt.Message);
        using var next = GameInputLease.Acquire("next", Locks);
        Assert.True(next.CanDispatch);
    }

    [Theory]
    [InlineData("stale")]
    [InlineData("future")]
    [InlineData("unknown")]
    [InlineData("unavailable")]
    public async Task InvalidObservationNeverBecomesSuccess(string kind)
    {
        await using var scheduler = new OperationScheduler(_root, Locks);
        var runtime = Runtime(request => kind switch
        {
            "stale" => NotInBattle(request) with { ObservedUtcTicks = DateTime.UtcNow.AddMinutes(-1).Ticks },
            "future" => NotInBattle(request) with { ObservedUtcTicks = DateTime.UtcNow.AddMinutes(1).Ticks },
            "unknown" => NotInBattle(request) with { InBattle = null },
            _ => NotInBattle(request) with { Status = "unavailable", InBattle = null }
        });
        Assert.Equal(OperationState.Failed, (await WizwalkerCombatReadOperation.Submit(scheduler, new(_target, true), _launch, runtime).Completion).State);
        using var next = GameInputLease.Acquire("next", Locks); Assert.True(next.CanDispatch);
    }

    [Fact]
    public async Task FailedObservationMessageIncludesTheWorkersErrorType()
    {
        await using var scheduler = new OperationScheduler(_root, Locks);
        var runtime = Runtime(request => NotInBattle(request) with { Status = "unavailable", InBattle = null, ErrorType = "HookNotActive" });
        var receipt = await WizwalkerCombatReadOperation.Submit(scheduler, new(_target, true), _launch, runtime).Completion;
        Assert.Equal(OperationState.Failed, receipt.State);
        Assert.Contains("(HookNotActive)", receipt.Message);
    }

    [Theory]
    [InlineData("cleanup")]
    [InlineData("run")]
    [InlineData("target")]
    [InlineData("method")]
    [InlineData("source")]
    [InlineData("protocol")]
    public async Task UnconfirmedDisconnectOrProvenanceBlocksNextOwner(string kind)
    {
        await using var scheduler = new OperationScheduler(_root, Locks);
        var runtime = Runtime(request => kind switch
        {
            "cleanup" => NotInBattle(request) with { CleanupConfirmed = false },
            "run" => NotInBattle(request) with { RunId = Guid.NewGuid().ToString("N") },
            "target" => NotInBattle(request) with { Target = _target with { StartedUtcTicks = 101 } },
            "method" => NotInBattle(request) with { Operation = "teleport" },
            "source" => NotInBattle(request) with { SourceSha256 = new string('0', 64) },
            _ => NotInBattle(request) with { Status = "unexpected" }
        });
        var receipt = await WizwalkerCombatReadOperation.Submit(scheduler, new(_target, true), _launch, runtime).Completion;
        Assert.Equal(OperationState.CleanupFailed, receipt.State);
        Assert.Throws<InvalidOperationException>(() => GameInputLease.Acquire("next", Locks));
    }

    [Fact]
    public async Task WorkerExceptionIsNotAConfirmedDisconnect()
    {
        await using var scheduler = new OperationScheduler(_root, Locks);
        var runtime = new WizwalkerCombatReadRuntime(_ => true, (_, _, _, _) => throw new IOException("worker failed"));
        Assert.Equal(OperationState.CleanupFailed, (await WizwalkerCombatReadOperation.Submit(scheduler, new(_target, true), _launch, runtime).Completion).State);
        Assert.Throws<InvalidOperationException>(() => GameInputLease.Acquire("next", Locks));
    }

    public void Dispose()
    {
        // Windows can briefly retain directory handles after a confirmed child exit.
        for (var attempt = 0; Directory.Exists(_root); attempt++)
        {
            try { Directory.Delete(_root, true); return; }
            catch (IOException) when (attempt < 20) { Thread.Sleep(50); }
        }
    }
}
