namespace ProjectMaelstrom.Utilities;

/// <summary>One frame's qualified facts. Every value comes from the owning reader/scope; the
/// policy itself opens no process, window or capture and never sends input.</summary>
internal sealed record DoctrineFrame(string Scene, bool ExpectedScene, bool Loading, bool Focused,
    bool Fresh, bool IdentityCurrent, bool RecoveryHold, double TimeMs);

public enum FrameVerdict { Expected, Loading, FocusLost, Stale, Unknown }
public enum FrameAction { Continue, Hold, WaitForQuiet, Requalify, Stop }

/// <summary>P1/P2: classify a frame and hold input on anything unexpected. Never guess a scene
/// or an outcome; an unexpected frame is evidence for the recovery ladder, not a retry trigger.</summary>
internal static class FramePolicy
{
    internal static (FrameVerdict Verdict, FrameAction Action) Evaluate(DoctrineFrame frame)
    {
        if (!double.IsFinite(frame.TimeMs) || frame.TimeMs < 0)
            return (FrameVerdict.Unknown, FrameAction.Stop);
        if (frame.RecoveryHold)
            return (FrameVerdict.Unknown, FrameAction.Stop);
        if (!frame.Focused)
            return (FrameVerdict.FocusLost, FrameAction.WaitForQuiet);
        if (!frame.IdentityCurrent)
            return (FrameVerdict.Unknown, FrameAction.Requalify);
        if (!frame.Fresh)
            return (FrameVerdict.Stale, FrameAction.Hold);
        if (frame.Loading)
            return (FrameVerdict.Loading, FrameAction.Hold);
        if (!frame.ExpectedScene)
            return (FrameVerdict.Unknown, FrameAction.Requalify);
        return (FrameVerdict.Expected, FrameAction.Continue);
    }
}

public enum RecoveryStep { Reobserve, ResumeWithCountdown, FinalizeIdle, Fail }

/// <summary>P3: bounded recovery ladder. A hold, takeover or unverified cleanup ends the
/// routine; no step dispatches input or clears a recovery latch by itself.</summary>
internal static class RecoveryPolicy
{
    internal static RecoveryStep Decide(FrameVerdict verdict, bool quietSustained,
        bool requalified, bool cleanupVerified)
    {
        // Uncertain cleanup dominates every other step: never re-enter without a verified release.
        if (!cleanupVerified)
            return RecoveryStep.Fail;
        if (verdict == FrameVerdict.Expected && requalified)
            return RecoveryStep.ResumeWithCountdown;
        if (quietSustained && verdict is FrameVerdict.FocusLost or FrameVerdict.Loading or FrameVerdict.Stale)
            return RecoveryStep.Reobserve;
        if (verdict == FrameVerdict.Unknown && !requalified)
            return RecoveryStep.Reobserve;
        return RecoveryStep.FinalizeIdle;
    }
}

public enum RepeatDecision { Continue, Finalize, Stop }

/// <summary>P4: repeat only with independent post-game verification, a current owner/target,
/// budget remaining and no recovery hold. Any uncertainty ends the loop.</summary>
internal static class RepeatPolicy
{
    internal static RepeatDecision Decide(bool postGameVerified, bool ownerCurrent, bool targetCurrent,
        bool recoveryHold, int repeatsUsed, int maximumRepeats, long elapsedMs, long maximumMs)
    {
        if (recoveryHold || !ownerCurrent || !targetCurrent)
            return RepeatDecision.Stop;
        if (!postGameVerified || repeatsUsed >= maximumRepeats || maximumMs <= 0 || elapsedMs >= maximumMs)
            return RepeatDecision.Finalize;
        return RepeatDecision.Continue;
    }
}
