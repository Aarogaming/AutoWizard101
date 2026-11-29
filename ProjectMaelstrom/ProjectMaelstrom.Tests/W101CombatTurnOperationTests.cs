using System.Text.Json;
using ProjectMaelstrom.Utilities;

namespace ProjectMaelstrom.Tests;

public sealed class W101CombatTurnOperationTests : IDisposable
{
    private readonly string _root = Path.Combine(Path.GetTempPath(), "combat-turn-" + Guid.NewGuid().ToString("N"));
    private string Locks => Path.Combine(_root, "locks");
    private readonly WizwalkerTarget _target;
    private readonly long _utc = new DateTime(2026, 11, 11, 12, 0, 0, DateTimeKind.Utc).Ticks;
    private double _time = 1000;
    private readonly List<W101CombatDispatch> _sent = [];
    private readonly List<W101CombatSnapshot> _read = [];

    public W101CombatTurnOperationTests()
    {
        Directory.CreateDirectory(_root);
        var image = Path.Combine(_root, "WizardGraphicalClient.exe");
        File.WriteAllText(image, "inert test identity");
        _target = new(123, 42, 100, "WizardGraphicalClient", image, GameExperiments.Digest(image));
    }

    private W101CombatSnapshot Snapshot(int index, W101CombatPhase phase, int round = 1) => new(
        "snapshot-" + index, _target, "encounter-1", round, "1280x720.client", _utc + (long)(_time * TimeSpan.TicksPerMillisecond), phase,
        [new("card-" + index, "spell-instance-1", W101CombatControlRole.Card, new(.1f, .7f, .1f, .2f), true),
         new("target-" + index, "combatant-1", W101CombatControlRole.Enemy, new(.6f, .4f, .1f, .1f), true, Alive: true),
         new("pass-" + index, "pass", W101CombatControlRole.Pass, new(.5f, .8f, .1f, .1f), true),
         new("wizard-" + index, "wizard-1", W101CombatControlRole.Self, new(.25f, .4f, .1f, .1f), true, Alive: true)],
        phase == W101CombatPhase.Targeting ? "spell-instance-1" : null, true,
        JsonSerializer.SerializeToElement(new { source = "synthetic", player = new { hp = 100 } }), "wizard-1");

