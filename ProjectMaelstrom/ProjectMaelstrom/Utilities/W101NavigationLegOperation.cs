using System.Globalization;
using System.Text.Json;
using ProjectMaelstrom.Data;
using ProjectMaelstrom.Routing;

namespace ProjectMaelstrom.Utilities;

/// <summary>
/// Observed live or simulated world pose for epoch-fenced single-leg navigation.
/// </summary>
internal sealed record W101NavigationPose(
    string Zone,
    double X,
    double Y,
    double Z,
    double YawRad,
    long TransitionEpoch,
    bool Loading,
    bool InCombat = false,
    string? ActivePrompt = null);

/// <summary>
/// Outcome of steering toward a single intra-zone waypoint under <see cref="GameInputLease"/>.
/// </summary>
internal sealed record W101WaypointStepResult(
    bool Reached,
    bool Stalled,
    bool InterruptedByCombat,
    bool ReleasedAllKeys,
    W101NavigationPose EndPose);

/// <summary>
/// Parsed Rust <c>PlannedNavigationLeg</c> returned by <c>nav.plan-leg</c>.
/// </summary>
internal sealed record W101PlannedLegView(
    string LegKind,
    JsonElement Payload,
    string Rationale);

/// <summary>
/// Trusted runtime callbacks for <see cref="W101NavigationLegOperation"/>.
/// </summary>
internal sealed record W101NavigationLegRuntime(
    Func<WizwalkerTarget, bool> IsCurrent,
    Func<uint> Activity,
    Func<WizwalkerTarget, uint, bool> Ready,
    Func<DataBorrow> BorrowTruth,
    Func<W101NavigationPose> ReadPose,
    Func<OperationContext, string, Func<bool>, CancellationToken, Task<RoutineReceipt>> SendKeyPulse,
    Func<OperationContext, (double X, double Y, double Z), string, Func<bool>, CancellationToken, Task<W101WaypointStepResult>> MoveTowardWaypoint,
    Func<double> Clock,
    Func<int, CancellationToken, Task> Delay,
    Func<OperationContext, string, int, string, int, Func<bool>, CancellationToken, Task<bool>>? ExecuteReverseTurn = null,
    MaelstromCapabilityRouter? Router = null,
    string? PackAssetDirectory = null,
    MaelstromDataHub? Hub = null);

internal sealed record W101NavigationLegLimits(
    int TimeoutSeconds = 60,
    int PollMilliseconds = 150,
    int MaxTransitionPolls = 40,
    int MaxStallRecoveriesPerLeg = 3);

/// <summary>
/// Bounded Single-Epoch Navigation, Fast-Travel Bookmark, Stall-Ladder, and Anchor-Distillation
/// Executor (<c>w101.navigation-leg</c>).
/// Decomposes multi-zone progression goals into one verified <c>TransitionEpoch</c> leg at a time,
/// places/recalls Location Marks around maintenance/training detours, handles mid-transit street
/// combat pulls with verified key release, escalates geometry stalls through a 3-stage recovery
/// ladder, and distills newly discovered Tier-2 Quest Arrow targets into <c>world_topology.json</c>.
/// </summary>
internal static class W101NavigationLegOperation
{
    internal const string Id = "w101.navigation-leg";
    internal const string Version = "w101-navigation-leg-v1";

    internal static PreparedDeckJob Prepare(
        WizwalkerTarget target,
        bool enableActions,
        W101ProgressionDecisionView goalDecision,
        W101NavigationLegRuntime runtime,
        W101ProgressionSessionState? session = null,
        W101NavigationLegLimits? limits = null,
        IReadOnlyDictionary<string, string>? sourcePins = null)
    {
        if (!enableActions)
            throw new InvalidOperationException("Navigation leg actions are disabled; enable explicitly.");
        ArgumentNullException.ThrowIfNull(goalDecision);
        ArgumentNullException.ThrowIfNull(runtime);
        limits ??= new();
        if (limits.TimeoutSeconds is < 5 or > 300 || limits.PollMilliseconds is < 20 or > 5000 ||
            limits.MaxTransitionPolls is < 1 or > 400 || limits.MaxStallRecoveriesPerLeg is < 1 or > 5)
            throw new InvalidDataException("Invalid navigation leg timeout, poll, or stall limit.");
        if (target.Handle <= 0 || target.ProcessId <= 0 || target.StartedUtcTicks <= 0 ||
            target.ProcessName != "WizardGraphicalClient" || !Path.IsPathFullyQualified(target.ImagePath) ||
            target.ImageSha256 is not { Length: 64 } || !target.ImageSha256.All(Uri.IsHexDigit) || !runtime.IsCurrent(target))
            throw new InvalidOperationException("Select the exact current Wizard101 process instance.");

        var pins = sourcePins?.ToDictionary(p => p.Key, p => p.Value, StringComparer.OrdinalIgnoreCase)
            ?? new(StringComparer.OrdinalIgnoreCase);
        pins[Path.GetFullPath(target.ImagePath)] = target.ImageSha256;
        var request = OperationRequestSnapshot.Freeze(new(
            Guid.NewGuid().ToString("N"),
            Id,
            Version,
            limits.TimeoutSeconds + 5,
            true,
            W101QuestStep.TargetBinding(target),
            pins));
        var activeSession = session ?? new W101ProgressionSessionState();
        var frozenLimits = limits;
        return new(request, (context, token) => RunAsync(context, target, goalDecision, runtime, activeSession, frozenLimits, token));
    }

