using System.Text.Json;
using ProjectMaelstrom.Utilities;

namespace ProjectMaelstrom.Tests;

public sealed class W101CombatBattleOperationTests : IDisposable
{
    private readonly string _root = Path.Combine(Path.GetTempPath(), "combat-battle-" + Guid.NewGuid().ToString("N"));
    private string Locks => Path.Combine(_root, "locks");
    private readonly WizwalkerTarget _target;
    private readonly long _utc = new DateTime(2026, 11, 11, 12, 0, 0, DateTimeKind.Utc).Ticks;
    private double _time = 1000;
    private uint _activity = 12;
    private readonly List<W101CombatDispatch> _sent = [];
    private readonly List<W101CombatSnapshot> _read = [];
    private readonly List<OperationContext> _contexts = [];
    private readonly List<int> _plannedRounds = [];

    public W101CombatBattleOperationTests()
    {
        Directory.CreateDirectory(_root);
        var image = Path.Combine(_root, "WizardGraphicalClient.exe");
        File.WriteAllText(image, "inert test identity");
        _target = new(123, 42, 100, "WizardGraphicalClient", image, GameExperiments.Digest(image));
    }

    private W101CombatTurnRuntime Runtime((W101CombatPhase Phase, int Round)[] states,
        Func<W101CombatSnapshot, int, W101CombatSnapshot>? alter = null,
        Func<W101CombatDispatch, RoutineReceipt>? dispatch = null,
        bool observeActions = true,
        Func<W101CombatSnapshot, W101CombatTurnPlan?>? plan = null)
    {
        var observedDispatches = 0;
        return new(_ => true, () => _activity, (_, _) => true,
            (context, _, _, _) =>
            {
                Assert.Same(context.Input, GameInputLease.Current);
                Assert.Throws<InvalidOperationException>(() => GameInputLease.Acquire("competitor", Locks));
                if (_contexts.Count > 0) Assert.Same(_contexts[0].Input, context.Input);
                _contexts.Add(context);
                var index = _read.Count;
                _time += 150;
                var state = states[Math.Min(index, states.Length - 1)];
                var snapshot = new W101CombatSnapshot("snapshot-" + index, _target, "encounter-1", state.Round,
                    "1280x720.client", _utc + (long)(_time * TimeSpan.TicksPerMillisecond), state.Phase,
                    [new("pass-" + index, "pass", W101CombatControlRole.Pass, new(.5f, .8f, .1f, .1f), true),
                     new("card-" + index, "spell-round-" + state.Round, W101CombatControlRole.Card, new(.1f, .7f, .1f, .2f), true),
                     new("wizard-" + index, "wizard-1", W101CombatControlRole.Self, new(.25f, .4f, .1f, .1f), true, Alive: true)],
                    CleanupConfirmed: true, PlayerSubjectId: "wizard-1");
                if (observeActions && observedDispatches < _sent.Count &&
                    state.Phase is W101CombatPhase.Resolving or W101CombatPhase.Planning or W101CombatPhase.Victory)
                {
                    var action = _sent[^1];
                    observedDispatches = _sent.Count;
                    snapshot = snapshot with
                    {
                        ActionObserved = new(_plannedRounds[^1], "wizard-1",
                        action.ActionId == W101CombatTurnOperation.Pass ? W101CombatActionOutcome.PassConfirmed : W101CombatActionOutcome.SpellCast,
                        action.Control.SubjectId, null, snapshot.ObservedUtcTicks)
                    };
                }
                if (alter is not null) snapshot = alter(snapshot, index);
                _read.Add(snapshot);
                return Task.FromResult(snapshot);
            },
            (snapshot, _) =>
            {
                _plannedRounds.Add(snapshot.Round!.Value);
                if (plan is not null) return Task.FromResult(plan(snapshot));
                return Task.FromResult<W101CombatTurnPlan?>(new(snapshot.Id,
                    snapshot.Round == 1 ? W101CombatPlanKind.Pass : W101CombatPlanKind.Card,
                    snapshot.Round == 1 ? "pass" : "spell-round-" + snapshot.Round));
            },
            (action, context, gate, _) =>
            {
                Assert.Same(context.Input, GameInputLease.Current);
                Assert.True(gate());
                _sent.Add(action); _time += 40;
                return Task.FromResult(dispatch?.Invoke(action) ?? new(action.ProposalId, action.ActionId, _time, true, true));
            }, () => _time, () => _utc + (long)(_time * TimeSpan.TicksPerMillisecond),
            (delay, token) => { token.ThrowIfCancellationRequested(); _time += delay; return Task.CompletedTask; });
    }

