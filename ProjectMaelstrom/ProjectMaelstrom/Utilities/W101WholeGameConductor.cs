using System.Text.Json;
using ProjectMaelstrom.Data;
using ProjectMaelstrom.Routing;

namespace ProjectMaelstrom.Utilities;

/// <summary>
/// Unified host hardware/UI bindings supplying single-owner input primitives and optional domain
/// observers so <see cref="W101WholeGameConductor"/> can compose every Wizard101 automation domain
/// under one <see cref="MaelstromDataHub"/> and <see cref="MaelstromCapabilityRouter"/>.
/// </summary>
internal sealed record W101WholeGameBindings(
    WizwalkerTarget Target,
    Func<WizwalkerTarget, bool> IsCurrent,
    Func<uint> Activity,
    Func<WizwalkerTarget, uint, bool> Ready,
    MaelstromDataHub Hub,
    MaelstromCapabilityRouter Router,
    Func<OperationContext, string, Func<bool>, CancellationToken, Task<RoutineReceipt>> SendKeyPulse,
    Func<OperationContext, RectangleF, Func<bool>, CancellationToken, Task<RoutineReceipt>> ClickControl,
    Func<OperationContext, (double X, double Y, double Z), string, Func<bool>, CancellationToken, Task<W101WaypointStepResult>> MoveTowardWaypoint,
    Func<double> Clock,
    Func<long> UtcTicks,
    Func<int, CancellationToken, Task> Delay,
    Func<W101NavigationPose>? ReadNavigationPose = null,
    W101CombatTurnRuntime? CombatTurnRuntime = null,
    Func<OperationContext, CancellationToken, Task<W101DeckUiSnapshot>>? ObserveDeckUi = null,
    Func<OperationContext, CancellationToken, Task<W101InventoryUiSnapshot>>? ObserveInventoryUi = null,
    Func<OperationContext, CancellationToken, Task<W101SilverChestSnapshot>>? ObserveSilverChestUi = null,
    Func<OperationContext, CancellationToken, Task<W101FishingSnapshot>>? ObserveFishingPond = null,
    Func<OperationContext, CancellationToken, Task<W101FairgroundsMinigameSnapshot>>? ObserveFairgroundsGame = null,
    Func<OperationContext, RectangleF, bool, Func<bool>, CancellationToken, Task<RoutineReceipt>>? ClickMouseWithButton = null,
    Func<OperationContext, PointF, int, Func<bool>, CancellationToken, Task<RoutineReceipt>>? ChargeReleaseControl = null,
    Func<OperationContext, CancellationToken, Task<W101PetGameSnapshot>>? ObservePetGame = null,
    Func<Bitmap?>? CaptureCanaryTooltip = null,
    GardenCanaryRoiSpec? CanaryRoi = null,
    Func<OperationContext, int, Func<bool>, CancellationToken, Task<RoutineReceipt>>? SwitchWizardSlot = null,
    W101AcousticSplashListener? AcousticListener = null,
    W101SideActivityOptions? SideActivityOptions = null,
    W101CombatBattleLimits? CombatBattleLimits = null,
    Func<int, string?>? OverrideTickRequestJson = null,
    Func<int, string?>? ObserveCombatAnomalyJson = null,
    Func<int, string, string?>? BuildArrivedAnchorJson = null);

