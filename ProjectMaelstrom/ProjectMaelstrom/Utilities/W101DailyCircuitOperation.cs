using System.Text.Json;
using ProjectMaelstrom.Data;
using ProjectMaelstrom.Routing;

namespace ProjectMaelstrom.Utilities;

/// <summary>
/// Bounded runtime bindings for <see cref="W101DailyCircuitOperation"/> (<c>w101.daily-circuit</c>).
/// </summary>
internal sealed record W101DailyCircuitRuntime(
    Func<WizwalkerTarget, bool> IsCurrent,
    Func<uint> Activity,
    Func<WizwalkerTarget, uint, bool> Ready,
    Func<DataBorrow> BorrowTruth,
    Func<OperationContext, string, Func<bool>, CancellationToken, Task<RoutineReceipt>> SendKeyPulse,
    Func<OperationContext, RectangleF, Func<bool>, CancellationToken, Task<RoutineReceipt>> ClickControl,
    Func<double> Clock,
    Func<int, CancellationToken, Task> Delay,
    MaelstromCapabilityRouter? Router = null,
    Func<Bitmap?>? CaptureTooltipFrame = null,
    GardenCanaryRoiSpec? CanaryRoi = null,
    Func<OperationContext, int, Func<bool>, CancellationToken, Task<RoutineReceipt>>? SwitchWizardSlot = null,
    RectangleF? CenterGardenAnchorBounds = null,
    RectangleF? HarvestAllButtonBounds = null,
    RectangleF? TendNeedsSpellBounds = null,
    RectangleF? ForgeInteractBounds = null,
    RectangleF? SharedBankButtonBounds = null,
    RectangleF? EnergyGearSetButtonBounds = null,
    RectangleF? SafeExitCommonsBounds = null);

/// <summary>
/// Options controlling multi-wizard daily circuit execution.
/// Crown Shop / elixir speedup prompts are unconditionally blocked and dismissed via <c>ESCAPE</c>.
/// </summary>
internal sealed record W101DailyCircuitOptions(
    int TimeoutSeconds = 120,
    bool EnforcePreLogoutEnergyGear = true,
    double WiltElderThreshold = 0.80,
    double CanaryConfidenceMin = 0.90,
    int SharedBankAmberReserve = 5);

/// <summary>
/// Multi-Wizard Daily Account Circuit, UKP Wilt-Revive Scheduler &amp; Utility Loadout Executor
/// (<c>w101.daily-circuit</c>). Calls Rust <c>daily.plan-circuit</c>, captures optional canary plant
/// frames via <see cref="W101GardenCanaryVision"/>, and executes bounded actions under one input owner.
/// </summary>
internal static class W101DailyCircuitOperation
{
    internal const string Id = "w101.daily-circuit";
    internal const string Version = "w101-daily-circuit-v1";

    private static readonly RectangleF DefaultCenterAnchorBounds = new(0.47f, 0.45f, 0.06f, 0.10f);
    private static readonly RectangleF DefaultHarvestAllBounds = new(0.32f, 0.82f, 0.06f, 0.05f);
    private static readonly RectangleF DefaultTendNeedsBounds = new(0.40f, 0.82f, 0.06f, 0.05f);
    private static readonly RectangleF DefaultForgeBounds = new(0.50f, 0.48f, 0.05f, 0.06f);
    private static readonly RectangleF DefaultSharedBankBounds = new(0.68f, 0.72f, 0.08f, 0.05f);
    private static readonly RectangleF DefaultEnergyGearBounds = new(0.24f, 0.30f, 0.08f, 0.05f);
    private static readonly RectangleF DefaultCommonsExitBounds = new(0.78f, 0.88f, 0.06f, 0.05f);

