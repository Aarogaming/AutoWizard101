using System.Text.Json;
using ProjectMaelstrom.Utilities;

namespace ProjectMaelstrom.Tests;

public sealed class W101CombatPlanningTests
{
    private static W101CombatSnapshot Snapshot(params W101CombatControl[] additionalControls) => new("observation-1",
        new(123, 101, 234, "WizardGraphicalClient", "unused", "digest"), "duel-1", 1, "geometry-1", 1000,
        W101CombatPhase.Planning,
        [Control("same-card-2", W101CombatControlRole.Card), Control("enemy-7", W101CombatControlRole.Enemy, true),
         Control("wizard-5", W101CombatControlRole.Self, true), Control("same-card-1", W101CombatControlRole.Card),
         Control("pass", W101CombatControlRole.Pass), .. additionalControls],
        CleanupConfirmed: true, PlayerSubjectId: "wizard-5");

    private static W101CombatControl Control(string subject, W101CombatControlRole role, bool? living = null) =>
        new("local-" + subject, subject, role, new(.1f, .1f, .1f, .1f), true, living);

    private static W101CombatPlanningCard Attack(string subject, int index, int baseDamage, int pipCost = 2) =>
        new(subject, new("Firecat", "Fire", "Attack", pipCost, BaseDamage: baseDamage, HandIndex: index),
            W101CombatControlRole.Enemy);

    private static W101CombatPlanningParticipant Participant(string subject, int slot, bool self, int hp) =>
        new(subject, new(subject, self ? "Fire" : "Ice", hp, 100, NormalPips: 2, PowerPips: 0, IsClient: self,
            BattleSlot: slot, ActiveBlades: [], ActiveShields: [], ActiveTraps: [], ActiveWeaknesses: []));

    private static W101CombatPlanningFacts Facts() => new("observation-1", Participant("wizard-5", 6, true, 100),
        [Participant("enemy-7", 3, false, 100)], [Attack("same-card-1", 4, 10), Attack("same-card-2", 2, 140)]);

    [Fact]
    public void UsesEvaluatorAndResolvesIdenticalCardNamesAndNonSequentialTargetSlotByIdentity()
    {
        var snapshot = Snapshot();
        var expected = new W101CombatTurnPlan(snapshot.Id, W101CombatPlanKind.Card, "same-card-2", "enemy-7");
        Assert.Equal(expected, W101CombatPlanning.Plan(snapshot, Facts()));
        Assert.Equal(expected, W101CombatPlanning.Plan(snapshot with { Controls = snapshot.Controls.Reverse().ToArray() }, Facts()));
    }

    [Fact]
    public void EmergencyHealTargetsTheObservedWizard()
    {
        var facts = Facts() with
        {
            Player = Participant("wizard-5", 6, true, 25),
            Hand = [new("same-card-1", new("Fairy", "Fire", "Heal", 2, HealAmount: 80, HandIndex: 5), W101CombatControlRole.Self),
                    Attack("same-card-2", 2, 140)]
        };
        var plan = W101CombatPlanning.Plan(Snapshot(), facts);
        Assert.Equal(new W101CombatTurnPlan("observation-1", W101CombatPlanKind.Card, "same-card-1", "wizard-5"), plan);
    }

    [Theory]
    [InlineData("Loading")]
    [InlineData("Submitted")]
    [InlineData("Targeting")]
    [InlineData("Unknown")]
    public void RequiresTheBoundCleanPlanningSnapshot(string phase)
    {
        var snapshot = Snapshot();
        Assert.Null(W101CombatPlanning.Plan(snapshot with { Phase = Enum.Parse<W101CombatPhase>(phase) }, Facts()));
        Assert.Null(W101CombatPlanning.Plan(snapshot with { CleanupConfirmed = false }, Facts()));
        Assert.Null(W101CombatPlanning.Plan(snapshot with { EncounterId = null }, Facts()));
        Assert.Null(W101CombatPlanning.Plan(snapshot with { PlayerSubjectId = "different-wizard" }, Facts()));
        Assert.Null(W101CombatPlanning.Plan(snapshot with { SelectedCardSubjectId = "same-card-2" }, Facts()));
        Assert.Null(W101CombatPlanning.Plan(snapshot, Facts() with { SnapshotId = "previous-observation" }));
    }

