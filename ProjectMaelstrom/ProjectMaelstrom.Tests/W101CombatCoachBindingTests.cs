using System.Drawing;
using ProjectMaelstrom.Utilities;

namespace ProjectMaelstrom.Tests;

public sealed class W101CombatCoachBindingTests
{
    private static W101CombatUiContext Context(params uint[] spells)
    {
        var controls = new List<W101CombatUiControl>
        {
            new(1, null, "PlanningPhase", "planning-container", null, true, true),
            new(2, 1, "Hand", "hand-container", null, true, true),
            new(3, null, "CombatantControl", "combatant-container", null, true, true)
        };
        var candidates = new List<W101CombatCardCandidate>();
        for (var i = 0; i < spells.Length; i++)
        {
            var x = 320 - 67 * i;
            controls.Add(new(20 + i, 2, $"Card{i + 1}", "hand-descendant", [x, 16, x + 64, 112], true, true));
            candidates.Add(new(20 + i, 45, spells[i], "Same spell", "Heal", 12, 100, 0,
                false, false, true, false, null, []));
        }
        var pips = new[] { "generic", "power", "balance", "death", "fire", "ice", "life", "myth", "storm", "shadow" }
            .ToDictionary(name => name, _ => 0);
        W101CombatParticipantCandidate player = new(3, "17", "1", 0, true, 12, 100, 100, false, pips, true, null);
        W101CombatFieldCandidates fields = new(1, "deimos-development-df2283f", "source-layout-only", false, null, null,
            null, candidates.ToArray(), [player], [], 0, 0);
        W101CombatDuelCandidates duel = new(1, "deimos-development-df2283f", "source-layout-only", false, "matched", null,
            "92", "planning", 2, 2, ["17"], null, null, 0, 0);
        return new(1, "structural-unqualified", "raw-layout-unqualified", false, false, true, true,
            controls.ToArray(), fields, duel);
    }

    private static W101VisibleHand ImageHand => new("aligned", 3,
        [new(3, new(410, 320, 64, 96)), new(1, new(544, 320, 64, 96)), new(2, new(477, 320, 64, 96))]);

    private static W101CoachBindingReview Bind(W101CombatUiContext context, W101VisibleHand? hand = null,
        long photoTime = 4050, string owner = "17") =>
        W101CombatCoachBinding.Bind(context, hand ?? ImageHand, new(1280, 720), owner, "snapshot", "image", 4000, photoTime);

    [Fact]
    public void DistinguishesDuplicateTemplatesAndUsesTheCurrentPhysicalSlot()
    {
        var fields = Context(41, 42, 43);
        var bound = Bind(fields with { Controls = fields.Controls.Reverse().ToArray() });
        Assert.Equal("bound", bound.State);
        Assert.Equal(2, Assert.Single(bound.Cards, card => card.SubjectId == "spell:42").SlotFromRight);
        var frame = Assert.IsType<W101CoachFrame>(bound.Frame);
        W101CoachResult advice = new(1, new(frame.Context, "17", "spell:42"));
        Assert.Equal(477, W101CombatShimmer.Resolve(advice, frame)!.Value.X, precision: 3);

        var shifted = Context(42, 43, 41);
        var rebound = Assert.IsType<W101CoachFrame>(Bind(shifted with
        {
            DuelCandidates = shifted.DuelCandidates! with { Round = 4 }
        }).Frame);
        Assert.Null(W101CombatShimmer.Resolve(advice, rebound));
        Assert.Equal(544, W101CombatShimmer.Resolve(new(1, advice.Suggestion! with { Context = rebound.Context }),
            rebound)!.Value.X, precision: 3);
    }

    [Fact]
    public void WithholdsOnMissingIdentityPositionsSelectedCardAndSkew()
    {
        var context = Context(41, 42, 43);
        Assert.Equal("spell-instance-or-selection-unconfirmed", Bind(Context(41, 42, 42)).State);
        Assert.Equal("wizard-owner-unconfirmed", Bind(context, owner: "18").State);
        Assert.Equal("frame-observation-skew", Bind(context, photoTime: 4151).State);
        Assert.Equal("full-visual-hand-unconfirmed", Bind(context, ImageHand with { Cards = [ImageHand.Cards[0]] }).State);
        var fields = context.FieldCandidates!;
        Assert.Equal("spell-instance-or-selection-unconfirmed", Bind(context with
        {
            FieldCandidates = fields with { Cards = [fields.Cards[0] with { CheckedCandidate = true }, .. fields.Cards[1..]] }
        }).State);
        Assert.Equal("card-row-geometry-disagrees", Bind(context, ImageHand with
        {
            Cards = [.. ImageHand.Cards[..2], new(2, new(489, 275, 64, 96))]
        }).State);
    }

    [Fact]
    public void GrayedInstanceKeepsItsSlotButCannotReceiveASuggestion()
    {
        var context = Context(41, 42, 43);
        var fields = context.FieldCandidates!;
        var frame = Assert.IsType<W101CoachFrame>(Bind(context with
        {
            FieldCandidates = fields with
            {
                Cards = [fields.Cards[0] with { GrayedCandidate = true, CastableCandidate = false }, .. fields.Cards[1..]]
            }
        }).Frame);
        Assert.Equal(3, frame.Cards.Length);
        Assert.Null(W101CombatShimmer.Resolve(new(1, new(frame.Context, "17", "spell:41")), frame));
    }

    [Fact]
    public void RejectedInstanceKeepsItsPhysicalSlotButSuppliesNoIdentity()
    {
        var context = Context(41, 42, 43);
        var fields = context.FieldCandidates!;
        var missing = fields with { Cards = fields.Cards[1..] };
        Assert.Equal("full-observed-hand-unconfirmed", Bind(context with { FieldCandidates = missing }).State);
        var reviewed = missing with { Rejected = [new(fields.Cards[0].ControlIndex, "card", "type-mismatch")] };
        var bound = Bind(context with { FieldCandidates = reviewed });
        var frame = Assert.IsType<W101CoachFrame>(bound.Frame);
        Assert.Equal(2, frame.Cards.Length);
        Assert.Equal(2, Assert.Single(bound.Cards, card => card.SubjectId == "spell:42").SlotFromRight);
        Assert.Null(W101CombatShimmer.Resolve(new(1, new(frame.Context, "17", "spell:41")), frame));
    }
}
