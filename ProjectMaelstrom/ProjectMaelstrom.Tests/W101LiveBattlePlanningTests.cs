using ProjectMaelstrom.Utilities;

namespace ProjectMaelstrom.Tests;

public sealed class W101LiveBattlePlanningTests
{
    private const uint Fire = 2343174;
    private const string Layout = "deimos-development-df2283f";
    private const string SourceOnly = "source-layout-only";

    [Fact]
    public void PairedSelectionPromptCanResolveMissingChecksButCannotOverrideASelection()
    {
        var (read, scene) = PlanningHand(true);
        var fields = scene.FieldCandidates!;
        var unknown = fields.Cards.Select(card => card with { CheckedCandidate = null }).ToArray();
        scene = scene with { FieldCandidates = fields with { Cards = unknown } };
        const long stamp = TimeSpan.TicksPerSecond;
        read = read with { ObservedUtcTicks = stamp };
        Assert.Null(W101LiveBattlePlanning.Plan(read, scene));
        W101CombatUiContext At(string mode, long frame = stamp, string wizard = "17") =>
            scene with { ScreenPrompt = W101CombatSelectionPrompt.Pair(mode, scene, wizard, stamp, frame) };
        Assert.Equal("spell:42", W101LiveBattlePlanning.Plan(read, At(W101CombatSelectionPrompt.Choose))?.ControlSubjectId);
        Assert.All(unknown, card => Assert.Null(card.CheckedCandidate));
        Assert.Null(W101LiveBattlePlanning.Plan(read, At(W101CombatSelectionPrompt.Target)));
        Assert.Null(W101LiveBattlePlanning.Plan(read, At(W101CombatSelectionPrompt.Enchant)));
        Assert.Null(W101LiveBattlePlanning.Plan(read, At(W101CombatSelectionPrompt.Choose, stamp + 1_500_001)));
        Assert.Null(W101LiveBattlePlanning.Plan(read, At(W101CombatSelectionPrompt.Choose, wizard: "18")));
        var paired = At(W101CombatSelectionPrompt.Choose);
        Assert.False(W101CombatSelectionPrompt.CanChoose(paired with { DuelCandidates = scene.DuelCandidates! with { Round = 4 } }));
        Assert.False(W101CombatSelectionPrompt.CanChoose(paired with
        {
            FieldCandidates = fields with { Cards = [unknown[0], unknown[1] with { CheckedCandidate = true }] }
        }));
    }

    [Fact]
    public void RescueObservesAPlayersSelectionAndExecutionBeforeItsFirstAction()
    {
        var (read, scene) = PlanningHand(castable: true);
        var rescue = new W101BattleRescue.Encounter(read.EncounterId!, read.PlayerSubjectId!);
        Assert.Null(W101BattleRescue.PendingPhase(scene, rescue, read.ObservedUtcTicks));
        var fields = scene.FieldCandidates!;
        var selected = scene with { FieldCandidates = fields with { Cards =
            [fields.Cards[0] with { CheckedCandidate = true }, fields.Cards[1]] } };
        Assert.Equal(W101CombatPhase.Targeting, W101BattleRescue.PendingPhase(selected, rescue, read.ObservedUtcTicks));
        var resolving = scene with { DuelCandidates = scene.DuelCandidates! with { Phase = "execution", PhaseCode = 4 } };
        Assert.Equal(W101CombatPhase.Resolving, W101BattleRescue.PendingPhase(resolving, rescue, read.ObservedUtcTicks));
        Assert.Null(W101BattleRescue.PendingPhase(resolving, rescue with { Duel = "93" }, read.ObservedUtcTicks));
    }