    internal static W101PlannedLegView? ParsePlannedLegJson(string legJson)
    {
        if (string.IsNullOrWhiteSpace(legJson))
            return null;
        try
        {
            using var doc = JsonDocument.Parse(legJson);
            var root = doc.RootElement;
            if (root.TryGetProperty("error", out _))
                return null;
            if (root.ValueKind == JsonValueKind.Object)
            {
                foreach (var prop in root.EnumerateObject())
                {
                    string rationale = prop.Value.ValueKind == JsonValueKind.Object &&
                                       prop.Value.TryGetProperty("rationale", out var rEl)
                        ? (rEl.GetString() ?? string.Empty)
                        : (prop.Value.ValueKind == JsonValueKind.Object &&
                           prop.Value.TryGetProperty("reason", out var rsEl)
                            ? (rsEl.GetString() ?? string.Empty)
                            : string.Empty);
                    return new W101PlannedLegView(prop.Name, prop.Value.Clone(), rationale);
                }
            }
            return null;
        }
        catch (JsonException)
        {
            return null;
        }
    }

    private static async Task<OperationOutcome> RunAsync(
        OperationContext context,
        WizwalkerTarget target,
        W101ProgressionDecisionView goalDecision,
        W101NavigationLegRuntime runtime,
        W101ProgressionSessionState session,
        W101NavigationLegLimits limits,
        CancellationToken cancellation)
    {
        using var deadline = new CancellationTokenSource(TimeSpan.FromSeconds(limits.TimeoutSeconds));
        using var bounded = CancellationTokenSource.CreateLinkedTokenSource(cancellation, deadline.Token);
        var token = bounded.Token;

        double started = runtime.Clock();
        uint baseline = runtime.Activity();
        string reportPath = Path.Combine(context.Directory, "navigation-leg.json");
        var receipts = new List<object>();
        var state = OperationState.Completed;
        string reason = "navigation-leg-completed";
        var hub = runtime.Hub ?? runtime.Router?.Hub;
        (string? Zone, string? Target) activeGoal = (
            ReadString(goalDecision.ActionPayload, "zone") ?? ReadString(goalDecision.ActionPayload, "target_zone"),
            ReadString(goalDecision.ActionPayload, "target") ?? ReadString(goalDecision.ActionPayload, "target_mob") ?? ReadString(goalDecision.ActionPayload, "milestone"));

        bool Ready() =>
            !token.IsCancellationRequested &&
            context.Request.WritesGame &&
            !context.Request.DelegatedInput &&
            context.Input is { CanDispatch: true } &&
            ReferenceEquals(context.Input, GameInputLease.Current) &&
            runtime.IsCurrent(target) &&
            runtime.Activity() == baseline &&
            runtime.Ready(target, baseline) &&
            double.IsFinite(started) &&
            double.IsFinite(runtime.Clock()) &&
            runtime.Clock() >= started &&
            runtime.Clock() - started < limits.TimeoutSeconds * 1000.0;

        try
        {
            if (!Ready())
            {
                state = OperationState.Failed;
                reason = "navigation-target-owner-or-activity-changed";
            }
            else
            {
                var borrow = runtime.BorrowTruth();
                var initialPose = runtime.ReadPose();
                if (borrow.Loading || initialPose.Loading)
                {
                    state = OperationState.Failed;
                    reason = "navigation-cannot-start-while-loading";
                }
                else
                {
                    var leg = await PlanLegAsync(borrow, initialPose, goalDecision, session, runtime, token).ConfigureAwait(false);
                    if (leg is null)
                    {
                        state = OperationState.Failed;
                        reason = "navigation-leg-plan-unavailable";
                    }
                    else
                    {
                        activeGoal = (
                            activeGoal.Zone ?? ReadString(leg.Payload, "expected_destination_zone") ?? ReadString(leg.Payload, "next_zone"),
                            activeGoal.Target ?? ReadString(leg.Payload, "target_name") ?? ReadString(leg.Payload, "target_mob") ?? ReadString(leg.Payload, "label"));
                        SyncNavigationIntentToHub(hub, activeGoal.Zone, activeGoal.Target, session);
                        hub?.PublishActions(a => a with
                        {
                            ActiveOperationId = context.Request.Id,
                            ActiveActionKind = $"nav.leg:{leg.LegKind}",
                            ActiveTargetId = activeGoal.Target ?? activeGoal.Zone ?? leg.LegKind,
                        });
                        (state, reason) = await ExecutePlannedLegWithStallLadderAsync(
                            context,
                            leg,
                            initialPose,
                            borrow,
                            goalDecision,
                            runtime,
                            session,
                            limits,
                            Ready,
                            receipts,
                            token).ConfigureAwait(false);
                    }
                }
            }
        }
        catch (OperationCanceledException)
        {
            state = deadline.IsCancellationRequested ? OperationState.TimedOut : OperationState.Cancelled;
            reason = deadline.IsCancellationRequested ? "navigation-leg-deadline-exceeded" : "navigation-leg-cancelled";
        }
        catch (Exception ex)
        {
            state = receipts.Count > 0 ? OperationState.Unknown : OperationState.Failed;
            reason = ex.Message.Length <= 300 ? ex.Message : ex.Message[..300];
        }

        if (context.Input?.RecoveryRequired == true)
        {
            state = OperationState.CleanupFailed;
            reason = "navigation-input-recovery-required";
        }

        bool cleanupConfirmed = context.Input?.RecoveryRequired != true;
        SyncNavigationIntentToHub(hub, activeGoal.Zone, activeGoal.Target, session);
        hub?.PublishActions(a => a with
        {
            ActiveOperationId = null,
            ActiveActionKind = null,
            ActiveTargetId = null,
            LastReceiptId = context.Request.Id,
            LastReceiptAction = Id,
            LastReceiptAccepted = state == OperationState.Completed,
            LastReceiptReleased = cleanupConfirmed,
            LastReceiptSummary = reason,
        });

        GameExperiments.WriteAtomic(reportPath, new
        {
            schemaVersion = 1,
            operationId = context.Request.Id,
            target,
            state,
            reason,
            activeBookmark = session.ActiveDetourBookmark,
            blockedEdges = session.BlockedNavigationEdges.Select(e => new { from = e.From, to = e.To }).ToArray(),
            distilledAnchors = session.DistilledAnchors.ToArray(),
            consecutiveStalls = session.ConsecutiveNavStalls,
            receipts,
            cleanupConfirmed,
            elapsedMs = runtime.Clock() - started,
        });

        return new OperationOutcome(state, reason, [reportPath]);
    }

