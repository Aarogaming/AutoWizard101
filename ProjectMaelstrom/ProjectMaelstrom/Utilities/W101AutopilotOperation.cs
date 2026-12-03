using System.Text.Json;
using ProjectMaelstrom.Data;
using ProjectMaelstrom.Routing;

namespace ProjectMaelstrom.Utilities;

/// <summary>
/// Bounded runtime bindings for <see cref="W101AutopilotOperation"/> (<c>w101.autopilot</c>).
/// </summary>
internal sealed record W101AutopilotRuntime(
    Func<WizwalkerTarget, bool> IsCurrent,
    Func<uint> Activity,
    Func<WizwalkerTarget, uint, bool> Ready,
    Func<DataBorrow> BorrowTruth,
    Func<OperationContext, string, Func<bool>, CancellationToken, Task<RoutineReceipt>> SendKeyPulse,
    Func<OperationContext, RectangleF, Func<bool>, CancellationToken, Task<RoutineReceipt>> ClickControl,
    Func<OperationContext, (double X, double Y, double Z), string, Func<bool>, CancellationToken, Task<W101WaypointStepResult>> MoveTowardWaypoint,
    Func<double> Clock,
    Func<int, CancellationToken, Task> Delay,
    MaelstromCapabilityRouter? Router = null,
    Func<OperationContext, bool, bool, Func<bool>, CancellationToken, Task<OperationOutcome>>? ExecuteCombatBattle = null,
    Func<OperationContext, string, Func<bool>, CancellationToken, Task<bool>>? SwapDeckProfile = null,
    Func<OperationContext, Func<bool>, CancellationToken, Task<OperationOutcome>>? ExecuteSideActivity = null,
    Func<int, string?>? BuildTickRequestJson = null,
    RectangleF? CommonsRecallBounds = null,
    RectangleF? PotionButtonBounds = null,
    Func<OperationContext, string, Func<bool>, CancellationToken, Task<OperationOutcome>>? ExecuteInventoryCleanup = null,
    Func<OperationContext, string, Func<bool>, CancellationToken, Task<OperationOutcome>>? ExecuteMilestoneDetour = null,
    Func<int, string?>? ObserveCombatAnomalyJson = null,
    Func<int, string, string?>? BuildArrivedAnchorJson = null,
    Func<OperationContext, Func<bool>, CancellationToken, Task<OperationOutcome>>? ExecuteSilverChest = null,
    Func<OperationContext, Func<bool>, CancellationToken, Task<OperationOutcome>>? ExecuteFishingSession = null,
    Func<OperationContext, string, Func<bool>, CancellationToken, Task<OperationOutcome>>? ExecuteFairgroundsMiniGame = null,
    Func<long>? UtcTicks = null);

internal sealed record W101AutopilotOptions(
    int TimeoutSeconds = 180,
    int MaxTicksPerRun = 16,
    int PollDelayMs = 150);

/// <summary>
/// Closed-Loop End-to-End Questing, Auto-Battle, Dungeon, Safe World Pickup, and Safe-Hub
/// Autopilot Executor (<c>w101.autopilot</c>). Calls Rust <c>autopilot.evaluate-tick</c>
/// each cycle under one input owner, verifies cleanup/release after every dispatch, and writes
/// correlated receipts.
/// </summary>
internal static class W101AutopilotOperation
{
    internal const string Id = "w101.autopilot";
    internal const string Version = "w101-autopilot-v1";

    private static readonly RectangleF DefaultCommonsRecallBounds = new(0.78f, 0.88f, 0.06f, 0.05f);
    private static readonly RectangleF DefaultPotionButtonBounds = new(0.14f, 0.88f, 0.05f, 0.05f);