    internal static PreparedDeckJob Prepare(
        WizwalkerTarget target,
        bool enableActions,
        W101DailyCircuitRuntime runtime,
        string circuitRequestJson,
        W101DailyCircuitOptions? options = null,
        IReadOnlyDictionary<string, string>? sourcePins = null)
    {
        if (!enableActions)
            throw new InvalidOperationException("Daily circuit actions are disabled; enable explicitly.");
        ArgumentNullException.ThrowIfNull(runtime);
        if (string.IsNullOrWhiteSpace(circuitRequestJson))
            throw new ArgumentException("Daily circuit request JSON is required.", nameof(circuitRequestJson));

        options ??= new W101DailyCircuitOptions();
        if (options.TimeoutSeconds is < 5 or > 600)
            throw new InvalidDataException("Daily circuit timeout must be 5–600 seconds.");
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
            options.TimeoutSeconds + 5,
            true,
            W101QuestStep.TargetBinding(target),
            pins));

        var frozenOpts = options;
        return new(request, (context, token) => RunAsync(context, target, runtime, circuitRequestJson, frozenOpts, token));
    }

    internal static async Task<OperationOutcome> RunAsync(
        OperationContext context,
        WizwalkerTarget target,
        W101DailyCircuitRuntime runtime,
        string circuitRequestJson,
        W101DailyCircuitOptions options,
        CancellationToken external)
    {
        Directory.CreateDirectory(context.Directory);
        string reportPath = Path.Combine(context.Directory, "daily-circuit-report.json");
        double started = runtime.Clock();
        uint initialActivity = runtime.Activity();

        using var deadline = new CancellationTokenSource(TimeSpan.FromSeconds(options.TimeoutSeconds));
        using var linked = CancellationTokenSource.CreateLinkedTokenSource(external, deadline.Token);
        var token = linked.Token;

        bool Ready() =>
            !token.IsCancellationRequested &&
            runtime.IsCurrent(target) &&
            runtime.Ready(target, initialActivity) &&
            context.Input is { CanDispatch: true } &&
            !context.Input.RecoveryRequired;

        var receipts = new List<object>();
        OperationState state = OperationState.Completed;
        string reason = "daily-circuit-completed";
        bool crownBlocked = false;
        int executedSteps = 0;

        try
        {
            if (!Ready())
            {
                state = OperationState.Failed;
                reason = "daily-circuit-target-or-lease-unavailable";
            }
            else
            {
                string planJson;
                if (runtime.Router is not null)
                {
                    var routed = await runtime.Router.DispatchAsync(
                        new CapabilityRequest("daily.plan-circuit", CombatTurnRequestJson: circuitRequestJson),
                        token).ConfigureAwait(false);
                    planJson = routed.Payload as string ?? string.Empty;
                }
                else
                {
                    planJson = MaelstromRustBridge.PlanDailyCircuitJson(circuitRequestJson);
                }

                if (string.IsNullOrWhiteSpace(planJson) || planJson.Contains("\"error\"", StringComparison.Ordinal))
                {
                    state = OperationState.Failed;
                    reason = "daily-circuit-plan-failed";
                }
                else
                {
                    using var doc = JsonDocument.Parse(planJson);
                    var stepsEl = doc.RootElement.GetProperty("steps");
                    bool haltedForCanaryAbort = false;

                    foreach (var stepEl in stepsEl.EnumerateArray())
                    {
                        if (!Ready())
                        {
                            state = OperationState.Cancelled;
                            reason = "daily-circuit-interrupted-mid-sweep";
                            break;
                        }

                        var actionEl = stepEl.GetProperty("action");
                        string actionKind = actionEl.ValueKind == JsonValueKind.String
                            ? (actionEl.GetString() ?? string.Empty)
                            : actionEl.EnumerateObject().First().Name;
                        JsonElement actionBody = actionEl.ValueKind == JsonValueKind.Object
                            ? actionEl.EnumerateObject().First().Value
                            : actionEl;
                        string wizardName = stepEl.TryGetProperty("wizard_name", out var wEl)
                            ? (wEl.GetString() ?? string.Empty)
                            : string.Empty;

                        switch (actionKind)
                        {
                            case "AbortCrownPrompt":
                                {
                                    crownBlocked = true;
                                    string prompt = actionBody.TryGetProperty("prompt_text", out var pEl)
                                        ? (pEl.GetString() ?? "CrownPrompt")
                                        : "CrownPrompt";
                                    var esc = await runtime.SendKeyPulse(context, "ESCAPE", Ready, token).ConfigureAwait(false);
                                    receipts.Add(new { actionKind, wizardName, prompt, esc });
                                    if (!esc.InputReleased)
                                    {
                                        context.Input!.RequireRecovery("Daily circuit Crown prompt ESCAPE unconfirmed.");
                                        state = OperationState.CleanupFailed;
                                        reason = "daily-circuit-crown-escape-unconfirmed";
                                    }
                                    else
                                    {
                                        executedSteps++;
                                        reason = $"daily-circuit-crown-blocked:{prompt}";
                                    }
                                    break;
                                }

                            case "SwitchWizardSlot":
                                {
                                    int slotIdx = actionBody.TryGetProperty("slot_index", out var sEl) ? sEl.GetInt32() : 0;
                                    RoutineReceipt receipt = runtime.SwitchWizardSlot is not null
                                        ? await runtime.SwitchWizardSlot(context, slotIdx, Ready, token).ConfigureAwait(false)
                                        : await runtime.SendKeyPulse(context, "ESCAPE", Ready, token).ConfigureAwait(false);
                                    receipts.Add(new { actionKind, wizardName, slotIdx, receipt });
                                    if (!receipt.InputReleased)
                                    {
                                        context.Input!.RequireRecovery("SwitchWizardSlot input release unconfirmed.");
                                        state = OperationState.CleanupFailed;
                                        reason = "daily-circuit-switch-slot-unconfirmed";
                                    }
                                    else
                                    {
                                        executedSteps++;
                                    }
                                    break;
                                }

                            case "PortHomeAndAlign":
                                {
                                    var homePulse = await runtime.SendKeyPulse(context, "HOME", Ready, token).ConfigureAwait(false);
                                    var alignPulse = await runtime.SendKeyPulse(context, "W", Ready, token).ConfigureAwait(false);
                                    receipts.Add(new { actionKind, wizardName, homePulse, alignPulse });
                                    if (!homePulse.InputReleased || !alignPulse.InputReleased)
                                    {
                                        context.Input!.RequireRecovery("PortHomeAndAlign key release unconfirmed.");
                                        state = OperationState.CleanupFailed;
                                        reason = "daily-circuit-port-home-unconfirmed";
                                    }
                                    else
                                    {
                                        executedSteps++;
                                    }
                                    break;
                                }

                            case "InspectCanaryPlant":
                                {
                                    GardenCanaryObservation? liveObs = null;
                                    if (runtime.CaptureTooltipFrame is not null)
                                    {
                                        using var bmp = runtime.CaptureTooltipFrame();
                                        if (bmp is not null)
                                        {
                                            liveObs = W101GardenCanaryVision.InspectBitmap(bmp, runtime.CanaryRoi);
                                        }
                                    }

                                    receipts.Add(new { actionKind, wizardName, liveObs });
                                    executedSteps++;
                                    if (liveObs is not null && liveObs.Confidence < options.CanaryConfidenceMin)
                                    {
                                        haltedForCanaryAbort = true;
                                        var exitReceipt = await runtime.ClickControl(
                                            context,
                                            runtime.SafeExitCommonsBounds ?? DefaultCommonsExitBounds,
                                            Ready,
                                            token).ConfigureAwait(false);
                                        receipts.Add(new { actionKind = "LiveCanarySafetyAbort", wizardName, exitReceipt });
                                        reason = $"daily-circuit-live-canary-aborted:{liveObs.Confidence:F2}";
                                    }
                                    break;
                                }

                            case "AbortUnreliableCanary":
                                haltedForCanaryAbort = true;
                                receipts.Add(new { actionKind, wizardName });
                                executedSteps++;
                                break;

                            case "HarvestGardenAndReSeed":
                            case "HarvestMatureKeepNeeds":
                                {
                                    if (haltedForCanaryAbort)
                                        break;
                                    var click = await runtime.ClickControl(
                                        context,
                                        runtime.HarvestAllButtonBounds ?? DefaultHarvestAllBounds,
                                        Ready,
                                        token).ConfigureAwait(false);
                                    receipts.Add(new { actionKind, wizardName, click });
                                    if (!click.InputReleased)
                                    {
                                        context.Input!.RequireRecovery("Garden harvest click unconfirmed.");
                                        state = OperationState.CleanupFailed;
                                        reason = "daily-circuit-harvest-unconfirmed";
                                    }
                                    else
                                    {
                                        executedSteps++;
                                    }
                                    break;
                                }

                            case "TendGardenNeeds":
                                {
                                    if (haltedForCanaryAbort)
                                        break;
                                    var spellClick = await runtime.ClickControl(
                                        context,
                                        runtime.TendNeedsSpellBounds ?? DefaultTendNeedsBounds,
                                        Ready,
                                        token).ConfigureAwait(false);
                                    var anchorClick = await runtime.ClickControl(
                                        context,
                                        runtime.CenterGardenAnchorBounds ?? DefaultCenterAnchorBounds,
                                        Ready,
                                        token).ConfigureAwait(false);
                                    receipts.Add(new { actionKind, wizardName, spellClick, anchorClick });
                                    if (!spellClick.InputReleased || !anchorClick.InputReleased)
                                    {
                                        context.Input!.RequireRecovery("Garden tend click unconfirmed.");
                                        state = OperationState.CleanupFailed;
                                        reason = "daily-circuit-tend-unconfirmed";
                                    }
                                    else
                                    {
                                        executedSteps++;
                                    }
                                    break;
                                }

                            case "CollectBlacksmithsFjordForge":
                                {
                                    var forgeClick = await runtime.ClickControl(
                                        context,
                                        runtime.ForgeInteractBounds ?? DefaultForgeBounds,
                                        Ready,
                                        token).ConfigureAwait(false);
                                    var interactPulse = await runtime.SendKeyPulse(context, "X", Ready, token).ConfigureAwait(false);
                                    receipts.Add(new { actionKind, wizardName, forgeClick, interactPulse });
                                    if (!forgeClick.InputReleased || !interactPulse.InputReleased)
                                    {
                                        context.Input!.RequireRecovery("Blacksmith's Fjord forge interaction unconfirmed.");
                                        state = OperationState.CleanupFailed;
                                        reason = "daily-circuit-forge-unconfirmed";
                                    }
                                    else
                                    {
                                        executedSteps++;
                                    }
                                    break;
                                }

                            case "CollectCraftingSlots":
                                {
                                    var craftPulse = await runtime.SendKeyPulse(context, "X", Ready, token).ConfigureAwait(false);
                                    receipts.Add(new { actionKind, wizardName, craftPulse });
                                    if (!craftPulse.InputReleased)
                                    {
                                        context.Input!.RequireRecovery("Crafting slot pulse unconfirmed.");
                                        state = OperationState.CleanupFailed;
                                        reason = "daily-circuit-craft-unconfirmed";
                                    }
                                    else
                                    {
                                        executedSteps++;
                                    }
                                    break;
                                }

                            case "DepositToSharedBank":
                                {
                                    var bankClick = await runtime.ClickControl(
                                        context,
                                        runtime.SharedBankButtonBounds ?? DefaultSharedBankBounds,
                                        Ready,
                                        token).ConfigureAwait(false);
                                    receipts.Add(new { actionKind, wizardName, bankClick });
                                    if (!bankClick.InputReleased)
                                    {
                                        context.Input!.RequireRecovery("Shared Bank click unconfirmed.");
                                        state = OperationState.CleanupFailed;
                                        reason = "daily-circuit-bank-unconfirmed";
                                    }
                                    else
                                    {
                                        executedSteps++;
                                    }
                                    break;
                                }

                            case "EquipEnergyGearBeforeLogout":
                                {
                                    var gearClick = await runtime.ClickControl(
                                        context,
                                        runtime.EnergyGearSetButtonBounds ?? DefaultEnergyGearBounds,
                                        Ready,
                                        token).ConfigureAwait(false);
                                    receipts.Add(new { actionKind, wizardName, gearClick });
                                    if (!gearClick.InputReleased)
                                    {
                                        context.Input!.RequireRecovery("Energy gear swap click unconfirmed.");
                                        state = OperationState.CleanupFailed;
                                        reason = "daily-circuit-energy-gear-unconfirmed";
                                    }
                                    else
                                    {
                                        executedSteps++;
                                    }
                                    break;
                                }

                            case "SafeExitToCommons":
                                {
                                    var exitClick = await runtime.ClickControl(
                                        context,
                                        runtime.SafeExitCommonsBounds ?? DefaultCommonsExitBounds,
                                        Ready,
                                        token).ConfigureAwait(false);
                                    receipts.Add(new { actionKind, wizardName, exitClick });
                                    if (!exitClick.InputReleased)
                                    {
                                        context.Input!.RequireRecovery("Safe exit to Commons click unconfirmed.");
                                        state = OperationState.CleanupFailed;
                                        reason = "daily-circuit-safe-exit-unconfirmed";
                                    }
                                    else
                                    {
                                        executedSteps++;
                                    }
                                    break;
                                }

                            case "DeferGardenVisit":
                            case "CircuitComplete":
                                receipts.Add(new { actionKind, wizardName });
                                executedSteps++;
                                break;
                        }

                        if (state != OperationState.Completed || crownBlocked)
                            break;
                    }
                }
            }
        }
        catch (OperationCanceledException)
        {
            state = deadline.IsCancellationRequested ? OperationState.TimedOut : OperationState.Cancelled;
            reason = deadline.IsCancellationRequested ? "daily-circuit-deadline-exceeded" : "daily-circuit-cancelled";
        }
        catch (Exception ex)
        {
            state = receipts.Count > 0 ? OperationState.Unknown : OperationState.Failed;
            reason = ex.Message.Length <= 300 ? ex.Message : ex.Message[..300];
        }

        if (context.Input?.RecoveryRequired == true)
        {
            state = OperationState.CleanupFailed;
            reason = "daily-circuit-input-recovery-required";
        }

        if (runtime.Router?.Hub is { } hub)
        {
            hub.PublishGovernance(g => g with
            {
                CrownPromptsBlocked = g.CrownPromptsBlocked + (crownBlocked ? 1 : 0),
                RecoveryRequired = context.Input?.RecoveryRequired == true,
            });
            hub.PublishActions(a => a with
            {
                ActiveOperationId = null,
                ActiveActionKind = null,
                InputLeaseHeld = false,
                LatchesClean = context.Input?.RecoveryRequired != true,
                LastReceiptId = context.Request.Id,
                LastReceiptAction = Id,
                LastReceiptAccepted = state == OperationState.Completed,
                LastReceiptReleased = context.Input?.RecoveryRequired != true,
                LastReceiptSummary = reason,
            });
        }

        DateTimeOffset attemptedUtc = DateTimeOffset.UtcNow;
        bool verifiedCollection = state == OperationState.Completed && !crownBlocked;
        DateTimeOffset? lastVerifiedCollectionUtc = verifiedCollection ? attemptedUtc : null;
        DateTimeOffset nextEligibleUtc = verifiedCollection
            ? attemptedUtc.AddHours(20)
            : attemptedUtc.AddMinutes(5);

        GameExperiments.WriteAtomic(reportPath, new
        {
            schemaVersion = 1,
            operationId = context.Request.Id,
            target,
            state,
            reason,
            crownBlocked,
            executedSteps,
            receipts,
            lastAttemptedUtc = attemptedUtc,
            lastVerifiedCollectionUtc,
            nextEligibleUtc,
            cleanupConfirmed = context.Input?.RecoveryRequired != true,
            elapsedMs = runtime.Clock() - started,
        });

        return new OperationOutcome(state, reason, [reportPath]);
    }
}