    private static (W101CombatSnapshot Snapshot, W101CombatUiContext Context) PlanningHand(bool castable)
    {
        var pips = new[] { "generic", "power", "balance", "death", "fire", "ice", "life", "myth", "storm", "shadow" }
            .ToDictionary(name => name, _ => 0);
        W101CombatParticipantCandidate wizard = new(2, "17", "1", 0, true, Fire, 100, 100, false, pips, true, null);
        W101CombatParticipantCandidate enemy = new(3, "18", "2", 1, false, Fire, 900, 900, false, pips, true, null);
        W101CombatCardCandidate scald = new(4, 73862227, 41, "Scald", "AOE", Fire, 75, 0, false, !castable, castable, false,
            null, [new(76, 525, 0, Fire, 4, 3, 0, false)]);
        W101CombatCardCandidate dragon = new(5, 921541606, 42, "Fire Dragon", "Damage", Fire, 75, 0, false, !castable, castable, false,
            null, [new(1, 540, 0, Fire, 5, 0, 0, false), new(76, 435, 0, Fire, 5, 3, 0, false)]);
        W101CombatFieldCandidates fields = new(1, Layout, SourceOnly, false, null, null, null,
            [scald, dragon], [wizard, enemy], [], 0, 0);
        W101CombatDuelCandidates duel = new(1, Layout, SourceOnly, false, "matched", null,
            "92", "planning", 2, 3, ["17", "18"], null, null, 0, 0);
        W101CombatUiContext context = new(1, "structural-unqualified", "raw-layout-unqualified", false, false, true, true,
            [new(2, null, "Self", "combatant-container", null, true, true),
             new(3, null, "Enemy", "combatant-container", null, true, true),
             new(4, 1, "Card1", "hand-descendant", null, true, castable),
             new(5, 1, "Card2", "hand-descendant", null, true, castable)], fields, duel);
        W101CombatSnapshot snapshot = new("planning-3", W101QuestConversationTests.Target, "92", 3, "geometry", 10,
            W101CombatPhase.Planning,
            [new("self", "17", W101CombatControlRole.Self, new(.08f, .07f, .03f, .05f), true, Alive: true),
             new("card-1", "spell:41", W101CombatControlRole.Card, new(.3f, .3f, .04f, .08f), castable),
             new("card-2", "spell:42", W101CombatControlRole.Card, new(.4f, .3f, .04f, .08f), castable),
             new("pass", "pass-control", W101CombatControlRole.Pass, new(.45f, .2f, .04f, .08f), true)],
            CleanupConfirmed: true, PlayerSubjectId: "17");
        return (snapshot, context);
    }

    [Fact]
    public void PredictionCanRankVerifiedAreaAttacksOnlyOnTheSameHand()
    {
        var (snapshot, context) = PlanningHand(true);
        var native = W101LiveBattlePlanning.Plan(snapshot, context)!;
        var basis = new W101CoachContext(snapshot.Id, "17", "92", 3, 0);
        var suggested = new W101CoachSuggestion(basis, "17", "spell:41", new("all_enemies"));
        Assert.Equal("spell:41", W101BattlePrediction.Choose(snapshot, context, native, suggested)?.ControlSubjectId);
        Assert.Equal(native, W101BattlePrediction.Choose(snapshot, context, native, suggested with { Context = basis with { Round = 2 } }));
        Assert.Equal(native, W101BattlePrediction.Choose(snapshot, context, native, suggested with { Target = new("enemy", "18") }));
        Assert.Null(W101BattlePrediction.Choose(snapshot, context, null, suggested));
        var altered = context.FieldCandidates!.Cards[0] with { Treasure = true };
        var changed = context with { FieldCandidates = context.FieldCandidates with { Cards = [altered, context.FieldCandidates.Cards[1]] } };
        Assert.Equal(native, W101BattlePrediction.Choose(snapshot, changed, native, suggested));
    }

    [Fact]
    public void ChoosesTheStrongerReviewedAreaSpellWithoutInventingATarget()
    {
        var (snapshot, context) = PlanningHand(castable: true);
        Assert.Equal(new W101CombatTurnPlan(snapshot.Id, W101CombatPlanKind.Card, "spell:42"),
            W101LiveBattlePlanning.Plan(snapshot, context));

        var fields = context.FieldCandidates!;
        var changedDragon = fields.Cards[1] with { Effects = [fields.Cards[1].Effects[0] with { Target = 3 }, fields.Cards[1].Effects[1]] };
        Assert.Equal(new W101CombatTurnPlan(snapshot.Id, W101CombatPlanKind.Card, "spell:41"),
            W101LiveBattlePlanning.Plan(snapshot, context with { FieldCandidates = fields with { Cards = [fields.Cards[0], changedDragon] } }));
    }

    [Fact]
    public void PassRequiresAVerifiedControlAndAReviewedAttackThatIsUnavailable()
    {
        var (snapshot, context) = PlanningHand(castable: false);
        Assert.Equal(new W101CombatTurnPlan(snapshot.Id, W101CombatPlanKind.Pass, "pass-control"),
            W101LiveBattlePlanning.Plan(snapshot, context));
        Assert.Null(W101LiveBattlePlanning.Plan(snapshot with { Controls = snapshot.Controls[..^1] }, context));

        var fields = context.FieldCandidates!;
        Assert.Null(W101LiveBattlePlanning.Plan(snapshot, context with
        {
            FieldCandidates = fields with { Cards = [fields.Cards[0] with { Treasure = true }, fields.Cards[1] with { EnchantmentId = 1 }] }
        }));
    }

