using System.Text.Json;
using ProjectMaelstrom.Data;
using ProjectMaelstrom.Routing;

namespace ProjectMaelstrom.Utilities;

/// <summary>
/// Runtime bindings for <see cref="W101SideActivityOperation"/> (<c>w101.side-activity</c>).
/// </summary>
internal sealed record W101SideActivityRuntime(
    Func<WizwalkerTarget, bool> IsCurrent,
    Func<uint> Activity,
    Func<WizwalkerTarget, uint, bool> Ready,
    Func<DataBorrow> BorrowTruth,
    Func<W101NavigationPose> ReadPose,
    Func<OperationContext, string, Func<bool>, CancellationToken, Task<RoutineReceipt>> SendKeyPulse,
    Func<OperationContext, RectangleF, Func<bool>, CancellationToken, Task<RoutineReceipt>> ClickControl,
    Func<OperationContext, (double X, double Y, double Z), string, Func<bool>, CancellationToken, Task<W101WaypointStepResult>> MoveTowardWaypoint,
    Func<double> Clock,
    Func<int, CancellationToken, Task> Delay,
    MaelstromCapabilityRouter? Router = null,
    RectangleF? SkipSnackButtonBounds = null,
    RectangleF? FeedSnackButtonBounds = null,
    RectangleF? CraftConfirmButtonBounds = null,
    W101SilverChestRuntime? SilverChestRuntime = null,
    W101FishingRuntime? FishingRuntime = null);

/// <summary>
/// Explicit live-session policy options for <see cref="W101SideActivityOperation"/>.
/// Per <c>AGENTS.md</c>, <see cref="AuthorizeLiveSnackFeeding"/> strictly defaults to <c>false</c>
/// so unattended runs never consume pet snacks without explicit live authorization, and Crown Shop /
/// Crowns speedup prompts are unconditionally blocked and dismissed via <c>ESCAPE</c>.
/// </summary>
internal sealed record W101SideActivityOptions(
    bool PetTrainingEnabled = true,
    bool AuthorizeLiveSnackFeeding = false,
    int MaxPermittedSnackRank = 7,
    bool AllowMegaSnacks = false,
    double EnergyCapRatioTrigger = 0.85,
    int TimeoutSeconds = 60,
    bool FishingEnabled = false,
    string? PreferredFishSchool = null);

/// <summary>
/// Bounded Energy, Gardening, Crafting/Transmutation/Bazaar, and Policy-Gated Pet Pavilion
/// Side-Activity Executor (<c>w101.side-activity</c>).
/// </summary>
internal static class W101SideActivityOperation
{
    internal const string Id = "w101.side-activity";
    internal const string Version = "w101-side-activity-v1";

    private static readonly RectangleF DefaultSkipSnackBounds = new(0.40f, 0.80f, 0.08f, 0.05f);
    private static readonly RectangleF DefaultFeedSnackBounds = new(0.60f, 0.80f, 0.08f, 0.05f);
    private static readonly RectangleF DefaultCraftConfirmBounds = new(0.50f, 0.78f, 0.10f, 0.05f);

    internal static PreparedDeckJob Prepare(
        WizwalkerTarget target,
        bool enableActions,
        W101SideActivityRuntime runtime,
        W101ProgressionSessionState? session = null,
        W101SideActivityOptions? options = null,
        string? customSideContextJson = null,
        IReadOnlyDictionary<string, string>? sourcePins = null)
    {
        if (!enableActions)
            throw new InvalidOperationException("Side-activity actions are disabled; enable explicitly.");
        ArgumentNullException.ThrowIfNull(runtime);
        options ??= new W101SideActivityOptions();
        if (options.TimeoutSeconds is < 5 or > 300)
            throw new InvalidDataException("Side-activity timeout must be 5–300 seconds.");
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
        var activeSession = session ?? new W101ProgressionSessionState();
        var frozenOpts = options;
        return new(request, (context, token) => RunAsync(context, target, runtime, activeSession, frozenOpts, customSideContextJson, token));
    }