    private static (W101CombatPhase, int)[] TwoTurns =>
        [(W101CombatPhase.Planning, 1), (W101CombatPhase.Planning, 1), (W101CombatPhase.Planning, 2),
         (W101CombatPhase.Planning, 2), (W101CombatPhase.Planning, 2), (W101CombatPhase.Victory, 2)];

    private async Task<OperationReceipt> Run(W101CombatTurnRuntime runtime, W101CombatBattleLimits? limits = null,
        Func<W101CombatSnapshot, bool>? scope = null, CancellationToken cancellation = default,
        IReadOnlyDictionary<string, string>? pins = null, W101CombatBattleRecovery? recovery = null)
    {
        await using var scheduler = new OperationScheduler(_root, Locks);
        var prepared = W101CombatBattleOperation.Prepare(_target, true, runtime,
            limits ?? new(MaximumReads: 18, TurnLimits: new(MaximumReads: 9)), pins, scope, recovery);
        return await scheduler.Submit(prepared.Request, async (context, token) =>
        {
            using var linked = CancellationTokenSource.CreateLinkedTokenSource(token, cancellation);
            return await prepared.Execute(context, linked.Token);
        }).Completion;
    }

    private static JsonElement Report(OperationReceipt receipt)
    {
        using var document = JsonDocument.Parse(File.ReadAllText(Assert.Single(receipt.Artifacts)));
        return document.RootElement.Clone();
    }

    private W101CombatBattleRecovery Recovery(Func<int, (bool? InCombat, string Wizard)> scene, Action idle,
        bool proveIdle = true, int maximumReads = 10)
    {
        bool entered = false;
        int index = 0;
        return new((context, _) =>
        {
            Assert.Same(_contexts[0].Input, context.Input);
            Assert.Same(context.Input, GameInputLease.Current);
            var (inCombat, wizard) = scene(index++);
            _time += 100;
            return Task.FromResult<W101CombatRecoveryReading?>(new(wizard, new(context.Request.Target,
                new(_utc + (long)(_time * TimeSpan.TicksPerMillisecond), DateTimeKind.Utc), new()
                {
                    Focused = true,
                    InputOwned = true,
                    TargetVerified = true,
                    ObservationFresh = true,
                    ReleaseVerified = true,
                    Loading = false,
                    InCombat = inCombat,
                    Settled = true,
                    Area = W101SafeHarborArea.VerifiedSafe,
                    PatrolClear = true
                }, NativeIdleVerified: proveIdle && entered)));
        }, (_, _, _, _) => throw new InvalidOperationException("Unexpected recovery maneuver."),
        (context, gate, _) =>
        {
            Assert.Same(_contexts[0].Input, context.Input);
            Assert.True(gate());
            entered = true;
            idle();
            return Task.FromResult(new OperationOutcome(OperationState.Completed, "idle-dispatch-released", []));
        }, MaximumReads: maximumReads);
    }

    [Theory]
    [InlineData(true)]
    [InlineData(false)]
    public async Task TurnBudgetExhaustionKeepsWatchingUntilTerminalAndVerifiedIdle(bool defeated)
    {
        var terminal = defeated ? W101CombatPhase.Defeat : W101CombatPhase.Victory;
        int idleActions = 0;
        var recovery = Recovery(i => (i < 2, "wizard-1"), () => idleActions++);
        var runtime = Runtime([(W101CombatPhase.Planning, 1), (W101CombatPhase.Planning, 1),
            (W101CombatPhase.Planning, 2), (W101CombatPhase.Loading, 2), (W101CombatPhase.Unknown, 2), (terminal, 2)]);
        var receipt = await Run(runtime, new(MaximumTurns: 1), recovery: recovery);
        Assert.Equal(terminal == W101CombatPhase.Defeat ? OperationState.Failed : OperationState.Unknown, receipt.State);
        Assert.Single(_sent);
        Assert.Equal(6, _read.Count);
        Assert.Equal(1, idleActions);
        var report = Report(receipt);
        Assert.Equal((int)terminal, report.GetProperty("terminalOutcome").GetInt32());
        Assert.True(report.GetProperty("nativeIdleVerified").GetBoolean());
        Assert.False(report.GetProperty("handoffRequired").GetBoolean());
        Assert.False(report.GetProperty("battleVerified").GetBoolean());
    }

