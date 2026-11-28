using System.Text.Json;
using ProjectMaelstrom.Routing;

namespace ProjectMaelstrom.Utilities;

/// <summary>
/// Observed pond, energy, and splash-cue state for <see cref="W101FishingOperation"/> (<c>w101.fishing</c>).
/// </summary>
internal sealed record W101FishingSnapshot(
    string SnapshotId,
    long ObservedUtcTicks,
    bool CleanupConfirmed,
    int CurrentEnergy,
    bool LureArmed,
    bool WaitingForBite,
    double? SplashCueTimestampMs = null,
    bool RewardDialogOpen = false,
    string? ActivePromptText = null,
    JsonElement? PondJson = null,
    JsonElement? ObservedFishJson = null,
    Func<(double X, double Y, double Z), RectangleF>? ProjectCastToViewport = null);

/// <summary>
/// Trusted pond observation and single-lease input bindings for <see cref="W101FishingOperation"/>.
/// </summary>
internal sealed record W101FishingRuntime(
    Func<WizwalkerTarget, bool> IsCurrent,
    Func<uint> Activity,
    Func<WizwalkerTarget, uint, bool> Ready,
    Func<OperationContext, CancellationToken, Task<W101FishingSnapshot>> ObservePond,
    Func<OperationContext, string, Func<bool>, CancellationToken, Task<RoutineReceipt>> SendKeyPulse,
    Func<OperationContext, RectangleF, Func<bool>, CancellationToken, Task<RoutineReceipt>> ClickWater,
    Func<double> Clock,
    Func<int, CancellationToken, Task> Delay,
    MaelstromCapabilityRouter? Router = null,
    W101AcousticSplashListener? AcousticListener = null);

internal sealed record W101FishingOptions(
    int MaxFishToCatch = 4,
    int MaxSteps = 32,
    int LureEnergyCost = 3,
    int LureSlotIndex = 0,
    string? PreferredSchool = null,
    int TimeoutSeconds = 90,
    int PollMilliseconds = 40);

/// <summary>
/// Bounded acoustic/kinematic fishing executor (<c>w101.fishing</c>) backed by Rust <c>fishing.evaluate</c>.
/// Arms hotbar lures, computes kinematic lead-casts onto pond fish, strikes within the &lt; 150 ms Goertzel
/// splash window, dismisses catch rewards, halts cleanly when energy is depleted, and hard-blocks Crown Shop /
/// Energy Elixir purchase prompts via <c>ESCAPE</c>.
/// </summary>
internal static class W101FishingOperation
{
    internal const string Id = "w101.fishing";
    internal const string Version = "w101-fishing-v1";

    private static readonly RectangleF DefaultPondCastBounds = new(0.48f, 0.48f, 0.04f, 0.04f);

    internal static PreparedDeckJob Prepare(
        WizwalkerTarget target,
        bool enableActions,
        W101FishingRuntime runtime,
        W101FishingOptions? options = null,
        IReadOnlyDictionary<string, string>? sourcePins = null)
    {
        if (!enableActions)
            throw new InvalidOperationException("Fishing actions are disabled; enable explicitly.");
        ArgumentNullException.ThrowIfNull(runtime);
        options ??= new W101FishingOptions();
        if (options.MaxFishToCatch is < 1 or > 30 || options.MaxSteps is < 2 or > 200 || options.TimeoutSeconds is < 5 or > 300)
            throw new InvalidDataException("Invalid fishing catch, step, or timeout limit.");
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
        var frozenOptions = options;
        return new(request, (context, token) => RunAsync(context, target, runtime, frozenOptions, token));
    }