    internal static string BuildSideActivityRequestFromBorrow(DataBorrow borrow, W101ProgressionSessionState session, W101SideActivityOptions options)
    {
        var facts = borrow.LatestFacts?.Values;
        bool inCombat = borrow.MetaTags.Any(t => t.Equals("combat", StringComparison.OrdinalIgnoreCase));
        bool inDungeon = borrow.MetaTags.Any(t => t.Equals("dungeon", StringComparison.OrdinalIgnoreCase));
        bool nativeIdle = ReadBool(facts, "nativeIdle") ?? false;
        bool isSafe = nativeIdle || (borrow.Location is { } loc &&
                      (loc.Contains("Commons", StringComparison.OrdinalIgnoreCase) ||
                       loc.Contains("Home", StringComparison.OrdinalIgnoreCase) ||
                       loc.Contains("Pavilion", StringComparison.OrdinalIgnoreCase) ||
                       loc.Contains("Bazaar", StringComparison.OrdinalIgnoreCase)));

        int curEnergy = (int)Math.Round(ReadDouble(facts, "energy") ?? 0.0);
        int maxEnergy = Math.Max(1, (int)Math.Round(ReadDouble(facts, "energy.max") ?? 100.0));
        int curGold = (int)Math.Round(ReadDouble(facts, "gold.current") ?? 0.0);
        string? uiPrompt = ReadString(facts, "ui.prompt_text");

        JsonElement? gardenPlants = facts is not null && facts.TryGetValue("garden.plants", out var gp) ? gp : null;
        int emptyGardenPlots = Math.Max(0, (int)Math.Round(ReadDouble(facts, "garden.empty_plots") ?? 0.0));
        string? replantSeedName = ReadString(facts, "garden.replant_seed");
        string? gardenStrategy = ReadString(facts, "garden.strategy");
        double? canaryProgress = ReadDouble(facts, "garden.canary_progress");
        double? canaryConfidence = ReadDouble(facts, "garden.canary_confidence");
        int minFullGardenEnergy = Math.Max(0, (int)Math.Round(ReadDouble(facts, "garden.min_full_energy") ?? 0.0));
        bool freezeDoubleGardening = ReadBool(facts, "garden.freeze_double_gardening") ?? false;
        bool pauseVisitsLowEnergy = ReadBool(facts, "garden.pause_low_energy_visit") ?? false;
        JsonElement? availableSnacks = facts is not null && facts.TryGetValue("pet.snacks", out var ps) ? ps : null;
        string? preferredPetGame = ReadString(facts, "pet.preferred_game");
        JsonElement? targetRecipe = facts is not null && facts.TryGetValue("crafting.target_recipe", out var tr) ? tr : null;
        JsonElement? knownTransmutes = facts is not null && facts.TryGetValue("crafting.known_transmutes", out var kt) ? kt : null;
        JsonElement? reagentInv = facts is not null && facts.TryGetValue("crafting.reagents", out var ri) ? ri : null;
        JsonElement? bazaarListings = facts is not null && facts.TryGetValue("bazaar.listings", out var bl) ? bl : null;

        var payload = new
        {
            context = new
            {
                is_safe_from_mobs = isSafe && !inCombat,
                in_dungeon_instance = inDungeon,
                in_combat = inCombat,
                active_ui_prompt_text = uiPrompt,
                current_energy = Math.Max(0, curEnergy),
                max_energy = maxEnergy,
                energy_cap_ratio_trigger = options.EnergyCapRatioTrigger,
                current_gold = Math.Max(0, curGold),
                max_gold = Math.Max(50_000, session.MaxGold),
                garden_plants = gardenPlants ?? JsonSerializer.SerializeToElement(Array.Empty<object>()),
                empty_garden_plots = emptyGardenPlots,
                replant_seed_name = replantSeedName,
                harvest_strategy = gardenStrategy ?? "FullElderReSeed",
                canary_progress_to_elder = canaryProgress,
                canary_confidence = canaryConfidence,
                min_full_garden_energy = minFullGardenEnergy,
                freeze_for_double_gardening = freezeDoubleGardening,
                pause_house_visits_when_low_energy = pauseVisitsLowEnergy,
                crafting_slots_ready = ReadBool(facts, "crafting.slots_ready") ?? true,
                target_recipe = targetRecipe,
                known_transmutes = knownTransmutes ?? JsonSerializer.SerializeToElement(Array.Empty<object>()),
                reagent_inventory = reagentInv ?? JsonSerializer.SerializeToElement(new Dictionary<string, int>()),
                bazaar_listings = bazaarListings ?? JsonSerializer.SerializeToElement(new Dictionary<string, int[]>()),
                pet_training_enabled = options.PetTrainingEnabled,
                preferred_pet_game = preferredPetGame,
                pet_school = session.WizardSchool,
                snack_feeding_policy = new
                {
                    authorized = options.AuthorizeLiveSnackFeeding,
                    max_snack_rank = options.MaxPermittedSnackRank,
                    allow_mega_snacks = options.AllowMegaSnacks,
                    reserve_count = 1,
                },
                available_snacks = availableSnacks ?? JsonSerializer.SerializeToElement(Array.Empty<object>()),
            },
        };

        return JsonSerializer.Serialize(payload);
    }