    [Fact]
    public async Task StaleOrForeignTerminalNeverPermitsRecovery()
    {
        var runtime = Runtime([(W101CombatPhase.Planning, 1), (W101CombatPhase.Planning, 1),
            (W101CombatPhase.Planning, 2), (W101CombatPhase.Defeat, 2), (W101CombatPhase.Defeat, 2)],
            (reading, index) => index switch
            {
                3 => reading with { ObservedUtcTicks = _read[2].ObservedUtcTicks },
                4 => reading with { EncounterId = "encounter-other" },
                _ => reading
            });
        var receipt = await Run(runtime, new(MaximumTurns: 1), recovery: Recovery(
            _ => throw new InvalidOperationException("Recovery must not observe a different fight."),
            () => throw new InvalidOperationException("No Idle action is allowed.")));
        Assert.Equal(OperationState.Interrupted, receipt.State);
        Assert.Equal("combat-finalization-context-changed", receipt.Message);
        Assert.Single(_sent);
        Assert.True(Report(receipt).GetProperty("handoffRequired").GetBoolean());
    }

    [Fact]
    public async Task VerifiedVictoryAndAnIdleClickStillRequireObservedIdle()
    {
        int idleActions = 0;
        var receipt = await Run(Runtime(TwoTurns), recovery: Recovery(_ => (false, "wizard-1"), () => idleActions++, proveIdle: false));
        Assert.Equal(OperationState.Interrupted, receipt.State);
        Assert.Equal("combat-idle-unverified", receipt.Message);
        Assert.Equal(1, idleActions);
        var report = Report(receipt);
        Assert.True(report.GetProperty("battleVerified").GetBoolean());
        Assert.False(report.GetProperty("nativeIdleVerified").GetBoolean());
        Assert.True(report.GetProperty("handoffRequired").GetBoolean());
    }

    [Fact]
    public async Task UserTakeoverDuringTerminalWatchLeavesRecoveryToTheUser()
    {
        var runtime = Runtime([(W101CombatPhase.Planning, 1), (W101CombatPhase.Planning, 1),
            (W101CombatPhase.Planning, 2), (W101CombatPhase.Defeat, 2)], (reading, index) =>
        {
            if (index == 3) _activity++;
            return reading;
        });
        var receipt = await Run(runtime, new(MaximumTurns: 1), recovery: Recovery(
            _ => throw new InvalidOperationException("Recovery must honor user takeover."),
            () => throw new InvalidOperationException("No Idle action is allowed.")));
        Assert.Equal(OperationState.Interrupted, receipt.State);
        Assert.Equal("combat-finalization-owner-changed", receipt.Message);
        Assert.Single(_sent);
        Assert.True(Report(receipt).GetProperty("handoffRequired").GetBoolean());
    }

    [Fact]
    public async Task FinalizationWaitsForReadinessWithoutLosingTheOwner()
    {
        double blockedUntil = 0;
        int rejectedChecks = 0;
        int idleActions = 0;
        var runtime = Runtime([(W101CombatPhase.Planning, 1), (W101CombatPhase.Planning, 1),
            (W101CombatPhase.Planning, 2), (W101CombatPhase.Unknown, 2), (W101CombatPhase.Victory, 2)], (reading, index) =>
        {
            if (index == 3) blockedUntil = _time + 600;
            return reading;
        }) with
        {
            Ready = (_, _) =>
            {
                if (_time >= blockedUntil) return true;
                rejectedChecks++;
                return false;
            }
        };
        var receipt = await Run(runtime, new(MaximumTurns: 1), recovery: Recovery(_ => (false, "wizard-1"), () => idleActions++));
        Assert.True(rejectedChecks >= 2);
        Assert.Single(_sent);
        Assert.Equal(5, _read.Count);
        Assert.Equal(1, idleActions);
        Assert.True(Report(receipt).GetProperty("nativeIdleVerified").GetBoolean());
    }

