using ProjectMaelstrom.Utilities;

namespace ProjectMaelstrom.Tests;

public sealed class W101CombatCoachContinuityTests
{
    private static (W101CoachBindingReview Binding, W101CoachResult Advice) Sample(long ms, float x = .4f,
        int round = 2, bool visible = true, bool discarded = false)
    {
        W101CoachContext context = new($"snapshot-{ms}", "wizard", "duel", round, ms);
        W101CoachHandInstance[] hand = discarded ? [new("recommended", true), new("second", true), new("fourth", true)]
            : [new("recommended", true), new("second", true), new("third", true), new("fourth", true)];
        W101CoachFrame? frame = visible ? new(1, context, ms, "wizard", true, false, 1280, 720, "",
            [new("recommended", true, new(x, .5f, .1f, .2f))]) : null;
        return (new(visible ? "bound" : "full-visual-hand-unconfirmed", frame, [], new(context, hand)),
            new(1, new(context, "wizard", "recommended")));
    }

    [Fact]
    public void HidesDuringExpansionAndRecoversOnFreshSameInstanceGeometry()
    {
        var tracker = new W101CombatCoachContinuity();
        var before = Sample(1000);
        var initial = tracker.Advance(1000, before.Binding, before.Advice);
        Assert.Equal("new-advice", initial.State);

        var ambiguous = Sample(1120, visible: false);
        var hidden = tracker.Advance(1120, ambiguous.Binding, ambiguous.Advice);
        Assert.Null(hidden.Arrow);
        var after = Sample(1180, x: .47f);
        Assert.Null(tracker.Advance(1180, after.Binding, before.Advice).Arrow);

        var confirmed = Sample(1230, x: .48f);
        var recovered = tracker.Advance(1230, confirmed.Binding, confirmed.Advice);
        Assert.Equal("recovered", recovered.State);
        Assert.Equal("recommended", recovered.CardSubjectId);
        Assert.Equal(110, recovered.RecoveryMs);
        Assert.True(recovered.Arrow!.Value.X > initial.Arrow!.Value.X);
    }

    [Theory]
    [InlineData(2, true)]
    [InlineData(3, false)]
    public void ChangedHandOrRoundStartsFreshEvenIfTheSameCardIsRecommended(int round, bool discarded)
    {
        var tracker = new W101CombatCoachContinuity();
        var before = Sample(1000);
        tracker.Advance(1000, before.Binding, before.Advice);
        var hidden = Sample(1050, visible: false);
        tracker.Advance(1050, hidden.Binding, null);

        var changed = Sample(1100, round: round, discarded: discarded);
        var waiting = tracker.Advance(1100, changed.Binding, before.Advice);
        Assert.Equal("withheld-hand-changed", waiting.State);
        Assert.Null(waiting.Arrow);

        var next = Sample(1150, round: round, discarded: discarded);
        var initialized = tracker.Advance(1150, next.Binding, next.Advice);
        Assert.Equal("new-advice", initialized.State);
        Assert.NotNull(initialized.Arrow);
        Assert.Null(initialized.RecoveryMs);
    }

    [Fact]
    public void RejectsOutOfOrderAndUnverifiedSamples()
    {
        var tracker = new W101CombatCoachContinuity();
        var before = Sample(1000);
        tracker.Advance(1000, before.Binding, before.Advice);
        Assert.Equal("withheld-out-of-order", tracker.Advance(1000, before.Binding, before.Advice).State);
        var next = Sample(1100);
        Assert.Equal("withheld-unverified-hand", tracker.Advance(1100, next.Binding with { Hand = null }, next.Advice).State);
        Assert.Null(tracker.Advance(1400, next.Binding, next.Advice).Arrow);
    }
}
