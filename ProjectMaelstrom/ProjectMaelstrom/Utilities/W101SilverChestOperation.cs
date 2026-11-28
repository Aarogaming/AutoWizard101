using System.Text.Json;
using ProjectMaelstrom.Routing;

namespace ProjectMaelstrom.Utilities;

/// <summary>
/// Observed UI snapshot for a Silver Chest puzzle session (<c>w101.silver-chest</c>).
/// </summary>
internal sealed record W101SilverChestSnapshot(
    string SnapshotId,
    long ObservedUtcTicks,
    bool CleanupConfirmed,
    bool ChestUiOpen,
    bool RewardDialogOpen,
    string PuzzleType = "ShockALock",
    int FailuresSoFar = 0,
    string? ActivePromptText = null,
    JsonElement? ShockALockGridJson = null,
    IReadOnlyDictionary<(int Row, int Col), RectangleF>? TileBounds = null,
    double BasketX = 0.5,
    JsonElement? FallingItemsJson = null);

/// <summary>
/// Trusted UI observation and single-lease input bindings for <see cref="W101SilverChestOperation"/>.
/// </summary>
internal sealed record W101SilverChestRuntime(
    Func<WizwalkerTarget, bool> IsCurrent,
    Func<uint> Activity,
    Func<WizwalkerTarget, uint, bool> Ready,
    Func<OperationContext, CancellationToken, Task<W101SilverChestSnapshot>> ObserveUi,
    Func<OperationContext, string, Func<bool>, CancellationToken, Task<RoutineReceipt>> SendKeyPulse,
    Func<OperationContext, RectangleF, Func<bool>, CancellationToken, Task<RoutineReceipt>> ClickControl,
    Func<double> Clock,
    Func<int, CancellationToken, Task> Delay,
    MaelstromCapabilityRouter? Router = null);

internal sealed record W101SilverChestLimits(
    int MaxSteps = 12,
    int MaxFailures = 2,
    int TimeoutSeconds = 45,
    int PollMilliseconds = 120);

/// <summary>
/// Bounded Silver Chest puzzle executor (<c>w101.silver-chest</c>) backed by Rust <c>chest.solve</c>
/// (<c>ShockALock</c> 2D BFS circuit solver, <c>CatchAKey</c> bomb evasion, <c>LavaLock</c>, retry/cooldown cap,
/// and unconditional Crown Shop / Silver Key purchase prompt hard-blocking).
/// </summary>
internal static class W101SilverChestOperation
{
    internal const string Id = "w101.silver-chest";
    internal const string Version = "w101-silver-chest-v1";

    internal static PreparedDeckJob Prepare(
        WizwalkerTarget target,
        bool enableActions,
        W101SilverChestRuntime runtime,
        W101SilverChestLimits? limits = null,
        IReadOnlyDictionary<string, string>? sourcePins = null)
    {
        if (!enableActions)
            throw new InvalidOperationException("Silver chest actions are disabled; enable explicitly.");
        ArgumentNullException.ThrowIfNull(runtime);
        limits ??= new W101SilverChestLimits();
        if (limits.MaxSteps is < 1 or > 64 || limits.MaxFailures is < 1 or > 5 || limits.TimeoutSeconds is < 5 or > 180)
            throw new InvalidDataException("Invalid Silver Chest step, failure, or timeout limit.");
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
        var frozenLimits = limits;
        return new(request, (context, token) => RunAsync(context, target, runtime, frozenLimits, token));
    }