    [Fact]
    public async Task UnresolvedCombatHandsOffAndNeverTriesIdle()
    {
        int recoveryReads = 0;
        var receipt = await Run(Runtime([(W101CombatPhase.Planning, 1), (W101CombatPhase.Planning, 1),
            (W101CombatPhase.Planning, 2), (W101CombatPhase.Unknown, 2)]), new(MaximumTurns: 1),
            recovery: Recovery(_ => { recoveryReads++; return (null, "wizard-1"); }, () => throw new InvalidOperationException(), maximumReads: 4));
        Assert.Equal(OperationState.Interrupted, receipt.State);
        Assert.Equal("combat-terminal-unverified", receipt.Message);
        Assert.Equal(0, recoveryReads);
        Assert.Single(_sent);
        Assert.True(Report(receipt).GetProperty("handoffRequired").GetBoolean());
    }

    [Fact]
    public async Task BattleJoinsDuringAPlayersSubmissionAndConfirmsOnlyItsOwnTurn()
    {
        var runtime = Runtime([(W101CombatPhase.Targeting, 17), (W101CombatPhase.Submitted, 17),
            (W101CombatPhase.Resolving, 17), (W101CombatPhase.Planning, 18),
            (W101CombatPhase.Planning, 18), (W101CombatPhase.Victory, 18)]);
        var receipt = await Run(runtime);
        Assert.Equal(OperationState.Completed, receipt.State);
        Assert.Equal(new[] { 18, 18 }, _plannedRounds);
        Assert.Equal("snapshot-4", Assert.Single(_sent).SnapshotId);
    }

    [Fact]
    public async Task TwoFreshTurnsUseOneLeaseDistinctEvidenceAndAnExplicitVictory()
    {
        var receipt = await Run(Runtime(TwoTurns));
        Assert.Equal(OperationState.Completed, receipt.State);
        Assert.Equal(new[] { 1, 1, 2, 2 }, _plannedRounds);
        Assert.Equal(new[] { W101CombatTurnOperation.Pass, W101CombatTurnOperation.SelectCard }, _sent.Select(a => a.ActionId));
        Assert.NotEqual(_sent[0].ProposalId, _sent[1].ProposalId);
        Assert.Equal("spell-round-2", _sent[1].Control.SubjectId);
        Assert.Equal(2, _contexts.Select(c => c.Request.Id).Distinct().Count());
        Assert.All(_contexts, context => Assert.NotEqual(receipt.Request.Id, context.Request.Id));
        Assert.All(_contexts, context => Assert.Equal(receipt.Request.Operation, context.Request.Operation));
        Assert.All(_contexts, context => Assert.Same(_contexts[0].Request.Pins, context.Request.Pins));
        Assert.Equal(new[] { "turn-001", "turn-002" }, _contexts.Select(c => Path.GetFileName(c.Directory)).Distinct());
        Assert.Single(Directory.GetDirectories(Path.Combine(_root, "operations")));
        var report = Report(receipt);
        Assert.True(report.GetProperty("battleVerified").GetBoolean());
        Assert.True(report.GetProperty("victoryObserved").GetBoolean());
        Assert.Equal(2, report.GetProperty("verifiedActions").GetInt32());
        Assert.Equal(1, report.GetProperty("observedSpellCasts").GetInt32());
        Assert.False(report.GetProperty("questProgressVerified").GetBoolean());
        Assert.Equal(6, report.GetProperty("reads").GetInt32());
        Assert.Equal(2, report.GetProperty("turns").GetArrayLength());
        foreach (var turn in report.GetProperty("turns").EnumerateArray())
            Assert.True(File.Exists(Path.Combine(Path.GetDirectoryName(receipt.Artifacts[0])!, turn.GetProperty("Report").GetString()!)));
        using var next = GameInputLease.Acquire("next", Locks);
        Assert.True(next.CanDispatch);
    }

