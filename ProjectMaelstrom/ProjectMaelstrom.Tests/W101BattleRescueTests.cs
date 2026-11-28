using ProjectMaelstrom.Utilities;

namespace ProjectMaelstrom.Tests;

public sealed class W101BattleRescueTests
{
    private const string Wizard = "1688849862594384";
    private const string Character = "49887749766705b2439170ad454bbac3c1fd80939bd1687354622b5ee4260b79";

    private static W101CombatUiContext Scene(string phase, int? round)
    {
        W101CombatParticipantCandidate self = new(1, Wizard, "1", 0, true, 2343174, 1, 5154, false, [], false, null);
        var foe = self with { OwnerId = "19", IsPlayer = false, TeamId = 1, ControlIndex = 2 };
        W101CombatFieldCandidates fields = new(1, "fixture", "fixture", false, null, null, null, [], [foe, self], [], 0, 0);
        W101CombatDuelCandidates duel = new(1, "fixture", "fixture", false, "matched", null, "123", phase, 2,
            round, [Wizard, "19"], null, null, 0, 0);
        return new(1, "fixture", "fixture", false, false, true, true, [], fields, duel);
    }

    [Theory]
    [InlineData("planning", null)]
    [InlineData("execution", 47)]
    [InlineData("resolution", null)]
    [InlineData("pre-execution", 0)]
    public void CanRequestRescueInAnActiveOwnedDuel(string phase, int? round)
    {
        var scene = Scene(phase, round);
        Assert.Equal(new W101BattleRescue.Encounter("123", Wizard), W101BattleRescue.Match(scene, Character));
    }

    [Fact]
    public void RejectsAWrongWizardPartyIncompleteRosterAndEndedDuel()
    {
        var scene = Scene("planning", 9);
        var fields = scene.FieldCandidates!;
        Assert.Null(W101BattleRescue.Match(scene, new string('a', 64)));
        Assert.Null(W101BattleRescue.Match(scene with { FieldCandidates = fields with { Participants = [fields.Participants[1]] } }, Character));
        Assert.Null(W101BattleRescue.Match(scene with
        {
            FieldCandidates = fields with
            {
                Participants = [fields.Participants[0] with { IsPlayer = true }, fields.Participants[1]]
            }
        }, Character));
        Assert.Null(W101BattleRescue.Match(Scene("ended", 9), Character));
        Assert.Null(W101BattleRescue.Match(Scene("victory", null), Character));
    }

    [Fact]
    public void ContinuityMustIdentifyTheSameLocalWizard()
    {
        var scene = Scene("execution", 9);
        var anchor = new W101CombatDuelContinuityCandidate(Wizard, 100, 9, scene.DuelCandidates!);
        var animation = scene with { DuelCandidates = null, FieldCandidates = null, DuelContinuityCandidate = anchor };
        Assert.NotNull(W101BattleRescue.Match(animation, Character));
        Assert.Null(W101BattleRescue.Match(animation with { DuelContinuityCandidate = anchor with { WizardOwnerId = "19" } }, Character));
    }

    [Fact]
    public void RescueIsAnExplicitModeOfTheExistingBattleCard()
    {
        var routine = JobDeckRoutines.Create().Single(r => r.Info.Id == "w101.battle");
        var card = JobDeckRoutines.NewCard(routine.Info);
        Assert.False(W101BattleRescue.Selected(card));
        card.Settings!["planMode"] = "rescue";
        routine.Validate(card);
        Assert.True(W101BattleRescue.Selected(card));
        Assert.True(routine.WritesGame(card));
    }