    private static async Task<(OperationState State, string Reason)> ExecutePlannedLegWithStallLadderAsync(
        OperationContext context,
        W101PlannedLegView leg,
        W101NavigationPose startPose,
        DataBorrow borrow,
        W101ProgressionDecisionView goalDecision,
        W101NavigationLegRuntime runtime,
        W101ProgressionSessionState session,
        W101NavigationLegLimits limits,
        Func<bool> ready,
        List<object> receipts,
        CancellationToken token)
    {
        switch (leg.LegKind)
        {
            case "HoldInPlace":
                receipts.Add(new { kind = leg.LegKind, rationale = leg.Rationale });
                return (OperationState.Failed, $"navigation-hold-in-place:{leg.Rationale}");

            case "ExecuteFastTravel":
                return await RunFastTravelLegAsync(context, leg, startPose, runtime, session, limits, ready, receipts, token).ConfigureAwait(false);

            case "ExecuteStallRecovery":
                return await RunExplicitStallRecoveryAsync(context, leg, startPose, runtime, session, limits, ready, receipts, token).ConfigureAwait(false);

            case "TransitToPortal":
            case "ApproachInZoneTarget":
            case "SeekAndPullMobs":
            case "CollectOpportunisticNode":
                return await RunWaypointLegAsync(
                    context,
                    leg,
                    startPose,
                    borrow,
                    goalDecision,
                    runtime,
                    session,
                    limits,
                    ready,
                    receipts,
                    token).ConfigureAwait(false);

            default:
                return (OperationState.Failed, $"unsupported-navigation-leg:{leg.LegKind}");
        }
    }