    [Fact]
    public async Task VictoryAloneDoesNotVerifyAnAutomatedBattle()
    {
        var runtime = Runtime([(W101CombatPhase.Planning, 1), (W101CombatPhase.Planning, 1),
            (W101CombatPhase.Victory, 1)], observeActions: false);
        var receipt = await Run(runtime);
        var report = Report(receipt);
        Assert.Equal(OperationState.Unknown, receipt.State);
        Assert.Single(_sent);
        Assert.True(report.GetProperty("victoryObserved").GetBoolean());
        Assert.False(report.GetProperty("battleVerified").GetBoolean());
        Assert.Equal(0, report.GetProperty("verifiedActions").GetInt32());
    }

    [Fact]
    public async Task VerifiedNextRoundIsNotBattleCompletion()
    {
        var receipt = await Run(Runtime(TwoTurns), new(MaximumTurns: 1));
        Assert.Equal(OperationState.Unknown, receipt.State);
        Assert.Equal("combat-battle-turn-budget-exceeded", receipt.Message);
        Assert.Single(_sent);
        Assert.False(Report(receipt).GetProperty("battleVerified").GetBoolean());
    }

    [Fact]
    public async Task FreshNextRoundContinuesWithoutCreditOrRetryForThePreviousAction()
    {
        var runtime = Runtime(TwoTurns, alter: (snapshot, index) => index == 2 ? snapshot with { ActionObserved = null } : snapshot);
        int idleActions = 0;
        var receipt = await Run(runtime, recovery: Recovery(_ => (false, "wizard-1"), () => idleActions++));
        var report = Report(receipt);

        Assert.Equal(OperationState.Unknown, receipt.State);
        Assert.Equal("combat-battle-victory-observed-action-unverified", receipt.Message);
        Assert.Equal(new[] { 1, 1, 2, 2 }, _plannedRounds);
        Assert.Equal(new[] { "pass", "spell-round-2" }, _sent.Select(action => action.Control.SubjectId));
        Assert.Equal(1, report.GetProperty("unattributedTurns").GetInt32());
        Assert.Equal(1, report.GetProperty("verifiedActions").GetInt32());
        Assert.True(report.GetProperty("victoryObserved").GetBoolean());
        Assert.False(report.GetProperty("battleVerified").GetBoolean());
        Assert.True(report.GetProperty("nativeIdleVerified").GetBoolean());
        Assert.Equal(1, idleActions);
    }

    [Fact]
    public async Task RoundClosesWhileTargetIsMissingAndBattleCanPlayNextHandUnderTheSameLease()
    {
        var runtime = Runtime([(W101CombatPhase.Planning, 1), (W101CombatPhase.Planning, 1),
            (W101CombatPhase.Targeting, 1), (W101CombatPhase.Targeting, 1), (W101CombatPhase.Resolving, 1),
            (W101CombatPhase.Targeting, 1), (W101CombatPhase.Planning, 2),
            (W101CombatPhase.Planning, 2), (W101CombatPhase.Planning, 2), (W101CombatPhase.Victory, 2)],
            plan: read => new(read.Id, W101CombatPlanKind.Card, "spell-round-" + read.Round, read.Round == 1 ? "intended-enemy" : null),
            alter: (read, index) => read with
            {
                SelectedCardSubjectId = read.Phase == W101CombatPhase.Targeting ? "spell-round-1" : null,
                Controls = [.. read.Controls, new("enemy-seat", index == 3 ? "different-enemy" : "intended-enemy",
                    W101CombatControlRole.Enemy, new(.7f, .4f, .1f, .1f), true, Alive: true)],
            });
        int idleActions = 0;
        var receipt = await Run(runtime, recovery: Recovery(_ => (false, "wizard-1"), () => idleActions++));
        var report = Report(receipt);
        Assert.Equal(OperationState.Unknown, receipt.State);
        Assert.Equal("combat-battle-victory-observed-action-unverified", receipt.Message);
        Assert.Equal(new[] { "spell-round-1", "spell-round-2" }, _sent.Select(action => action.Control.SubjectId));
        Assert.Equal(1, report.GetProperty("unattributedTurns").GetInt32());
        Assert.Equal(1, report.GetProperty("verifiedActions").GetInt32());
        Assert.True(report.GetProperty("victoryObserved").GetBoolean());
        Assert.True(report.GetProperty("nativeIdleVerified").GetBoolean());
        Assert.Equal(1, idleActions);
    }