    internal static async Task<OperationOutcome> RunAsync(
        OperationContext context,
        WizwalkerTarget target,
        W101SilverChestRuntime runtime,
        W101SilverChestLimits limits,
        CancellationToken cancellation)
    {
        using var deadline = new CancellationTokenSource(TimeSpan.FromSeconds(limits.TimeoutSeconds));
        using var bounded = CancellationTokenSource.CreateLinkedTokenSource(cancellation, deadline.Token);
        var token = bounded.Token;

        double started = runtime.Clock();
        uint baseline = runtime.Activity();
        string reportPath = Path.Combine(context.Directory, "silver-chest.json");
        var steps = new List<object>();
        var state = OperationState.Completed;
        string reason = "silver-chest-step-budget-exhausted";
        bool crownPromptBlocked = false;
        bool rewardCollected = false;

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
            runtime.Clock() - started < limits.TimeoutSeconds * 1000.0;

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

        try
        {
            for (int stepIdx = 1; stepIdx <= limits.MaxSteps; stepIdx++)
            {
                token.ThrowIfCancellationRequested();
                if (!Ready())
                {
                    state = OperationState.Failed;
                    reason = "silver-chest-target-or-lease-changed";
                    break;
                }

                var snap = await runtime.ObserveUi(context, token).ConfigureAwait(false);
                if (!snap.CleanupConfirmed)
                {
                    context.Input!.RequireRecovery("Silver chest UI observation reported unconfirmed input cleanup.");
                    state = OperationState.CleanupFailed;
                    reason = "silver-chest-unconfirmed-ui-cleanup";
                    break;
                }

                // Hard block any Crown Shop / Buy Silver Key with Crowns prompt!
                if (!string.IsNullOrWhiteSpace(snap.ActivePromptText) &&
                    snap.ActivePromptText.Contains("Crown", StringComparison.OrdinalIgnoreCase))
                {
                    crownPromptBlocked = true;
                    var esc = await runtime.SendKeyPulse(context, "ESCAPE", Ready, token).ConfigureAwait(false);
                    steps.Add(new { stepIdx, action = "AbortCrownPrompt", prompt = snap.ActivePromptText, esc });
                    if (!esc.InputReleased)
                    {
                        context.Input!.RequireRecovery("Crown prompt ESCAPE release unconfirmed.");
                        state = OperationState.CleanupFailed;
                        reason = "silver-chest-crown-escape-release-unconfirmed";
                    }
                    else
                    {
                        state = OperationState.Completed;
                        reason = $"silver-chest-crown-prompt-blocked:{snap.ActivePromptText}";
                    }
                    break;
                }

                if (!snap.ChestUiOpen && !snap.RewardDialogOpen)
                {
                    state = OperationState.Completed;
                    reason = rewardCollected ? "silver-chest-solved-and-collected" : "silver-chest-closed";
                    break;
                }

                string solveReqJson = BuildSolveRequestJson(snap, limits.MaxFailures);
                string planJson;
                if (runtime.Router is not null)
                {
                    var routed = await runtime.Router.DispatchAsync(
                        new CapabilityRequest("chest.solve", CombatTurnRequestJson: solveReqJson),
                        token).ConfigureAwait(false);
                    planJson = routed.Payload as string ?? string.Empty;
                }
                else
                {
                    planJson = MaelstromRustBridge.SolveSilverChestJson(solveReqJson);
                }

                if (string.IsNullOrWhiteSpace(planJson) || planJson.Contains("\"error\"", StringComparison.Ordinal))
                {
                    state = OperationState.Failed;
                    reason = "silver-chest-solver-unavailable";
                    break;
                }

                using var planDoc = JsonDocument.Parse(planJson);
                var root = planDoc.RootElement;
                string planKind = root.ValueKind == JsonValueKind.String
                    ? (root.GetString() ?? "Unknown")
                    : root.EnumerateObject().First().Name;
                JsonElement planBody = root.ValueKind == JsonValueKind.Object
                    ? root.EnumerateObject().First().Value
                    : root;

                bool shouldBreak = false;
                switch (planKind)
                {
                    case "DismissChestReward":
                        {
                            string key = planBody.TryGetProperty("key", out var kEl) ? (kEl.GetString() ?? "SPACE") : "SPACE";
                            var pulse = await runtime.SendKeyPulse(context, key, Ready, token).ConfigureAwait(false);
                            steps.Add(new { stepIdx, planKind, pulse });
                            if (!pulse.InputReleased)
                            {
                                context.Input!.RequireRecovery("Silver chest reward dismiss release unconfirmed.");
                                state = OperationState.CleanupFailed;
                                reason = "silver-chest-reward-release-unconfirmed";
                                shouldBreak = true;
                            }
                            else
                            {
                                rewardCollected = true;
                                await runtime.Delay(limits.PollMilliseconds, token).ConfigureAwait(false);
                            }
                            break;
                        }

                    case "RotateShockALockTiles":
                        {
                            var clickReceipts = new List<object>();
                            bool releaseFailed = false;
                            if (planBody.TryGetProperty("steps", out var stepsArr) && stepsArr.ValueKind == JsonValueKind.Array)
                            {
                                foreach (var tileStep in stepsArr.EnumerateArray())
                                {
                                    int r = tileStep.GetProperty("row").GetInt32();
                                    int c = tileStep.GetProperty("col").GetInt32();
                                    int clicks = tileStep.GetProperty("clicks").GetInt32();
                                    var rect = ResolveTileRect(snap, r, c);
                                    for (int k = 0; k < clicks; k++)
                                    {
                                        var click = await runtime.ClickControl(context, rect, Ready, token).ConfigureAwait(false);
                                        clickReceipts.Add(new { row = r, col = c, clickIndex = k + 1, click });
                                        if (!click.InputReleased)
                                        {
                                            context.Input!.RequireRecovery("Shock-A-Lock tile click release unconfirmed.");
                                            state = OperationState.CleanupFailed;
                                            reason = "shock-a-lock-click-release-unconfirmed";
                                            releaseFailed = true;
                                            break;
                                        }
                                        await runtime.Delay(limits.PollMilliseconds, token).ConfigureAwait(false);
                                    }
                                    if (releaseFailed)
                                        break;
                                }
                            }
                            steps.Add(new { stepIdx, planKind, clickReceipts });
                            if (releaseFailed)
                                shouldBreak = true;
                            break;
                        }

                    case "SwapPictureTiles":
                        {
                            var swapReceipts = new List<object>();
                            bool releaseFailed = false;
                            if (planBody.TryGetProperty("swaps", out var swapsArr) && swapsArr.ValueKind == JsonValueKind.Array)
                            {
                                foreach (var swap in swapsArr.EnumerateArray())
                                {
                                    int ar = swap.GetProperty("tile_a_row").GetInt32();
                                    int ac = swap.GetProperty("tile_a_col").GetInt32();
                                    int br = swap.GetProperty("tile_b_row").GetInt32();
                                    int bc = swap.GetProperty("tile_b_col").GetInt32();
                                    var clickA = await runtime.ClickControl(context, ResolveTileRect(snap, ar, ac), Ready, token).ConfigureAwait(false);
                                    swapReceipts.Add(new { ar, ac, phase = "select-a", clickA });
                                    if (!clickA.InputReleased)
                                    {
                                        context.Input!.RequireRecovery("PicturePuzzle first tile click release unconfirmed.");
                                        state = OperationState.CleanupFailed;
                                        reason = "picture-puzzle-click-release-unconfirmed";
                                        releaseFailed = true;
                                        break;
                                    }
                                    await runtime.Delay(limits.PollMilliseconds, token).ConfigureAwait(false);
                                    var clickB = await runtime.ClickControl(context, ResolveTileRect(snap, br, bc), Ready, token).ConfigureAwait(false);
                                    swapReceipts.Add(new { br, bc, phase = "select-b", clickB });
                                    if (!clickB.InputReleased)
                                    {
                                        context.Input!.RequireRecovery("PicturePuzzle second tile click release unconfirmed.");
                                        state = OperationState.CleanupFailed;
                                        reason = "picture-puzzle-click-release-unconfirmed";
                                        releaseFailed = true;
                                        break;
                                    }
                                    await runtime.Delay(limits.PollMilliseconds, token).ConfigureAwait(false);
                                }
                            }
                            steps.Add(new { stepIdx, planKind, swapReceipts });
                            if (releaseFailed)
                                shouldBreak = true;
                            break;
                        }

                    case "CircuitAlreadyComplete":
                        steps.Add(new { stepIdx, planKind });
                        await runtime.Delay(limits.PollMilliseconds, token).ConfigureAwait(false);
                        break;

                    case "SteerCatchAKeyBasket":
                        {
                            string? keyToHold = planBody.TryGetProperty("key_to_hold", out var kh) && kh.ValueKind == JsonValueKind.String
                                ? kh.GetString()
                                : null;
                            if (!string.IsNullOrWhiteSpace(keyToHold))
                            {
                                var move = await runtime.SendKeyPulse(context, keyToHold, Ready, token).ConfigureAwait(false);
                                steps.Add(new { stepIdx, planKind, keyToHold, move });
                                if (!move.InputReleased)
                                {
                                    context.Input!.RequireRecovery("Catch-A-Key movement key release unconfirmed.");
                                    state = OperationState.CleanupFailed;
                                    reason = "catch-a-key-release-unconfirmed";
                                    shouldBreak = true;
                                    break;
                                }
                            }
                            else
                            {
                                steps.Add(new { stepIdx, planKind, keyToHold = "STAY" });
                            }
                            await runtime.Delay(limits.PollMilliseconds, token).ConfigureAwait(false);
                            break;
                        }

                    case "AccelerateLavaFlow":
                        {
                            string key = planBody.TryGetProperty("key", out var kEl) ? (kEl.GetString() ?? "SPACE") : "SPACE";
                            var pulse = await runtime.SendKeyPulse(context, key, Ready, token).ConfigureAwait(false);
                            steps.Add(new { stepIdx, planKind, pulse });
                            if (!pulse.InputReleased)
                            {
                                context.Input!.RequireRecovery("LavaLock key release unconfirmed.");
                                state = OperationState.CleanupFailed;
                                reason = "lavalock-release-unconfirmed";
                                shouldBreak = true;
                            }
                            else
                            {
                                await runtime.Delay(limits.PollMilliseconds, token).ConfigureAwait(false);
                            }
                            break;
                        }

                    case "AbortChestCooldown":
                    case "UnsolvableGrid":
                        {
                            string escKey = planBody.TryGetProperty("dismiss_key", out var dk) ? (dk.GetString() ?? "ESCAPE") : "ESCAPE";
                            var esc = await runtime.SendKeyPulse(context, escKey, Ready, token).ConfigureAwait(false);
                            steps.Add(new { stepIdx, planKind, esc });
                            if (!esc.InputReleased)
                            {
                                context.Input!.RequireRecovery("Silver chest abort ESCAPE release unconfirmed.");
                                state = OperationState.CleanupFailed;
                                reason = "silver-chest-abort-release-unconfirmed";
                            }
                            else
                            {
                                state = OperationState.Completed;
                                reason = $"silver-chest-dismissed:{planKind}";
                            }
                            shouldBreak = true;
                            break;
                        }

                    default:
                        state = OperationState.Failed;
                        reason = $"unsupported-chest-plan:{planKind}";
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
            reason = deadline.IsCancellationRequested ? "silver-chest-deadline-exceeded" : "silver-chest-cancelled";
        }
        catch (Exception ex)
        {
            state = steps.Count > 0 ? OperationState.Unknown : OperationState.Failed;
            reason = ex.Message.Length <= 300 ? ex.Message : ex.Message[..300];
        }

        if (context.Input?.RecoveryRequired == true)
        {
            state = OperationState.CleanupFailed;
            reason = "silver-chest-input-recovery-required";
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
            rewardCollected,
            crownPromptBlocked,
            steps,
            cleanupConfirmed = context.Input?.RecoveryRequired != true,
            elapsedMs = runtime.Clock() - started,
        });

        return new OperationOutcome(state, reason, [reportPath]);
    }

    private static string BuildSolveRequestJson(W101SilverChestSnapshot snap, int maxFailures)
    {
        bool isPicture = snap.PuzzleType.Equals("PicturePuzzle", StringComparison.OrdinalIgnoreCase);
        var reqObj = new
        {
            puzzle_type = snap.PuzzleType,
            failures_so_far = Math.Max(0, snap.FailuresSoFar),
            max_failures = maxFailures,
            reward_dialog_open = snap.RewardDialogOpen,
            shock_a_lock = isPicture ? null : snap.ShockALockGridJson,
            picture_puzzle = isPicture ? snap.ShockALockGridJson : null,
            basket_x = Math.Clamp(snap.BasketX, 0.0, 1.0),
            falling_items = snap.FallingItemsJson ?? JsonSerializer.SerializeToElement(Array.Empty<object>()),
        };
        return JsonSerializer.Serialize(reqObj);
    }

    private static RectangleF ResolveTileRect(W101SilverChestSnapshot snap, int row, int col)
    {
        if (snap.TileBounds is not null && snap.TileBounds.TryGetValue((row, col), out var rect))
            return rect;
        return new RectangleF(0.35f + col * 0.08f, 0.30f + row * 0.08f, 0.06f, 0.06f);
    }
}
