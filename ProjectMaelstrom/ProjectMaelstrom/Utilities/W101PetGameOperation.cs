using System.Text.Json;
using ProjectMaelstrom.Routing;

namespace ProjectMaelstrom.Utilities;

/// <summary>
/// Bounded snapshot fed to <see cref="W101PetGameOperation"/> (<c>w101.pet-game</c>).
/// </summary>
internal sealed record W101PetGameSnapshot(
    string SnapshotId,
    long ObservedUtcTicks,
    bool CleanupConfirmed,
    string Game,
    int CurrentEnergy,
    string PetAge = "Adult",
    string Goal = "MaxPetXp",
    int RoundsWon = 0,
    bool RewardDialogOpen = false,
    string? ActivePromptText = null,
    IReadOnlyList<string>? ArrowSequence = null,
    int MazeWidth = 9,
    int MazeHeight = 9,
    int[]? MazePlayer = null,
    IReadOnlyList<int[]>? MazeGhosts = null,
    IReadOnlyList<int[]>? MazeSnacks = null,
    IReadOnlyList<int[]>? MazeWalls = null,
    int SnacksCollected = 0,
    double BasketX = 0.5,
    IReadOnlyList<object>? FallingItems = null,
    int CurrentScore = 0,
    int TargetScore = 50,
    double[]? CannonOrigin = null,
    double[]? CannonTarget = null,
    int CannonTargetsRemaining = 0,
    string? SelectedSnackName = null);

/// <summary>
/// Trusted observation and single-lease input bindings for <see cref="W101PetGameOperation"/>.
/// </summary>
internal sealed record W101PetGameRuntime(
    Func<WizwalkerTarget, bool> IsCurrent,
    Func<uint> Activity,
    Func<WizwalkerTarget, uint, bool> Ready,
    Func<OperationContext, CancellationToken, Task<W101PetGameSnapshot>> ObserveGame,
    Func<OperationContext, string, Func<bool>, CancellationToken, Task<RoutineReceipt>> SendKeyPulse,
    Func<OperationContext, RectangleF, Func<bool>, CancellationToken, Task<RoutineReceipt>> ClickControl,
    Func<double> Clock,
    Func<int, CancellationToken, Task> Delay,
    MaelstromCapabilityRouter? Router = null,
    RectangleF? SkipSnackButtonBounds = null,
    RectangleF? FeedSnackButtonBounds = null);

internal sealed record W101PetGameOptions(
    bool AuthorizeLiveSnackFeeding = false,
    int MaxSteps = 48,
    int TimeoutSeconds = 90,
    int PollMilliseconds = 110);

/// <summary>
/// Bounded multi-game Pet Pavilion executor (<c>w101.pet-game</c>) backed by Rust <c>pet.evaluate</c>.
/// Supports <c>DanceGame</c>, <c>MazeGame</c>, <c>GobblerDrop</c>, <c>CannonGame</c>,
/// <c>GrumpyGobblers</c>, and <c>ChooChooZoo</c>, enforces the strict default-false snack feeding gate,
/// and unconditionally blocks/dismisses Crown Shop or Energy Elixir prompts with <c>ESCAPE</c>.
/// </summary>
internal static class W101PetGameOperation
{
    internal const string Id = "w101.pet-game";
    internal const string Version = "w101-pet-game-v1";

    private static readonly RectangleF DefaultSkipSnackBounds = new(0.40f, 0.80f, 0.08f, 0.05f);
    private static readonly RectangleF DefaultFeedSnackBounds = new(0.60f, 0.80f, 0.08f, 0.05f);