    [Fact]
    public async Task RoundAdvanceWithoutTheLivingWizardCannotContinueAnUnattributedTurn()
    {
        var runtime = Runtime([(W101CombatPhase.Planning, 1), (W101CombatPhase.Planning, 1), (W101CombatPhase.Planning, 2)],
            alter: (snapshot, index) => index >= 2 ? snapshot with { PlayerSubjectId = null } : snapshot,
            observeActions: false);
        var receipt = await Run(runtime, new(MaximumReads: 6));

        Assert.Equal(OperationState.Unknown, receipt.State);
        Assert.Single(_sent);
        Assert.Equal(new[] { 1, 1 }, _plannedRounds);
        Assert.Equal(0, Report(receipt).GetProperty("unattributedTurns").GetInt32());
    }

    [Fact]
    public async Task TotalReadBudgetIncludesEveryTurnAndDoesNotRestart()
    {
        var receipt = await Run(Runtime(TwoTurns), new(MaximumReads: 4));
        Assert.Equal(OperationState.Unknown, receipt.State);
        Assert.Equal("combat-battle-read-budget-exceeded", receipt.Message);
        Assert.Equal(3, _read.Count);
        Assert.Single(_sent);
        Assert.Equal(1, Report(receipt).GetProperty("turns").GetArrayLength());
    }

    [Theory]
    [InlineData("encounter")]
    [InlineData("wizard")]
    [InlineData("geometry")]
    [InlineData("round")]
    [InlineData("replayed")]
    [InlineData("timestamp")]
    public async Task CrossTurnContextChangesCannotDispatchAnotherAction(string fault)
    {
        var receipt = await Run(Runtime(TwoTurns, alter: (snapshot, index) => index == 3 ? fault switch
        {
            "encounter" => snapshot with { EncounterId = "encounter-2" },
            "wizard" => snapshot with { PlayerSubjectId = "wizard-2" },
            "geometry" => snapshot with { GeometryId = "2560x1440.client" },
            "round" => snapshot with { Round = 3 },
            "replayed" => snapshot with { Id = "snapshot-2" },
            _ => snapshot with { ObservedUtcTicks = _read[2].ObservedUtcTicks }
        } : snapshot));
        Assert.Equal(OperationState.Unknown, receipt.State);
        Assert.Single(_sent);
        Assert.Equal(4, _read.Count);
        Assert.Contains(fault switch
        {
            "encounter" => "encounter-changed",
            "wizard" => "wizard-changed",
            "geometry" => "geometry-changed",
            "round" => "next-round-changed",
            "replayed" => "observation-replayed",
            _ => "observation-not-newer"
        }, receipt.Message);
        Assert.True(Report(receipt).GetProperty("cleanupConfirmed").GetBoolean());
    }

    [Fact]
    public async Task UserTakeoverBetweenTurnsCannotBecomeANewActivityBaseline()
    {
        var receipt = await Run(Runtime(TwoTurns), scope: snapshot =>
        {
            if (snapshot.Id == "snapshot-2") _activity++;
            return true;
        });
        Assert.Equal(OperationState.Unknown, receipt.State);
        Assert.Single(_sent);
        Assert.Equal(3, _read.Count);
        Assert.Contains("activity", receipt.Message);
    }

    [Fact]
    public async Task UnknownAfterInputPausesUntilFreshEvidenceWithoutRetryingTheTurn()
    {
        var receipt = await Run(Runtime([(W101CombatPhase.Planning, 1), (W101CombatPhase.Planning, 1),
            (W101CombatPhase.Unknown, 1), (W101CombatPhase.Victory, 1)]));
        Assert.Equal(OperationState.Completed, receipt.State);
        Assert.Equal("combat-battle-victory-observed", receipt.Message);
        Assert.Equal(4, _read.Count);
        Assert.Single(_sent);
        Assert.True(Report(receipt).GetProperty("cleanupConfirmed").GetBoolean());
    }

