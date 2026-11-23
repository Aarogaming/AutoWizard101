using ProjectMaelstrom.Utilities;

namespace ProjectMaelstrom.Tests;

public sealed class W101SafeHarborPolicyTests
{
    [Fact]
    public void LiveDeckCannotDealSafeHarborAsAnAvailableRoutine()
    {
        var routine = Assert.Single(JobDeckRoutines.Create(), routine => routine.Info.Id == "w101.safe-harbor");
        Assert.False(routine.Info.Available);
    }

    private static readonly W101SafeHarborPort AvailablePort = new(true, true, true);

    private static readonly W101SafeHarborState UnsafeOverworld = new()
    {
        ReleaseVerified = true,
        TargetVerified = true,
        InputOwned = true,
        Focused = true,
        ObservationFresh = true,
        Loading = false,
        InCombat = false,
        Settled = true,
        Area = W101SafeHarborArea.VerifiedUnsafe,
        PatrolClear = false
    };

    [Fact]
    public void StopTakeoverAndWatchdogOverrideAvailableRecovery()
    {
        var state = UnsafeOverworld with { EscapeQualified = true, Home = AvailablePort };

        AssertDecision(W101SafeHarborDecision.Stop, state with { StopRequested = true });
        AssertDecision(W101SafeHarborDecision.Stop, state with { UserTakeover = true });
        AssertDecision(W101SafeHarborDecision.Stop, state with { WatchdogTripped = true });
    }

    [Fact]
    public void UnverifiedReleaseAndOperatorPauseDoNotDispatch()
    {
        var state = UnsafeOverworld with { Home = AvailablePort };

        AssertDecision(W101SafeHarborDecision.InputRecoveryRequired, state with { ReleaseVerified = false });
        AssertDecision(W101SafeHarborDecision.WaitForOperator, state with { OperatorPaused = true });
    }

    [Fact]
    public void LostReadinessAndPendingActionsWaitForFreshObservations()
    {
        var state = UnsafeOverworld with { Home = AvailablePort };

        foreach (var unavailable in new[]
        {
            state with { Focused = false },
            state with { ObservationFresh = false },
            state with { TargetVerified = false },
            state with { InputOwned = false },
            state with { Loading = true },
            state with { Loading = null },
            state with { InCombat = null },
            state with { Settled = false },
            state with { Area = W101SafeHarborArea.Unknown },
            state with { PatrolClear = null },
            state with { ActionPending = true }
        })
            AssertDecision(W101SafeHarborDecision.WaitForObservation, unavailable);

        AssertDecision(W101SafeHarborDecision.GoHome, state);
    }

    [Fact]
    public void ActiveCombatReturnsToCombatInsteadOfPortingOrIdling()
    {
        var state = UnsafeOverworld with
        {
            InCombat = true,
            Area = W101SafeHarborArea.Unknown,
            PatrolClear = null,
            EscapeQualified = true,
            Home = AvailablePort
        };

        AssertDecision(W101SafeHarborDecision.ReturnToCombat, state);
    }

    [Fact]
    public void QualifiedPathPrecedesHomeAndCommons()
    {
        var state = UnsafeOverworld with { EscapeQualified = true, Home = AvailablePort, Commons = AvailablePort };

        AssertDecision(W101SafeHarborDecision.Escape, state);
        AssertDecision(W101SafeHarborDecision.GoHome, state with { EscapeQualified = false });
        AssertDecision(W101SafeHarborDecision.GoCommons, state with
        {
            EscapeQualified = false,
            Home = AvailablePort with { Available = false }
        });
    }

    [Fact]
    public void PortRequiresPermissionAvailableControlAndQualifiedDestination()
    {
        foreach (var unavailable in new[]
        {
            AvailablePort with { Authorized = false },
            AvailablePort with { Available = null },
            AvailablePort with { Available = false },
            AvailablePort with { LandingQualified = false }
        })
        {
            AssertDecision(W101SafeHarborDecision.WaitForQualifiedEscape,
                UnsafeOverworld with { Home = unavailable, Commons = unavailable });
        }
    }

    [Fact]
    public void AfterCombatIdleRequiresVerifiedSafeAreaAndClearPatrolCoverage()
    {
        var area = UnsafeOverworld with { Area = W101SafeHarborArea.VerifiedSafe };

        AssertDecision(W101SafeHarborDecision.WaitForObservation, area with { PatrolClear = null });
        AssertDecision(W101SafeHarborDecision.WaitForQualifiedEscape, area);
        AssertDecision(W101SafeHarborDecision.WaitForQualifiedEscape, UnsafeOverworld with { PatrolClear = true });
        AssertDecision(W101SafeHarborDecision.EnsureIdle, area with { PatrolClear = true });
    }

    private static void AssertDecision(W101SafeHarborDecision expected, W101SafeHarborState state) =>
        Assert.Equal(expected, W101SafeHarborPolicy.Decide(state));
}