    private static async Task<(OperationState State, string Reason)> RunFastTravelLegAsync(
        OperationContext context,
        W101PlannedLegView leg,
        W101NavigationPose startPose,
        W101NavigationLegRuntime runtime,
        W101ProgressionSessionState session,
        W101NavigationLegLimits limits,
        Func<bool> ready,
        List<object> receipts,
        CancellationToken token)
    {
        string ftAction = ReadString(leg.Payload, "action") ?? "RecallToCommons";
        bool placeMarkFirst = ReadBool(leg.Payload, "place_mark_first") ?? false;
        string expectedZone = ReadString(leg.Payload, "expected_destination_zone") ?? "COMMONS";
        long startEpoch = startPose.TransitionEpoch;

        if (placeMarkFirst)
        {
            var markReceipt = await runtime.SendKeyPulse(context, "M", ready, token).ConfigureAwait(false);
            receipts.Add(new { step = "place-mark", key = "M", markReceipt });
            if (!markReceipt.InputReleased)
            {
                context.Input!.RequireRecovery("Location Mark key release was not confirmed.");
                return (OperationState.CleanupFailed, "mark-key-release-unconfirmed");
            }
            if (!markReceipt.Accepted)
                return (OperationState.Failed, "mark-key-dispatch-rejected");

            if (leg.Payload.TryGetProperty("bookmark_to_push", out var bmEl) && bmEl.ValueKind == JsonValueKind.Object)
            {
                session.ActiveDetourBookmark = new W101DetourBookmarkState(
                    OriginZone: ReadString(bmEl, "origin_zone") ?? startPose.Zone,
                    OriginX: ReadDouble(bmEl, "origin_x") ?? startPose.X,
                    OriginY: ReadDouble(bmEl, "origin_y") ?? startPose.Y,
                    OriginZ: ReadDouble(bmEl, "origin_z") ?? startPose.Z,
                    MarkPlaced: ReadBool(bmEl, "mark_placed") ?? true,
                    Reason: ReadString(bmEl, "reason") ?? "Pre-detour bookmark");
            }
            session.InMaintenanceDetour = true;
        }

        string recallKey = ftAction switch
        {
            "RecallToMark" => "R",
            "RecallToHome" => "HOME",
            _ => "END",
        };

        var ftReceipt = await runtime.SendKeyPulse(context, recallKey, ready, token).ConfigureAwait(false);
        receipts.Add(new { step = "fast-travel", action = ftAction, key = recallKey, expectedZone, ftReceipt });
        if (!ftReceipt.InputReleased)
        {
            context.Input!.RequireRecovery($"Fast-travel ({recallKey}) key release was not confirmed.");
            return (OperationState.CleanupFailed, "fast-travel-key-release-unconfirmed");
        }
        if (!ftReceipt.Accepted)
            return (OperationState.Failed, $"fast-travel-dispatch-rejected:{ftAction}");

        var settledPose = await AwaitEpochTransitionAsync(startEpoch, expectedZone, runtime, limits, token).ConfigureAwait(false);
        if (settledPose is null)
            return (OperationState.Failed, $"fast-travel-epoch-transition-unverified:{expectedZone}");

        session.ConsecutiveNavStalls = 0;
        if (ftAction == "RecallToMark")
        {
            session.ActiveDetourBookmark = null;
            session.InMaintenanceDetour = false;
        }

        (runtime.Hub ?? runtime.Router?.Hub)?.PublishContext(c => c with
        {
            TransitionEpoch = Math.Max(c.TransitionEpoch, settledPose.TransitionEpoch),
            Zone = !string.IsNullOrWhiteSpace(settledPose.Zone) ? settledPose.Zone : c.Zone,
            Loading = settledPose.Loading,
            Grounded = !settledPose.Loading,
        });

        receipts.Add(new
        {
            step = "fast-travel-verified",
            action = ftAction,
            startEpoch,
            settledEpoch = settledPose.TransitionEpoch,
            settledZone = settledPose.Zone,
        });
        return (OperationState.Completed, $"fast-travel-completed:{ftAction}->{settledPose.Zone}");
    }

