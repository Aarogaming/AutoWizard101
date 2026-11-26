using Xunit;
using ProjectMaelstrom.Utilities;

namespace ProjectMaelstrom.Tests;

/// <summary>Doctrine policy tests: synthetic frames/decisions only. No window, lease, input,
/// capture or gameplay outcome is involved.</summary>
public class MaelstromDoctrineTests
{
    private static DoctrineFrame Frame(bool expected = true, bool loading = false, bool focused = true,
        bool fresh = true, bool identity = true, bool hold = false, double timeMs = 100)
        => new("GameResult", expected, loading, focused, fresh, identity, hold, timeMs);

    [Fact]
    public void ExpectedFrame_Continues()
    {
        var result = FramePolicy.Evaluate(Frame());
        Assert.Equal(FrameVerdict.Expected, result.Verdict);
        Assert.Equal(FrameAction.Continue, result.Action);
    }

    [Theory]
    [InlineData(true, false, true, false, true, false, FrameVerdict.FocusLost, FrameAction.WaitForQuiet)]
    [InlineData(true, true, false, false, true, false, FrameVerdict.Stale, FrameAction.Hold)]
    [InlineData(true, true, true, true, true, false, FrameVerdict.Loading, FrameAction.Hold)]
    [InlineData(true, true, true, false, false, false, FrameVerdict.Unknown, FrameAction.Requalify)]
    [InlineData(true, true, true, false, true, true, FrameVerdict.Unknown, FrameAction.Stop)]
    public void UnexpectedFrames_HoldOrStop(bool expected, bool focused, bool fresh, bool loading,
        bool identity, bool hold, FrameVerdict verdict, FrameAction action)
    {
        var result = FramePolicy.Evaluate(Frame(expected, loading, focused, fresh, identity, hold));
        Assert.Equal(verdict, result.Verdict);
        Assert.Equal(action, result.Action);
    }

    [Fact]
    public void InvalidClock_FailsClosed()
    {
        Assert.Equal(FrameAction.Stop, FramePolicy.Evaluate(Frame(timeMs: double.NaN)).Action);
    }

    [Fact]
    public void RecoveryLadder_RequiresVerificationBeforeResume()
    {
        Assert.Equal(RecoveryStep.ResumeWithCountdown,
            RecoveryPolicy.Decide(FrameVerdict.Expected, true, true, true));
        Assert.Equal(RecoveryStep.Reobserve,
            RecoveryPolicy.Decide(FrameVerdict.FocusLost, true, true, true));
        Assert.Equal(RecoveryStep.Reobserve,
            RecoveryPolicy.Decide(FrameVerdict.Unknown, false, false, true));
        Assert.Equal(RecoveryStep.Fail,
            RecoveryPolicy.Decide(FrameVerdict.Unknown, false, false, false));
    }

    [Fact]
    public void RepeatRule_RequiresVerificationAndBudget()
    {
        Assert.Equal(RepeatDecision.Continue, RepeatPolicy.Decide(true, true, true, false, 1, 3, 100, 1000));
        Assert.Equal(RepeatDecision.Finalize, RepeatPolicy.Decide(false, true, true, false, 1, 3, 100, 1000));
        Assert.Equal(RepeatDecision.Finalize, RepeatPolicy.Decide(true, true, true, false, 3, 3, 100, 1000));
        Assert.Equal(RepeatDecision.Stop, RepeatPolicy.Decide(true, true, true, true, 1, 3, 100, 1000));
        Assert.Equal(RepeatDecision.Stop, RepeatPolicy.Decide(true, false, true, false, 1, 3, 100, 1000));
    }
}