    internal static async Task<OperationOutcome> RunAsync(
        OperationContext context,
        WizwalkerTarget target,
        W101FishingRuntime runtime,
        W101FishingOptions options,
        CancellationToken cancellation)
    {
        using var deadline = new CancellationTokenSource(TimeSpan.FromSeconds(options.TimeoutSeconds));
        using var bounded = CancellationTokenSource.CreateLinkedTokenSource(cancellation, deadline.Token);
        var token = bounded.Token;

        double started = runtime.Clock();
        uint baseline = runtime.Activity();
        string reportPath = Path.Combine(context.Directory, "fishing-session.json");
        var steps = new List<object>();
        var state = OperationState.Completed;
        string reason = "fishing-step-budget-completed";
        int fishCaught = 0;
        int castsExecuted = 0;
        bool crownPromptBlocked = false;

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
            runtime.Clock() - started < options.TimeoutSeconds * 1000.0;

        if (runtime.Router?.Hub is { } startHub)
        {
            startHub.PublishActions(a => a with
            {
                ActiveOperationId = context.Request.Id,
                ActiveActionKind = Id,
                InputLeaseHeld = true,
                LatchesClean = true,
            });
        }

        bool startedAcousticHere = false;
        if (runtime.AcousticListener is { IsRunning: false } acousticListener)
        {
            acousticListener.Start();
            startedAcousticHere = acousticListener.IsRunning;
        }

        try
        {
            for (int stepIdx = 1; stepIdx <= options.MaxSteps; stepIdx++)
            {
                token.ThrowIfCancellationRequested();
                if (!Ready())
                {
                    state = OperationState.Failed;
                    reason = "fishing-target-or-lease-changed";
                    break;
                }

                var snap = await runtime.ObservePond(context, token).ConfigureAwait(false);
                if (!snap.CleanupConfirmed)
                {
                    context.Input!.RequireRecovery("Fishing pond observation reported unconfirmed input cleanup.");
                    state = OperationState.CleanupFailed;
                    reason = "fishing-unconfirmed-ui-cleanup";
                    break;
                }

                // Hard block any Crown Shop / Energy Elixir purchase prompt!
                if (!string.IsNullOrWhiteSpace(snap.ActivePromptText) &&
                    (snap.ActivePromptText.Contains("Crown", StringComparison.OrdinalIgnoreCase) ||
                     snap.ActivePromptText.Contains("Elixir", StringComparison.OrdinalIgnoreCase)))
                {
                    crownPromptBlocked = true;
                    var esc = await runtime.SendKeyPulse(context, "ESCAPE", Ready, token).ConfigureAwait(false);
                    steps.Add(new { stepIdx, action = "AbortCrownPrompt", prompt = snap.ActivePromptText, esc });
                    if (!esc.InputReleased)
                    {
                        context.Input!.RequireRecovery("Fishing Crown prompt ESCAPE release unconfirmed.");
                        state = OperationState.CleanupFailed;
                        reason = "fishing-crown-escape-release-unconfirmed";
                    }
                    else
                    {
                        state = OperationState.Completed;
                        reason = $"fishing-crown-prompt-blocked:{snap.ActivePromptText}";
                    }
                    break;
                }

                if (snap.WaitingForBite &&
                    !snap.SplashCueTimestampMs.HasValue &&
                    runtime.AcousticListener?.ConsumeSplashIfRecent(runtime.Clock(), maxAgeMs: 400.0) is { } liveSplashMs)
                {
                    snap = snap with { SplashCueTimestampMs = liveSplashMs };
                }

                string reqJson = BuildFishingRequestJson(snap, runtime.Clock(), options);
                string decJson;
                if (runtime.Router is not null)
                {
                    var routed = await runtime.Router.DispatchAsync(
                        new CapabilityRequest("fishing.evaluate", CombatTurnRequestJson: reqJson),
                        token).ConfigureAwait(false);
                    decJson = routed.Payload as string ?? string.Empty;
                }
                else
                {
                    decJson = MaelstromRustBridge.EvaluateFishingStepJson(reqJson);
                }

                if (string.IsNullOrWhiteSpace(decJson) || decJson.Contains("\"error\"", StringComparison.Ordinal))
                {
                    state = OperationState.Failed;
                    reason = "fishing-evaluator-unavailable";
                    break;
                }

                using var decDoc = JsonDocument.Parse(decJson);
                var root = decDoc.RootElement;
                string decKind = root.ValueKind == JsonValueKind.String
                    ? (root.GetString() ?? "Unknown")
                    : root.EnumerateObject().First().Name;
                JsonElement decBody = root.ValueKind == JsonValueKind.Object
                    ? root.EnumerateObject().First().Value
                    : root;

                bool shouldBreak = false;
                switch (decKind)
                {
                    case "HaltEnergyDepleted":
                        steps.Add(new { stepIdx, decKind, energy = snap.CurrentEnergy, fishCaught });
                        state = OperationState.Completed;
                        reason = $"fishing-halted-energy-depleted:{fishCaught}-caught";
                        shouldBreak = true;
                        break;

                    case "ArmLure":
                        {
                            string key = decBody.TryGetProperty("hotbar_key", out var kEl) ? (kEl.GetString() ?? "1") : "1";
                            var arm = await runtime.SendKeyPulse(context, key, Ready, token).ConfigureAwait(false);
                            steps.Add(new { stepIdx, decKind, key, arm });
                            if (!arm.InputReleased)
                            {
                                context.Input!.RequireRecovery("Fishing hotbar lure key release unconfirmed.");
                                state = OperationState.CleanupFailed;
                                reason = "fishing-lure-release-unconfirmed";
                                shouldBreak = true;
                            }
                            else
                            {
                                await runtime.Delay(options.PollMilliseconds, token).ConfigureAwait(false);
                            }
                            break;
                        }

                    case "CastBobber":
                        {
                            var xyz = ReadXyz(decBody);
                            var castRect = snap.ProjectCastToViewport?.Invoke(xyz) ?? DefaultPondCastBounds;
                            var click = await runtime.ClickWater(context, castRect, Ready, token).ConfigureAwait(false);
                            castsExecuted++;
                            steps.Add(new { stepIdx, decKind, xyz = new { xyz.X, xyz.Y, xyz.Z }, click });
                            if (!click.InputReleased)
                            {
                                context.Input!.RequireRecovery("Fishing bobber cast click release unconfirmed.");
                                state = OperationState.CleanupFailed;
                                reason = "fishing-cast-release-unconfirmed";
                                shouldBreak = true;
                            }
                            else
                            {
                                await runtime.Delay(options.PollMilliseconds, token).ConfigureAwait(false);
                            }
                            break;
                        }

                    case "HoldWaitingForBite":
                        steps.Add(new { stepIdx, decKind });
                        await runtime.Delay(options.PollMilliseconds, token).ConfigureAwait(false);
                        break;

                    case "StrikeBobber":
                        {
                            string key = decBody.TryGetProperty("key", out var kEl) ? (kEl.GetString() ?? "SPACE") : "SPACE";
                            double latencyMs = decBody.TryGetProperty("reflex_latency_ms", out var lEl) && lEl.TryGetDouble(out double lv) ? lv : 0.0;
                            bool withinSla = decBody.TryGetProperty("within_150ms_sla", out var sEl) && sEl.ValueKind == JsonValueKind.True;
                            var strike = await runtime.SendKeyPulse(context, key, Ready, token).ConfigureAwait(false);
                            steps.Add(new { stepIdx, decKind, latencyMs, withinSla, strike });
                            if (!strike.InputReleased)
                            {
                                context.Input!.RequireRecovery("Fishing splash strike SPACE release unconfirmed.");
                                state = OperationState.CleanupFailed;
                                reason = "fishing-strike-release-unconfirmed";
                                shouldBreak = true;
                            }
                            else
                            {
                                await runtime.Delay(options.PollMilliseconds, token).ConfigureAwait(false);
                            }
                            break;
                        }

                    case "DismissCatchReward":
                        {
                            string key = decBody.TryGetProperty("key", out var kEl) ? (kEl.GetString() ?? "X") : "X";
                            var dismiss = await runtime.SendKeyPulse(context, key, Ready, token).ConfigureAwait(false);
                            fishCaught++;
                            steps.Add(new { stepIdx, decKind, fishCaught, dismiss });
                            if (!dismiss.InputReleased)
                            {
                                context.Input!.RequireRecovery("Fishing catch reward dismiss release unconfirmed.");
                                state = OperationState.CleanupFailed;
                                reason = "fishing-reward-release-unconfirmed";
                                shouldBreak = true;
                            }
                            else if (fishCaught >= options.MaxFishToCatch)
                            {
                                state = OperationState.Completed;
                                reason = $"fishing-quota-completed:{fishCaught}-caught";
                                shouldBreak = true;
                            }
                            else
                            {
                                await runtime.Delay(options.PollMilliseconds, token).ConfigureAwait(false);
                            }
                            break;
                        }

                    default:
                        state = OperationState.Failed;
                        reason = $"unsupported-fishing-decision:{decKind}";
                        shouldBreak = true;
                        break;
                }

                if (shouldBreak)
                    break;
            }
        }
        catch (OperationCanceledException)
        {
            state = deadline.IsCancellationRequested ? OperationState.TimedOut : OperationState.Cancelled;
            reason = deadline.IsCancellationRequested ? "fishing-deadline-exceeded" : "fishing-cancelled";
        }
        catch (Exception ex)
        {
            state = steps.Count > 0 ? OperationState.Unknown : OperationState.Failed;
            reason = ex.Message.Length <= 300 ? ex.Message : ex.Message[..300];
        }
        finally
        {
            if (startedAcousticHere)
            {
                runtime.AcousticListener?.Stop();
            }
        }

        if (context.Input?.RecoveryRequired == true)
        {
            state = OperationState.CleanupFailed;
            reason = "fishing-input-recovery-required";
        }

        if (runtime.Router?.Hub is { } endHub)
        {
            if (crownPromptBlocked || context.Input?.RecoveryRequired == true)
            {
                endHub.PublishGovernance(g => g with
                {
                    CrownPromptsBlocked = g.CrownPromptsBlocked + (crownPromptBlocked ? 1 : 0),
                    RecoveryRequired = g.RecoveryRequired || context.Input?.RecoveryRequired == true,
                });
            }

            endHub.PublishActions(a => a with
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

        GameExperiments.WriteAtomic(reportPath, new
        {
            schemaVersion = 1,
            operationId = context.Request.Id,
            target,
            state,
            reason,
            castsExecuted,
            fishCaught,
            crownPromptBlocked,
            steps,
            cleanupConfirmed = context.Input?.RecoveryRequired != true,
            elapsedMs = runtime.Clock() - started,
        });

        return new OperationOutcome(state, reason, [reportPath]);
    }

    private static string BuildFishingRequestJson(W101FishingSnapshot snap, double nowMs, W101FishingOptions options)
    {
        var reqObj = new Dictionary<string, object?>
        {
            ["now_ms"] = nowMs,
            ["current_energy"] = Math.Max(0, snap.CurrentEnergy),
            ["lure_energy_cost"] = options.LureEnergyCost,
            ["lure_slot_index"] = options.LureSlotIndex,
            ["lure_armed"] = snap.LureArmed,
            ["waiting_for_bite"] = snap.WaitingForBite,
            ["splash_cue_timestamp_ms"] = snap.SplashCueTimestampMs,
            ["reward_dialog_open"] = snap.RewardDialogOpen,
            ["preferred_school"] = options.PreferredSchool,
        };
        if (snap.PondJson is { } pond)
            reqObj["pond"] = pond;
        if (snap.ObservedFishJson is { } fish)
            reqObj["observed_fish"] = fish;
        return JsonSerializer.Serialize(reqObj);
    }

    private static (double X, double Y, double Z) ReadXyz(JsonElement decBody)
    {
        if (decBody.TryGetProperty("cast_world_xyz", out var arr) && arr.ValueKind == JsonValueKind.Array && arr.GetArrayLength() == 3)
        {
            return (arr[0].GetDouble(), arr[1].GetDouble(), arr[2].GetDouble());
        }
        return (0.0, 0.0, 0.0);
    }
}