    private static async Task<(OperationState State, string Reason)> RunWaypointLegAsync(
        OperationContext context,
        W101PlannedLegView leg,
        W101NavigationPose startPose,
        DataBorrow borrow,
        W101ProgressionDecisionView goalDecision,
        W101NavigationLegRuntime runtime,
        W101ProgressionSessionState session,
        W101NavigationLegLimits limits,
        Func<bool> ready,
        List<object> receipts,
        CancellationToken token)
    {
        var waypoints = ReadWaypoints(leg.Payload);
        string guidanceTier = ReadString(leg.Payload, "guidance_tier") ?? "Tier1CertifiedCorridor";
        long startEpoch = startPose.TransitionEpoch;
        var currentPose = startPose;

        for (int wpIdx = 0; wpIdx < waypoints.Count; wpIdx++)
        {
            var wp = waypoints[wpIdx];
            bool waypointCompleted = false;

            while (!waypointCompleted)
            {
                if (!ready())
                    return (OperationState.Failed, "navigation-ready-lost-mid-leg");

                var stepResult = await runtime.MoveTowardWaypoint(context, wp, guidanceTier, ready, token).ConfigureAwait(false);
                currentPose = stepResult.EndPose;
                receipts.Add(new
                {
                    step = "move-waypoint",
                    legKind = leg.LegKind,
                    guidanceTier,
                    waypointIndex = wpIdx,
                    target = new { x = wp.X, y = wp.Y, z = wp.Z },
                    reached = stepResult.Reached,
                    stalled = stepResult.Stalled,
                    interruptedByCombat = stepResult.InterruptedByCombat,
                    releasedAllKeys = stepResult.ReleasedAllKeys,
                });

                if (!stepResult.ReleasedAllKeys)
                {
                    context.Input!.RequireRecovery("Movement key release was not confirmed after waypoint step.");
                    return (OperationState.CleanupFailed, "movement-key-release-unconfirmed");
                }

                // Mid-transit street combat pull: keys are verified released -> hand control cleanly back to ProgressionConductor!
                if (stepResult.InterruptedByCombat || stepResult.EndPose.InCombat)
                {
                    return (OperationState.Completed, "interrupted-by-combat-keys-released");
                }

                if (stepResult.Reached)
                {
                    session.ConsecutiveNavStalls = 0;
                    waypointCompleted = true;
                    break;
                }

                if (stepResult.Stalled)
                {
                    session.ConsecutiveNavStalls++;
                    var recoveryLeg = await PlanLegAsync(borrow, currentPose, goalDecision, session, runtime, token).ConfigureAwait(false);
                    if (recoveryLeg is null || recoveryLeg.LegKind != "ExecuteStallRecovery")
                        return (OperationState.Failed, "stall-recovery-plan-unavailable");

                    var (recState, recReason, stage3Triggered) = await ExecuteStallRecoveryStepAsync(
                        context,
                        recoveryLeg,
                        currentPose,
                        runtime,
                        session,
                        limits,
                        ready,
                        receipts,
                        token).ConfigureAwait(false);

                    if (recState != OperationState.Completed)
                        return (recState, recReason);

                    if (stage3Triggered || session.ConsecutiveNavStalls > limits.MaxStallRecoveriesPerLeg)
                    {
                        // Stage 3 blocked the snagged edge and reset stall count -> finish leg cleanly so conductor replans!
                        return (OperationState.Completed, recReason);
                    }

                    currentPose = runtime.ReadPose();
                    continue;
                }

                return (OperationState.Failed, "waypoint-not-reached-without-stall-or-combat");
            }
        }

        // Post-waypoint arrival actions by leg kind
        if (leg.LegKind == "TransitToPortal")
        {
            string? requiredPrompt = ReadString(leg.Payload, "required_prompt");
            string nextZone = ReadString(leg.Payload, "next_zone") ?? string.Empty;
            if (!string.IsNullOrWhiteSpace(requiredPrompt))
            {
                var interactReceipt = await runtime.SendKeyPulse(context, "X", ready, token).ConfigureAwait(false);
                receipts.Add(new { step = "portal-interact", prompt = requiredPrompt, interactReceipt });
                if (!interactReceipt.InputReleased)
                {
                    context.Input!.RequireRecovery("Portal interact key release was not confirmed.");
                    return (OperationState.CleanupFailed, "portal-interact-key-release-unconfirmed");
                }
            }

            var settledPose = await AwaitEpochTransitionAsync(startEpoch, nextZone, runtime, limits, token).ConfigureAwait(false);
            if (settledPose is null)
                return (OperationState.Failed, $"portal-epoch-transition-unverified:{nextZone}");

            (runtime.Hub ?? runtime.Router?.Hub)?.PublishContext(c => c with
            {
                TransitionEpoch = Math.Max(c.TransitionEpoch, settledPose.TransitionEpoch),
                Zone = !string.IsNullOrWhiteSpace(settledPose.Zone) ? settledPose.Zone : c.Zone,
                Loading = settledPose.Loading,
                Grounded = !settledPose.Loading,
            });

            receipts.Add(new
            {
                step = "portal-transition-verified",
                startEpoch,
                settledEpoch = settledPose.TransitionEpoch,
                settledZone = settledPose.Zone,
            });
            return (OperationState.Completed, $"portal-leg-completed:{settledPose.Zone}");
        }

        if (leg.LegKind == "ApproachInZoneTarget")
        {
            string targetName = ReadString(leg.Payload, "target_name") ?? string.Empty;
            string? requiredPrompt = ReadString(leg.Payload, "required_prompt");
            bool isSigil = ReadBool(leg.Payload, "is_sigil") ?? false;
            bool distillOnArrival = ReadBool(leg.Payload, "distill_anchor_on_arrival") ?? false;

            if (distillOnArrival && !string.IsNullOrWhiteSpace(targetName))
            {
                await DistillArrivedAnchorAsync(
                    currentPose,
                    targetName,
                    currentPose.ActivePrompt ?? requiredPrompt,
                    isSigil,
                    runtime,
                    session,
                    receipts,
                    token).ConfigureAwait(false);
            }

            if (isSigil || !string.IsNullOrWhiteSpace(currentPose.ActivePrompt) || !string.IsNullOrWhiteSpace(requiredPrompt))
            {
                var interactReceipt = await runtime.SendKeyPulse(context, "X", ready, token).ConfigureAwait(false);
                receipts.Add(new { step = "target-interact", targetName, isSigil, interactReceipt });
                if (!interactReceipt.InputReleased)
                {
                    context.Input!.RequireRecovery("Target interact key release was not confirmed.");
                    return (OperationState.CleanupFailed, "target-interact-key-release-unconfirmed");
                }
            }

            return (OperationState.Completed, $"approached-target:{targetName}");
        }

        if (leg.LegKind == "CollectOpportunisticNode")
        {
            string label = ReadString(leg.Payload, "label") ?? "collectible";
            var collectReceipt = await runtime.SendKeyPulse(context, "X", ready, token).ConfigureAwait(false);
            receipts.Add(new { step = "collect-node", label, collectReceipt });
            if (!collectReceipt.InputReleased)
            {
                context.Input!.RequireRecovery("Collectible interact key release was not confirmed.");
                return (OperationState.CleanupFailed, "collectible-key-release-unconfirmed");
            }
            return (OperationState.Completed, $"collected-node:{label}");
        }

        return (OperationState.Completed, $"seek-mobs-completed:{ReadString(leg.Payload, "target_mob")}");
    }