    [Fact]
    public void WithholdsOnMismatchedDuelRoundWizardAndAmbiguousSpellIdentity()
    {
        var (snapshot, context) = PlanningHand(castable: true);
        Assert.Null(W101LiveBattlePlanning.Plan(snapshot with { EncounterId = "93" }, context));
        Assert.Null(W101LiveBattlePlanning.Plan(snapshot with { Round = 4 }, context));
        Assert.Null(W101LiveBattlePlanning.Plan(snapshot with { PlayerSubjectId = null }, context));
        Assert.Null(W101LiveBattlePlanning.Plan(snapshot with { PlayerSubjectId = "18" }, context));

        var fields = context.FieldCandidates!;
        Assert.Null(W101LiveBattlePlanning.Plan(snapshot, context with
        {
            FieldCandidates = fields with { Cards = [fields.Cards[0], fields.Cards[1] with { SpellId = 41 }] }
        }));
    }

    [Fact]
    public void TargetsKnownHealingAndOnlyReusesFirebladeAfterFireDamage()
    {
        var (snapshot, context) = PlanningHand(castable: true);
        var fields = context.FieldCandidates!;
        W101CombatCardCandidate charm = new(6, 603748810, 43, "Fireblade", "Charm", Fire, 100, 0, false, false, true, false,
            null, [new(28, 35, 0, Fire, 9, 0, 0, false)]);
        W101CombatCardCandidate heal = new(7, 84793363, 44, "Satyr", "Heal", 2330892, 90, 0, false, false, true, false,
            null, [new(3, 860, 0, 2330892, 9, 0, 0, false)]);
        context = context with
        {
            Controls = [.. context.Controls, new(6, 1, "Card3", "hand-descendant", null, true, true),
                new(7, 1, "Card4", "hand-descendant", null, true, true)],
            FieldCandidates = fields with { Cards = [.. fields.Cards, charm, heal] }
        };
        snapshot = snapshot with
        {
            Controls = [.. snapshot.Controls,
            new("charm", "spell:43", W101CombatControlRole.Card, new(.5f, .3f, .04f, .08f), true),
            new("heal", "spell:44", W101CombatControlRole.Card, new(.55f, .3f, .04f, .08f), true)]
        };
        Assert.Equal(new W101CombatTurnPlan(snapshot.Id, W101CombatPlanKind.Card, "spell:43", "17"),
            W101LiveBattlePlanning.Plan(snapshot, context, allowTargetedSelf: true));
        Assert.Equal(new W101CombatTurnPlan(snapshot.Id, W101CombatPlanKind.Card, "spell:42"),
            W101LiveBattlePlanning.Plan(snapshot, context, allowTargetedSelf: true, fireCharmOutstanding: true));
        var fullPips = fields.Participants[0].Pips.ToDictionary();
        fullPips["life"] = 7;
        fullPips["shadow"] = 2;
        var fullPlayer = fields.Participants[0] with { Pips = fullPips };
        var atCapacity = context with
        {
            FieldCandidates = context.FieldCandidates! with { Participants = [fullPlayer, fields.Participants[1]] }
        };
        Assert.True(W101LiveBattlePlanning.AtPipCapacity(fullPlayer));
        Assert.False(W101LiveBattlePlanning.AtPipCapacity(fullPlayer with { SchoolPipsKnown = false }));
        Assert.Equal(new W101CombatTurnPlan(snapshot.Id, W101CombatPlanKind.Card, "spell:42"),
            W101LiveBattlePlanning.Plan(snapshot, atCapacity, allowTargetedSelf: true));
        context = context with { FieldCandidates = context.FieldCandidates! with { Participants = [fields.Participants[0] with { Health = 50 }, fields.Participants[1]] } };
        Assert.Equal(new W101CombatTurnPlan(snapshot.Id, W101CombatPlanKind.Card, "spell:44", "17"),
            W101LiveBattlePlanning.Plan(snapshot, context, allowTargetedSelf: true));
    }