    [Fact]
    public async Task PersistentlyUnknownBattleUsesTheSharedReadBudgetAndNeverRetriesInput()
    {
        var receipt = await Run(Runtime([(W101CombatPhase.Planning, 1), (W101CombatPhase.Planning, 1),
            (W101CombatPhase.Unknown, 1)]), new(MaximumReads: 6));
        Assert.Equal(OperationState.Unknown, receipt.State);
        Assert.Equal(6, _read.Count);
        Assert.Single(_sent);
        Assert.False(Report(receipt).GetProperty("battleVerified").GetBoolean());
    }

    [Fact]
    public async Task DefeatIsARecordedFailureAndNeverRestartsTheEncounter()
    {
        var receipt = await Run(Runtime([(W101CombatPhase.Planning, 1), (W101CombatPhase.Planning, 1), (W101CombatPhase.Defeat, 1)]));
        Assert.Equal(OperationState.Failed, receipt.State);
        Assert.Equal("combat-battle-defeat-observed", receipt.Message);
        Assert.Single(_sent);
        Assert.False(Report(receipt).GetProperty("victoryObserved").GetBoolean());
    }

    [Fact]
    public async Task PreexistingVictoryDoesNotCountAsThisBattlesOutcome()
    {
        var receipt = await Run(Runtime([(W101CombatPhase.Victory, 1)]), new(MaximumReads: 3));
        Assert.Equal(OperationState.Failed, receipt.State);
        Assert.Empty(_sent);
        Assert.False(Report(receipt).GetProperty("battleVerified").GetBoolean());
    }

    [Fact]
    public async Task LoadingPausesButDisappearingControlsDoNotProveVictory()
    {
        var receipt = await Run(Runtime([(W101CombatPhase.Loading, 1), (W101CombatPhase.Planning, 1),
            (W101CombatPhase.Planning, 1), (W101CombatPhase.Resolving, 1)],
            alter: (snapshot, index) => index >= 3 ? snapshot with { Controls = [] } : snapshot), new(MaximumReads: 6));
        Assert.Equal(OperationState.Unknown, receipt.State);
        Assert.Equal(6, _read.Count);
        Assert.Single(_sent);
        Assert.False(Report(receipt).GetProperty("victoryObserved").GetBoolean());
    }

    [Fact]
    public async Task MissingInputReleaseBlocksTheWholeBattleAndNextOwner()
    {
        var receipt = await Run(Runtime(TwoTurns, dispatch: action => new(action.ProposalId, action.ActionId, _time, true, false)));
        Assert.Equal(OperationState.CleanupFailed, receipt.State);
        Assert.Single(_sent);
        Assert.Equal(2, _read.Count);
        Assert.False(Report(receipt).GetProperty("cleanupConfirmed").GetBoolean());
        Assert.Throws<InvalidOperationException>(() => GameInputLease.Acquire("next", Locks));
    }

    [Fact]
    public async Task UnconfirmedObserverDisconnectBlocksAllFurtherTurns()
    {
        var receipt = await Run(Runtime(TwoTurns, alter: (snapshot, index) => index == 3 ? snapshot with { CleanupConfirmed = false } : snapshot));
        Assert.Equal(OperationState.CleanupFailed, receipt.State);
        Assert.Single(_sent);
        Assert.Equal(4, _read.Count);
        Assert.False(Report(receipt).GetProperty("cleanupConfirmed").GetBoolean());
    }

    [Fact]
    public async Task CancellationAfterInputReturnsWithoutAnotherAction()
    {
        using var stop = new CancellationTokenSource();
        var receipt = await Run(Runtime(TwoTurns, dispatch: action =>
        {
            stop.Cancel();
            return new(action.ProposalId, action.ActionId, _time, true, true);
        }), cancellation: stop.Token);
        Assert.Equal(OperationState.Cancelled, receipt.State);
        Assert.Single(_sent);
        Assert.True(Report(receipt).GetProperty("cleanupConfirmed").GetBoolean());
        using var next = GameInputLease.Acquire("next", Locks);
        Assert.True(next.CanDispatch);
    }

    [Fact]
    public async Task OverallClockBudgetCannotResetAtEachTurn()
    {
        var receipt = await Run(Runtime(TwoTurns, alter: (snapshot, _) =>
        {
            _time += 80;
            return snapshot;
        }), new(TimeoutSeconds: 1));
        Assert.Equal(OperationState.TimedOut, receipt.State);
        Assert.Equal("combat-battle-deadline-exceeded", receipt.Message);
        Assert.False(Report(receipt).GetProperty("battleVerified").GetBoolean());
    }

