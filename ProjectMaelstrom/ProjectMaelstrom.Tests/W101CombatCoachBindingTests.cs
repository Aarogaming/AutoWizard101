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

    [Theory]
    [InlineData(1)]
    [InlineData(2)]
    public void OneRestingInteriorGapNeedsFourMeasuredEdges(int scale)
    {
        using var image = new Bitmap(440 * scale, 180 * scale);
        using var graphics = Graphics.FromImage(image);
        Rectangle Box(int slot) => new((350 - 70 * (slot - 1)) * scale, 52 * scale, 60 * scale, 90 * scale);
        var observed = new[] { 5, 2, 1, 4 }.Select(i => new W101VisibleHandCard(i, Box(i))).ToArray();
        foreach (var card in observed) graphics.FillRectangle(Brushes.White, card.Bounds);
        var hand = new W101VisibleHand("aligned", 5, observed);
        Assert.Null(W101CombatHandPlacement.FindInteriorGap(image, hand));
        var actual = Box(3);
        actual.Offset(3 * scale, -2 * scale);
        graphics.FillRectangle(Brushes.White, actual);
        Assert.Equal(new W101VisibleHandCard(3, actual), W101CombatHandPlacement.FindInteriorGap(image, hand));
        Assert.Null(W101CombatHandPlacement.FindInteriorGap(image, hand with { HoverPreview = actual }));
        Assert.Null(W101CombatHandPlacement.FindInteriorGap(image, hand with { Cards = observed[..3] }));
        Assert.Null(W101CombatHandPlacement.FindInteriorGap(image, hand with { Cards = [.. observed[..2], new(3, actual), observed[3]] }));
    }

    [Fact]
    public void ArtworkMustMatchTheBackendNameInsideThisSlotAndPreservesEligibility()
    {
        using var image = new Bitmap(1282, 720);
        using var graphics = Graphics.FromImage(image);
        using var illustration = new Bitmap(Path.Combine(AppContext.BaseDirectory, "Resources", "Templates", "CombatHandArt", "Fire_Dragon-gray.png"));
        var slot = new W101VisibleHandCard(2, new(477, 320, 64, 96));
        var card = new W101CoachBoundCard("spell:42", 2, "Fire Dragon", false);
        var binding = new W101CoachBindingReview("bound", null, [card]);
        graphics.DrawImageUnscaled(illustration, slot.Bounds.Right + 5, slot.Bounds.Top + 10);
        Assert.Null(W101CombatCoachBinding.ConfirmSlotArtwork(image, slot, binding));
        graphics.DrawImageUnscaled(illustration, slot.Bounds.Left + 5, slot.Bounds.Top + 10);
        Assert.Null(W101CombatCoachBinding.ConfirmSlotArtwork(image, slot,
            binding with { Cards = [card with { TemplateName = "Satyr" }] }));
        foreach (var enabled in new[] { true, false })
        {
            var confirmed = W101CombatCoachBinding.ConfirmSlotArtwork(image, slot,
                binding with { Cards = [card with { Enabled = enabled }] });
            var result = Assert.Single(Assert.IsType<W101CoachBindingReview>(confirmed).Cards);
            Assert.Equal(card.SubjectId, result.SubjectId);
            Assert.Equal(enabled, result.Enabled);
            Assert.True(result.ArtworkSimilarity > .9);
        }
    }

    [Fact]
    public void RecordedDraftRequiresAPairedChoosePromptAndTheUsualFieldChecks()
    {
        var context = Context(41, 42, 43);
        var fields = context.FieldCandidates! with { LayoutId = "deimos-12fe6958-draft" };
        context = context with { FieldCandidates = fields };
        var prompt = W101CombatSelectionPrompt.Pair(W101CombatSelectionPrompt.Choose, context, "17", 100, 101);
        Assert.NotNull(prompt);
        Assert.False(W101CombatRuntime.ValidReviewCandidates(context));
        context = context with { ScreenPrompt = prompt };
        Assert.True(W101CombatRuntime.ValidReviewCandidates(context));
        Assert.False(W101CombatRuntime.ValidCandidates(context));
        Assert.Equal("planning-duel-unconfirmed", Bind(context).State);
        Assert.False(W101CombatRuntime.ValidReviewCandidates(context with
        {
            FieldCandidates = fields with { LayoutId = "unreviewed" }
        }));
        Assert.False(W101CombatRuntime.ValidReviewCandidates(context with
        {
            FieldCandidates = fields with { Cards = [fields.Cards[0] with { Accuracy = 101 }, .. fields.Cards[1..]] }
        }));
        Assert.Null(W101CombatSelectionPrompt.Pair(W101CombatSelectionPrompt.Choose, context, "18", 100, 101));
        Assert.Null(W101CombatSelectionPrompt.Pair(W101CombatSelectionPrompt.Choose, context, "17", 100, 1_500_101));
        Assert.False(W101CombatSelectionPrompt.CanChoose(context with { ScreenPrompt = prompt! with { Round = 3 } }));
        Assert.False(W101CombatSelectionPrompt.CanChoose(context with
        {
            FieldCandidates = fields with { Cards = [fields.Cards[0] with { CheckedCandidate = true }, .. fields.Cards[1..]] }
        }));
    }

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
    public void HoverBindsOnlyToTheIndependentlyExpandedInstance()
    {
        var context = Context(41, 42, 43, 44);
        context = context with
        {
            Controls = context.Controls.Select(control => control.Index switch
            {
                20 => control with { RawRectangle = [352, 16, 416, 112] },
                21 => control with { RawRectangle = [221, -32, 349, 160] },
                22 => control with { RawRectangle = [154, 16, 218, 112] },
                23 => control with { RawRectangle = [87, 16, 151, 112] },
                _ => control
            }).ToArray()
        };
        var hover = new Rectangle(445, 272, 128, 192);
        W101VisibleHand visible = new("aligned", 4,
            [new(1, new(576, 320, 64, 96)), new(3, new(378, 320, 64, 96)), new(4, new(311, 320, 64, 96))],
            HoverPreview: hover, HoverSlotFromRight: 2);
        Assert.Equal("full-visual-hand-unconfirmed", Bind(context, visible).State);

        W101CoachBindingReview Advisory(W101VisibleHand hand) => W101CombatCoachBinding.Bind(context, hand,
            new(1280, 720), "17", "snapshot", "image", 4000, 4050, allowHover: true);
        var review = Advisory(visible);
        var frame = Assert.IsType<W101CoachFrame>(review.Frame);
        var bounds = W101CombatShimmer.Resolve(new(1, new(frame.Context, "17", "spell:42")), frame);
        Assert.Equal(hover, Rectangle.Round(Assert.IsType<RectangleF>(bounds)));
        Assert.Equal("expanded-card-unconfirmed", Advisory(visible with { HoverSlotFromRight = 3 }).State);

        W101VisibleHand ShiftNeighbor(int pixels) => visible with
        {
            Cards = visible.Cards.Select(card => card.SlotFromRight == 3
                ? card with { Bounds = new(378 + pixels, 320, 64, 96) }
                : card).ToArray()
        };
        Assert.Equal("bound", Advisory(ShiftNeighbor(14)).State);
        Assert.Equal("card-row-geometry-disagrees", Advisory(ShiftNeighbor(16)).State);

        var transitioning = context with
        {
            Controls = context.Controls.Select(control => control.Index == 22
                ? control with { RawRectangle = [126, -24, 246, 156] }
                : control).ToArray()
        };
        Assert.Equal("expanded-card-unconfirmed", W101CombatCoachBinding.Bind(transitioning, visible,
            new(1280, 720), "17", "snapshot", "image", 4000, 4050, allowHover: true).State);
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