    [Fact]
    public void DiscardVerifiesOnlyRemovalOfThatSpellInTheSameOwnedRound()
    {
        var (before, _) = PlanningHand(castable: true);
        var after = before with { ObservedUtcTicks = before.ObservedUtcTicks + 1 };
        Assert.True(W101LiveBattleReading.DiscardObserved(before, ["spell:41", "spell:42"], after, ["spell:41"], "spell:42"));
        Assert.False(W101LiveBattleReading.DiscardObserved(before, ["spell:41", "spell:42"], after, ["spell:42"], "spell:42"));
        Assert.False(W101LiveBattleReading.DiscardObserved(before, ["spell:41", "spell:42"], after with { Round = 4 }, ["spell:41"], "spell:42"));
        Assert.False(W101LiveBattleReading.DiscardObserved(before, ["spell:41", "spell:42"], after, ["spell:41", "spell:43"], "spell:42"));
    }

    [Fact]
    public void AtCapacityAnUnaffordableAttackWaitsForAConfirmedDiscardBeforePassing()
    {
        var (snapshot, context) = PlanningHand(castable: false);
        var fields = context.FieldCandidates!;
        var pips = fields.Participants[0].Pips.ToDictionary();
        pips["life"] = 7;
        W101CombatCardCandidate aura = new(6, 235884281, 43, "Empowerment", "Aura", 2625203, 100,
            0, false, false, true, false, null, [new(46, 1, 0, 80289, 11, 4, 0, false)]);
        context = context with
        {
            Controls = [.. context.Controls, new(6, 1, "Card3", "hand-descendant", null, true, true)],
            FieldCandidates = fields with
            {
                Cards = [.. fields.Cards, aura],
                Participants = [fields.Participants[0] with { Pips = pips }, fields.Participants[1]]
            }
        };
        snapshot = snapshot with
        {
            Controls = [.. snapshot.Controls, new("aura", "spell:43", W101CombatControlRole.Card, new(.5f, .3f, .04f, .08f), true)]
        };
        Assert.Null(W101LiveBattlePlanning.Plan(snapshot, context));
        Assert.Equal(new W101CombatTurnPlan(snapshot.Id, W101CombatPlanKind.Pass, "pass-control"),
            W101LiveBattlePlanning.Plan(snapshot, context, allowPassAfterDiscard: true));
    }

    [Fact]
    public void CyclesOnlyReviewedEnchantmentsAndDuplicateAurasInTheRetainedHand()
    {
        W101CombatCardCandidate primordial = new(4, 1596035799, 30, "Primordial", "Enchantment", 78483, 100,
            0, false, false, true, false, null, [new(53, 100, 0, 80289, 1, 0, 0, false)]);
        W101CombatCardCandidate empowerment = new(5, 235884281, 31, "Empowerment", "Aura", 2625203, 100,
            0, false, false, true, false, null, [new(46, 1, 0, 80289, 11, 4, 0, false)]);
        W101CombatCardCandidate heal = new(6, 84793363, 32, "Satyr", "Heal", 2330892, 90,
            0, false, false, true, false, null, [new(3, 860, 0, 2330892, 9, 0, 0, false)]);
        W101CombatCardCandidate sharpened = new(7, 966810308, 35, "Sharpened Blade", "Enchantment", 78483, 100,
            0, false, false, true, false, null, [new(60, 10, 1, 80289, 1, 0, 0, false)]);
        W101CombatCardCandidate wildBlade = new(8, 1143725836, 36, "Wild Blade", "Charm", 2330892, 100,
            0, false, false, true, false, null,
            [new(28, 45, 0, Fire, 9, 0, 0, false), new(28, 45, 0, 2330892, 9, 0, 0, false)]);
        Assert.True(W101LiveBattlePlanning.CanCycle(primordial, [primordial]));
        Assert.False(W101LiveBattlePlanning.CanCycle(primordial, [primordial, heal]));
        Assert.True(W101LiveBattlePlanning.CanCycle(primordial, [primordial, primordial with { SpellId = 33 }, heal]));
        Assert.False(W101LiveBattlePlanning.CanCycle(empowerment, [empowerment]));
        Assert.True(W101LiveBattlePlanning.CanCycle(empowerment, [empowerment], atPipCapacity: true));
        Assert.True(W101LiveBattlePlanning.CanCycle(empowerment, [empowerment, empowerment with { SpellId = 34 }]));
        Assert.False(W101LiveBattlePlanning.CanCycle(empowerment with { Treasure = true }, [empowerment, empowerment with { SpellId = 34 }]));
        Assert.True(W101LiveBattlePlanning.CanCycle(sharpened, [sharpened, heal]));
        Assert.True(W101LiveBattlePlanning.IsFireCharm(wildBlade));
        Assert.False(W101LiveBattlePlanning.CanCycle(sharpened, [sharpened, wildBlade]));
    }
}
