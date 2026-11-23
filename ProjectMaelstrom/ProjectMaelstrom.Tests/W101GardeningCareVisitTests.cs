using ProjectMaelstrom.Utilities;

namespace ProjectMaelstrom.Tests;

public sealed class W101GardeningCareVisitTests
{
    private static readonly RoutineBinding Binding = new("wizard-instance", "capture-geometry", "one-plot-visit");

    private static W101GardeningCareVisit Visit() => new(Binding, "plot-one", "water", "selected-water-spell", maximumCost: 12);

    private static W101GardeningObservation Ready(double time) => new(new(time, "fixture", Binding, true, true, true, true, true),
        "plot-one", "water", true, "selected-water-spell", 8, 10, false);

    [Theory]
    [InlineData("different-plant")]
    [InlineData("wrong-need")]
    [InlineData("unknown-need-state")]
    [InlineData("wrong-spell")]
    [InlineData("unknown-energy")]
    [InlineData("low-energy")]
    [InlineData("unknown-cost")]
    [InlineData("over-budget")]
    [InlineData("zero-cost")]
    [InlineData("unknown-cooldown")]
    [InlineData("cooldown-active")]
    [InlineData("loading")]
    [InlineData("stale")]
    [InlineData("unverified-spell-control")]
    public void MissingOrIneligiblePreconditionsWithholdTheCast(string scenario)
    {
        var frame = Ready(100);
        var sample = scenario switch
        {
            "different-plant" => frame with { PlantId = "plot-two" },
            "wrong-need" => frame with { NeedId = "music" },
            "unknown-need-state" => frame with { NeedPresent = null },
            "wrong-spell" => frame with { SelectedSpellId = "music-spell" },
            "unknown-energy" => frame with { Energy = null },
            "low-energy" => frame with { Energy = 7 },
            "unknown-cost" => frame with { ObservedCost = null },
            "over-budget" => frame with { ObservedCost = 13, Energy = 15 },
            "zero-cost" => frame with { ObservedCost = 0 },
            "unknown-cooldown" => frame with { CooldownActive = null },
            "cooldown-active" => frame with { CooldownActive = true },
            "loading" => frame with { Loading = true },
            "stale" => frame with { Frame = frame.Frame with { Fresh = false } },
            "unverified-spell-control" => frame with { Frame = frame.Frame with { ControlVerified = false } },
            _ => throw new ArgumentOutOfRangeException(nameof(scenario))
        };
        var result = Visit().Observe(sample);
        Assert.False(result.IsProposal);
        Assert.False(result.Completed);
    }

    [Fact]
    public void OneCastRequiresReleaseAndIndependentCompletionOfTheSameNeed()
    {
        var visit = Visit();
        var proposal = visit.Observe(Ready(100));
        Assert.Equal(W101GardeningCareVisit.CastAction, proposal.ActionId);
        W101GardeningObservation Cleared(double time, string? proposalId)
        {
            var sample = Ready(time);
            return sample with { NeedPresent = false, Frame = sample.Frame with { OutcomeForProposalId = proposalId } };
        }
        Assert.False(visit.Observe(Cleared(200, proposal.ProposalId)).Completed);
        visit.RecordReceipt(new(proposal.ProposalId!, proposal.ActionId!, 250, true, true));
        Assert.False(visit.Observe(Cleared(250, proposal.ProposalId)).Completed);
        Assert.False(visit.Observe(Cleared(260, proposal.ProposalId) with { PlantId = "plot-two" }).Completed);
        Assert.False(visit.Observe(Cleared(270, "other-proposal")).Completed);
        var completed = visit.Observe(Cleared(300, proposal.ProposalId));
        Assert.True(completed.Completed);
        Assert.False(visit.Observe(Ready(500)).IsProposal);
    }

    [Theory]
    [InlineData(false, true, false)]
    [InlineData(true, false, false)]
    [InlineData(true, true, true)]
    public void RejectedReceiptMissingReleaseOrCancellationPreventsCompletion(bool accept, bool release, bool cancel)
    {
        var visit = Visit();
        var proposal = visit.Observe(Ready(100));
        visit.RecordReceipt(new(proposal.ProposalId!, proposal.ActionId!, 150, accept, release));
        var sample = Ready(200);
        var decision = visit.Observe(sample with
        {
            NeedPresent = false,
            Frame = sample.Frame with { Cancelled = cancel, OutcomeForProposalId = proposal.ProposalId }
        });
        Assert.True(decision.Stopped);
        Assert.False(decision.Completed);
        Assert.False(visit.Observe(Ready(300)).IsProposal);
    }
}
