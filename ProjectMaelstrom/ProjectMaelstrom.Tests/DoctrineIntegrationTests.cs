using Xunit;
using ProjectMaelstrom.Utilities;

namespace ProjectMaelstrom.Tests;

/// <summary>Routine-migration pattern: one synthetic session composes frame policy → recovery
/// ladder → injected host action → journal → repeat rule. No lease, window, input or outcome.</summary>
public class DoctrineIntegrationTests
{
    [Fact]
    public void UnexpectedFocusFrame_HoldsThenReobservesBeforeAnyResume()
    {
        var directory = Path.Combine(Path.GetTempPath(), "doctrine-integration-" + Guid.NewGuid().ToString("N"));
        try
        {
            var journal = new DoctrineJournal(directory);
            var frame = new DoctrineFrame("DanceSigil", true, false, false, true, true, false, 100);
            var (verdict, action) = FramePolicy.Evaluate(frame);
            Assert.Equal(FrameVerdict.FocusLost, verdict);
            Assert.Equal(FrameAction.WaitForQuiet, action);

            var recovery = RecoveryPolicy.Decide(verdict, quietSustained: true,
                requalified: false, cleanupVerified: true);
            Assert.Equal(RecoveryStep.Reobserve, recovery);

            var calls = new List<string>();
            var receipt = DoctrineRecoveryRunner.Run(recovery, new(
                () => { calls.Add("reobserve"); return true; },
                () => { calls.Add("resume"); return true; },
                () => { calls.Add("idle"); return true; }));
            Assert.True(receipt.Performed);
            Assert.Equal(["reobserve"], calls); // no resume happened before fresh evidence

            journal.Append(new(1, 100, verdict, action, recovery, RepeatDecision.Stop,
                "integration", "held-until-quiet"));
            Assert.Single(journal.Read());

            var repeat = DoctrineRepeatSession.Decide(new(true, true, true, false, 1, 3, 100, 1000));
            Assert.Equal(RepeatDecision.Continue, repeat); // decision only; no loop ran here
        }
        finally { if (Directory.Exists(directory)) Directory.Delete(directory, true); }
    }

    [Fact]
    public void UncertainCleanup_EendsWithFailAndNoHostCall()
    {
        var calls = 0;
        var recovery = RecoveryPolicy.Decide(FrameVerdict.Unknown, false, false, false);
        Assert.Equal(RecoveryStep.Fail, recovery);
        var receipt = DoctrineRecoveryRunner.Run(recovery, new(
            () => { calls++; return true; }, () => { calls++; return true; }, () => { calls++; return true; }));
        Assert.False(receipt.Performed);
        Assert.Equal(0, calls);
    }
}