    internal static PreparedDeckJob Prepare(
        WizwalkerTarget target,
        bool enableActions,
        W101PetGameRuntime runtime,
        W101PetGameOptions? options = null,
        IReadOnlyDictionary<string, string>? sourcePins = null)
    {
        if (!enableActions)
            throw new InvalidOperationException("Pet game actions are disabled; enable explicitly.");
        ArgumentNullException.ThrowIfNull(runtime);
        options ??= new W101PetGameOptions();
        if (options.MaxSteps is < 1 or > 200 || options.TimeoutSeconds is < 5 or > 300)
            throw new InvalidDataException("Invalid pet game step or timeout limit.");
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
        W101PetGameRuntime runtime,
        W101PetGameOptions options,
        CancellationToken cancellation)
    {
        using var deadline = new CancellationTokenSource(TimeSpan.FromSeconds(options.TimeoutSeconds));
        using var bounded = CancellationTokenSource.CreateLinkedTokenSource(cancellation, deadline.Token);
        var token = bounded.Token;

        double started = runtime.Clock();
        uint baseline = runtime.Activity();
        string reportPath = Path.Combine(context.Directory, "pet-game.json");
        var receipts = new List<object>();
        var state = OperationState.Completed;
        string reason = "pet-game-step-budget-exhausted";
        bool crownBlocked = false;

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
            startHub.PublishGovernance(g => g with
            {
                SnackFeedingAuthorized = options.AuthorizeLiveSnackFeeding,
            });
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
            for (int stepIdx = 0; stepIdx < options.MaxSteps; stepIdx++)
            {
                if (!Ready())
                {
                    state = OperationState.Failed;
                    reason = "pet-game-target-or-lease-unavailable";
                    break;
                }

                var snap = await runtime.ObserveGame(context, token).ConfigureAwait(false);
                if (!snap.CleanupConfirmed)
                {
                    await runtime.Delay(options.PollMilliseconds, token).ConfigureAwait(false);
                    continue;
                }

                string reqJson = JsonSerializer.Serialize(new
                {
                    game = snap.Game,
                    pet_age = snap.PetAge,
                    current_energy = snap.CurrentEnergy,
                    goal = snap.Goal,
                    rounds_won = snap.RoundsWon,
                    reward_dialog_open = snap.RewardDialogOpen,
                    active_ui_prompt_text = snap.ActivePromptText,
                    arrow_sequence = snap.ArrowSequence ?? Array.Empty<string>(),
                    maze_width = snap.MazeWidth,
                    maze_height = snap.MazeHeight,
                    maze_player = snap.MazePlayer ?? [4, 4],
                    maze_ghosts = snap.MazeGhosts ?? Array.Empty<int[]>(),
                    maze_snacks = snap.MazeSnacks ?? Array.Empty<int[]>(),
                    maze_walls = snap.MazeWalls ?? Array.Empty<int[]>(),
                    snacks_collected = snap.SnacksCollected,
                    basket_x = snap.BasketX,
                    falling_items = snap.FallingItems ?? Array.Empty<object>(),
                    current_score = snap.CurrentScore,
                    target_score = snap.TargetScore,
                    cannon_origin = snap.CannonOrigin ?? [0.15, 0.85],
                    cannon_target = snap.CannonTarget,
                    cannon_targets_remaining = snap.CannonTargetsRemaining,
                    snack_feeding_authorized = options.AuthorizeLiveSnackFeeding,
                    selected_snack_name = snap.SelectedSnackName,
                });

                string decJson;
                if (runtime.Router is not null)
                {
                    var routed = await runtime.Router.DispatchAsync(
                        new CapabilityRequest("pet.evaluate", CombatTurnRequestJson: reqJson),
                        token).ConfigureAwait(false);
                    decJson = routed.Payload as string ?? string.Empty;
                }
                else
                {
                    decJson = MaelstromRustBridge.EvaluatePetGameJson(reqJson);
                }

                if (string.IsNullOrWhiteSpace(decJson) || decJson.Contains("\"error\"", StringComparison.Ordinal))
                {
                    state = OperationState.Failed;
                    reason = "pet-game-evaluation-failed";
                    break;
                }

                using var decDoc = JsonDocument.Parse(decJson);
                var root = decDoc.RootElement;
                string kind = root.ValueKind == JsonValueKind.String
                    ? (root.GetString() ?? "Unknown")
                    : root.EnumerateObject().First().Name;
                JsonElement body = root.ValueKind == JsonValueKind.Object
                    ? root.EnumerateObject().First().Value
                    : root;

                bool stop = false;
                switch (kind)
                {
                    case "AbortCrownPrompt":
                        {
                            crownBlocked = true;
                            var esc = await runtime.SendKeyPulse(context, "ESCAPE", Ready, token).ConfigureAwait(false);
                            receipts.Add(new { stepIdx, kind, esc });
                            if (!esc.InputReleased)
                            {
                                context.Input!.RequireRecovery("Pet game Crown abort ESCAPE release unconfirmed.");
                                state = OperationState.CleanupFailed;
                                reason = "pet-game-crown-escape-unconfirmed";
                            }
                            else
                            {
                                state = OperationState.Completed;
                                reason = "pet-game-crown-prompt-blocked";
                            }
                            stop = true;
                            break;
                        }

                    case "HaltInsufficientEnergy":
                        receipts.Add(new { stepIdx, kind });
                        state = OperationState.Completed;
                        reason = "pet-game-insufficient-energy";
                        stop = true;
                        break;

                    case "PlayDanceArrows":
                        {
                            bool failed = false;
                            var keys = body.TryGetProperty("keys", out var kArr) && kArr.ValueKind == JsonValueKind.Array
                                ? kArr.EnumerateArray().Select(e => e.GetString() ?? "").Where(s => !string.IsNullOrEmpty(s)).ToArray()
                                : [];
                            foreach (var arrowKey in keys)
                            {
                                var pulse = await runtime.SendKeyPulse(context, arrowKey, Ready, token).ConfigureAwait(false);
                                receipts.Add(new { stepIdx, kind, arrowKey, pulse });
                                if (!pulse.InputReleased)
                                {
                                    context.Input!.RequireRecovery($"Dance arrow {arrowKey} release unconfirmed.");
                                    state = OperationState.CleanupFailed;
                                    reason = "pet-dance-arrow-release-unconfirmed";
                                    failed = true;
                                    break;
                                }
                            }
                            if (failed) stop = true;
                            break;
                        }

                    case "MoveMazeDirection":
                        {
                            string dir = body.TryGetProperty("direction_key", out var dEl) ? (dEl.GetString() ?? "UP") : "UP";
                            var pulse = await runtime.SendKeyPulse(context, dir, Ready, token).ConfigureAwait(false);
                            receipts.Add(new { stepIdx, kind, dir, pulse });
                            if (!pulse.InputReleased)
                            {
                                context.Input!.RequireRecovery($"Maze direction {dir} release unconfirmed.");
                                state = OperationState.CleanupFailed;
                                reason = "pet-maze-release-unconfirmed";
                                stop = true;
                            }
                            break;
                        }

                    case "SteerDropBasket":
                        {
                            string? key = body.TryGetProperty("key_to_hold", out var khEl) && khEl.ValueKind == JsonValueKind.String
                                ? khEl.GetString()
                                : null;
                            if (!string.IsNullOrWhiteSpace(key))
                            {
                                var pulse = await runtime.SendKeyPulse(context, key, Ready, token).ConfigureAwait(false);
                                receipts.Add(new { stepIdx, kind, key, pulse });
                                if (!pulse.InputReleased)
                                {
                                    context.Input!.RequireRecovery("GobblerDrop key release unconfirmed.");
                                    state = OperationState.CleanupFailed;
                                    reason = "pet-drop-release-unconfirmed";
                                    stop = true;
                                }
                            }
                            break;
                        }

                    case "FireCannonShot":
                        {
                            var fire = await runtime.SendKeyPulse(context, "SPACE", Ready, token).ConfigureAwait(false);
                            receipts.Add(new { stepIdx, kind, shot = body.Clone(), fire });
                            if (!fire.InputReleased)
                            {
                                context.Input!.RequireRecovery("Cannon shot SPACE release unconfirmed.");
                                state = OperationState.CleanupFailed;
                                reason = "pet-cannon-release-unconfirmed";
                                stop = true;
                            }
                            break;
                        }

                    case "ExitAndSelectSnack":
                        {
                            bool authorized = options.AuthorizeLiveSnackFeeding &&
                                              body.TryGetProperty("snack_feeding_authorized", out var authEl) &&
                                              authEl.ValueKind == JsonValueKind.True;
                            string? snack = authorized &&
                                            body.TryGetProperty("selected_snack_name", out var snEl) &&
                                            snEl.ValueKind == JsonValueKind.String
                                ? snEl.GetString()
                                : null;
                            RectangleF targetBtn = authorized && !string.IsNullOrWhiteSpace(snack)
                                ? (runtime.FeedSnackButtonBounds ?? DefaultFeedSnackBounds)
                                : (runtime.SkipSnackButtonBounds ?? DefaultSkipSnackBounds);
                            var snackClick = await runtime.ClickControl(context, targetBtn, Ready, token).ConfigureAwait(false);
                            receipts.Add(new { stepIdx, kind, authorized, snack, snackClick });
                            if (!snackClick.InputReleased)
                            {
                                context.Input!.RequireRecovery("Pet post-game snack click release unconfirmed.");
                                state = OperationState.CleanupFailed;
                                reason = "pet-snack-release-unconfirmed";
                            }
                            else
                            {
                                state = OperationState.Completed;
                                reason = authorized && snack is not null
                                    ? $"pet-game-complete-fed:{snack}"
                                    : "pet-game-complete-snack-skipped";
                            }
                            stop = true;
                            break;
                        }

                    default:
                        receipts.Add(new { stepIdx, kind });
                        break;
                }

                if (stop) break;
                await runtime.Delay(options.PollMilliseconds, token).ConfigureAwait(false);
            }
        }
        catch (OperationCanceledException)
        {
            state = deadline.IsCancellationRequested ? OperationState.TimedOut : OperationState.Cancelled;
            reason = deadline.IsCancellationRequested ? "pet-game-deadline-exceeded" : "pet-game-cancelled";
        }
        catch (Exception ex)
        {
            state = receipts.Count > 0 ? OperationState.Unknown : OperationState.Failed;
            reason = ex.Message.Length <= 300 ? ex.Message : ex.Message[..300];
        }

        if (context.Input?.RecoveryRequired == true)
        {
            state = OperationState.CleanupFailed;
            reason = "pet-game-input-recovery-required";
        }

        if (runtime.Router?.Hub is { } endHub)
        {
            endHub.PublishActions(a => a with
            {
                ActiveOperationId = null,
                ActiveActionKind = null,
                InputLeaseHeld = false,
                LatchesClean = state != OperationState.CleanupFailed,
                LastReceiptAction = Id,
                LastReceiptAccepted = state == OperationState.Completed,
                LastReceiptReleased = state != OperationState.CleanupFailed,
                LastReceiptSummary = reason,
            });
        }

        await File.WriteAllTextAsync(
            reportPath,
            JsonSerializer.Serialize(new
            {
                operation = Id,
                version = Version,
                state = state.ToString(),
                reason,
                crownBlocked,
                steps = receipts.Count,
                receipts,
            }, new JsonSerializerOptions { WriteIndented = true }),
            CancellationToken.None).ConfigureAwait(false);

        return new OperationOutcome(state, reason, new Dictionary<string, string> { ["report"] = reportPath });
    }
}