    private static async Task<OperationOutcome> RunAsync(
        OperationContext context,
        WizwalkerTarget target,
        W101SideActivityRuntime runtime,
        W101ProgressionSessionState session,
        W101SideActivityOptions options,
        string? customSideContextJson,
        CancellationToken cancellation)
    {
        using var deadline = new CancellationTokenSource(TimeSpan.FromSeconds(options.TimeoutSeconds));
        using var bounded = CancellationTokenSource.CreateLinkedTokenSource(cancellation, deadline.Token);
        var token = bounded.Token;

        double started = runtime.Clock();
        uint baseline = runtime.Activity();
        string reportPath = Path.Combine(context.Directory, "side-activity.json");
        var receipts = new List<object>();
        var state = OperationState.Completed;
        string reason = "side-activity-idle";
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
            if (!Ready())
            {
                state = OperationState.Failed;
                reason = "side-activity-target-or-lease-unavailable";
            }
            else
            {
                var borrow = runtime.BorrowTruth();
                string reqJson = !string.IsNullOrWhiteSpace(customSideContextJson)
                    ? customSideContextJson
                    : BuildSideActivityRequestFromBorrow(borrow, session, options);

                string decJson;
                if (runtime.Router is not null)
                {
                    var routed = await runtime.Router.DispatchAsync(
                        new CapabilityRequest("side.evaluate", CombatTurnRequestJson: reqJson),
                        token).ConfigureAwait(false);
                    decJson = routed.Payload as string ?? string.Empty;
                }
                else
                {
                    decJson = MaelstromRustBridge.EvaluateSideActivityJson(reqJson);
                }

                if (string.IsNullOrWhiteSpace(decJson) || decJson.Contains("\"error\"", StringComparison.Ordinal))
                {
                    state = OperationState.Failed;
                    reason = "side-activity-evaluation-failed";
                }
                else
                {
                    using var doc = JsonDocument.Parse(decJson);
                    var actionEl = doc.RootElement.GetProperty("action");
                    string actionKind = actionEl.ValueKind == JsonValueKind.String
                        ? (actionEl.GetString() ?? "IdleNone")
                        : actionEl.EnumerateObject().First().Name;
                    JsonElement actionBody = actionEl.ValueKind == JsonValueKind.Object
                        ? actionEl.EnumerateObject().First().Value
                        : actionEl;

                    switch (actionKind)
                    {
                        case "IdleNone":
                            if (runtime.SilverChestRuntime is not null &&
                                ReadBool(borrow.LatestFacts?.Values, "silver_chest.active") == true)
                            {
                                var chestFolder = Path.Combine(context.Directory, "silver-chest-child");
                                Directory.CreateDirectory(chestFolder);
                                var chestOut = await W101SilverChestOperation.RunAsync(
                                    context with { Directory = chestFolder },
                                    target,
                                    runtime.SilverChestRuntime,
                                    new W101SilverChestLimits(),
                                    token).ConfigureAwait(false);
                                receipts.Add(new { delegated = "w101.silver-chest", chestOut.State, chestOut.Message });
                                state = chestOut.State;
                                reason = $"side-activity-silver-chest:{chestOut.Message}";
                            }
                            else if (options.FishingEnabled &&
                                     runtime.FishingRuntime is not null &&
                                     ReadBool(borrow.LatestFacts?.Values, "fishing.pond_active") == true)
                            {
                                var fishFolder = Path.Combine(context.Directory, "fishing-child");
                                Directory.CreateDirectory(fishFolder);
                                var fishOut = await W101FishingOperation.RunAsync(
                                    context with { Directory = fishFolder },
                                    target,
                                    runtime.FishingRuntime,
                                    new W101FishingOptions(MaxFishToCatch: 1, PreferredSchool: options.PreferredFishSchool),
                                    token).ConfigureAwait(false);
                                receipts.Add(new { delegated = "w101.fishing", fishOut.State, fishOut.Message });
                                state = fishOut.State;
                                reason = $"side-activity-fishing:{fishOut.Message}";
                            }
                            else
                            {
                                reason = "side-activity-idle-none";
                            }
                            break;

                        case "AbortCrownPrompt":
                            {
                                crownPromptBlocked = true;
                                string prompt = actionBody.TryGetProperty("detected_prompt", out var pEl) ? (pEl.GetString() ?? "CrownPrompt") : "CrownPrompt";
                                var esc = await runtime.SendKeyPulse(context, "ESCAPE", Ready, token).ConfigureAwait(false);
                                receipts.Add(new { actionKind, prompt, esc });
                                if (!esc.InputReleased)
                                {
                                    context.Input!.RequireRecovery("Crown prompt ESCAPE release unconfirmed.");
                                    state = OperationState.CleanupFailed;
                                    reason = "crown-abort-escape-release-unconfirmed";
                                }
                                else
                                {
                                    reason = $"crown-prompt-blocked-and-dismissed:{prompt}";
                                }
                                break;
                            }

                        case "ExecuteGardenCare":
                            {
                                var pose = runtime.ReadPose();
                                if (!pose.Zone.Contains("HOME", StringComparison.OrdinalIgnoreCase))
                                {
                                    var homePulse = await runtime.SendKeyPulse(context, "HOME", Ready, token).ConfigureAwait(false);
                                    receipts.Add(new { step = "go-home", homePulse });
                                    if (!homePulse.InputReleased)
                                    {
                                        context.Input!.RequireRecovery("Home recall key release unconfirmed.");
                                        state = OperationState.CleanupFailed;
                                        reason = "garden-home-release-unconfirmed";
                                        break;
                                    }
                                }
                                var interact = await runtime.SendKeyPulse(context, "X", Ready, token).ConfigureAwait(false);
                                receipts.Add(new { step = "garden-interact", proposal = actionBody.Clone(), interact });
                                if (!interact.InputReleased)
                                {
                                    context.Input!.RequireRecovery("Garden interact key release unconfirmed.");
                                    state = OperationState.CleanupFailed;
                                    reason = "garden-interact-release-unconfirmed";
                                }
                                else
                                {
                                    reason = "garden-care-executed";
                                }
                                break;
                            }

                        case "ExecuteGardenReplant":
                            {
                                var pose = runtime.ReadPose();
                                if (!pose.Zone.Contains("HOME", StringComparison.OrdinalIgnoreCase))
                                {
                                    var homePulse = await runtime.SendKeyPulse(context, "HOME", Ready, token).ConfigureAwait(false);
                                    receipts.Add(new { step = "go-home-replant", homePulse });
                                    if (!homePulse.InputReleased)
                                    {
                                        context.Input!.RequireRecovery("Home recall key release unconfirmed.");
                                        state = OperationState.CleanupFailed;
                                        reason = "garden-replant-home-release-unconfirmed";
                                        break;
                                    }
                                }
                                var interact = await runtime.SendKeyPulse(context, "X", Ready, token).ConfigureAwait(false);
                                receipts.Add(new { step = "garden-replant", details = actionBody.Clone(), interact });
                                if (!interact.InputReleased)
                                {
                                    context.Input!.RequireRecovery("Garden replant interact key release unconfirmed.");
                                    state = OperationState.CleanupFailed;
                                    reason = "garden-replant-interact-release-unconfirmed";
                                }
                                else
                                {
                                    reason = "garden-replant-executed";
                                }
                                break;
                            }

                        case "DeferGardenVisit":
                            reason = actionBody.TryGetProperty("reason", out var drEl)
                                ? $"garden-visit-deferred:{drEl.GetString() ?? "policy"}"
                                : "garden-visit-deferred";
                            receipts.Add(new { actionKind, reason });
                            break;

                        case "AbortUnreliableGardenCanary":
                            reason = actionBody.TryGetProperty("reason", out var crEl)
                                ? $"garden-canary-aborted:{crEl.GetString() ?? "low-confidence"}"
                                : "garden-canary-aborted";
                            receipts.Add(new { actionKind, reason });
                            break;

                        case "ExecuteCraftingSynthesis":
                        case "ExecuteCardStationTransmute":
                            {
                                var openStation = await runtime.SendKeyPulse(context, "X", Ready, token).ConfigureAwait(false);
                                if (!openStation.InputReleased)
                                {
                                    context.Input!.RequireRecovery("Crafting station key release unconfirmed.");
                                    state = OperationState.CleanupFailed;
                                    reason = "crafting-station-release-unconfirmed";
                                    break;
                                }
                                var confirmClick = await runtime.ClickControl(
                                    context,
                                    runtime.CraftConfirmButtonBounds ?? DefaultCraftConfirmBounds,
                                    Ready,
                                    token).ConfigureAwait(false);
                                receipts.Add(new { actionKind, details = actionBody.Clone(), openStation, confirmClick });
                                if (!confirmClick.InputReleased)
                                {
                                    context.Input!.RequireRecovery("Crafting confirm click release unconfirmed.");
                                    state = OperationState.CleanupFailed;
                                    reason = "crafting-confirm-release-unconfirmed";
                                }
                                else
                                {
                                    reason = $"crafting-executed:{actionKind}";
                                }
                                break;
                            }

                        case "ExecuteBazaarReagentTrades":
                            {
                                var openCounter = await runtime.SendKeyPulse(context, "X", Ready, token).ConfigureAwait(false);
                                receipts.Add(new { actionKind, details = actionBody.Clone(), openCounter });
                                if (!openCounter.InputReleased)
                                {
                                    context.Input!.RequireRecovery("Bazaar reagent counter key release unconfirmed.");
                                    state = OperationState.CleanupFailed;
                                    reason = "bazaar-counter-release-unconfirmed";
                                }
                                else
                                {
                                    reason = "bazaar-reagent-trades-executed";
                                }
                                break;
                            }

                        case "ExecutePetPavilionTraining":
                            {
                                bool snackAuthorized = options.AuthorizeLiveSnackFeeding &&
                                                       actionBody.TryGetProperty("snack_feeding_authorized", out var authEl) &&
                                                       authEl.ValueKind == JsonValueKind.True;
                                string? snackName = snackAuthorized &&
                                                    actionBody.TryGetProperty("selected_snack_name", out var snEl) &&
                                                    snEl.ValueKind == JsonValueKind.String
                                    ? snEl.GetString()
                                    : null;

                                var enterKiosk = await runtime.SendKeyPulse(context, "X", Ready, token).ConfigureAwait(false);
                                if (!enterKiosk.InputReleased)
                                {
                                    context.Input!.RequireRecovery("Pet kiosk key release unconfirmed.");
                                    state = OperationState.CleanupFailed;
                                    reason = "pet-kiosk-release-unconfirmed";
                                    break;
                                }

                                RectangleF postGameBtn = snackAuthorized && !string.IsNullOrWhiteSpace(snackName)
                                    ? (runtime.FeedSnackButtonBounds ?? DefaultFeedSnackBounds)
                                    : (runtime.SkipSnackButtonBounds ?? DefaultSkipSnackBounds);
                                var snackStep = await runtime.ClickControl(context, postGameBtn, Ready, token).ConfigureAwait(false);
                                receipts.Add(new
                                {
                                    actionKind,
                                    snackAuthorized,
                                    snackName,
                                    enterKiosk,
                                    snackStep,
                                });
                                if (!snackStep.InputReleased)
                                {
                                    context.Input!.RequireRecovery("Pet snack screen click release unconfirmed.");
                                    state = OperationState.CleanupFailed;
                                    reason = "pet-snack-click-release-unconfirmed";
                                }
                                else
                                {
                                    reason = snackAuthorized && snackName is not null
                                        ? $"pet-trained-and-fed:{snackName}"
                                        : "pet-trained-snack-skipped-per-policy";
                                }
                                break;
                            }

                        default:
                            state = OperationState.Failed;
                            reason = $"unsupported-side-activity:{actionKind}";
                            break;
                    }
                }
            }
        }
        catch (OperationCanceledException)
        {
            state = deadline.IsCancellationRequested ? OperationState.TimedOut : OperationState.Cancelled;
            reason = deadline.IsCancellationRequested ? "side-activity-deadline-exceeded" : "side-activity-cancelled";
        }
        catch (Exception ex)
        {
            state = receipts.Count > 0 ? OperationState.Unknown : OperationState.Failed;
            reason = ex.Message.Length <= 300 ? ex.Message : ex.Message[..300];
        }

