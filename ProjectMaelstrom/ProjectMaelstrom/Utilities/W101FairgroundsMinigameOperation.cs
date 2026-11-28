using System.Text.Json;
using ProjectMaelstrom.Data;
using ProjectMaelstrom.Routing;

namespace ProjectMaelstrom.Utilities;

internal sealed record W101FairgroundsMinigameSnapshot(
    string SnapshotId,
    long ObservedUtcTicks,
    bool CleanupConfirmed,
    string Game, // "PotionMotion", "Conjuration", "SorceryStones", "ChooChooZoo", "DuelingDiego", "DoodleDug", "SkullRiders", "HotShots"
    bool RewardDialogOpen = false,
    string? ActivePromptText = null,
    int GridRows = 8,
    int GridCols = 8,
    IReadOnlyList<byte>? GridCells = null,
    IReadOnlyList<object>? MemorySlots = null,
    int[]? ChooTargetTile = null,
    bool ChooRightClick = false,
    bool ChooPathClear = false,
    double? DiegoHazardDist = null,
    bool DiegoHazardIsLow = false,
    bool DiegoEnemyBlocking = false,
    int[]? DoodlePlayer = null,
    IReadOnlyList<int[]>? DoodleGems = null,
    IReadOnlyList<int[]>? DoodleHazards = null,
    IReadOnlyList<int[]>? DoodleWalls = null,
    double RiderY = 0.5,
    double? RiderTargetY = null,
    double? RiderObstacleY = null,
    bool RiderFireReady = true,
    double[]? HotShotsOrigin = null,
    IReadOnlyList<object>? HotShotsTargets = null);

internal sealed record W101FairgroundsMinigameRuntime(
    Func<WizwalkerTarget, bool> IsCurrent,
    Func<uint> Activity,
    Func<WizwalkerTarget, uint, bool> Ready,
    Func<OperationContext, CancellationToken, Task<W101FairgroundsMinigameSnapshot>> ObserveGame,
    Func<OperationContext, string, Func<bool>, CancellationToken, Task<RoutineReceipt>> SendKeyPulse,
    Func<OperationContext, RectangleF, bool, Func<bool>, CancellationToken, Task<RoutineReceipt>> ClickControl,
    Func<double> Clock,
    Func<int, CancellationToken, Task> Delay,
    MaelstromCapabilityRouter? Router = null,
    Func<OperationContext, PointF, int, Func<bool>, CancellationToken, Task<RoutineReceipt>>? ChargeReleaseControl = null,
    RectangleF? BoardBounds = null,
    IReadOnlyList<RectangleF>? MemoryCardBounds = null);

internal sealed record W101FairgroundsMinigameOptions(
    int MaxSteps = 64,
    int TimeoutSeconds = 120,
    int PollMilliseconds = 80);

/// <summary>
/// Bounded multi-game Fairgrounds executor (<c>w101.fairgrounds</c>) backed by Rust <c>minigame.evaluate</c>.
/// Executes all 8 Fairgrounds mini-games (<c>PotionMotion</c>, <c>Conjuration</c>, <c>SorceryStones</c>,
/// <c>ChooChooZoo</c>, <c>DuelingDiego</c>, <c>DoodleDug</c>, <c>SkullRiders</c>, <c>HotShots</c>)
/// under the single <see cref="GameInputLease"/>, blocks Crown Shop prompts via <c>ESCAPE</c>,
/// dismisses end-of-round rewards, and writes atomic <c>fairgrounds-report.json</c> receipts.
/// </summary>
internal static class W101FairgroundsMinigameOperation
{
    internal const string Id = "w101.fairgrounds";
    internal const string Version = "w101-fairgrounds-v1";

    private static readonly RectangleF DefaultBoardBounds = new(0.28f, 0.20f, 0.44f, 0.62f);