/// <summary>
/// Single-entry Whole-Game Composition Layer wiring Questing, Auto-Battle, Combat Aux (Pet Will-Cast /
/// Sideboard TC / Reshuffle), Deck Synthesis, Inventory Cleanup &amp; Lock Vision, Silver Chests,
/// Acoustic Fishing, 8-Game Fairgrounds, Pet Pavilion, 68-Plot Gardening / Daily Account Circuit,
/// and Castle Tapestry Fast-Travel together under one scheduler &amp; input owner.
/// </summary>
internal static class W101WholeGameConductor
{
    internal static PreparedDeckJob ComposeAutopilotJob(
        W101WholeGameBindings bindings,
        bool enableActions,
        W101AutopilotOptions? options = null,
        W101ProgressionSessionState? sessionState = null,
        IReadOnlyDictionary<string, string>? sourcePins = null)
    {
        ArgumentNullException.ThrowIfNull(bindings);
        var session = sessionState ?? new W101ProgressionSessionState();

        var silverChestRuntime = bindings.ObserveSilverChestUi is not null
            ? new W101SilverChestRuntime(
                bindings.IsCurrent,
                bindings.Activity,
                bindings.Ready,
                bindings.ObserveSilverChestUi,
                bindings.SendKeyPulse,
                bindings.ClickControl,
                bindings.Clock,
                bindings.Delay,
                bindings.Router)
            : null;

        var fishingRuntime = bindings.ObserveFishingPond is not null
            ? new W101FishingRuntime(
                bindings.IsCurrent,
                bindings.Activity,
                bindings.Ready,
                bindings.ObserveFishingPond,
                bindings.SendKeyPulse,
                bindings.ClickControl,
                bindings.Clock,
                bindings.Delay,
                bindings.Router,
                bindings.AcousticListener)
            : null;

        var fairgroundsRuntime = bindings.ObserveFairgroundsGame is not null
            ? new W101FairgroundsMinigameRuntime(
                bindings.IsCurrent,
                bindings.Activity,
                bindings.Ready,
                bindings.ObserveFairgroundsGame,
                bindings.SendKeyPulse,
                bindings.ClickMouseWithButton ?? ((ctx, rect, _, ready, tok) => bindings.ClickControl(ctx, rect, ready, tok)),
                bindings.Clock,
                bindings.Delay,
                bindings.Router,
                bindings.ChargeReleaseControl)
            : null;

        var sideRuntime = new W101SideActivityRuntime(
            bindings.IsCurrent,
            bindings.Activity,
            bindings.Ready,
            () => bindings.Hub.Borrow(),
            bindings.ReadNavigationPose ?? (() => new W101NavigationPose(bindings.Hub.Borrow().ContextDomain?.Zone ?? "COMMONS", 0, 0, 0, 0, bindings.Hub.Borrow().TransitionEpoch, false)),
            bindings.SendKeyPulse,
            bindings.ClickControl,
            bindings.MoveTowardWaypoint,
            bindings.Clock,
            bindings.Delay,
            bindings.Router,
            SilverChestRuntime: silverChestRuntime,
            FishingRuntime: fishingRuntime);

        Func<OperationContext, bool, bool, Func<bool>, CancellationToken, Task<OperationOutcome>>? combatRunner =
            bindings.CombatTurnRuntime is { } combatRt
                ? (childCtx, _, _, _, tok) =>
                {
                    var battleJob = W101CombatBattleOperation.Prepare(
                        bindings.Target,
                        enableActions,
                        combatRt with { Hub = combatRt.Hub ?? bindings.Hub },
                        bindings.CombatBattleLimits,
                        childCtx.Request.Pins,
                        onSpentCardsUpdated: spent =>
                        {
                            if (spent is { Count: > 0 } && session.ActiveDeckCards is { Count: > 0 })
                            {
                                var spentQueue = new List<string>(spent);
                                var remaining = new List<CombatCardState>(session.ActiveDeckCards.Count);
                                foreach (var card in session.ActiveDeckCards)
                                {
                                    int matchIdx = spentQueue.FindIndex(s => s.Equals(card.Name, StringComparison.OrdinalIgnoreCase));
                                    if (matchIdx >= 0)
                                    {
                                        spentQueue.RemoveAt(matchIdx);
                                        continue;
                                    }
                                    remaining.Add(card);
                                }
                                session.ActiveDeckCards = remaining;
                                bindings.Hub.PublishResources(r => r with { ActiveDeckCardCount = remaining.Count });
                            }
                        });
                    return battleJob.Execute(childCtx, tok);
                }
                : null;

        Func<OperationContext, string, Func<bool>, CancellationToken, Task<bool>> swapRunner = async (childCtx, targetTag, _, tok) =>
        {
            var borrow = bindings.Hub.Borrow();
            string school = string.IsNullOrWhiteSpace(borrow.ResourcesDomain?.WizardSchool) ? "Fire" : borrow.ResourcesDomain!.WizardSchool;
            int level = borrow.ResourcesDomain?.WizardLevel ?? 1;
            var plan = W101DeckApplyOperation.SynthesizePlan(school, level, targetTag);
            if (plan is null)
                return false;

            session.ActiveDeckTag = targetTag;
            session.ActiveDeckCards = [.. plan.TargetCombatCards];
            bindings.Hub.PublishIntent(i => i with { TargetDeckTag = targetTag });

            if (bindings.ObserveDeckUi is { } readDeckUi)
            {
                var deckRt = new W101DeckApplyRuntime(
                    bindings.IsCurrent,
                    bindings.Activity,
                    bindings.Ready,
                    readDeckUi,
                    bindings.SendKeyPulse,
                    bindings.ClickControl,
                    bindings.Clock,
                    bindings.Delay,
                    bindings.Router.Hub);
                var deckJob = W101DeckApplyOperation.Prepare(bindings.Target, enableActions, deckRt, plan, session, sourcePins: childCtx.Request.Pins);
                var deckDir = Path.Combine(childCtx.Directory, "deck-apply");
                Directory.CreateDirectory(deckDir);
                var deckOut = await deckJob.Execute(childCtx with { Directory = deckDir, Request = deckJob.Request }, tok).ConfigureAwait(false);
                return deckOut.State == OperationState.Completed;
            }
            return true;
        };

        Func<OperationContext, string, Func<bool>, CancellationToken, Task<OperationOutcome>>? invRunner =
            bindings.ObserveInventoryUi is { } readInvUi
                ? (childCtx, _, _, tok) =>
                {
                    var borrow = bindings.Hub.Borrow();
                    string school = string.IsNullOrWhiteSpace(borrow.ResourcesDomain?.WizardSchool) ? "Fire" : borrow.ResourcesDomain!.WizardSchool;
                    int level = borrow.ResourcesDomain?.WizardLevel ?? 1;
                    var invRt = new W101InventoryCleanupRuntime(
                        bindings.IsCurrent,
                        bindings.Activity,
                        bindings.Ready,
                        readInvUi,
                        bindings.SendKeyPulse,
                        bindings.ClickControl,
                        bindings.Clock,
                        bindings.Delay,
                        bindings.Router.Hub);
                    var invJob = W101InventoryCleanupOperation.Prepare(bindings.Target, enableActions, invRt, school, level, session, sourcePins: childCtx.Request.Pins);
                    return invJob.Execute(childCtx with { Request = invJob.Request }, tok);
                }
                : null;

        Func<OperationContext, Func<bool>, CancellationToken, Task<OperationOutcome>>? chestRunner =
            silverChestRuntime is not null
                ? (childCtx, _, tok) =>
                {
                    var job = W101SilverChestOperation.Prepare(bindings.Target, enableActions, silverChestRuntime, sourcePins: childCtx.Request.Pins);
                    return job.Execute(childCtx with { Request = job.Request }, tok);
                }
                : null;

        Func<OperationContext, Func<bool>, CancellationToken, Task<OperationOutcome>>? fishingRunner =
            fishingRuntime is not null
                ? (childCtx, _, tok) =>
                {
                    var job = W101FishingOperation.Prepare(bindings.Target, enableActions, fishingRuntime, sourcePins: childCtx.Request.Pins);
                    return job.Execute(childCtx with { Request = job.Request }, tok);
                }
                : null;

        Func<OperationContext, string, Func<bool>, CancellationToken, Task<OperationOutcome>>? fairgroundsRunner =
            fairgroundsRuntime is not null
                ? (childCtx, _, _, tok) =>
                {
                    var job = W101FairgroundsMinigameOperation.Prepare(bindings.Target, enableActions, fairgroundsRuntime, sourcePins: childCtx.Request.Pins);
                    return job.Execute(childCtx with { Request = job.Request }, tok);
                }
                : null;

        Func<OperationContext, Func<bool>, CancellationToken, Task<OperationOutcome>> sideRunner = (childCtx, _, tok) =>
        {
            var job = W101SideActivityOperation.Prepare(
                bindings.Target,
                enableActions,
                sideRuntime,
                session,
                bindings.SideActivityOptions,
                sourcePins: childCtx.Request.Pins);
            return job.Execute(childCtx with { Request = job.Request }, tok);
        };

        var autopilotRuntime = new W101AutopilotRuntime(
            bindings.IsCurrent,
            bindings.Activity,
            bindings.Ready,
            () => bindings.Hub.Borrow(),
            bindings.SendKeyPulse,
            bindings.ClickControl,
            bindings.MoveTowardWaypoint,
            bindings.Clock,
            bindings.Delay,
            bindings.Router,
            ExecuteCombatBattle: combatRunner,
            SwapDeckProfile: swapRunner,
            ExecuteSideActivity: sideRunner,
            BuildTickRequestJson: bindings.OverrideTickRequestJson,
            ExecuteInventoryCleanup: invRunner,
            ObserveCombatAnomalyJson: bindings.ObserveCombatAnomalyJson,
            BuildArrivedAnchorJson: bindings.BuildArrivedAnchorJson,
            ExecuteSilverChest: chestRunner,
            ExecuteFishingSession: fishingRunner,
            ExecuteFairgroundsMiniGame: fairgroundsRunner,
            UtcTicks: bindings.UtcTicks);

        return W101AutopilotOperation.Prepare(bindings.Target, enableActions, autopilotRuntime, options, sourcePins);
    }