    internal static PreparedDeckJob Prepare(
        WizwalkerTarget target,
        bool enableActions,
        W101AutopilotRuntime runtime,
        W101AutopilotOptions? options = null,
        IReadOnlyDictionary<string, string>? sourcePins = null)
    {
        if (!enableActions)
            throw new InvalidOperationException("Autopilot actions are disabled; enable explicitly.");
        ArgumentNullException.ThrowIfNull(runtime);
        options ??= new W101AutopilotOptions();
        if (options.TimeoutSeconds is < 5 or > 900 || options.MaxTicksPerRun is < 1 or > 128)
            throw new InvalidDataException("Invalid autopilot timeout or tick budget.");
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

    // Owner 2026-12-03: a briefly lost gauge may be deduced from a recent reading; an old one may not.
    // Same window as VITALS_CARRY_MS in autonomous_game_engine.rs.
    internal const int VitalsCarryMs = 5000;

    internal static string BuildSnapshotRequestFromBorrow(DataBorrow borrow, long? nowUtcTicks = null)
    {
        long now = nowUtcTicks ?? DateTime.UtcNow.Ticks;
        bool Recent(long ticks) => ticks > 0 && Math.Abs(now - ticks) <= TimeSpan.FromMilliseconds(VitalsCarryMs).Ticks;
        var facts = borrow.LatestFacts?.Values;
        var ctx = borrow.ContextDomain;
        var intent = borrow.IntentDomain;
        var res = borrow.ResourcesDomain;

        // Owner 2026-12-03 rule: never default unread health/mana to full (1.0).
        // Emit null whenever a gauge was not read recently or belongs to an unresolved owner switch.
        bool healthMissingForOwner = borrow.MissingOwnerVitals?.HasFlag(MissingWizardVitals.Health) == true;
        bool manaMissingForOwner = borrow.MissingOwnerVitals?.HasFlag(MissingWizardVitals.Mana) == true;

        var observed = res?.ObservedVitals;
        // Adapter facts that the hub does not project are only as recent as the frame carrying them.
        var recentFacts = borrow.LatestFacts is { } latest && Recent(latest.ObservedUtc.Ticks) ? facts : null;
        double? rawHp = healthMissingForOwner
            ? null
            : (Recent(observed?.HealthObservedUtcTicks ?? 0) ? observed!.HealthRatio : null)
                ?? ReadDouble(recentFacts, "health_ratio") ?? ReadDouble(recentFacts, "vital.health_ratio");
        double? rawMana = manaMissingForOwner
            ? null
            : (Recent(observed?.ManaObservedUtcTicks ?? 0) ? observed!.ManaRatio : null)
                ?? ReadDouble(recentFacts, "mana_ratio") ?? ReadDouble(recentFacts, "vital.mana_ratio");

        double? hpRatio = rawHp is { } h && double.IsFinite(h) ? Math.Clamp(h, 0.0, 1.0) : null;
        double? manaRatio = rawMana is { } m && double.IsFinite(m) ? Math.Clamp(m, 0.0, 1.0) : null;

        var payload = new
        {
            snapshot = new
            {
                active_ui_prompt_text = ctx?.ActiveUiPrompt ?? ReadString(facts, "ui.prompt_text"),
                loading = ctx?.Loading ?? borrow.Loading,
                in_combat = ctx?.InCombat ?? borrow.MetaTags.Any(t => t.Equals("combat", StringComparison.OrdinalIgnoreCase)),
                dialogue_open = ctx?.DialogueOpen ?? false,
                in_dungeon_instance = ctx?.InDungeonInstance ?? !string.IsNullOrWhiteSpace(intent?.ActiveDungeonName),
                is_safe_from_mobs = ReadBool(facts, "is_safe_from_mobs") ?? (ctx?.InCombat != true),
                wizard_level = res?.WizardLevel ?? 1,
                wizard_school = string.IsNullOrWhiteSpace(res?.WizardSchool) ? "Fire" : res!.WizardSchool,
                health_ratio = hpRatio,
                mana_ratio = manaRatio,
                potions_available = (uint)Math.Max(0, res?.Potions ?? 0),
                current_energy = (uint)Math.Max(0, res?.EnergyCurrent ?? (int)Math.Round(ReadDouble(facts, "energy") ?? 0.0)),
                max_energy = (uint)Math.Max(1, res?.EnergyMax ?? (int)Math.Round(ReadDouble(facts, "energy.max") ?? 100.0)),
                backpack_used = (uint)Math.Max(0, res?.BackpackUsed ?? 0),
                backpack_max = (uint)Math.Max(1, res?.BackpackMax ?? 80),
                current_gold = (uint)Math.Max(0, res?.GoldCurrent ?? 0),
                max_gold = (uint)Math.Max(1, res?.GoldMax ?? 100_000),
                active_deck_tag = !string.IsNullOrWhiteSpace(res?.ActiveDeckTag)
                    ? res!.ActiveDeckTag
                    : (string.IsNullOrWhiteSpace(intent?.TargetDeckTag) ? "MobAoE" : intent!.TargetDeckTag),
                gear_damage_bonus = res?.GearDamageBonus ?? 0.0,
                has_feint_trained = res?.HasFeintTrained ?? false,
                has_sky_iron_hasta = res?.HasSkyIronHasta ?? false,
                highest_sun_enchant_bonus = (uint)Math.Max(0, res?.HighestSunEnchantBonus ?? 0),
                current_zone = string.IsNullOrWhiteSpace(ctx?.Zone) ? (borrow.Location ?? "COMMONS") : ctx!.Zone,
                quest_tracker_line = intent?.ActiveQuestObjective ?? ReadString(facts, "quest.objective"),
                active_boss_name = ReadString(facts, "combat.boss_name"),
                interact_prompt_text = ReadString(facts, "interaction.title"),
                silver_chest_active = ctx?.SilverChestOpen ?? (ReadBool(facts, "silver_chest.active") ?? false),
                fishing_pond_active = ctx?.FishingPondActive ?? (ReadBool(facts, "fishing.pond_active") ?? false),
                fairgrounds_game_active = ReadString(facts, "fairgrounds.active_game"),
                dungeon_name = intent?.ActiveDungeonName,
                current_dungeon_floor = (uint)Math.Max(1, intent?.CurrentDungeonFloor ?? 1),
                total_dungeon_floors = (uint)Math.Max(1, intent?.TotalDungeonFloors ?? 1),
                current_dungeon_floor_cleared = intent?.CurrentDungeonFloorCleared ?? false,
            },
        };

        return JsonSerializer.Serialize(payload);
    }

    internal static async Task<OperationOutcome> RunAsync(
        OperationContext context,
        WizwalkerTarget target,
        W101AutopilotRuntime runtime,
        W101AutopilotOptions options,
        CancellationToken external)
    {
        Directory.CreateDirectory(context.Directory);
        string reportPath = Path.Combine(context.Directory, "autopilot-loop-report.json");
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
        var artifacts = new List<string> { reportPath };
        OperationState state = OperationState.Completed;
        string reason = "autopilot-loop-completed";
        bool crownBlocked = false;
        int ticksExecuted = 0;

        try
        {
            for (int tick = 0; tick < options.MaxTicksPerRun; tick++)
            {
                if (!Ready())
                {
                    state = receipts.Count == 0 ? OperationState.Failed : OperationState.Cancelled;
                    reason = "autopilot-target-or-lease-unavailable";
                    break;
                }

                var borrow = runtime.BorrowTruth();
                string reqJson = runtime.BuildTickRequestJson?.Invoke(tick) ?? BuildSnapshotRequestFromBorrow(borrow);

                string decJson;
                if (runtime.Router is not null)
                {
                    var routed = await runtime.Router.DispatchAsync(
                        new CapabilityRequest("autopilot.evaluate-tick", CombatTurnRequestJson: reqJson),
                        token).ConfigureAwait(false);
                    decJson = routed.Payload as string ?? string.Empty;
                }
                else
                {
                    decJson = MaelstromRustBridge.EvaluateAutopilotTickJson(reqJson);
                }

                if (string.IsNullOrWhiteSpace(decJson) || decJson.Contains("\"error\"", StringComparison.Ordinal))
                {
                    state = OperationState.Failed;
                    reason = "autopilot-tick-evaluation-failed";
                    break;
                }

                using var doc = JsonDocument.Parse(decJson);
                var actionEl = doc.RootElement.GetProperty("action");
                string actionKind = actionEl.ValueKind == JsonValueKind.String
                    ? (actionEl.GetString() ?? "IdleReady")
                    : actionEl.EnumerateObject().First().Name;
                JsonElement actionBody = actionEl.ValueKind == JsonValueKind.Object
                    ? actionEl.EnumerateObject().First().Value
                    : actionEl;

                ticksExecuted++;

                switch (actionKind)
                {
                    case "AbortCrownPrompt":
                        {
                            crownBlocked = true;
                            string prompt = actionBody.TryGetProperty("prompt_text", out var pEl)
                                ? (pEl.GetString() ?? "CrownPrompt")
                                : "CrownPrompt";
                            var esc = await runtime.SendKeyPulse(context, "ESCAPE", Ready, token).ConfigureAwait(false);
                            receipts.Add(new { tick, actionKind, prompt, esc });
                            if (!esc.InputReleased)
                            {
                                context.Input!.RequireRecovery("Autopilot Crown ESCAPE release unconfirmed.");
                                state = OperationState.CleanupFailed;
                                reason = "autopilot-crown-escape-unconfirmed";
                            }
                            else
                            {
                                reason = $"autopilot-crown-blocked:{prompt}";
                            }
                            break;
                        }

                    case "IdleReady":
                        receipts.Add(new { tick, actionKind });
                        reason = "autopilot-idle-ready";
                        goto Done;

                    case "WaitForTransition":
                        {
                            string waitReason = actionBody.TryGetProperty("reason", out var wEl)
                                ? (wEl.GetString() ?? "transition")
                                : "transition";
                            receipts.Add(new { tick, actionKind, waitReason });
                            await runtime.Delay(options.PollDelayMs, token).ConfigureAwait(false);
                            break;
                        }

                    case "AdvanceQuestDialogue":
                        {
                            var space = await runtime.SendKeyPulse(context, "SPACE", Ready, token).ConfigureAwait(false);
                            receipts.Add(new { tick, actionKind, space });
                            if (!space.InputReleased)
                            {
                                context.Input!.RequireRecovery("Autopilot SPACE dialogue release unconfirmed.");
                                state = OperationState.CleanupFailed;
                                reason = "autopilot-dialogue-release-unconfirmed";
                            }
                            break;
                        }

                    case "ExecuteCombatBattleTurn":
                        {
                            bool wantPet = actionBody.TryGetProperty("prefer_pet_will_cast", out var pw) && pw.ValueKind == JsonValueKind.True;
                            bool wantTc = actionBody.TryGetProperty("prefer_tc_sideboard", out var tc) && tc.ValueKind == JsonValueKind.True;
                            if (runtime.ExecuteCombatBattle is not null)
                            {
                                var combatDir = Path.Combine(context.Directory, $"combat-tick-{tick}");
                                Directory.CreateDirectory(combatDir);
                                var combatOut = await runtime.ExecuteCombatBattle(
                                    context with { Directory = combatDir },
                                    wantPet,
                                    wantTc,
                                    Ready,
                                    token).ConfigureAwait(false);
                                string? distilledAnomaly = null;
                                if (combatOut.State == OperationState.Completed &&
                                    runtime.ObserveCombatAnomalyJson?.Invoke(tick) is { Length: > 0 } anomalyJson &&
                                    runtime.Router is not null)
                                {
                                    var distillOutcome = await runtime.Router.DispatchAsync(
                                        new CapabilityRequest("combat.distill-encounter", CombatTurnRequestJson: anomalyJson),
                                        token).ConfigureAwait(false);
                                    distilledAnomaly = distillOutcome.Executed ? distillOutcome.Reason : null;
                                }
                                receipts.Add(new { tick, actionKind, wantPet, wantTc, combatOut.State, combatOut.Message, distilledAnomaly });
                                if (combatOut.State != OperationState.Completed)
                                {
                                    state = combatOut.State;
                                    reason = $"autopilot-combat-stopped:{combatOut.Message}";
                                }
                            }
                            else
                            {
                                receipts.Add(new { tick, actionKind, deferred = "no-combat-runner" });
                                reason = "autopilot-combat-callback-unconfigured";
                                goto Done;
                            }
                            break;
                        }

                    case "SwapDeckProfile":
                        {
                            string targetTag = actionBody.TryGetProperty("target_tag", out var tEl)
                                ? (tEl.GetString() ?? "MobAoE")
                                : "MobAoE";
                            bool swapped;
                            if (runtime.SwapDeckProfile is not null)
                            {
                                swapped = await runtime.SwapDeckProfile(context, targetTag, Ready, token).ConfigureAwait(false);
                            }
                            else
                            {
                                var curRes = borrow.ResourcesDomain;
                                var synth = W101DeckApplyOperation.SynthesizePlan(
                                    string.IsNullOrWhiteSpace(curRes?.WizardSchool) ? "Fire" : curRes!.WizardSchool,
                                    curRes?.WizardLevel ?? 1,
                                    targetTag);
                                swapped = synth is { TargetCombatCards.Count: > 0 };
                            }
                            receipts.Add(new { tick, actionKind, targetTag, swapped });
                            if (runtime.Router?.Hub is { } swapHub && swapped)
                            {
                                swapHub.PublishIntent(i => i with { TargetDeckTag = targetTag });
                            }
                            if (!swapped)
                            {
                                state = OperationState.Failed;
                                reason = $"autopilot-deck-swap-failed:{targetTag}";
                            }
                            break;
                        }

                    case "ConsumePotion":
                        {
                            var potionDir = Path.Combine(context.Directory, $"potion-tick-{tick}");
                            Directory.CreateDirectory(potionDir);
                            var result = await W101QuestPotionRecovery.ExecuteAsync(context with { Directory = potionDir },
                                target, runtime.BorrowTruth, runtime.ClickControl, Ready, runtime.Delay, token,
                                options.PollDelayMs, runtime.PotionButtonBounds ?? DefaultPotionButtonBounds, runtime.UtcTicks).ConfigureAwait(false);
                            receipts.Add(new { tick, actionKind, result.State, result.Message, result.Artifacts });
                            artifacts.AddRange(result.Artifacts);
                            if (result is { State: OperationState.Interrupted, Message: W101QuestPotionRecovery.AwaitPotionBaseline } &&
                                tick + 1 < options.MaxTicksPerRun && Ready())
                            {
                                await runtime.Delay(Math.Clamp(options.PollDelayMs, 1, 15_000), token).ConfigureAwait(false);
                                break;
                            }
                            if (result.State != OperationState.Completed)
                            {
                                state = result.State;
                                reason = result.Message;
                            }
                            break;
                        }

                    case "DivertToCommonsRefill":
                        {
                            var click = await runtime.ClickControl(
                                context,
                                runtime.CommonsRecallBounds ?? DefaultCommonsRecallBounds,
                                Ready,
                                token).ConfigureAwait(false);
                            receipts.Add(new { tick, actionKind, click });
                            if (!click.InputReleased)
                            {
                                context.Input!.RequireRecovery("Autopilot Commons recall release unconfirmed.");
                                state = OperationState.CleanupFailed;
                                reason = "autopilot-commons-recall-unconfirmed";
                            }
                            break;
                        }

                    case "SolveSilverChestPuzzle":
                        {
                            if (runtime.ExecuteSilverChest is not null)
                            {
                                var chestDir = Path.Combine(context.Directory, $"chest-tick-{tick}");
                                Directory.CreateDirectory(chestDir);
                                var chestOut = await runtime.ExecuteSilverChest(
                                    context with { Directory = chestDir },
                                    Ready,
                                    token).ConfigureAwait(false);
                                receipts.Add(new { tick, actionKind, chestOut.State, chestOut.Message });
                                if (chestOut.State != OperationState.Completed)
                                {
                                    state = chestOut.State;
                                    reason = $"autopilot-chest-stopped:{chestOut.Message}";
                                }
                            }
                            else
                            {
                                receipts.Add(new { tick, actionKind, deferred = "no-silver-chest-runner" });
                                reason = "autopilot-chest-callback-unconfigured";
                                goto Done;
                            }
                            break;
                        }

                    case "RunFishingSession":
                        {
                            if (runtime.ExecuteFishingSession is not null)
                            {
                                var fishDir = Path.Combine(context.Directory, $"fishing-tick-{tick}");
                                Directory.CreateDirectory(fishDir);
                                var fishOut = await runtime.ExecuteFishingSession(
                                    context with { Directory = fishDir },
                                    Ready,
                                    token).ConfigureAwait(false);
                                receipts.Add(new { tick, actionKind, fishOut.State, fishOut.Message });
                                if (fishOut.State != OperationState.Completed)
                                {
                                    state = fishOut.State;
                                    reason = $"autopilot-fishing-stopped:{fishOut.Message}";
                                }
                            }
                            else
                            {
                                receipts.Add(new { tick, actionKind, deferred = "no-fishing-runner" });
                                reason = "autopilot-fishing-callback-unconfigured";
                                goto Done;
                            }
                            break;
                        }

                    case "PlayFairgroundsMiniGame":
                        {
                            string gameId = actionBody.TryGetProperty("game_id", out var gEl)
                                ? (gEl.GetString() ?? "PotionMotion")
                                : "PotionMotion";
                            if (runtime.ExecuteFairgroundsMiniGame is not null)
                            {
                                var fgDir = Path.Combine(context.Directory, $"fairgrounds-tick-{tick}");
                                Directory.CreateDirectory(fgDir);
                                var fgOut = await runtime.ExecuteFairgroundsMiniGame(
                                    context with { Directory = fgDir },
                                    gameId,
                                    Ready,
                                    token).ConfigureAwait(false);
                                receipts.Add(new { tick, actionKind, gameId, fgOut.State, fgOut.Message });
                                if (fgOut.State != OperationState.Completed)
                                {
                                    state = fgOut.State;
                                    reason = $"autopilot-fairgrounds-stopped:{fgOut.Message}";
                                }
                            }
                            else
                            {
                                receipts.Add(new { tick, actionKind, gameId, deferred = "no-fairgrounds-runner" });
                                reason = "autopilot-fairgrounds-callback-unconfigured";
                                goto Done;
                            }
                            break;
                        }

                    case "HarvestSafeReagentOrChest":
                    case "OpenCantripChest":
                    case "EnterDungeonSigil":
                        {
                            var pulse = await runtime.SendKeyPulse(context, "X", Ready, token).ConfigureAwait(false);
                            receipts.Add(new { tick, actionKind, body = actionBody.Clone(), pulse });
                            if (!pulse.InputReleased)
                            {
                                context.Input!.RequireRecovery($"Autopilot {actionKind} X release unconfirmed.");
                                state = OperationState.CleanupFailed;
                                reason = $"autopilot-{actionKind}-release-unconfirmed";
                            }
                            break;
                        }

                    case "MoveOrNavigateToQuest":
                    case "EngageQuestMob":
                    case "ExecuteDungeonAction":
                        {
                            bool interactReady = actionBody.TryGetProperty("interact_ready", out var ir) && ir.ValueKind == JsonValueKind.True;
                            if (interactReady)
                            {
                                var pulse = await runtime.SendKeyPulse(context, "X", Ready, token).ConfigureAwait(false);
                                receipts.Add(new { tick, actionKind, mode = "interact-x", pulse });
                                if (!pulse.InputReleased)
                                {
                                    context.Input!.RequireRecovery("Autopilot quest X release unconfirmed.");
                                    state = OperationState.CleanupFailed;
                                    reason = "autopilot-interact-unconfirmed";
                                }
                            }
                            else
                            {
                                string label = actionBody.TryGetProperty("target_name", out var tn)
                                    ? (tn.GetString() ?? actionKind)
                                    : actionKind;
                                var wp = await runtime.MoveTowardWaypoint(context, (0.0, 120.0, 0.0), label, Ready, token).ConfigureAwait(false);
                                string? distilledAnchor = null;
                                if (wp.Reached &&
                                    runtime.BuildArrivedAnchorJson?.Invoke(tick, label) is { Length: > 0 } anchorJson &&
                                    runtime.Router is not null)
                                {
                                    var navDistill = await runtime.Router.DispatchAsync(
                                        new CapabilityRequest("nav.distill-anchor", CombatTurnRequestJson: anchorJson),
                                        token).ConfigureAwait(false);
                                    distilledAnchor = navDistill.Executed ? navDistill.Reason : null;
                                }
                                receipts.Add(new { tick, actionKind, label, wp.Reached, wp.InterruptedByCombat, wp.ReleasedAllKeys, distilledAnchor });
                                if (!wp.ReleasedAllKeys)
                                {
                                    context.Input!.RequireRecovery("Autopilot movement key release unconfirmed.");
                                    state = OperationState.CleanupFailed;
                                    reason = "autopilot-move-release-unconfirmed";
                                }
                            }
                            break;
                        }

                    case "TriggerSideActivityOrDailyCircuit":
                        {
                            if (runtime.ExecuteSideActivity is not null)
                            {
                                var sideDir = Path.Combine(context.Directory, $"side-tick-{tick}");
                                Directory.CreateDirectory(sideDir);
                                var sideOut = await runtime.ExecuteSideActivity(
                                    context with { Directory = sideDir },
                                    Ready,
                                    token).ConfigureAwait(false);
                                receipts.Add(new { tick, actionKind, sideOut.State, sideOut.Message });
                                state = sideOut.State;
                                reason = $"autopilot-side-activity:{sideOut.Message}";
                            }
                            else
                            {
                                receipts.Add(new { tick, actionKind, skipped = "no-side-runner" });
                                reason = "autopilot-side-activity-unconfigured";
                            }
                            goto Done;
                        }

                    case "TakeMilestoneDetour":
                        {
                            string milestone = actionBody.TryGetProperty("milestone", out var msEl)
                                ? (msEl.GetString() ?? "Milestone")
                                : "Milestone";
                            if (runtime.ExecuteMilestoneDetour is not null)
                            {
                                var msDir = Path.Combine(context.Directory, $"milestone-tick-{tick}");
                                Directory.CreateDirectory(msDir);
                                var msOut = await runtime.ExecuteMilestoneDetour(
                                    context with { Directory = msDir },
                                    milestone,
                                    Ready,
                                    token).ConfigureAwait(false);
                                receipts.Add(new { tick, actionKind, milestone, msOut.State, msOut.Message });
                                if (msOut.State != OperationState.Completed)
                                {
                                    state = msOut.State;
                                    reason = $"autopilot-milestone-stopped:{msOut.Message}";
                                }
                            }
                            else
                            {
                                receipts.Add(new { tick, actionKind, milestone });
                                reason = $"autopilot-detour:{actionKind}";
                                goto Done;
                            }
                            break;
                        }

                    case "DivertToInventoryCleanup":
                    case "DivertToGoldSink":
                        {
                            if (runtime.ExecuteInventoryCleanup is not null)
                            {
                                var invDir = Path.Combine(context.Directory, $"inventory-tick-{tick}");
                                Directory.CreateDirectory(invDir);
                                var invOut = await runtime.ExecuteInventoryCleanup(
                                    context with { Directory = invDir },
                                    actionKind,
                                    Ready,
                                    token).ConfigureAwait(false);
                                receipts.Add(new { tick, actionKind, invOut.State, invOut.Message });
                                if (invOut.State != OperationState.Completed)
                                {
                                    state = invOut.State;
                                    reason = $"autopilot-inventory-stopped:{invOut.Message}";
                                }
                            }
                            else
                            {
                                receipts.Add(new { tick, actionKind, body = actionBody.Clone() });
                                reason = $"autopilot-detour:{actionKind}";
                                goto Done;
                            }
                            break;
                        }

                    default:
                        receipts.Add(new { tick, actionKind, unhandled = true });
                        goto Done;
                }

                if (crownBlocked || state != OperationState.Completed)
                    break;
            }
        }
        catch (OperationCanceledException)
        {
            state = deadline.IsCancellationRequested ? OperationState.TimedOut : OperationState.Cancelled;
            reason = deadline.IsCancellationRequested ? "autopilot-deadline-exceeded" : "autopilot-cancelled";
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
            reason = "autopilot-input-recovery-required";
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
            ticksExecuted,
            receipts,
            cleanupConfirmed = context.Input?.RecoveryRequired != true,
            elapsedMs = runtime.Clock() - started,
        });

        return new OperationOutcome(state, reason, [.. artifacts]);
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