    internal static PreparedDeckJob Prepare(
        WizwalkerTarget target,
        bool enableActions,
        W101FairgroundsMinigameRuntime runtime,
        W101FairgroundsMinigameOptions? options = null,
        IReadOnlyDictionary<string, string>? sourcePins = null)
    {
        if (!enableActions)
            throw new InvalidOperationException("Fairgrounds actions are disabled; enable explicitly.");
        ArgumentNullException.ThrowIfNull(runtime);
        options ??= new W101FairgroundsMinigameOptions();
        if (options.MaxSteps is < 1 or > 400 || options.TimeoutSeconds is < 5 or > 400)
            throw new InvalidDataException("Invalid fairgrounds step or timeout limit.");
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
        return new(request, (context, token) => RunAsync(context, target, runtime, frozenOpts, token));
    }

    internal static async Task<OperationOutcome> RunAsync(
        OperationContext context,
        WizwalkerTarget target,
        W101FairgroundsMinigameRuntime runtime,
        W101FairgroundsMinigameOptions options,
        CancellationToken external)
    {
        Directory.CreateDirectory(context.Directory);
        string reportPath = Path.Combine(context.Directory, "fairgrounds-report.json");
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
        var seenSnapshotIds = new HashSet<string>(StringComparer.Ordinal);
        long lastObservedTicks = 0;
        OperationState state = OperationState.Completed;
        string reason = "fairgrounds-step-budget-reached";
        bool crownBlocked = false;
        int actionsDispatched = 0;

        try
        {
            for (int step = 0; step < options.MaxSteps; step++)
            {
                if (!Ready())
                {
                    state = actionsDispatched > 0 ? OperationState.Unknown : OperationState.Failed;
                    reason = "fairgrounds-target-or-lease-unavailable";
                    break;
                }

                var snap = await runtime.ObserveGame(context, token).ConfigureAwait(false);
                if (!snap.CleanupConfirmed || !seenSnapshotIds.Add(snap.SnapshotId) || snap.ObservedUtcTicks <= lastObservedTicks)
                {
                    state = OperationState.Interrupted;
                    reason = "fairgrounds-observation-stale-or-uncleaned";
                    break;
                }
                lastObservedTicks = snap.ObservedUtcTicks;

                var reqJson = BuildMinigameRequestJson(snap);
                string decJson;
                if (runtime.Router is not null)
                {
                    var routed = await runtime.Router.DispatchAsync(
                        new CapabilityRequest("minigame.evaluate", CombatTurnRequestJson: reqJson),
                        token).ConfigureAwait(false);
                    decJson = routed.Payload as string ?? string.Empty;
                }
                else
                {
                    decJson = MaelstromRustBridge.EvaluateMinigameJson(reqJson);
                }

                if (string.IsNullOrWhiteSpace(decJson) || decJson.Contains("\"error\"", StringComparison.Ordinal))
                {
                    state = OperationState.Failed;
                    reason = "fairgrounds-evaluation-failed";
                    break;
                }

                using var doc = JsonDocument.Parse(decJson);
                var root = doc.RootElement;
                string actionKind = root.ValueKind == JsonValueKind.String
                    ? (root.GetString() ?? "HoldAwaitFrame")
                    : root.EnumerateObject().First().Name;
                JsonElement body = root.ValueKind == JsonValueKind.Object
                    ? root.EnumerateObject().First().Value
                    : root;

                var board = runtime.BoardBounds ?? DefaultBoardBounds;
                int rows = Math.Max(1, snap.GridRows);
                int cols = Math.Max(1, snap.GridCols);

                switch (actionKind)
                {
                    case "AbortCrownPrompt":
                        {
                            crownBlocked = true;
                            string prompt = body.TryGetProperty("detected_prompt", out var pEl)
                                ? (pEl.GetString() ?? "CrownPrompt")
                                : "CrownPrompt";
                            var esc = await runtime.SendKeyPulse(context, "ESCAPE", Ready, token).ConfigureAwait(false);
                            receipts.Add(new { step, actionKind, snap.Game, prompt, esc });
                            if (!esc.InputReleased)
                            {
                                context.Input!.RequireRecovery("Fairgrounds Crown ESCAPE release unconfirmed.");
                                state = OperationState.CleanupFailed;
                                reason = "fairgrounds-crown-escape-unconfirmed";
                            }
                            else
                            {
                                reason = $"fairgrounds-crown-blocked:{prompt}";
                            }
                            goto Done;
                        }

                    case "DismissReward":
                        {
                            string key = body.TryGetProperty("key", out var kEl) ? (kEl.GetString() ?? "SPACE") : "SPACE";
                            var pulse = await runtime.SendKeyPulse(context, key, Ready, token).ConfigureAwait(false);
                            receipts.Add(new { step, actionKind, snap.Game, pulse });
                            actionsDispatched++;
                            if (!pulse.InputReleased)
                            {
                                context.Input!.RequireRecovery("Fairgrounds reward key release unconfirmed.");
                                state = OperationState.CleanupFailed;
                                reason = "fairgrounds-reward-release-unconfirmed";
                            }
                            else
                            {
                                reason = $"fairgrounds-completed:{snap.Game}";
                            }
                            goto Done;
                        }

                    case "SwapPotionTiles":
                        {
                            int r1 = body.GetProperty("from_row").GetInt32();
                            int c1 = body.GetProperty("from_col").GetInt32();
                            int r2 = body.GetProperty("to_row").GetInt32();
                            int c2 = body.GetProperty("to_col").GetInt32();
                            var click1 = await runtime.ClickControl(context, CellRect(board, rows, cols, r1, c1), false, Ready, token).ConfigureAwait(false);
                            var click2 = await runtime.ClickControl(context, CellRect(board, rows, cols, r2, c2), false, Ready, token).ConfigureAwait(false);
                            receipts.Add(new { step, actionKind, r1, c1, r2, c2, click1, click2 });
                            actionsDispatched += 2;
                            if (!click1.InputReleased || !click2.InputReleased)
                            {
                                context.Input!.RequireRecovery("PotionMotion swap release unconfirmed.");
                                state = OperationState.CleanupFailed;
                                reason = "fairgrounds-swap-release-unconfirmed";
                            }
                            break;
                        }

                    case "FlipMemoryPair":
                        {
                            int s1 = body.GetProperty("first_slot").GetInt32();
                            int s2 = body.GetProperty("second_slot").GetInt32();
                            var c1 = await runtime.ClickControl(context, MemorySlotRect(runtime, board, cols, s1), false, Ready, token).ConfigureAwait(false);
                            var c2 = await runtime.ClickControl(context, MemorySlotRect(runtime, board, cols, s2), false, Ready, token).ConfigureAwait(false);
                            receipts.Add(new { step, actionKind, s1, s2, c1, c2 });
                            actionsDispatched += 2;
                            if (!c1.InputReleased || !c2.InputReleased)
                            {
                                context.Input!.RequireRecovery("Conjuration pair release unconfirmed.");
                                state = OperationState.CleanupFailed;
                                reason = "fairgrounds-memory-pair-release-unconfirmed";
                            }
                            break;
                        }

                    case "FlipMemoryProbe":
                        {
                            int slot = body.GetProperty("slot_index").GetInt32();
                            var click = await runtime.ClickControl(context, MemorySlotRect(runtime, board, cols, slot), false, Ready, token).ConfigureAwait(false);
                            receipts.Add(new { step, actionKind, slot, click });
                            actionsDispatched++;
                            if (!click.InputReleased)
                            {
                                context.Input!.RequireRecovery("Conjuration probe release unconfirmed.");
                                state = OperationState.CleanupFailed;
                                reason = "fairgrounds-memory-probe-release-unconfirmed";
                            }
                            break;
                        }

                    case "ClickStoneCluster":
                        {
                            int r = body.GetProperty("row").GetInt32();
                            int c = body.GetProperty("col").GetInt32();
                            var click = await runtime.ClickControl(context, CellRect(board, rows, cols, r, c), false, Ready, token).ConfigureAwait(false);
                            receipts.Add(new { step, actionKind, r, c, click });
                            actionsDispatched++;
                            if (!click.InputReleased)
                            {
                                context.Input!.RequireRecovery("SorceryStones cluster release unconfirmed.");
                                state = OperationState.CleanupFailed;
                                reason = "fairgrounds-stones-release-unconfirmed";
                            }
                            break;
                        }

                    case "RotateChooChooTile":
                        {
                            int r = body.GetProperty("row").GetInt32();
                            int c = body.GetProperty("col").GetInt32();
                            bool rightClick = body.TryGetProperty("right_click", out var rc) && rc.ValueKind == JsonValueKind.True;
                            var click = await runtime.ClickControl(context, CellRect(board, rows, cols, r, c), rightClick, Ready, token).ConfigureAwait(false);
                            receipts.Add(new { step, actionKind, r, c, rightClick, click });
                            actionsDispatched++;
                            if (!click.InputReleased)
                            {
                                context.Input!.RequireRecovery("ChooChooZoo tile release unconfirmed.");
                                state = OperationState.CleanupFailed;
                                reason = "fairgrounds-choo-release-unconfirmed";
                            }
                            break;
                        }

                    case "ToggleChooChooSpeed":
                    case "ExecuteDiegoMove":
                    case "MoveDoodleDirection":
                        {
                            string key = body.TryGetProperty("key", out var kEl) ? (kEl.GetString() ?? "SPACE") : "SPACE";
                            var pulse = await runtime.SendKeyPulse(context, key, Ready, token).ConfigureAwait(false);
                            receipts.Add(new { step, actionKind, snap.Game, key, pulse });
                            actionsDispatched++;
                            if (!pulse.InputReleased)
                            {
                                context.Input!.RequireRecovery($"Fairgrounds key '{key}' release unconfirmed.");
                                state = OperationState.CleanupFailed;
                                reason = "fairgrounds-key-release-unconfirmed";
                            }
                            break;
                        }

                    case "ControlSkullRider":
                        {
                            if (body.TryGetProperty("vertical_key", out var vkEl) && vkEl.ValueKind == JsonValueKind.String && vkEl.GetString() is { } vkey)
                            {
                                var move = await runtime.SendKeyPulse(context, vkey, Ready, token).ConfigureAwait(false);
                                receipts.Add(new { step, actionKind, key = vkey, move });
                                actionsDispatched++;
                                if (!move.InputReleased)
                                {
                                    context.Input!.RequireRecovery("SkullRiders vertical key release unconfirmed.");
                                    state = OperationState.CleanupFailed;
                                    reason = "fairgrounds-rider-move-unconfirmed";
                                    goto Done;
                                }
                            }
                            if (body.TryGetProperty("fire", out var fEl) && fEl.ValueKind == JsonValueKind.True)
                            {
                                var fire = await runtime.SendKeyPulse(context, "SPACE", Ready, token).ConfigureAwait(false);
                                receipts.Add(new { step, actionKind, key = "SPACE", fire });
                                actionsDispatched++;
                                if (!fire.InputReleased)
                                {
                                    context.Input!.RequireRecovery("SkullRiders fire key release unconfirmed.");
                                    state = OperationState.CleanupFailed;
                                    reason = "fairgrounds-rider-fire-unconfirmed";
                                    goto Done;
                                }
                            }
                            break;
                        }

                    case "FireHotShots":
                        {
                            double tx = body.GetProperty("target_x").GetDouble();
                            double ty = body.GetProperty("target_y").GetDouble();
                            int holdMs = body.GetProperty("hold_ms").GetInt32();
                            var pt = new PointF((float)Math.Clamp(tx, 0.0, 1.0), (float)Math.Clamp(ty, 0.0, 1.0));
                            RoutineReceipt shot = runtime.ChargeReleaseControl is not null
                                ? await runtime.ChargeReleaseControl(context, pt, holdMs, Ready, token).ConfigureAwait(false)
                                : await runtime.ClickControl(context, new RectangleF(Math.Clamp(pt.X - 0.02f, 0f, 0.96f), Math.Clamp(pt.Y - 0.02f, 0f, 0.96f), 0.04f, 0.04f), false, Ready, token).ConfigureAwait(false);
                            receipts.Add(new { step, actionKind, tx, ty, holdMs, shot });
                            actionsDispatched++;
                            if (!shot.InputReleased)
                            {
                                context.Input!.RequireRecovery("HotShots charge release unconfirmed.");
                                state = OperationState.CleanupFailed;
                                reason = "fairgrounds-hotshots-release-unconfirmed";
                            }
                            break;
                        }

                    default:
                        receipts.Add(new { step, actionKind });
                        await runtime.Delay(options.PollMilliseconds, token).ConfigureAwait(false);
                        break;
                }

                if (state != OperationState.Completed)
                    break;
            }
        }
        catch (OperationCanceledException)
        {
            state = deadline.IsCancellationRequested ? OperationState.TimedOut : OperationState.Cancelled;
            reason = deadline.IsCancellationRequested ? "fairgrounds-deadline-exceeded" : "fairgrounds-cancelled";
        }
        catch (Exception ex)
        {
            state = receipts.Count > 0 ? OperationState.Unknown : OperationState.Failed;
            reason = ex.Message.Length <= 300 ? ex.Message : ex.Message[..300];
        }

    Done:
        if (context.Input?.RecoveryRequired == true)
        {
            state = OperationState.CleanupFailed;
            reason = "fairgrounds-input-recovery-required";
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

        GameExperiments.WriteAtomic(reportPath, new
        {
            schemaVersion = 1,
            operationId = context.Request.Id,
            target,
            state,
            reason,
            crownBlocked,
            actionsDispatched,
            receipts,
            cleanupConfirmed = context.Input?.RecoveryRequired != true,
            elapsedMs = runtime.Clock() - started,
        });

        return new OperationOutcome(state, reason, [reportPath]);
    }

    internal static string BuildMinigameRequestJson(W101FairgroundsMinigameSnapshot snap) =>
        JsonSerializer.Serialize(new
        {
            game = snap.Game,
            reward_dialog_open = snap.RewardDialogOpen,
            active_ui_prompt_text = snap.ActivePromptText,
            grid_rows = Math.Max(1, snap.GridRows),
            grid_cols = Math.Max(1, snap.GridCols),
            grid_cells = snap.GridCells ?? [],
            memory_slots = snap.MemorySlots ?? [],
            choo_target_tile = snap.ChooTargetTile,
            choo_right_click = snap.ChooRightClick,
            choo_path_clear = snap.ChooPathClear,
            diego_hazard_dist = snap.DiegoHazardDist,
            diego_hazard_is_low = snap.DiegoHazardIsLow,
            diego_enemy_blocking = snap.DiegoEnemyBlocking,
            doodle_player = snap.DoodlePlayer ?? [4, 4],
            doodle_gems = snap.DoodleGems ?? [],
            doodle_hazards = snap.DoodleHazards ?? [],
            doodle_walls = snap.DoodleWalls ?? [],
            rider_y = snap.RiderY,
            rider_target_y = snap.RiderTargetY,
            rider_obstacle_y = snap.RiderObstacleY,
            rider_fire_ready = snap.RiderFireReady,
            hot_shots_origin = snap.HotShotsOrigin ?? [0.5, 0.9],
            hot_shots_targets = snap.HotShotsTargets ?? [],
        });

    private static RectangleF CellRect(RectangleF board, int rows, int cols, int row, int col)
    {
        float cw = board.Width / cols;
        float ch = board.Height / rows;
        int clampedCol = Math.Clamp(col, 0, cols - 1);
        int clampedRow = Math.Clamp(row, 0, rows - 1);
        return new RectangleF(board.X + clampedCol * cw, board.Y + clampedRow * ch, cw, ch);
    }

    private static RectangleF MemorySlotRect(W101FairgroundsMinigameRuntime runtime, RectangleF board, int cols, int slotIndex)
    {
        if (runtime.MemoryCardBounds is { } list && slotIndex >= 0 && slotIndex < list.Count)
            return list[slotIndex];
        int c = slotIndex % Math.Max(1, cols);
        int r = slotIndex / Math.Max(1, cols);
        return CellRect(board, Math.Max(1, cols), Math.Max(1, cols), r, c);
    }
}