    [Fact]
    public void RescueAndVisitPrepareTheControlScopeTargetWhileRescueKeepsObserverPins()
    {
        var directory = Directory.CreateTempSubdirectory("battle-rescue-admission-");
        try
        {
            string Fixture(string name)
            {
                var path = Path.Combine(directory.FullName, name);
                File.WriteAllText(path, "inert fixture");
                return path;
            }
            var image = Fixture("WizardGraphicalClient.exe");
            var target = new WizwalkerTarget(123, 42, 100, "WizardGraphicalClient", image, GameExperiments.Digest(image));
            var session = new WizwalkerSession(target, true);
            var launch = new WizwalkerLaunch(Fixture("python.exe"), Fixture("w101_ui_tree.py"), directory.FullName);
            Fixture(W101UiTreeOperation.CommonHelperFileName);
            Fixture("wizwalker_adapter.py");
            Fixture("w101_combat_reader.py");
            Fixture("w101_duel_reader.py");
            var validation = new W101UiTreeRuntime(_ => true, (_, _, _, _) => throw new InvalidOperationException("Observation not requested."));
            var observation = W101UiTreeOperation.PrepareObservation(session, launch, true, 3, validation, includeCombatContext: true);
            var rescue = W101BattleRescue.PrepareRequest(session, launch, 45, null, validation);
            var approach = W101NavigationProbe.Prepare(session, launch, true, "W", 100,
                validation: new WizwalkerRuntime(_ => true, (_, _, _, _) => throw new InvalidOperationException("Movement not requested.")));
            var visit = approach.Request with { Operation = W101LiveBattleVisit.Id };

            Assert.Equal(W101BattleRescue.Id, rescue.Operation);
            Assert.Equal(55, rescue.TimeoutSeconds);
            Assert.True(rescue.WritesGame);
            Assert.True(rescue.PersistentFocusWait);
            Assert.Equal(observation.Pins.Count, rescue.Pins.Count);
            Assert.All(observation.Pins, pin => Assert.Equal(pin.Value, rescue.Pins[pin.Key]));
            foreach (var request in new[] { rescue, visit })
            {
                Assert.Equal(ModuleOwnedInput.TargetId(target.Window), request.Target);
                Assert.True(W101CombatInput.MatchesOwnerTarget(request, target));
                Assert.False(W101CombatInput.MatchesOwnerTarget(request with { Target = observation.Target }, target));
                Assert.False(W101CombatInput.MatchesOwnerTarget(request with { Operation = "test.other" }, target));
                Assert.False(W101CombatInput.MatchesOwnerTarget(request, target with { StartedUtcTicks = 101 }));
            }
        }
        finally { directory.Delete(true); }
    }

    [Theory]
    [InlineData(0, false)]
    [InlineData(150, true)]
    public void EmergencyHealingOnlyCountsAnObservedImmediateSelfHeal(int direct, bool usableNow)
    {
        W101CombatEffectCandidate[] effects = [new(77, 900, 0, 2330892, 9, 3, 300, false)];
        if (direct > 0) effects = [.. effects, new(3, direct, 0, 2330892, 9, 0, 0, false)];
        W101CombatCardCandidate card = new(1, 10, 20, "fixture periodic heal", "Heal", 2330892, 100, 0, false,
            false, true, false, null, effects);
        var result = W101LiveCombatFactAdapter.MapCandidateCard(card, 0, "Life", true);
        Assert.Equal(usableNow, result.HasValue);
        if (result.HasValue) Assert.Equal((double)direct, result.Value.Model.HealAmount);
    }

    [Theory]
    [InlineData(23, -40, 80289, 0, false, true)]
    [InlineData(23, -100, 80289, 0, false, true)]
    [InlineData(29, -50, 80289, 0, false, false)]
    [InlineData(23, 40, 80289, 0, false, false)]
    [InlineData(23, -40, 72777, 0, false, false)]
    [InlineData(23, -40, 80289, 2, false, false)]
    [InlineData(23, -40, 80289, 0, true, false)]
    public void OnlyKnownUniversalWardsReceiveGeneralShieldCredit(int kind, int magnitude, int school,
        int rounds, bool cloaked, bool expected)
    {
        W101CombatCardCandidate card = new(1, 10, 20, "fixture ward", "Ward", 72777, 100, 0, false,
            false, true, false, null, [new(kind, magnitude, 0, (uint)school, 9, rounds, 0, cloaked)]);
        var result = W101LiveCombatFactAdapter.MapCandidateCard(card, 0, "Ice", true);
        Assert.Equal(expected, result.HasValue);
        if (result.HasValue) Assert.Equal((double)-magnitude, result.Value.Model.BuffPercent);
    }
}