    private static async Task<(OperationState State, string Reason)> RunExplicitStallRecoveryAsync(
        OperationContext context,
        W101PlannedLegView leg,
        W101NavigationPose startPose,
        W101NavigationLegRuntime runtime,
        W101ProgressionSessionState session,
        W101NavigationLegLimits limits,
        Func<bool> ready,
        List<object> receipts,
        CancellationToken token)
    {
        var (state, reason, _) = await ExecuteStallRecoveryStepAsync(
            context,
            leg,
            startPose,
            runtime,
            session,
            limits,
            ready,
            receipts,
            token).ConfigureAwait(false);
        return (state, reason);
    }

    private static async Task<(OperationState State, string Reason, bool Stage3Triggered)> ExecuteStallRecoveryStepAsync(
        OperationContext context,
        W101PlannedLegView recoveryLeg,
        W101NavigationPose currentPose,
        W101NavigationLegRuntime runtime,
        W101ProgressionSessionState session,
        W101NavigationLegLimits limits,
        Func<bool> ready,
        List<object> receipts,
        CancellationToken token)
    {
        if (!recoveryLeg.Payload.TryGetProperty("recovery", out var recEl) || recEl.ValueKind != JsonValueKind.Object)
            return (OperationState.Failed, "malformed-stall-recovery-payload", false);

        foreach (var prop in recEl.EnumerateObject())
        {
            string stageName = prop.Name;
            var stageBody = prop.Value;

            if (stageName == "Stage1ReverseAndTurn")
            {
                int reverseMs = (int)(ReadDouble(stageBody, "reverse_ms") ?? 400);
                string turnDir = ReadString(stageBody, "turn_direction") ?? "Right";
                int turnMs = (int)(ReadDouble(stageBody, "turn_ms") ?? 350);
                bool releasedOk;
                if (runtime.ExecuteReverseTurn is not null)
                {
                    releasedOk = await runtime.ExecuteReverseTurn(context, "S", reverseMs, turnDir, turnMs, ready, token).ConfigureAwait(false);
                }
                else
                {
                    var backReceipt = await runtime.SendKeyPulse(context, "S", ready, token).ConfigureAwait(false);
                    string turnKey = turnDir.Equals("Left", StringComparison.OrdinalIgnoreCase) ? "A" : "D";
                    var turnReceipt = await runtime.SendKeyPulse(context, turnKey, ready, token).ConfigureAwait(false);
                    releasedOk = backReceipt.InputReleased && turnReceipt.InputReleased;
                }
                receipts.Add(new { step = "stall-stage-1", reverseMs, turnDir, turnMs, releasedOk });
                if (!releasedOk)
                {
                    context.Input!.RequireRecovery("Stage-1 stall reverse/turn key release was not confirmed.");
                    return (OperationState.CleanupFailed, "stall-stage1-release-unconfirmed", false);
                }
                return (OperationState.Completed, "stall-stage1-executed", false);
            }

            if (stageName == "Stage2LateralBypassWaypoint")
            {
                double bx = ReadDouble(stageBody, "bypass_x") ?? currentPose.X;
                double by = ReadDouble(stageBody, "bypass_y") ?? currentPose.Y;
                double bz = ReadDouble(stageBody, "bypass_z") ?? currentPose.Z;
                var bypassStep = await runtime.MoveTowardWaypoint(context, (bx, by, bz), "StallStage2Bypass", ready, token).ConfigureAwait(false);
                receipts.Add(new { step = "stall-stage-2", bypass = new { x = bx, y = by, z = bz }, bypassStep.Reached, bypassStep.ReleasedAllKeys });
                if (!bypassStep.ReleasedAllKeys)
                {
                    context.Input!.RequireRecovery("Stage-2 lateral bypass key release was not confirmed.");
                    return (OperationState.CleanupFailed, "stall-stage2-release-unconfirmed", false);
                }
                return (OperationState.Completed, "stall-stage2-bypass-executed", false);
            }

            if (stageName == "Stage3BlockEdgeAndReset")
            {
                string blockedFrom = ReadString(stageBody, "blocked_from") ?? currentPose.Zone;
                string blockedTo = ReadString(stageBody, "blocked_to") ?? "UNKNOWN";
                if (!session.BlockedNavigationEdges.Any(e =>
                        e.From.Equals(blockedFrom, StringComparison.OrdinalIgnoreCase) &&
                        e.To.Equals(blockedTo, StringComparison.OrdinalIgnoreCase)))
                {
                    session.BlockedNavigationEdges.Add((blockedFrom, blockedTo));
                }
                session.ConsecutiveNavStalls = 0;

                string? recommendedFt = ReadString(stageBody, "recommended_fast_travel");
                receipts.Add(new
                {
                    step = "stall-stage-3-block-edge",
                    blockedFrom,
                    blockedTo,
                    corridorGrade = "Blocked",
                    recommendedFastTravel = recommendedFt,
                });

                if (!string.IsNullOrWhiteSpace(recommendedFt))
                {
                    string key = recommendedFt switch
                    {
                        "RecallToMark" => "R",
                        "RecallToHome" => "HOME",
                        _ => "END",
                    };
                    var resetReceipt = await runtime.SendKeyPulse(context, key, ready, token).ConfigureAwait(false);
                    if (!resetReceipt.InputReleased)
                    {
                        context.Input!.RequireRecovery("Stage-3 reset fast-travel key release was not confirmed.");
                        return (OperationState.CleanupFailed, "stall-stage3-reset-release-unconfirmed", true);
                    }
                    if (resetReceipt.Accepted)
                    {
                        string expectedResetZone = recommendedFt == "RecallToCommons" ? "COMMONS" : string.Empty;
                        await AwaitEpochTransitionAsync(currentPose.TransitionEpoch, expectedResetZone, runtime, limits, token).ConfigureAwait(false);
                    }
                }

                return (OperationState.Completed, $"stall-stage3-edge-blocked:{blockedFrom}->{blockedTo}", true);
            }
        }

        return (OperationState.Failed, "unknown-stall-recovery-stage", false);
    }