        if (context.Input?.RecoveryRequired == true)
        {
            state = OperationState.CleanupFailed;
            reason = "side-activity-input-recovery-required";
        }

        if (runtime.Router?.Hub is { } endHub)
        {
            endHub.PublishGovernance(g => g with
            {
                CrownPromptsBlocked = g.CrownPromptsBlocked + (crownPromptBlocked ? 1 : 0),
                SnackFeedingAuthorized = options.AuthorizeLiveSnackFeeding,
                RecoveryRequired = context.Input?.RecoveryRequired == true,
            });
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
            crownPromptBlocked,
            snackFeedingAuthorized = options.AuthorizeLiveSnackFeeding,
            receipts,
            cleanupConfirmed = context.Input?.RecoveryRequired != true,
            elapsedMs = runtime.Clock() - started,
        });

        return new OperationOutcome(state, reason, [reportPath]);
    }

    private static double? ReadDouble(IReadOnlyDictionary<string, JsonElement>? facts, string key) =>
        facts is not null && facts.TryGetValue(key, out var el) && el.ValueKind == JsonValueKind.Number && el.TryGetDouble(out double d)
            ? d
            : null;

    private static bool? ReadBool(IReadOnlyDictionary<string, JsonElement>? facts, string key) =>
        facts is not null && facts.TryGetValue(key, out var el)
            ? el.ValueKind switch
            {
                JsonValueKind.True => true,
                JsonValueKind.False => false,
                _ => null,
            }
            : null;

    private static string? ReadString(IReadOnlyDictionary<string, JsonElement>? facts, string key) =>
        facts is not null && facts.TryGetValue(key, out var el) && el.ValueKind == JsonValueKind.String
            ? el.GetString()
            : null;
}
