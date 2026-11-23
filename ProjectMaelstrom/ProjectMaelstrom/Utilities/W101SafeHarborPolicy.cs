namespace ProjectMaelstrom.Utilities;

internal enum W101SafeHarborArea { Unknown, VerifiedSafe, VerifiedUnsafe }

internal enum W101SafeHarborDecision
{
    Stop,
    InputRecoveryRequired,
    WaitForOperator,
    WaitForObservation,
    ReturnToCombat,
    WaitForQualifiedEscape,
    Escape,
    GoHome,
    GoCommons,
    EnsureIdle
}

internal readonly record struct W101SafeHarborPort(bool Authorized, bool? Available, bool LandingQualified)
{
    internal bool CanUse => Authorized && Available == true && LandingQualified;
}

internal sealed record W101SafeHarborState
{
    internal bool StopRequested { get; init; }
    internal bool UserTakeover { get; init; }
    internal bool WatchdogTripped { get; init; }
    internal bool ReleaseVerified { get; init; }
    internal bool OperatorPaused { get; init; }
    internal bool TargetVerified { get; init; }
    internal bool InputOwned { get; init; }
    internal bool Focused { get; init; }
    internal bool ObservationFresh { get; init; }
    internal bool ActionPending { get; init; }
    internal bool? Loading { get; init; }
    internal bool? InCombat { get; init; }
    internal bool Settled { get; init; }
    internal W101SafeHarborArea Area { get; init; }
    internal bool? PatrolClear { get; init; }
    internal bool EscapeQualified { get; init; }
    internal W101SafeHarborPort Home { get; init; }
    internal W101SafeHarborPort Commons { get; init; }
}

/// <summary>Proposes recovery from one scoped observation. The existing input owner
/// must recheck live readiness and verify the outcome of any dispatched proposal.</summary>
internal static class W101SafeHarborPolicy
{
    internal static W101SafeHarborDecision Decide(W101SafeHarborState state)
    {
        if (state.StopRequested || state.UserTakeover || state.WatchdogTripped)
            return W101SafeHarborDecision.Stop;
        if (!state.ReleaseVerified)
            return W101SafeHarborDecision.InputRecoveryRequired;
        if (state.OperatorPaused)
            return W101SafeHarborDecision.WaitForOperator;
        if (!state.TargetVerified || !state.InputOwned || !state.Focused || !state.ObservationFresh ||
            state.ActionPending || state.Loading != false || state.InCombat is null)
            return W101SafeHarborDecision.WaitForObservation;
        if (state.InCombat == true)
            return W101SafeHarborDecision.ReturnToCombat;
        if (!state.Settled || state.PatrolClear is null ||
            state.Area is not (W101SafeHarborArea.VerifiedSafe or W101SafeHarborArea.VerifiedUnsafe))
            return W101SafeHarborDecision.WaitForObservation;
        if (state.Area == W101SafeHarborArea.VerifiedSafe && state.PatrolClear == true)
            return W101SafeHarborDecision.EnsureIdle;
        if (state.EscapeQualified)
            return W101SafeHarborDecision.Escape;
        if (state.Home.CanUse)
            return W101SafeHarborDecision.GoHome;
        return state.Commons.CanUse
            ? W101SafeHarborDecision.GoCommons
            : W101SafeHarborDecision.WaitForQualifiedEscape;
    }
}