    private static async Task<W101PlannedLegView?> PlanLegAsync(
        DataBorrow borrow,
        W101NavigationPose pose,
        W101ProgressionDecisionView goalDecision,
        W101ProgressionSessionState session,
        W101NavigationLegRuntime runtime,
        CancellationToken token)
    {
        string reqJson = W101ProgressionConductorOperation.BuildNavigationLegRequestFromBorrow(
            borrow,
            goalDecision,
            session,
            poseOverride: pose);

        string legJson;
        if (runtime.Router is not null)
        {
            var routed = await runtime.Router.DispatchAsync(
                new CapabilityRequest("nav.plan-leg", CombatTurnRequestJson: reqJson),
                token).ConfigureAwait(false);
            legJson = routed.Payload as string ?? string.Empty;
        }
        else
        {
            legJson = MaelstromRustBridge.PlanNavigationLegJson(reqJson);
        }

        return ParsePlannedLegJson(legJson);
    }

    private static async Task DistillArrivedAnchorAsync(
        W101NavigationPose arrivedPose,
        string targetName,
        string? observedPrompt,
        bool isSigil,
        W101NavigationLegRuntime runtime,
        W101ProgressionSessionState session,
        List<object> receipts,
        CancellationToken token)
    {
        string distillReq = JsonSerializer.Serialize(new
        {
            zone = arrivedPose.Zone,
            target_name = targetName,
            x = arrivedPose.X,
            y = arrivedPose.Y,
            z = arrivedPose.Z,
            observed_prompt = observedPrompt,
            is_sigil = isSigil,
        });

        bool persisted = false;
        if (runtime.Router is not null)
        {
            var outcome = await runtime.Router.DispatchAsync(
                new CapabilityRequest(
                    "nav.distill-anchor",
                    AssetDirectory: runtime.PackAssetDirectory,
                    CombatTurnRequestJson: distillReq),
                token).ConfigureAwait(false);
            persisted = outcome.Executed;
        }
        else
        {
            string updatedJson = MaelstromRustBridge.DistillTopologyAnchorJson(distillReq);
            persisted = !string.IsNullOrWhiteSpace(updatedJson) && !updatedJson.Contains("\"error\"", StringComparison.Ordinal);
            if (persisted)
            {
                runtime.Hub?.PublishWorldTopologyPack(updatedJson);
                if (!string.IsNullOrWhiteSpace(runtime.PackAssetDirectory))
                {
                    string fullDir = Path.GetFullPath(runtime.PackAssetDirectory);
                    Directory.CreateDirectory(fullDir);
                    File.WriteAllText(Path.Combine(fullDir, "world_topology.json"), updatedJson);
                }
            }
        }

        if (persisted)
        {
            string key = $"{arrivedPose.Zone}/{targetName}";
            if (!session.DistilledAnchors.Contains(key, StringComparer.OrdinalIgnoreCase))
                session.DistilledAnchors.Add(key);

            (runtime.Hub ?? runtime.Router?.Hub)?.PublishKnowledge(k =>
            {
                var existing = k.DistilledAnchors?.ToList() ?? [];
                if (!existing.Contains(key, StringComparer.OrdinalIgnoreCase))
                    existing.Add(key);
                return k with { DistilledAnchors = existing };
            });
        }

        receipts.Add(new
        {
            step = "distill-arrived-anchor",
            zone = arrivedPose.Zone,
            targetName,
            coords = new { x = arrivedPose.X, y = arrivedPose.Y, z = arrivedPose.Z },
            persisted,
        });
    }