    internal static PreparedDeckJob ComposeDailyCircuitJob(
        W101WholeGameBindings bindings,
        bool enableActions,
        string circuitRequestJson,
        W101DailyCircuitOptions? options = null,
        IReadOnlyDictionary<string, string>? sourcePins = null)
    {
        ArgumentNullException.ThrowIfNull(bindings);
        var circuitRuntime = new W101DailyCircuitRuntime(
            bindings.IsCurrent,
            bindings.Activity,
            bindings.Ready,
            () => bindings.Hub.Borrow(),
            bindings.SendKeyPulse,
            bindings.ClickControl,
            bindings.Clock,
            bindings.Delay,
            bindings.Router,
            bindings.CaptureCanaryTooltip,
            bindings.CanaryRoi,
            bindings.SwitchWizardSlot);
        return W101DailyCircuitOperation.Prepare(bindings.Target, enableActions, circuitRuntime, circuitRequestJson, options, sourcePins);
    }

    internal static async Task<CapabilityOutcome> PlanEstateTapestryAsync(
        MaelstromCapabilityRouter router,
        string goalZone,
        string? activeUiPromptText = null,
        CancellationToken token = default)
    {
        ArgumentNullException.ThrowIfNull(router);
        string payload = JsonSerializer.Serialize(new
        {
            goal_zone = goalZone,
            active_ui_prompt_text = activeUiPromptText,
        });
        return await router.DispatchAsync(
            new CapabilityRequest("estate.plan-tapestry", CombatTurnRequestJson: payload),
            token).ConfigureAwait(false);
    }
}