    private W101CombatTurnRuntime Runtime(W101CombatPhase[] phases, bool pass = false,
        Func<W101CombatSnapshot, int, W101CombatSnapshot>? alter = null,
        Func<W101CombatSnapshot, W101CombatTurnPlan?>? plan = null,
        Func<W101CombatDispatch, RoutineReceipt>? dispatch = null,
        bool observeActions = true)
    {
        W101CombatTurnPlan? openingPlan = null;
        return new(_ => true, () => 12, (_, _) => true,
            (context, _, index, _) =>
            {
                Assert.Same(context.Input, GameInputLease.Current);
                Assert.Throws<InvalidOperationException>(() => GameInputLease.Acquire("competing-input", Locks));
                _time += 150;
                var phase = phases[Math.Min(index, phases.Length - 1)];
                var round = index >= phases.Length - 1 && phase == W101CombatPhase.Planning ? 2 : 1;
                var read = Snapshot(index, phase, round);
                if (observeActions && openingPlan is { } planned &&
                    _sent.Count == (planned.TargetSubjectId is null ? 1 : 2) &&
                    phase is W101CombatPhase.Resolving or W101CombatPhase.Victory or W101CombatPhase.Planning)
                    read = read with
                    {
                        ActionObserved = new(1, "wizard-1",
                        planned.Kind == W101CombatPlanKind.Pass ? W101CombatActionOutcome.PassConfirmed : W101CombatActionOutcome.SpellCast,
                        planned.ControlSubjectId, planned.TargetSubjectId, read.ObservedUtcTicks)
                    };
                if (alter is not null) read = alter(read, index);
                _read.Add(read);
                return Task.FromResult(read);
            },
            (snapshot, _) =>
            {
                var planned = plan is not null ? plan(snapshot) : new(snapshot.Id,
                    pass ? W101CombatPlanKind.Pass : W101CombatPlanKind.Card,
                    pass ? "pass" : "spell-instance-1", pass ? null : "combatant-1");
                openingPlan ??= planned;
                return Task.FromResult<W101CombatTurnPlan?>(planned);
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

    private async Task<OperationReceipt> Run(W101CombatTurnRuntime runtime, int reads = 12, CancellationToken cancellation = default,
        int timeoutSeconds = 60, bool continueOnNextRound = false)
    {
        await using var scheduler = new OperationScheduler(_root, Locks);
        var prepared = W101CombatTurnOperation.Prepare(_target, true, runtime, new(TimeoutSeconds: timeoutSeconds, MaximumReads: reads),
            continueOnNextRound: continueOnNextRound);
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

    [Fact]
    public async Task TargetedCardUsesFreshSemanticControlsAndObservesNextRound()
    {
        var runtime = Runtime([W101CombatPhase.Planning, W101CombatPhase.Planning, W101CombatPhase.Targeting,
            W101CombatPhase.Targeting, W101CombatPhase.Resolving, W101CombatPhase.Planning], alter: (read, index) =>
        {
            if (index == 1) read.Controls[0] = read.Controls[0] with { Bounds = new(.3f, .7f, .1f, .2f) };
            if (index == 3) Array.Reverse(read.Controls);
            return read;
        });
        var receipt = await Run(runtime);
        Assert.Equal(OperationState.Completed, receipt.State);
        Assert.Equal(2, _sent.Count);
        Assert.Equal("card-1", _sent[0].Control.Id);
        Assert.Equal(.3f, _sent[0].Control.Bounds.X);
        Assert.Equal("target-3", _sent[1].Control.Id);
        Assert.True(Report(receipt).GetProperty("turnVerified").GetBoolean());
        Assert.True(Report(receipt).GetProperty("actionVerified").GetBoolean());
        Assert.True(Report(receipt).GetProperty("spellCastObserved").GetBoolean());
        Assert.False(Report(receipt).GetProperty("victoryObserved").GetBoolean());
        Assert.False(Report(receipt).GetProperty("questProgressVerified").GetBoolean());
        using var next = GameInputLease.Acquire("next", Locks); Assert.True(next.CanDispatch);
    }

    [Fact]
    public async Task RecoveryCanTakeOverTheFirstOwnedPlanningHandWithoutDispatch()
    {
        var runtime = Runtime([W101CombatPhase.Planning, W101CombatPhase.Planning], plan: _ => null) with
        {
            CanRecoverWithoutPlan = snapshot => snapshot.PlayerSubjectId == "wizard-1"
        };

        var receipt = await Run(runtime);

        Assert.Single(_read);
        Assert.Empty(_sent);
        Assert.Equal("combat-plan-unavailable", Report(receipt).GetProperty("reason").GetString());
    }

    [Fact]
    public async Task SchedulerRehearsesARealEvaluatorPlanWithSimulatedInputAndActionEvidence()
    {
        var runtime = Runtime([W101CombatPhase.Planning, W101CombatPhase.Planning,
            W101CombatPhase.Targeting, W101CombatPhase.Targeting, W101CombatPhase.Submitted,
            W101CombatPhase.Resolving, W101CombatPhase.Planning],
            plan: read =>
            {
                CombatantState player = new("Wizard", "Fire", 100, 100, 2, 0, IsClient: true, BattleSlot: 4,
                    ActiveBlades: [], ActiveShields: [], ActiveTraps: [], ActiveWeaknesses: []);
                CombatantState enemy = new("Enemy", "Ice", 70, 100, 0, 0, BattleSlot: 1,
                    ActiveBlades: [], ActiveShields: [], ActiveTraps: [], ActiveWeaknesses: []);
                W101CombatPlanningFacts facts = new(read.Id, new("wizard-1", player), [new("combatant-1", enemy)],
                    [new("spell-instance-1", new("Firecat", "Fire", "Attack", 1, BaseDamage: 100), W101CombatControlRole.Enemy)]);
                return Assert.IsType<W101CombatTurnPlan>(W101CombatPlanning.Plan(read, facts));
            });
        var receipt = await Run(runtime);
        Assert.Equal(OperationState.Completed, receipt.State);
        Assert.Equal(new[] { "spell-instance-1", "combatant-1" }, _sent.Select(action => action.Control.SubjectId));
        Assert.True(Report(receipt).GetProperty("spellCastObserved").GetBoolean());
    }

    [Fact]
    public async Task TemporaryPlannerAbstentionWaitsForFreshFactsWithoutSendingAPass()
    {
        var runtime = Runtime([W101CombatPhase.Planning, W101CombatPhase.Planning, W101CombatPhase.Planning,
            W101CombatPhase.Targeting, W101CombatPhase.Targeting, W101CombatPhase.Victory],
            plan: read => read.Id == "snapshot-0" ? null
                : new(read.Id, W101CombatPlanKind.Card, "spell-instance-1", "combatant-1"));
        var receipt = await Run(runtime);
        Assert.Equal(OperationState.Completed, receipt.State);
        Assert.Equal(2, _sent.Count);
        Assert.Equal("snapshot-2", _sent[0].SnapshotId);
        Assert.True(Report(receipt).GetProperty("spellCastObserved").GetBoolean());
    }

    [Fact]
    public async Task AnAbstainedRoundCanYieldToAFreshRoundBeforeAnyInput()
    {
        var runtime = Runtime([W101CombatPhase.Planning, W101CombatPhase.Planning, W101CombatPhase.Planning, W101CombatPhase.Victory],
            alter: (read, index) => read with
            {
                Round = index == 0 ? 7 : 8,
                ActionObserved = index == 3 ? new(8, "wizard-1", W101CombatActionOutcome.PassConfirmed, "pass", null, read.ObservedUtcTicks) : null
            }, plan: read => read.Round == 7 ? null : new(read.Id, W101CombatPlanKind.Pass, "pass"));
        var receipt = await Run(runtime);
        Assert.Equal(OperationState.Completed, receipt.State);
        Assert.Equal("snapshot-2", Assert.Single(_sent).SnapshotId);
    }

    [Theory]
    [InlineData("Targeting")]
    [InlineData("Submitted")]
    [InlineData("Resolving")]
    [InlineData("Planning")]
    public async Task RespectsThePlayersExistingPlayUntilAFreshNumberedHand(string initial)
    {
        var planned = new List<int?>();
        var runtime = Runtime([Enum.Parse<W101CombatPhase>(initial), W101CombatPhase.Planning,
            W101CombatPhase.Planning, W101CombatPhase.Planning, W101CombatPhase.Victory],
            alter: (read, index) => read with
            {
                Round = index < 2 ? 17 : 18,
                SelectedCardSubjectId = index == 0 && initial == "Planning" ? "player-choice" : read.SelectedCardSubjectId,
                ActionObserved = index == 4 ? new(18, "wizard-1", W101CombatActionOutcome.PassConfirmed, "pass", null, read.ObservedUtcTicks) : null
            }, plan: read => { planned.Add(read.Round); return new(read.Id, W101CombatPlanKind.Pass, "pass"); });

        var receipt = await Run(runtime);

        Assert.Equal(OperationState.Completed, receipt.State);
        Assert.Equal(new int?[] { 18, 18 }, planned);
        Assert.Equal("snapshot-3", Assert.Single(_sent).SnapshotId);
    }

    [Fact]
    public async Task WaitsThroughMissingRoundsAndUsesTheFirstConfirmedNumberedHand()
    {
        var runtime = Runtime([W101CombatPhase.Planning, W101CombatPhase.Submitted, W101CombatPhase.Resolving,
            W101CombatPhase.Planning, W101CombatPhase.Planning, W101CombatPhase.Victory], pass: true,
            alter: (read, index) => read with
            {
                Round = index switch { 0 or 2 => null, 1 => 0, _ => 9 },
                ActionObserved = index == 5 ? new(9, "wizard-1", W101CombatActionOutcome.PassConfirmed, "pass", null, read.ObservedUtcTicks) : null
            });

        var receipt = await Run(runtime);

        Assert.Equal(OperationState.Completed, receipt.State);
        Assert.Equal(2, Report(receipt).GetProperty("planningCalls").GetInt32());
        Assert.Equal("snapshot-4", Assert.Single(_sent).SnapshotId);
    }

    [Fact]
    public async Task ASelectedUnnumberedHandCannotBePlayedAgainWhenItsNumberReturns()
    {
        var runtime = Runtime([W101CombatPhase.Submitted, W101CombatPhase.Planning, W101CombatPhase.Planning,
            W101CombatPhase.Planning, W101CombatPhase.Planning, W101CombatPhase.Victory], pass: true,
            alter: (read, index) => read with
            {
                Round = index switch { 0 => null, 1 or 2 => 17, _ => 18 },
                ActionObserved = index == 5 ? new(18, "wizard-1", W101CombatActionOutcome.PassConfirmed, "pass", null, read.ObservedUtcTicks) : null
            });
        var receipt = await Run(runtime);
        Assert.Equal(OperationState.Completed, receipt.State);
        Assert.Equal("snapshot-4", Assert.Single(_sent).SnapshotId);
    }

    [Fact]
    public async Task RoundlessHandCanExhaustItsObservationBudgetWithoutInput()
    {
        var runtime = Runtime([W101CombatPhase.Planning], alter: (read, _) => read with { Round = null });
        var receipt = await Run(runtime, reads: 4);

        Assert.Equal(4, _read.Count);
        Assert.Equal(0, Report(receipt).GetProperty("planningCalls").GetInt32());
        Assert.Empty(_sent);
        Assert.False(Report(receipt).GetProperty("actionVerified").GetBoolean());
    }

    [Fact]
    public async Task LosingTheNumberedRoundAfterCardSelectionCannotAuthorizeATarget()
    {
        var runtime = Runtime([W101CombatPhase.Planning, W101CombatPhase.Planning, W101CombatPhase.Targeting],
            alter: (read, index) => index >= 2 ? read with { Round = null } : read);
        var receipt = await Run(runtime);

        Assert.Equal(OperationState.Unknown, receipt.State);
        Assert.Equal("combat-encounter-or-round-unknown", receipt.Message);
        Assert.Equal(W101CombatTurnOperation.SelectCard, Assert.Single(_sent).ActionId);
        Assert.False(Report(receipt).GetProperty("actionVerified").GetBoolean());
    }

    [Fact]
    public async Task HumanSelectionBetweenProposalAndDispatchRetiresTheProposal()
    {
        var runtime = Runtime([W101CombatPhase.Planning, W101CombatPhase.Planning, W101CombatPhase.Submitted,
            W101CombatPhase.Planning, W101CombatPhase.Resolving, W101CombatPhase.Planning, W101CombatPhase.Planning,
            W101CombatPhase.Victory], pass: true, alter: (read, index) => read with
            {
                Round = index < 5 ? 21 : 22,
                SelectedCardSubjectId = index == 1 ? "player-choice" : null,
                ActionObserved = index == 7 ? new(22, "wizard-1", W101CombatActionOutcome.PassConfirmed, "pass", null, read.ObservedUtcTicks) : null
            });

        var receipt = await Run(runtime);

        Assert.Equal(OperationState.Completed, receipt.State);
        Assert.Equal("snapshot-6", Assert.Single(_sent).SnapshotId);
        Assert.Equal("snapshot-5", Report(receipt).GetProperty("openingSnapshotId").GetString());
    }

    [Theory]
    [InlineData(false)]
    [InlineData(true)]
    public async Task HealthLossBeforeFirstInputReplacesAttackWithFreshlyConfirmedHeal(bool healNewlyDrawn)
    {
        var runtime = Runtime([W101CombatPhase.Planning, W101CombatPhase.Planning, W101CombatPhase.Planning,
            W101CombatPhase.Targeting, W101CombatPhase.Targeting, W101CombatPhase.Submitted, W101CombatPhase.Victory],
            alter: (read, index) => read with
            {
                PlannerInput = JsonSerializer.SerializeToElement(new { hp = index == 0 ? 100 : 15 }),
                Controls = healNewlyDrawn && index == 0 ? read.Controls :
                    [.. read.Controls, new("heal-" + index, "heal-instance", W101CombatControlRole.Card, new(.32f, .7f, .1f, .2f), true)],
                SelectedCardSubjectId = read.Phase == W101CombatPhase.Targeting ? "heal-instance" : null,
                ActionObserved = index == 6 ? new(1, "wizard-1", W101CombatActionOutcome.SpellCast, "heal-instance", "wizard-1", read.ObservedUtcTicks) : null
            }, plan: read => read.PlannerInput.GetProperty("hp").GetInt32() < 20
                ? new(read.Id, W101CombatPlanKind.Card, "heal-instance", "wizard-1")
                : new(read.Id, W101CombatPlanKind.Card, "spell-instance-1", "combatant-1"), observeActions: false);

        var receipt = await Run(runtime);

        Assert.Equal(OperationState.Completed, receipt.State);
        Assert.Equal(new[] { "heal-instance", "wizard-1" }, _sent.Select(action => action.Control.SubjectId));
        Assert.Equal("snapshot-2", _sent[0].SnapshotId);
        Assert.Equal(3, Report(receipt).GetProperty("planningCalls").GetInt32());
    }

    [Theory]
    [InlineData("encounter", "combat-encounter-changed")]
    [InlineData("wizard", "combat-wizard-changed")]
    [InlineData("geometry", "combat-geometry-changed")]
    [InlineData("replayed", "combat-observation-replayed")]
    [InlineData("timestamp", "combat-observation-not-newer")]
    public async Task AcquisitionPreservesDuelWizardGeometryAndObservationHistory(string fault, string reason)
    {
        var runtime = Runtime([W101CombatPhase.Submitted, W101CombatPhase.Planning], pass: true, alter: (read, index) =>
            index == 0 ? read with { Round = null } : fault switch
            {
                "encounter" => read with { EncounterId = "other-duel" },
                "wizard" => read with { PlayerSubjectId = "other-wizard" },
                "geometry" => read with { GeometryId = "different-geometry" },
                "replayed" => read with { Id = _read[0].Id },
                _ => read with { ObservedUtcTicks = _read[0].ObservedUtcTicks }
            });

        var receipt = await Run(runtime);

        Assert.Equal(reason, receipt.Message);
        Assert.Empty(_sent);
    }

    [Fact]
    public async Task RepeatedSubmittedAndSameRoundPlanningCannotResendAnAcceptedPass()
    {
        var runtime = Runtime([W101CombatPhase.Planning, W101CombatPhase.Planning,
            W101CombatPhase.Submitted, W101CombatPhase.Submitted, W101CombatPhase.Planning], pass: true,
            alter: (read, _) => read with { Round = 11 }, observeActions: false);

        var receipt = await Run(runtime, reads: 8);

        Assert.Equal(OperationState.Unknown, receipt.State);
        Assert.Equal(W101CombatTurnOperation.Pass, Assert.Single(_sent).ActionId);
        Assert.False(Report(receipt).GetProperty("actionVerified").GetBoolean());
    }

    [Fact]
    public async Task ConflictingActionOutcomesCannotProveACast()
    {
        var receipt = await Run(Runtime([W101CombatPhase.Planning, W101CombatPhase.Planning,
            W101CombatPhase.Targeting, W101CombatPhase.Targeting, W101CombatPhase.Resolving,
            W101CombatPhase.Planning], alter: (read, index) => index == 5 && read.ActionObserved is { } action
                ? read with { ActionObserved = action with { Outcome = W101CombatActionOutcome.SpellFizzled } }
                : read));
        var report = Report(receipt);
        Assert.Equal(OperationState.Unknown, receipt.State);
        Assert.Equal("combat-action-observation-conflict", receipt.Message);
        Assert.Equal(2, _sent.Count);
        Assert.True(report.GetProperty("roundAdvanced").GetBoolean());
        Assert.False(report.GetProperty("actionVerified").GetBoolean());
        Assert.False(report.GetProperty("spellCastObserved").GetBoolean());
    }

    [Fact]
    public async Task MisboundSelfTargetCannotSelectACard()
    {
        var runtime = Runtime([W101CombatPhase.Planning, W101CombatPhase.Victory],
            alter: (read, _) => read with
            {
                Controls = [.. read.Controls, new("alternate", "wizard-2", W101CombatControlRole.Self,
                    new(.4f, .4f, .1f, .1f), true, Alive: true)]
            },
            plan: read => new(read.Id, W101CombatPlanKind.Card, "spell-instance-1", "wizard-2"));
        var receipt = await Run(runtime);
        Assert.Equal(OperationState.Failed, receipt.State);
        Assert.Equal("combat-plan-target-unavailable", receipt.Message);
        Assert.Empty(_sent);
    }

    [Fact]
    public async Task PassDoesNotCompleteUntilRoundAdvances()
    {
        var receipt = await Run(Runtime([W101CombatPhase.Planning, W101CombatPhase.Planning,
            W101CombatPhase.Resolving, W101CombatPhase.Planning], pass: true));
        Assert.Equal(OperationState.Completed, receipt.State);
        Assert.Equal(W101CombatTurnOperation.Pass, Assert.Single(_sent).ActionId);
        Assert.Equal(4, _read.Count);
    }

    [Fact]
    public async Task ExplicitVictoryIsSeparateFromQuestProgress()
    {
        var receipt = await Run(Runtime([W101CombatPhase.Planning, W101CombatPhase.Planning, W101CombatPhase.Victory], pass: true));
        Assert.Equal(OperationState.Completed, receipt.State);
        Assert.True(Report(receipt).GetProperty("victoryObserved").GetBoolean());
        Assert.False(Report(receipt).GetProperty("questProgressVerified").GetBoolean());
    }

    [Fact]
    public async Task LoadingBeforeDispatchAndDuringResolutionPausesWithinReadBudget()
    {
        var receipt = await Run(Runtime([W101CombatPhase.Loading, W101CombatPhase.Planning, W101CombatPhase.Loading,
            W101CombatPhase.Planning, W101CombatPhase.Loading, W101CombatPhase.Resolving, W101CombatPhase.Planning], pass: true));
        Assert.Equal(OperationState.Completed, receipt.State);
        Assert.Equal("snapshot-3", Assert.Single(_sent).SnapshotId);
    }

    [Theory]
    [InlineData("stale")]
    [InlineData("future")]
    [InlineData("target")]
    [InlineData("geometry")]
    [InlineData("round")]
    [InlineData("missing-card")]
    [InlineData("ambiguous")]
    public async Task ChangedOrInvalidDispatchEvidenceCannotSend(string fault)
    {
        var receipt = await Run(Runtime([W101CombatPhase.Planning, W101CombatPhase.Planning], pass: true, alter: (read, index) =>
        {
            if (index != 1) return read;
            return fault switch
            {
                "stale" => read with { ObservedUtcTicks = read.ObservedUtcTicks - TimeSpan.FromSeconds(3).Ticks },
                "future" => read with { ObservedUtcTicks = read.ObservedUtcTicks + TimeSpan.TicksPerSecond },
                "target" => read with { Target = _target with { StartedUtcTicks = 101 } },
                "geometry" => read with { GeometryId = "changed" },
                "round" => read with { Round = 3 },
                "missing-card" => read with { Round = 1, Controls = read.Controls.Where(c => c.Role != W101CombatControlRole.Pass).ToArray() },
                _ => read with { Round = 1, Controls = [read.Controls[2], read.Controls[2] with { Id = "different" }] }
            };
        }));
        Assert.Equal(OperationState.Failed, receipt.State);
        Assert.Empty(_sent);
        Assert.Contains(fault switch
        {
            "stale" or "future" => "observation-invalid-or-stale",
            "target" => "target-changed",
            "geometry" => "geometry-changed",
            "round" => "round-regressed-before-input",
            "missing-card" => "selected-control-unavailable",
            _ => "control-ambiguous-or-invalid"
        }, receipt.Message);
    }

    [Fact]
    public async Task WrongSelectedCardNeverClicksTarget()
    {
        var receipt = await Run(Runtime([W101CombatPhase.Planning, W101CombatPhase.Planning, W101CombatPhase.Targeting],
            alter: (read, index) => index < 2 ? read : read with { SelectedCardSubjectId = "different-card" }), reads: 5);
        Assert.Equal(OperationState.Unknown, receipt.State);
        Assert.Equal(W101CombatTurnOperation.SelectCard, Assert.Single(_sent).ActionId);
        Assert.True(Report(receipt).GetProperty("outcomeUnverified").GetBoolean());
    }

    [Fact]
    public async Task ReceiptAndHiddenHandCannotPretendToBeVictory()
    {
        var receipt = await Run(Runtime([W101CombatPhase.Planning, W101CombatPhase.Planning, W101CombatPhase.Resolving], pass: true), reads: 5);
        Assert.Equal(OperationState.Unknown, receipt.State);
        Assert.Single(_sent);
        Assert.False(Report(receipt).GetProperty("turnVerified").GetBoolean());
        Assert.False(Report(receipt).GetProperty("victoryObserved").GetBoolean());
    }

    [Theory]
    [InlineData("missing")]
    [InlineData("old-event")]
    [InlineData("different-spell")]
    [InlineData("different-target")]
    [InlineData("different-round")]
    [InlineData("different-wizard")]
    public async Task AnotherPlayersProgressCannotVerifyOurCast(string fault)
    {
        var receipt = await Run(Runtime([W101CombatPhase.Planning, W101CombatPhase.Planning,
            W101CombatPhase.Targeting, W101CombatPhase.Targeting, W101CombatPhase.Submitted,
            W101CombatPhase.Resolving, W101CombatPhase.Planning], alter: (read, _) =>
        {
            if (read.ActionObserved is not { } action) return read;
            return read with
            {
                ActionObserved = fault switch
                {
                    "old-event" => action with { ObservedUtcTicks = _utc + 1000 * TimeSpan.TicksPerMillisecond },
                    "different-spell" => action with { ControlSubjectId = "spell-instance-2" },
                    "different-target" => action with { TargetSubjectId = "combatant-2" },
                    "different-round" => action with { Round = 2 },
                    "different-wizard" => action with { ActorSubjectId = "wizard-2" },
                    _ => null
                }
            };
        }), reads: 9);
        var report = Report(receipt);
        Assert.Equal(OperationState.Unknown, receipt.State);
        Assert.Equal("combat-action-outcome-unverified", receipt.Message);
        Assert.Equal(2, _sent.Count);
        Assert.True(report.GetProperty("roundAdvanced").GetBoolean());
        Assert.False(report.GetProperty("actionVerified").GetBoolean());
        Assert.False(report.GetProperty("spellCastObserved").GetBoolean());
    }

    [Fact]
    public async Task AnotherWizardsPassDoesNotConfirmOurPassControl()
    {
        var receipt = await Run(Runtime([W101CombatPhase.Planning, W101CombatPhase.Planning,
            W101CombatPhase.Submitted, W101CombatPhase.Planning], pass: true,
            alter: (read, _) => read.ActionObserved is { } action
                ? read with { ActionObserved = action with { ActorSubjectId = "party-wizard" } }
                : read), reads: 6);
        Assert.Equal(OperationState.Unknown, receipt.State);
        Assert.Single(_sent);
        Assert.False(Report(receipt).GetProperty("actionVerified").GetBoolean());
    }

    [Theory]
    [InlineData(0, null)]
    [InlineData(1, null)]
    [InlineData(1, "next-wizard")]
    public async Task MissingOrChangedWizardCannotSendInput(int index, string? wizardSubjectId)
    {
        var receipt = await Run(Runtime([W101CombatPhase.Planning, W101CombatPhase.Planning,
            W101CombatPhase.Victory], pass: true, alter: (read, current) => current == index
                ? read with { PlayerSubjectId = wizardSubjectId }
                : read));
        Assert.Equal(OperationState.Failed, receipt.State);
        Assert.Empty(_sent);
        Assert.Contains("combat-wizard-", receipt.Message);
    }

    [Fact]
    public async Task FizzleVerifiesTheAttemptButDoesNotCountAsACast()
    {
        var receipt = await Run(Runtime([W101CombatPhase.Planning, W101CombatPhase.Planning,
            W101CombatPhase.Targeting, W101CombatPhase.Targeting, W101CombatPhase.Resolving,
            W101CombatPhase.Planning], alter: (read, _) => read.ActionObserved is { } action
                ? read with { ActionObserved = action with { Outcome = W101CombatActionOutcome.SpellFizzled } }
                : read));
        var report = Report(receipt);
        Assert.Equal(OperationState.Completed, receipt.State);
        Assert.True(report.GetProperty("actionVerified").GetBoolean());
        Assert.False(report.GetProperty("spellCastObserved").GetBoolean());
    }

    [Fact]
    public async Task LateActionEvidenceCanCompleteWithoutClickingTheNextRound()
    {
        var receipt = await Run(Runtime([W101CombatPhase.Planning, W101CombatPhase.Planning,
            W101CombatPhase.Targeting, W101CombatPhase.Targeting, W101CombatPhase.Planning,
            W101CombatPhase.Planning], alter: (read, index) => index == 4
                ? read with { Round = 2, ActionObserved = null }
                : read));
        Assert.Equal(OperationState.Completed, receipt.State);
        Assert.Equal(2, _sent.Count);
        Assert.True(Report(receipt).GetProperty("spellCastObserved").GetBoolean());
    }

    [Fact]
    public async Task VictoryBeforePlanningDoesNotStartOrVerifyATurn()
    {
        var receipt = await Run(Runtime([W101CombatPhase.Victory]));
        var report = Report(receipt);
        Assert.Equal(OperationState.Failed, receipt.State);
        Assert.Empty(_sent);
        Assert.True(report.GetProperty("victoryObserved").GetBoolean());
        Assert.False(report.GetProperty("turnVerified").GetBoolean());
    }

    [Fact]
    public async Task CancellationAfterInputPreservesUnverifiedOutcome()
    {
        using var cancelled = new CancellationTokenSource();
        var runtime = Runtime([W101CombatPhase.Planning, W101CombatPhase.Planning, W101CombatPhase.Victory], pass: true,
            alter: (read, _) => read with { Round = 1 }, dispatch: action =>
            {
                cancelled.Cancel();
                return new(action.ProposalId, action.ActionId, _time, true, true);
            });
        var receipt = await Run(runtime, cancellation: cancelled.Token);
        Assert.Equal(OperationState.Cancelled, receipt.State);
        Assert.Single(_sent);
        Assert.True(Report(receipt).GetProperty("outcomeUnverified").GetBoolean());
        Assert.False(Report(receipt).GetProperty("victoryObserved").GetBoolean());
    }

    [Fact]
    public async Task UnconfirmedReleaseKeepsExistingOwnerRecoveryBlocked()
    {
        var receipt = await Run(Runtime([W101CombatPhase.Planning, W101CombatPhase.Planning, W101CombatPhase.Victory], pass: true,
            dispatch: action => new(action.ProposalId, action.ActionId, _time, true, false)));
        Assert.Equal(OperationState.CleanupFailed, receipt.State);
        Assert.Throws<InvalidOperationException>(() => GameInputLease.Acquire("next", Locks));
    }

    [Fact]
    public async Task UnconfirmedObserverCleanupBlocksBeforeAnyInput()
    {
        var receipt = await Run(Runtime([W101CombatPhase.Planning], alter: (read, _) => read with { CleanupConfirmed = false }));
        Assert.Equal(OperationState.CleanupFailed, receipt.State);
        Assert.Empty(_sent);
        Assert.Throws<InvalidOperationException>(() => GameInputLease.Acquire("next", Locks));
    }

    [Fact]
    public async Task TargetRoleCannotChangeBetweenPlanningAndTargetClick()
    {
        var receipt = await Run(Runtime([W101CombatPhase.Planning, W101CombatPhase.Planning, W101CombatPhase.Targeting,
            W101CombatPhase.Targeting, W101CombatPhase.Victory], alter: (read, index) =>
        {
            if (index == 3) read.Controls[1] = read.Controls[1] with { Role = W101CombatControlRole.Self };
            return read;
        }));
        Assert.Equal(OperationState.Unknown, receipt.State);
        Assert.Single(_sent);
        Assert.Contains("control-role-or-availability-changed", receipt.Message);
    }

    [Fact]
    public async Task DesktopTakeoverAfterReadingPreventsDispatch()
    {
        var ready = true;
        var runtime = Runtime([W101CombatPhase.Planning, W101CombatPhase.Planning, W101CombatPhase.Victory], pass: true,
            alter: (read, index) => { if (index == 1) ready = false; return read; });
        runtime = runtime with { Ready = (_, _) => ready };
        var receipt = await Run(runtime);
        Assert.Equal(OperationState.Failed, receipt.State);
        Assert.Empty(_sent);
    }

    [Fact]
    public async Task PlannerCannotMutateAdmittedControlEvidence()
    {
        var runtime = Runtime([W101CombatPhase.Planning, W101CombatPhase.Planning, W101CombatPhase.Victory], pass: true,
            plan: read =>
            {
                read.Controls[2] = read.Controls[2] with { SubjectId = "mutated" };
                return new(read.Id, W101CombatPlanKind.Pass, "pass");
            });
        var receipt = await Run(runtime);
        Assert.Equal(OperationState.Completed, receipt.State);
        Assert.Equal("pass", Assert.Single(_sent).Control.SubjectId);
    }

    [Theory]
    [InlineData(false)]
    [InlineData(true)]
    public async Task FreshDecisionFactsAreReplannedBeforeAnyInput(bool reject)
    {
        var calls = 0;
        var runtime = Runtime([W101CombatPhase.Planning, W101CombatPhase.Planning, W101CombatPhase.Targeting],
            alter: (read, index) => read with { PlannerInput = JsonSerializer.SerializeToElement(new { pips = index == 0 ? 4 : 0 }) },
            plan: read =>
            {
                calls++;
                if (read.PlannerInput.GetProperty("pips").GetInt32() == 0)
                {
                    if (reject) throw new InvalidDataException("current-pips-unavailable");
                    return new(read.Id, W101CombatPlanKind.Pass, "pass");
                }
                return new(read.Id, W101CombatPlanKind.Card, "spell-instance-1", "combatant-1");
            });
        var receipt = await Run(runtime);
        Assert.Equal(OperationState.Failed, receipt.State);
        Assert.Equal(2, calls);
        Assert.Empty(_sent);
        if (reject) Assert.Equal("current-pips-unavailable", receipt.Message);
        else Assert.Contains(Report(receipt).GetProperty("events").EnumerateArray(), entry =>
            entry.GetProperty("kind").GetString() == "reacquire-before-input" && entry.GetProperty("reason").GetString() == "plan-changed");
    }

    [Theory]
    [InlineData("5309818", "2441513947993977929", "2441513947993977916", 2)]
    [InlineData("4880430", "1688849862594384", "2439825098133155017", 1)]
    public async Task ReacquiresRecordedTargetAtItsNewBoundsWithoutReselectingTheCard(
        string card, string recipient, string duel, int round)
    {
        const string caster = "1688849862594384";
        var runtime = Runtime([W101CombatPhase.Planning, W101CombatPhase.Planning, W101CombatPhase.Targeting,
            W101CombatPhase.Targeting, W101CombatPhase.Loading, W101CombatPhase.Targeting,
            W101CombatPhase.Targeting, W101CombatPhase.Victory], alter: (read, index) =>
        {
            var targetRole = recipient == caster ? W101CombatControlRole.Self : W101CombatControlRole.Enemy;
            var controls = read.Controls.Select(control => control.Role switch
            {
                W101CombatControlRole.Card => control with { SubjectId = card },
                var role when role == targetRole && index is 3 or 5 => control with { SubjectId = "different-occupant", Role = W101CombatControlRole.Enemy },
                var role when role == targetRole && index == 6 => control with { SubjectId = recipient, Bounds = new(.8f, .3f, .1f, .1f) },
                var role when role == targetRole => control with { SubjectId = recipient },
                W101CombatControlRole.Self => control with { SubjectId = caster },
                _ => control,
            }).Reverse().ToArray();
            return read with
            {
                Controls = controls,
                Round = round,
                EncounterId = duel,
                PlayerSubjectId = caster,
                SelectedCardSubjectId = read.Phase == W101CombatPhase.Targeting ? card : null,
                ActionObserved = read.ActionObserved is { } action ? action with { ActorSubjectId = caster, Round = round } : null
            };
        }, plan: read => new(read.Id, W101CombatPlanKind.Card, card, recipient));
        var receipt = await Run(runtime);
        Assert.Equal(OperationState.Completed, receipt.State);
        Assert.Equal(new[] { card, recipient }, _sent.Select(action => action.Control.SubjectId));
        Assert.Equal("snapshot-6", _sent[1].SnapshotId);
        Assert.Equal(.8f, _sent[1].Control.Bounds.X);
        Assert.True(Report(receipt).GetProperty("spellCastObserved").GetBoolean());
    }

    [Theory]
    [InlineData((int)W101CombatPhase.Victory, false, true)]
    [InlineData((int)W101CombatPhase.Defeat, false, false)]
    [InlineData((int)W101CombatPhase.Planning, true, false)]
    [InlineData((int)W101CombatPhase.Targeting, false, false)]
    public async Task MissingRecipientNeverCreditsACastOrTargetsItsReplacement(int finalPhase, bool advanced, bool victory)
    {
        var phase = (W101CombatPhase)finalPhase;
        var runtime = Runtime([W101CombatPhase.Planning, W101CombatPhase.Planning, W101CombatPhase.Targeting,
            W101CombatPhase.Targeting, phase], alter: (read, index) =>
        {
            if (index >= 3) read.Controls[1] = read.Controls[1] with { SubjectId = "another-enemy" };
            return read;
        });
        var receipt = await Run(runtime, reads: 8, continueOnNextRound: true);
        var report = Report(receipt);
        Assert.Equal(OperationState.Unknown, receipt.State);
        Assert.Equal(W101CombatTurnOperation.SelectCard, Assert.Single(_sent).ActionId);
        Assert.Equal(victory, report.GetProperty("victoryObserved").GetBoolean());
        Assert.Equal(advanced, report.GetProperty("roundAdvanced").GetBoolean());
        Assert.False(report.GetProperty("actionVerified").GetBoolean());
        Assert.False(report.GetProperty("questProgressVerified").GetBoolean());
        var expectedReason = phase switch
        {
            W101CombatPhase.Planning => W101CombatTurnOperation.NextRoundWithoutAction,
            W101CombatPhase.Victory => "combat-victory-before-target-selection",
            W101CombatPhase.Defeat => "combat-defeat-observed",
            _ => "combat-target-still-missing",
        };
        Assert.Equal(expectedReason, receipt.Message);
    }

    [Theory]
    [InlineData("dead")]
    [InlineData("unknown")]
    [InlineData("disabled")]
    public async Task TargetMustStillBeEnabledAndKnownAliveBeforeSecondInput(string state)
    {
        var receipt = await Run(Runtime([W101CombatPhase.Planning, W101CombatPhase.Planning, W101CombatPhase.Targeting,
            W101CombatPhase.Targeting, W101CombatPhase.Victory], alter: (read, index) =>
        {
            if (index == 3) read.Controls[1] = read.Controls[1] with
            {
                Enabled = state != "disabled",
                Alive = state == "unknown" ? null : state != "dead"
            };
            return read;
        }));
        Assert.Equal(OperationState.Unknown, receipt.State);
        Assert.Single(_sent);
        Assert.Contains(state == "disabled" ? "control-role-or-availability-changed" : "target-not-confirmed-alive", receipt.Message);
    }

    [Fact]
    public async Task FreshEvidenceCannotExpireDuringReplanningAndStillDispatch()
    {
        var calls = 0;
        var runtime = Runtime([W101CombatPhase.Planning, W101CombatPhase.Planning, W101CombatPhase.Victory], pass: true,
            plan: read =>
            {
                if (++calls == 2) _time += 2000;
                return new(read.Id, W101CombatPlanKind.Pass, "pass");
            });
        var receipt = await Run(runtime);
        Assert.Equal(OperationState.Failed, receipt.State);
        Assert.Empty(_sent);
        Assert.Contains("dispatch-evidence-expired", receipt.Message);
    }

    [Fact]
    public async Task TurnDeadlineCancelsCallbackButRetainsOwnerUntilCallbackReturns()
    {
        var cancelled = new TaskCompletionSource(TaskCreationOptions.RunContinuationsAsynchronously);
        var release = new TaskCompletionSource(TaskCreationOptions.RunContinuationsAsynchronously);
        var runtime = Runtime([W101CombatPhase.Planning, W101CombatPhase.Planning, W101CombatPhase.Victory], pass: true);
        runtime = runtime with
        {
            Plan = async (read, token) =>
            {
                using var registration = token.Register(() => cancelled.TrySetResult());
                await release.Task;
                return new(read.Id, W101CombatPlanKind.Pass, "pass");
            }
        };
        var pending = Run(runtime, timeoutSeconds: 1);
        try
        {
            await cancelled.Task.WaitAsync(TimeSpan.FromSeconds(5));
            Assert.False(pending.IsCompleted);
            Assert.Throws<InvalidOperationException>(() => GameInputLease.Acquire("premature-release", Locks));
        }
        finally
        {
            release.TrySetResult();
            await pending.WaitAsync(TimeSpan.FromSeconds(5));
        }
        var receipt = await pending.WaitAsync(TimeSpan.FromSeconds(5));
        Assert.Equal(OperationState.TimedOut, receipt.State);
        Assert.Empty(_sent);
        using var next = GameInputLease.Acquire("next", Locks); Assert.True(next.CanDispatch);
    }

    [Theory]
    [InlineData("wrong-proposal")]
    [InlineData("old-time")]
    [InlineData("future-time")]
    public async Task MalformedReceiptCannotVerifyTurn(string fault)
    {
        var receipt = await Run(Runtime([W101CombatPhase.Planning, W101CombatPhase.Planning, W101CombatPhase.Victory], pass: true,
            dispatch: action => new(fault == "wrong-proposal" ? "unrelated" : action.ProposalId, action.ActionId,
                fault == "old-time" ? _time - 500 : fault == "future-time" ? _time + 500 : _time, true, true)));
        Assert.Equal(OperationState.Unknown, receipt.State);
        Assert.Single(_sent);
        Assert.False(Report(receipt).GetProperty("turnVerified").GetBoolean());
    }

    [Fact]
    public async Task UnknownFramesStopAtTheReadLimitWithoutInput()
    {
        var receipt = await Run(Runtime([W101CombatPhase.Unknown]), reads: 4);
        Assert.Equal(OperationState.Failed, receipt.State);
        Assert.Equal(4, _read.Count);
        Assert.Empty(_sent);
    }

    [Fact]
    public async Task InvalidNormalizedBoundsCannotReachPlannerOrInput()
    {
        var receipt = await Run(Runtime([W101CombatPhase.Planning], alter: (read, _) =>
        {
            read.Controls[0] = read.Controls[0] with { Bounds = new(float.NaN, .2f, .1f, .1f) };
            return read;
        }));
        Assert.Equal(OperationState.Failed, receipt.State);
        Assert.Empty(_sent);
        Assert.Contains("control-ambiguous-or-invalid", receipt.Message);
    }

    [Fact]
    public void DisabledOperationDoesNotCallRuntimeOrSchedule()
    {
        var runtime = Runtime([W101CombatPhase.Planning]);
        Assert.Throws<InvalidOperationException>(() => W101CombatTurnOperation.Prepare(_target, false, runtime));
        Assert.Empty(_read); Assert.Empty(_sent);
    }

    [Fact]
    public async Task DiscardCardVerifiesHandRemovalWithoutRequiringEnabled()
    {
        var runtime = Runtime([W101CombatPhase.Planning, W101CombatPhase.Planning, W101CombatPhase.Planning],
            alter: (read, index) =>
            {
                if (index < 2)
                {
                    read.Controls[0] = read.Controls[0] with { Enabled = false };
                    return read;
                }
                return read with { Controls = read.Controls.Where(c => c.SubjectId != "spell-instance-1").ToArray() };
            },
            plan: read => new(read.Id, W101CombatPlanKind.Discard, "spell-instance-1"),
            observeActions: false);

        var receipt = await Run(runtime);

        Assert.Equal(OperationState.Completed, receipt.State);
        Assert.Single(_sent);
        Assert.Equal(W101CombatTurnOperation.DiscardCard, _sent[0].ActionId);
        Assert.True(Report(receipt).GetProperty("turnVerified").GetBoolean());
        Assert.Equal("card-discarded-observed", Report(receipt).GetProperty("reason").GetString());
    }

    [Fact]
    public void PlanningSupportsBuffSetupAoeAndPassWithContextualModifiers()
    {
        var snap = Snapshot(0, W101CombatPhase.Planning);
        var player = new CombatantState("Wizard", "Fire", 800, 1000, 2, 1, IsClient: true, BattleSlot: 4,
            ActiveBlades: [new("Fireblade", "Fire", 35, "Blade")],
            ActiveShields: [], ActiveTraps: [], ActiveWeaknesses: []);
        var boss = new CombatantState("Boss", "Ice", 2500, 2500, 0, 0, IsBoss: true, BattleSlot: 1,
            ActiveBlades: [], ActiveShields: [new("Tower Shield", "Ice", 50, "Shield")],
            ActiveTraps: [], ActiveWeaknesses: []);

        var bladeFacts = new W101CombatPlanningFacts(snap.Id, new("wizard-1", player), [new("combatant-1", boss)],
            [new("spell-instance-1", new("Wild Blade", "Fire", "Blade", 0, BuffPercent: 45, HandIndex: 0), W101CombatControlRole.Self)]);
        var bladePlan = W101CombatPlanning.Plan(snap, bladeFacts);
        Assert.NotNull(bladePlan);
        Assert.Equal(W101CombatPlanKind.Card, bladePlan.Kind);
        Assert.Equal("wizard-1", bladePlan.TargetSubjectId);

        var aoeFacts = new W101CombatPlanningFacts(snap.Id, new("wizard-1", player), [new("combatant-1", boss)],
            [new("spell-instance-1", new("Meteor Strike", "Fire", "Attack", 4, BaseDamage: 320, IsAoe: true, HandIndex: 0), W101CombatControlRole.Enemy)]);
        var aoePlan = W101CombatPlanning.Plan(snap, aoeFacts);
        Assert.NotNull(aoePlan);
        Assert.Equal(W101CombatPlanKind.Card, aoePlan.Kind);
        Assert.Null(aoePlan.TargetSubjectId);

        var emptyFacts = new W101CombatPlanningFacts(snap.Id, new("wizard-1", player), [new("combatant-1", boss)],
            [new("spell-instance-1", new("Phoenix", "Fire", "Attack", 5, BaseDamage: 500, IsCastable: false, HandIndex: 0), W101CombatControlRole.Enemy)]);
        var passPlan = W101CombatPlanning.Plan(snap, emptyFacts);
        Assert.NotNull(passPlan);
        Assert.Equal(W101CombatPlanKind.Pass, passPlan.Kind);
    }

    [Fact]
    public async Task EnchantCastSelectsAppliesCastsAndVerifiesNextRound()
    {
        var runtime = Runtime([
            W101CombatPhase.Planning,
            W101CombatPhase.Planning,
            W101CombatPhase.Targeting,
            W101CombatPhase.Targeting,
            W101CombatPhase.Planning,
            W101CombatPhase.Planning,
            W101CombatPhase.Targeting,
            W101CombatPhase.Targeting,
            W101CombatPhase.Resolving,
            W101CombatPhase.Planning],
            alter: (read, index) =>
            {
                var controls = read.Controls.ToList();
                if (index < 4)
                    controls.Add(new("enchant-" + index, "enchant-1", W101CombatControlRole.Card, new(.2f, .7f, .1f, .2f), true));
                var updated = read with { Controls = [.. controls] };
                if (index is 2 or 3)
                    updated = updated with { SelectedCardSubjectId = "enchant-1" };
                if (index == 9)
                {
                    updated = updated with
                    {
                        Round = 2,
                        ActionObserved = new(1, "wizard-1", W101CombatActionOutcome.SpellCast, "spell-instance-1", "combatant-1", read.ObservedUtcTicks)
                    };
                }
                return updated;
            },
            plan: read => new(read.Id, W101CombatPlanKind.Card, "spell-instance-1", "combatant-1", "enchant-1"),
            observeActions: false);

        var receipt = await Run(runtime, reads: 16);

        Assert.Equal(OperationState.Completed, receipt.State);
        Assert.Equal(4, _sent.Count);
        Assert.Equal(W101CombatTurnOperation.EnchantCard, _sent[0].ActionId);
        Assert.Equal("enchant-1", _sent[0].Control.SubjectId);
        Assert.Equal(W101CombatTurnOperation.ApplyEnchant, _sent[1].ActionId);
        Assert.Equal("spell-instance-1", _sent[1].Control.SubjectId);
        Assert.Equal(W101CombatTurnOperation.SelectCard, _sent[2].ActionId);
        Assert.Equal("spell-instance-1", _sent[2].Control.SubjectId);
        Assert.Equal(W101CombatTurnOperation.SelectTarget, _sent[3].ActionId);
        Assert.Equal("combatant-1", _sent[3].Control.SubjectId);
        Assert.True(Report(receipt).GetProperty("turnVerified").GetBoolean());
    }

    [Fact]
    public void PlanningDiscardsUncastableHighCostCardWhenHandIsClogged()
    {
        var baseSnap = Snapshot(0, W101CombatPhase.Planning);
        var controls = baseSnap.Controls.Where(c => c.Role != W101CombatControlRole.Card).ToList();
        var hand = new List<W101CombatPlanningCard>();
        for (int i = 0; i < 6; i++)
        {
            string subj = $"spell-instance-{i}";
            controls.Add(new($"card-{i}", subj, W101CombatControlRole.Card, new(.1f + i * .1f, .7f, .08f, .2f), false));
            hand.Add(new(subj, new($"Expensive-{i}", "Fire", "Attack", 6 + i, BaseDamage: 500, IsCastable: false, HandIndex: i),
                W101CombatControlRole.Enemy));
        }

        var snap = baseSnap with { Controls = [.. controls] };
        var player = new CombatantState("Wizard", "Fire", 800, 1000, 1, 0, IsClient: true, BattleSlot: 4,
            ActiveBlades: [], ActiveShields: [], ActiveTraps: [], ActiveWeaknesses: []);
        var enemy = new CombatantState("Mob", "Ice", 500, 500, 0, 0, BattleSlot: 1,
            ActiveBlades: [], ActiveShields: [], ActiveTraps: [], ActiveWeaknesses: []);

        var plan = W101CombatPlanning.Plan(snap, new(snap.Id, new("wizard-1", player), [new("combatant-1", enemy)], hand));
        Assert.NotNull(plan);
        Assert.Equal(W101CombatPlanKind.Discard, plan.Kind);
        Assert.Equal("spell-instance-5", plan.ControlSubjectId);
    }

    public void Dispose() { if (Directory.Exists(_root)) Directory.Delete(_root, true); }
}