    private static async Task<W101NavigationPose?> AwaitEpochTransitionAsync(
        long startEpoch,
        string expectedZone,
        W101NavigationLegRuntime runtime,
        W101NavigationLegLimits limits,
        CancellationToken token)
    {
        for (int poll = 0; poll < limits.MaxTransitionPolls; poll++)
        {
            var pose = runtime.ReadPose();
            if (!pose.Loading && pose.TransitionEpoch > startEpoch &&
                (string.IsNullOrWhiteSpace(expectedZone) || ZonesMatch(pose.Zone, expectedZone)))
            {
                return pose;
            }
            await runtime.Delay(limits.PollMilliseconds, token).ConfigureAwait(false);
        }
        return null;
    }

    private static bool ZonesMatch(string actualZone, string expectedZone)
    {
        string normActual = NormalizeAlphaNum(actualZone);
        string normExpected = NormalizeAlphaNum(expectedZone);
        return normActual.Length > 0 &&
               (normActual.Contains(normExpected, StringComparison.OrdinalIgnoreCase) ||
                normExpected.Contains(normActual, StringComparison.OrdinalIgnoreCase));
    }

    private static string NormalizeAlphaNum(string s) =>
        new(s.Where(char.IsLetterOrDigit).Select(char.ToUpperInvariant).ToArray());

    private static IReadOnlyList<(double X, double Y, double Z)> ReadWaypoints(JsonElement payload)
    {
        var list = new List<(double, double, double)>();
        if (payload.TryGetProperty("waypoints", out var wpsEl) && wpsEl.ValueKind == JsonValueKind.Array)
        {
            foreach (var item in wpsEl.EnumerateArray())
            {
                if (item.ValueKind == JsonValueKind.Array && item.GetArrayLength() >= 3 &&
                    item[0].TryGetDouble(out double x) &&
                    item[1].TryGetDouble(out double y) &&
                    item[2].TryGetDouble(out double z))
                {
                    list.Add((x, y, z));
                }
            }
        }
        else if (payload.TryGetProperty("waypoint", out var wpEl) &&
                 wpEl.ValueKind == JsonValueKind.Array && wpEl.GetArrayLength() >= 3 &&
                 wpEl[0].TryGetDouble(out double sx) &&
                 wpEl[1].TryGetDouble(out double sy) &&
                 wpEl[2].TryGetDouble(out double sz))
        {
            list.Add((sx, sy, sz));
        }
        return list;
    }

    private static string? ReadString(JsonElement el, string prop) =>
        el.ValueKind == JsonValueKind.Object && el.TryGetProperty(prop, out var v) && v.ValueKind == JsonValueKind.String
            ? v.GetString()
            : null;

    private static bool? ReadBool(JsonElement el, string prop) =>
        el.ValueKind == JsonValueKind.Object && el.TryGetProperty(prop, out var v)
            ? v.ValueKind switch
            {
                JsonValueKind.True => true,
                JsonValueKind.False => false,
                _ => null,
            }
            : null;

    private static double? ReadDouble(JsonElement el, string prop) =>
        el.ValueKind == JsonValueKind.Object && el.TryGetProperty(prop, out var v) &&
        v.ValueKind == JsonValueKind.Number && v.TryGetDouble(out double d) && double.IsFinite(d)
            ? d
            : null;

    private static void SyncNavigationIntentToHub(
        MaelstromDataHub? hub,
        string? targetZone,
        string? targetName,
        W101ProgressionSessionState session)
    {
        if (hub is null)
            return;

        hub.PublishIntent(cur => cur with
        {
            ActiveQuestTarget = !string.IsNullOrWhiteSpace(targetName) ? targetName : cur.ActiveQuestTarget,
            ActiveQuestZone = !string.IsNullOrWhiteSpace(targetZone) ? targetZone : cur.ActiveQuestZone,
            InMaintenanceDetour = session.InMaintenanceDetour,
            DetourMarkPlaced = session.ActiveDetourBookmark?.MarkPlaced ?? false,
            DetourOriginZone = session.ActiveDetourBookmark?.OriginZone,
            DetourOriginXyz = session.ActiveDetourBookmark is { } bm ? new[] { bm.OriginX, bm.OriginY, bm.OriginZ } : null,
            DetourReason = session.ActiveDetourBookmark?.Reason,
            BlockedNavigationEdges = session.BlockedNavigationEdges.Select(e => new[] { e.From, e.To }).ToArray(),
            ConsecutiveNavStalls = Math.Max(0, session.ConsecutiveNavStalls),
        });
    }
}