    [Fact]
    public void CandidateJsonDoesNotFillMissingTypedFactsOrUnknownModifiers()
    {
        var snapshot = Snapshot() with
        {
            PlannerInput = JsonSerializer.SerializeToElement(new { metadataQualified = true, playerSchool = "Fire" })
        };
        var facts = Facts();
        Assert.Null(W101CombatPlanning.Plan(snapshot, null));
        Assert.Null(W101CombatPlanning.Plan(snapshot, facts with
        {
            Player = facts.Player with { Model = facts.Player.Model with { ActiveWeaknesses = null } }
        }));
    }

    [Fact]
    public void ReorderedTiesKeepTheSameCombatSubjects()
    {
        var snapshot = Snapshot(Control("enemy-8", W101CombatControlRole.Enemy, true));
        var facts = Facts() with
        {
            Enemies = [Participant("enemy-8", 2, false, 100), Participant("enemy-7", 3, false, 100)],
            Hand = [Attack("same-card-2", 2, 140), Attack("same-card-1", 4, 140)]
        };
        var expected = new W101CombatTurnPlan(snapshot.Id, W101CombatPlanKind.Card, "same-card-1", "enemy-7");
        Assert.Equal(expected, W101CombatPlanning.Plan(snapshot, facts));
        Assert.Equal(expected, W101CombatPlanning.Plan(snapshot, facts with
        {
            Enemies = facts.Enemies.Reverse().ToArray(),
            Hand = facts.Hand.Reverse().ToArray()
        }));
    }

    [Theory]
    [InlineData("missing")]
    [InlineData("disabled")]
    [InlineData("unknown-life")]
    [InlineData("wrong-role")]
    [InlineData("duplicate-subject")]
    public void TargetMustBeUnambiguousEnabledAndKnownAlive(string fault)
    {
        var snapshot = Snapshot();
        var enemy = snapshot.Controls.Single(control => control.Role == W101CombatControlRole.Enemy);
        var unaffected = snapshot.Controls.Where(control => control != enemy);
        var controls = fault switch
        {
            "missing" => unaffected,
            "disabled" => unaffected.Append(enemy with { Enabled = false }),
            "unknown-life" => unaffected.Append(enemy with { Alive = null }),
            "wrong-role" => unaffected.Append(enemy with { Role = W101CombatControlRole.Self }),
            _ => snapshot.Controls.Append(enemy)
        };
        Assert.Null(W101CombatPlanning.Plan(snapshot with { Controls = controls.ToArray() }, Facts()));
    }

    [Fact]
    public void DuplicateSnapshotLocalCardAndPedestalSlotsCannotAliasDistinctSubjects()
    {
        var snapshot = Snapshot(Control("enemy-8", W101CombatControlRole.Enemy, true));
        var facts = Facts();
        Assert.Null(W101CombatPlanning.Plan(snapshot, facts with
        {
            Hand = [Attack("same-card-1", 2, 100), Attack("same-card-2", 2, 140)]
        }));
        Assert.Null(W101CombatPlanning.Plan(snapshot, facts with
        {
            Enemies = [facts.Enemies[0], Participant("enemy-8", 3, false, 100)]
        }));
    }

    [Theory]
    [InlineData("unaffordable")]
    [InlineData("not-castable")]
    [InlineData("area-of-effect")]
    [InlineData("enchant")]
    [InlineData("off-school")]
    [InlineData("target-mode")]
    public void UnsupportedOrUncastableCardsDoNotBecomeAnImplicitPass(string fault)
    {
        var card = Attack("same-card-1", 2, 140);
        var changed = fault switch
        {
            "unaffordable" => card with { Model = card.Model with { PipCost = 3 } },
            "not-castable" => card with { Model = card.Model with { IsCastable = false } },
            "area-of-effect" => card with { Model = card.Model with { IsAoe = true } },
            "enchant" => card with { Model = card.Model with { SpellType = "Enchant" } },
            "off-school" => card with { Model = card.Model with { School = "Storm" } },
            _ => card with { TargetRole = W101CombatControlRole.Self }
        };
        Assert.Null(W101CombatPlanning.Plan(Snapshot(), Facts() with { Hand = [changed] }));
    }
}
