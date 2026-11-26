using Xunit;
using ProjectMaelstrom.Utilities;

namespace ProjectMaelstrom.Tests;

/// <summary>Doctrine adoption seams: journal, recovery runner and repeat session. Synthetic
/// delegates only — no lease, scope, window, input or gameplay outcome.</summary>
public class MaelstromDoctrineRuntimeTests
{
    private static DoctrineRecord Record(int sequence) => new(sequence, 100 + sequence,
        FrameVerdict.Expected, FrameAction.Continue, RecoveryStep.Reobserve,
        RepeatDecision.Continue, "test", null);

    [Fact]
    public void Journal_RoundTripsAndFailsClosedOnBudget()
    {
        var directory = Path.Combine(Path.GetTempPath(), "doctrine-" + Guid.NewGuid().ToString("N"));
        try
        {
            var journal = new DoctrineJournal(directory, maximumBytes: 4096);
            journal.Append(Record(1));
            journal.Append(Record(2));
            Assert.Equal([1, 2], journal.Read().Select(record => record.Sequence));
            var tiny = new DoctrineJournal(directory, maximumBytes: 1);
            Assert.Throws<InvalidDataException>(() => tiny.Append(Record(3)));
        }
        finally { if (Directory.Exists(directory)) Directory.Delete(directory, true); }
    }

    [Fact]
    public void RecoveryRunner_UsesOnlyInjectedActions()
    {
        var calls = new List<string>();
        var actions = new DoctrineRecoveryActions(
            () => { calls.Add("reobserve"); return true; },
            () => { calls.Add("resume"); return false; },
            () => { calls.Add("idle"); return true; });
        var first = DoctrineRecoveryRunner.Run(RecoveryStep.Reobserve, actions);
        var second = DoctrineRecoveryRunner.Run(RecoveryStep.ResumeWithCountdown, actions);
        Assert.True(first.Performed);
        Assert.Equal("visible-countdown-required", second.Reason);
        Assert.False(second.Performed);
        Assert.Equal(["reobserve", "resume"], calls);
    }

    [Fact]
    public void RecoveryRunner_NeverPerformsForHold()
    {
        var calls = 0;
        var receipt = DoctrineRecoveryRunner.Run(RecoveryStep.Fail, new(
            () => { calls++; return true; }, () => { calls++; return true; }, () => { calls++; return true; }));
        Assert.False(receipt.Performed);
        Assert.Equal(0, calls);
    }

    [Fact]
    public void RepeatSession_StopsOnUncertaintyAndBudget()
    {
        Assert.Equal(RepeatDecision.Continue, DoctrineRepeatSession.Decide(new(
            true, true, true, false, 1, 3, 100, 1000)));
        Assert.Equal(RepeatDecision.Stop, DoctrineRepeatSession.Decide(new(
            true, true, true, true, 1, 3, 100, 1000)));
        Assert.Equal(RepeatDecision.Finalize, DoctrineRepeatSession.Decide(new(
            false, true, true, false, 1, 3, 100, 1000)));
        Assert.Equal(RepeatDecision.Finalize, DoctrineRepeatSession.Decide(new(
            true, true, true, false, 3, 3, 100, 1000)));
    }
}