    [Fact]
    public async Task EveryChildRetainsTheFrozenParentWorkerPins()
    {
        var worker = Path.Combine(_root, "worker.py");
        File.WriteAllText(worker, "# inert worker identity");
        var pins = new Dictionary<string, string> { [worker] = GameExperiments.Digest(worker) };
        await using var scheduler = new OperationScheduler(_root, Locks);
        var prepared = W101CombatBattleOperation.Prepare(_target, true, Runtime(TwoTurns), sourcePins: pins);
        pins.Clear();
        var receipt = await scheduler.Submit(prepared.Request, prepared.Execute).Completion;
        Assert.Equal(OperationState.Completed, receipt.State);
        Assert.All(_contexts, context =>
        {
            Assert.Equal(2, context.Request.Pins.Count);
            Assert.Equal(GameExperiments.Digest(worker), context.Request.Pins[worker]);
            Assert.Equal(_target.ImageSha256, context.Request.Pins[_target.ImagePath]);
            Assert.False(context.Request.DelegatedInput);
            Assert.True(context.Request.WritesGame);
            Assert.Equal(prepared.Request.Target, context.Request.Target);
        });
    }

    [Theory]
    [InlineData(0, 180, 256)]
    [InlineData(13, 180, 256)]
    [InlineData(6, 0, 256)]
    [InlineData(6, 601, 256)]
    [InlineData(6, 180, 1)]
    [InlineData(6, 180, 1025)]
    public void InvalidBattleBudgetsCannotPrepare(int turns, int seconds, int reads)
    {
        Assert.Throws<InvalidDataException>(() => W101CombatBattleOperation.Prepare(_target, true, Runtime(TwoTurns), new(turns, seconds, reads)));
        Assert.Empty(_read); Assert.Empty(_sent);
    }

    [Fact]
    public void DisabledByDefaultCannotPrepareAnyInput()
    {
        Assert.Throws<InvalidOperationException>(() => W101CombatBattleOperation.Prepare(_target, false, Runtime(TwoTurns)));
        Assert.Empty(_read); Assert.Empty(_sent);
    }

    [Fact]
    public async Task VerifiedDiscardCyclesIntoSameRoundAttackAndVictory()
    {
        var phases = new (W101CombatPhase, int)[]
        {
            (W101CombatPhase.Planning, 1),
            (W101CombatPhase.Planning, 1),
            (W101CombatPhase.Planning, 1),
            (W101CombatPhase.Planning, 1),
            (W101CombatPhase.Planning, 1),
            (W101CombatPhase.Victory, 1)
        };
        var runtime = Runtime(phases,
            alter: (snapshot, index) =>
            {
                var controls = snapshot.Controls.ToList();
                if (index < 2)
                {
                    controls.Add(new("dead-" + index, "dead-card", W101CombatControlRole.Card, new(.2f, .7f, .1f, .2f), false));
                    return snapshot with { Controls = [.. controls] };
                }
                if (index == 5)
                {
                    return snapshot with
                    {
                        ActionObserved = new(1, "wizard-1", W101CombatActionOutcome.SpellCast, "spell-round-1", null, snapshot.ObservedUtcTicks)
                    };
                }
                return snapshot;
            },
            plan: snapshot => snapshot.Controls.Any(c => c.SubjectId == "dead-card")
                ? new(snapshot.Id, W101CombatPlanKind.Discard, "dead-card")
                : new(snapshot.Id, W101CombatPlanKind.Card, "spell-round-1"),
            observeActions: false);

        var receipt = await Run(runtime);

        Assert.Equal(OperationState.Completed, receipt.State);
        Assert.Equal(2, _sent.Count);
        Assert.Equal(W101CombatTurnOperation.DiscardCard, _sent[0].ActionId);
        Assert.Equal(W101CombatTurnOperation.SelectCard, _sent[1].ActionId);
        Assert.True(Report(receipt).GetProperty("battleVerified").GetBoolean());
    }

    public void Dispose() { if (Directory.Exists(_root)) Directory.Delete(_root, true); }
}
