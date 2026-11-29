using ProjectMaelstrom.Utilities;

namespace ProjectMaelstrom.Tests;

public sealed class W101AutomaticCombatRecordingTests
{
    [Fact]
    public void WaitsThroughAnimationsAndLoadingAndRearmsOnlyAfterVerifiedExit()
    {
        var trigger = new W101CombatRecordingTrigger();
        Assert.Equal(W101RecordingDecision.Wait, trigger.Observe(1, 100, W101RecordingScene.Overworld));
        Assert.Equal(W101RecordingDecision.Wait, trigger.Observe(2, 600, W101RecordingScene.Planning));
        Assert.Equal(W101RecordingDecision.Start, trigger.Observe(3, 1100, W101RecordingScene.Planning));
        Assert.Equal(W101RecordingDecision.Wait, trigger.Observe(4, 8400, W101RecordingScene.Unknown));
        Assert.Equal(W101RecordingDecision.Wait, trigger.Observe(5, 15000, W101RecordingScene.Unknown));
        Assert.Equal(W101RecordingDecision.Wait, trigger.Observe(6, 15500, W101RecordingScene.Overworld));
        Assert.Equal(W101RecordingDecision.Wait, trigger.Observe(7, 16000, W101RecordingScene.Planning));
        Assert.True(trigger.InEncounter);
        Assert.Equal(W101RecordingDecision.Wait, trigger.Observe(8, 16500, W101RecordingScene.Overworld));
        Assert.Equal(W101RecordingDecision.Wait, trigger.Observe(9, 17000, W101RecordingScene.Overworld));
        Assert.Equal(W101RecordingDecision.VerifiedExit, trigger.Observe(10, 17500, W101RecordingScene.Overworld));
        Assert.False(trigger.InEncounter);
        Assert.Equal(W101RecordingDecision.Wait, trigger.Observe(11, 18000, W101RecordingScene.Planning));
        Assert.Equal(W101RecordingDecision.Start, trigger.Observe(12, 18500, W101RecordingScene.Planning));
    }

    [Fact]
    public void DuplicateAndStaleFramesCannotCompleteTheTrigger()
    {
        var trigger = new W101CombatRecordingTrigger();
        Assert.Equal(W101RecordingDecision.Wait, trigger.Observe(1, 100, W101RecordingScene.Planning));
        Assert.Equal(W101RecordingDecision.Wait, trigger.Observe(1, 700, W101RecordingScene.Planning));
        Assert.Equal(W101RecordingDecision.Wait, trigger.Observe(2, 100, W101RecordingScene.Planning));
        Assert.Equal(W101RecordingDecision.Wait, trigger.Observe(3, 3500, W101RecordingScene.Planning));
        Assert.Equal(W101RecordingDecision.Start, trigger.Observe(4, 4000, W101RecordingScene.Planning));
    }
}
