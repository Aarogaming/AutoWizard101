using System.Text.Json;
using ProjectMaelstrom.Data;

namespace ProjectMaelstrom.Utilities;

/// <summary>
/// Observed backpack/equipment item in the live/test Inventory UI, paired with optional
/// normalized slot &amp; padlock button bounds.
/// </summary>
internal sealed record W101InventoryUiItem(
    string ItemId,
    string Name,
    string Category, // "Hat","Robe","Boots","Wand","Athame","Amulet","Ring","Deck","Mount","Pet","PetSnack","Reagent","TreasureCard","Housing","Jewel","QuestItem","Trash"
    string? SchoolRequirement = null,
    int LevelRequirement = 1,
    bool IsEquipped = false,
    bool IsLocked = false,
    bool IsCrownOrRaidGear = false,
    bool IsAuctionable = true,
    int BazaarGoldValue = 100,
    int QuickSellGoldValue = 25,
    double MaxHealth = 0,
    double DamagePercent = 0,
    double UniversalResistPercent = 0,
    double PowerPipPercent = 0,
    double AccuracyPercent = 0,
    double PiercePercent = 0,
    double CriticalRating = 0,
    double SpeedBoostPercent = 0,
    bool GrantsKeyItemCard = false,
    RectangleF? SlotBounds = null);

internal sealed record W101InventoryUiSnapshot(
    string Id,
    long ObservedUtcTicks,
    bool CleanupConfirmed,
    bool BackpackOpen,
    int CurrentGold,
    int MaxGold,
    int BackpackCapacity,
    bool BazaarAccessible,
    IReadOnlyList<W101InventoryUiItem> Items,
    byte[]? FrameBgra = null,
    int FrameWidth = 0,
    int FrameHeight = 0,
    RectangleF? EquipButtonBounds = null,
    RectangleF? LockButtonBounds = null,
    RectangleF? MoveToBankButtonBounds = null,
    RectangleF? QuickSellButtonBounds = null,
    RectangleF? BazaarSellButtonBounds = null,
    RectangleF? GoldSinkBuyButtonBounds = null,
    // False unless a producer says it read CurrentGold off this frame; stored gold never buys.
    bool GoldObservedFromScreen = false);

internal sealed record W101InventoryActionStep(
    string Kind, // "EquipUpgrade","LockItem","MoveToBank","SellAtBazaar","QuickSell","GoldSinkPurchase"
    string ItemId,
    string Name,
    string Detail);

internal sealed record W101InventoryCleanupRuntime(
    Func<WizwalkerTarget, bool> IsCurrent,
    Func<uint> Activity,
    Func<WizwalkerTarget, uint, bool> Ready,
    Func<OperationContext, CancellationToken, Task<W101InventoryUiSnapshot>> ReadUi,
    Func<OperationContext, string, Func<bool>, CancellationToken, Task<RoutineReceipt>> SendKeyPulse,
    Func<OperationContext, RectangleF, Func<bool>, CancellationToken, Task<RoutineReceipt>> ClickControl,
    Func<double> Clock,
    Func<int, CancellationToken, Task> Delay,
    MaelstromDataHub? Hub = null);

/// <summary>
/// Bounded Inventory, Item-Lock Whitelist, and Gold-Cap Executor (<c>w101.inventory-cleanup</c>).
/// Corroborates backpack padlock icons via Rust <c>inventory_lock_vision</c>, plans upgrades,
/// native item-locking, banking, Bazaar/quick-sell, and gold-only sinks via Rust
/// <c>InventoryManager</c> (<c>inventory.plan-cleanup</c>, Crown Shop strictly excluded),
/// verifies each UI state transition before proceeding, and feeds equipped gear totals back
/// into <see cref="W101ProgressionSessionState"/>.
/// </summary>
internal static class W101InventoryCleanupOperation
{
    internal const string Id = "w101.inventory-cleanup";
    internal const string Version = "w101-inventory-cleanup-v1";

    private static readonly HashSet<string> EquipmentSlots = new(StringComparer.OrdinalIgnoreCase)
    {
        "Hat", "Robe", "Boots", "Wand", "Athame", "Amulet", "Ring", "Deck", "Mount"
    };

    /// <summary>
    /// Fuses optional BGRA padlock vision (<c>InspectInventorySlotLocks</c>) onto <paramref name="snapshot"/>
    /// so any item displaying Wizard101's gold padlock badge is treated as <c>IsLocked = true</c>.
    /// </summary>
    internal static IReadOnlyList<W101InventoryUiItem> CorroborateLocksWithVision(W101InventoryUiSnapshot snapshot)
    {
        if (snapshot.FrameBgra is null || snapshot.FrameWidth <= 0 || snapshot.FrameHeight <= 0)
            return snapshot.Items;

        var indexedWithRects = snapshot.Items
            .Select((item, idx) => (item, idx))
            .Where(x => x.item.SlotBounds is { Width: > 0, Height: > 0 })
            .Take(32)
            .ToArray();
        if (indexedWithRects.Length == 0)
            return snapshot.Items;

        var rectFloats = new float[indexedWithRects.Length * 4];
        for (int i = 0; i < indexedWithRects.Length; i++)
        {
            var r = indexedWithRects[i].item.SlotBounds!.Value;
            rectFloats[i * 4 + 0] = r.X;
            rectFloats[i * 4 + 1] = r.Y;
            rectFloats[i * 4 + 2] = r.Width;
            rectFloats[i * 4 + 3] = r.Height;
        }

        var obs = MaelstromRustBridge.InspectInventorySlotLocks(
            snapshot.FrameBgra,
            snapshot.FrameWidth,
            snapshot.FrameHeight,
            rectFloats);
        if (obs.Length == 0)
            return snapshot.Items;

        var lockByItemIdx = new Dictionary<int, bool>();
        for (int i = 0; i < Math.Min(obs.Length, indexedWithRects.Length); i++)
        {
            if (obs[i].IsLocked != 0)
                lockByItemIdx[indexedWithRects[i].idx] = true;
        }

        return snapshot.Items
            .Select((item, idx) => lockByItemIdx.ContainsKey(idx) ? item with { IsLocked = true } : item)
            .ToArray();
    }

    /// <summary>
    /// Plans inventory cleanup via Rust <c>InventoryManager::plan_cleanup</c> after padlock vision corroboration.
    /// </summary>
    internal static IReadOnlyList<W101InventoryActionStep> PlanCleanupSteps(
        string wizardSchool,
        int wizardLevel,
        W101InventoryUiSnapshot snapshot)
    {
        var corroboratedItems = CorroborateLocksWithVision(snapshot);
        var rustItems = corroboratedItems.Select(item =>
        {
            object categoryPayload = EquipmentSlots.Contains(item.Category)
                ? new Dictionary<string, string> { ["Equipment"] = item.Category }
                : item.Category;

            return new
            {
                item_id = item.ItemId,
                name = item.Name,
                category = categoryPayload,
                school_requirement = item.SchoolRequirement,
                level_requirement = Math.Max(1, item.LevelRequirement),
                is_equipped = item.IsEquipped,
                is_locked = item.IsLocked,
                is_crown_or_raid_gear = item.IsCrownOrRaidGear,
                is_auctionable = item.IsAuctionable,
                bazaar_gold_value = Math.Max(0, item.BazaarGoldValue),
                quick_sell_gold_value = Math.Max(0, item.QuickSellGoldValue),
                stats = new
                {
                    max_health = item.MaxHealth,
                    damage_percent = item.DamagePercent,
                    universal_resist_percent = item.UniversalResistPercent,
                    power_pip_percent = item.PowerPipPercent,
                    accuracy_percent = item.AccuracyPercent,
                    pierce_percent = item.PiercePercent,
                    critical_rating = item.CriticalRating,
                    speed_boost_percent = item.SpeedBoostPercent,
                    grants_key_item_card = item.GrantsKeyItemCard,
                },
            };
        }).ToArray();

        var request = new
        {
            wizard_level = Math.Max(1, wizardLevel),
            wizard_school = wizardSchool,
            current_gold = Math.Max(0, snapshot.CurrentGold),
            max_gold = Math.Max(50_000, snapshot.MaxGold),
            backpack_capacity = Math.Max(1, snapshot.BackpackCapacity),
            bazaar_accessible = snapshot.BazaarAccessible,
            items = rustItems,
        };

        string planJson = MaelstromRustBridge.PlanInventoryJson(JsonSerializer.Serialize(request));
        if (string.IsNullOrWhiteSpace(planJson))
            return Array.Empty<W101InventoryActionStep>();

        try
        {
            using var doc = JsonDocument.Parse(planJson);
            var root = doc.RootElement;
            if (root.TryGetProperty("error", out _) ||
                !root.TryGetProperty("actions", out var actionsEl) ||
                actionsEl.ValueKind != JsonValueKind.Array)
                return Array.Empty<W101InventoryActionStep>();

            var steps = new List<W101InventoryActionStep>();
            foreach (var action in actionsEl.EnumerateArray())
            {
                if (action.TryGetProperty("EquipUpgrade", out var eq))
                    steps.Add(new("EquipUpgrade", eq.GetProperty("item_id").GetString() ?? "", eq.GetProperty("name").GetString() ?? "", eq.GetProperty("slot").GetString() ?? ""));
                else if (action.TryGetProperty("LockItem", out var lk))
                    steps.Add(new("LockItem", lk.GetProperty("item_id").GetString() ?? "", lk.GetProperty("name").GetString() ?? "", lk.GetProperty("reason").GetString() ?? ""));
                else if (action.TryGetProperty("MoveToBank", out var mb))
                    steps.Add(new("MoveToBank", mb.GetProperty("item_id").GetString() ?? "", mb.GetProperty("name").GetString() ?? "", mb.GetProperty("reason").GetString() ?? ""));
                else if (action.TryGetProperty("SellAtBazaar", out var sb))
                    steps.Add(new("SellAtBazaar", sb.GetProperty("item_id").GetString() ?? "", sb.GetProperty("name").GetString() ?? "", sb.GetProperty("expected_gold").GetRawText()));
                else if (action.TryGetProperty("QuickSell", out var qs))
                    steps.Add(new("QuickSell", qs.GetProperty("item_id").GetString() ?? "", qs.GetProperty("name").GetString() ?? "", qs.GetProperty("expected_gold").GetRawText()));
                else if (action.TryGetProperty("GoldSinkPurchase", out var gs))
                {
                    string sinkKind = gs.GetProperty("sink").GetString() ?? "";
                    // Hard safety boundary: only gold-based sinks are ever admissible; Crown Shop is strictly excluded.
                    if (sinkKind is "BuyEmpowerTreasureCards" or "BuyBazaarReagents")
                        steps.Add(new("GoldSinkPurchase", sinkKind, sinkKind, gs.GetProperty("rationale").GetString() ?? ""));
                }
            }
            return steps;
        }
        catch (JsonException)
        {
            return Array.Empty<W101InventoryActionStep>();
        }
    }

    internal static PreparedDeckJob Prepare(
        WizwalkerTarget target,
        bool enableActions,
        W101InventoryCleanupRuntime runtime,
        string wizardSchool = "Fire",
        int wizardLevel = 1,
        W101ProgressionSessionState? sessionToUpdate = null,
        int timeoutSeconds = 60,
        IReadOnlyDictionary<string, string>? sourcePins = null)
    {
        if (!enableActions)
            throw new InvalidOperationException("Inventory cleanup actions are disabled; enable explicitly.");
        ArgumentNullException.ThrowIfNull(runtime);
        if (timeoutSeconds is < 5 or > 180)
            throw new InvalidDataException("Inventory cleanup timeout must be 5–180 seconds.");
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
            timeoutSeconds + 5,
            true,
            W101QuestStep.TargetBinding(target),
            pins));
        return new(request, (context, token) => RunAsync(context, target, runtime, wizardSchool, wizardLevel, sessionToUpdate, timeoutSeconds, token));
    }

    private static async Task<OperationOutcome> RunAsync(
        OperationContext context,
        WizwalkerTarget target,
        W101InventoryCleanupRuntime runtime,
        string wizardSchool,
        int wizardLevel,
        W101ProgressionSessionState? sessionToUpdate,
        int timeoutSeconds,
        CancellationToken cancellation)
    {
        using var deadline = new CancellationTokenSource(TimeSpan.FromSeconds(timeoutSeconds));
        using var bounded = CancellationTokenSource.CreateLinkedTokenSource(cancellation, deadline.Token);
        var token = bounded.Token;

        double started = runtime.Clock();
        uint baseline = runtime.Activity();
        string reportPath = Path.Combine(context.Directory, "inventory-cleanup.json");
        var executedSteps = new List<object>();
        var state = OperationState.Completed;
        string reason = "inventory-cleanup-verified";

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
            runtime.Clock() - started < timeoutSeconds * 1000.0;

        async Task<W101InventoryUiSnapshot> ReadVerifiedAsync()
        {
            if (!Ready()) throw new InvalidOperationException("inventory-target-or-lease-lost");
            var snap = await runtime.ReadUi(context, token).ConfigureAwait(false);
            if (!snap.CleanupConfirmed)
            {
                context.Input!.RequireRecovery("Inventory UI reader did not confirm disconnect.");
                throw new InvalidDataException("inventory-ui-cleanup-unconfirmed");
            }
            return snap;
        }

        async Task<bool> ClickVerifiedAsync(RectangleF rect)
        {
            var receipt = await runtime.ClickControl(context, rect, Ready, token).ConfigureAwait(false);
            if (!receipt.InputReleased)
            {
                context.Input!.RequireRecovery("Inventory click release unconfirmed.");
                return false;
            }
            return receipt.Accepted;
        }

        try
        {
            var ui = await ReadVerifiedAsync().ConfigureAwait(false);
            runtime.Hub?.PublishResources(r => r with
            {
                GoldCurrent = Math.Max(0, ui.CurrentGold),
                GoldMax = Math.Max(50_000, ui.MaxGold),
                BackpackUsed = Math.Max(0, ui.Items.Count),
                BackpackMax = Math.Max(1, ui.BackpackCapacity),
            });
            runtime.Hub?.PublishActions(a => a with
            {
                ActiveOperationId = context.Request.Id,
                ActiveActionKind = Id,
                ActiveTargetId = $"gold:{ui.CurrentGold}/bag:{ui.Items.Count}",
            });

            if (!ui.BackpackOpen)
            {
                var open = await runtime.SendKeyPulse(context, "B", Ready, token).ConfigureAwait(false);
                if (!open.InputReleased)
                {
                    context.Input!.RequireRecovery("Backpack open key release unconfirmed.");
                    throw new InvalidDataException("backpack-open-release-unconfirmed");
                }
                await runtime.Delay(120, token).ConfigureAwait(false);
                ui = await ReadVerifiedAsync().ConfigureAwait(false);
                if (!ui.BackpackOpen)
                {
                    state = OperationState.Failed;
                    reason = "backpack-did-not-open";
                }
            }

            if (state == OperationState.Completed)
            {
                var steps = PlanCleanupSteps(wizardSchool, wizardLevel, ui);
                foreach (var step in steps)
                {
                    if (step.Kind == "GoldSinkPurchase")
                    {
                        if (!ui.GoldObservedFromScreen)
                        {
                            state = OperationState.Failed;
                            reason = "gold-sink-gold-not-observed-from-screen";
                            break;
                        }
                        if (ui.GoldSinkBuyButtonBounds is not { } buyRect)
                        {
                            state = OperationState.Failed;
                            reason = "gold-sink-button-missing";
                            break;
                        }
                        int goldBefore = ui.CurrentGold;
                        if (!await ClickVerifiedAsync(buyRect).ConfigureAwait(false))
                        {
                            state = OperationState.Failed;
                            reason = "gold-sink-click-rejected";
                            break;
                        }
                        await runtime.Delay(100, token).ConfigureAwait(false);
                        ui = await ReadVerifiedAsync().ConfigureAwait(false);
                        if (!ui.GoldObservedFromScreen || ui.CurrentGold >= goldBefore)
                        {
                            state = OperationState.Failed;
                            reason = "gold-sink-purchase-unverified";
                            break;
                        }
                        executedSteps.Add(new { step.Kind, sink = step.ItemId, goldBefore, goldAfter = ui.CurrentGold });
                        continue;
                    }

                    var itemList = CorroborateLocksWithVision(ui);
                    var targetItem = itemList.FirstOrDefault(i => i.ItemId == step.ItemId);
                    if (targetItem is null || targetItem.SlotBounds is not { } itemRect)
                    {
                        state = OperationState.Failed;
                        reason = $"inventory-item-slot-missing:{step.ItemId}";
                        break;
                    }

                    // Double-check safety invariant: never sell/bank an already locked item!
                    if (targetItem.IsLocked && step.Kind is "SellAtBazaar" or "QuickSell" or "MoveToBank")
                        continue;

                    RectangleF? actionButton = step.Kind switch
                    {
                        "EquipUpgrade" => ui.EquipButtonBounds,
                        "LockItem" => ui.LockButtonBounds,
                        "MoveToBank" => ui.MoveToBankButtonBounds,
                        "QuickSell" => ui.QuickSellButtonBounds,
                        "SellAtBazaar" => ui.BazaarSellButtonBounds,
                        _ => null,
                    };
                    if (actionButton is not { } btnRect)
                    {
                        state = OperationState.Failed;
                        reason = $"inventory-action-button-missing:{step.Kind}";
                        break;
                    }

                    // Select item slot then click action control
                    if (!await ClickVerifiedAsync(itemRect).ConfigureAwait(false) ||
                        !await ClickVerifiedAsync(btnRect).ConfigureAwait(false))
                    {
                        state = context.Input?.RecoveryRequired == true ? OperationState.CleanupFailed : OperationState.Failed;
                        reason = $"inventory-click-failed:{step.Kind}:{step.ItemId}";
                        break;
                    }

                    await runtime.Delay(90, token).ConfigureAwait(false);
                    ui = await ReadVerifiedAsync().ConfigureAwait(false);
                    var afterItems = CorroborateLocksWithVision(ui);
                    var afterItem = afterItems.FirstOrDefault(i => i.ItemId == step.ItemId);

                    // A missing target alone is not proof of removal: a closed backpack or a reader that
                    // lost the list also hides it. Exactly one entry must have left an open backpack.
                    bool removed = ui.BackpackOpen && afterItem is null && afterItems.Count == itemList.Count - 1;

                    bool verified = step.Kind switch
                    {
                        "EquipUpgrade" => afterItem is { IsEquipped: true },
                        "LockItem" => afterItem is { IsLocked: true },
                        "MoveToBank" or "QuickSell" or "SellAtBazaar" => removed,
                        _ => false,
                    };
                    if (!verified)
                    {
                        state = OperationState.Failed;
                        reason = $"inventory-postcondition-unverified:{step.Kind}:{step.ItemId}";
                        break;
                    }

                    executedSteps.Add(new { step.Kind, step.ItemId, step.Name, verified = true });
                }

                // Sync equipped gear stats back into progression session continuity
                if (state == OperationState.Completed && sessionToUpdate is not null)
                {
                    var equipped = ui.Items.Where(i => i.IsEquipped).ToArray();
                    if (equipped.Length > 0)
                    {
                        sessionToUpdate.GearDamageBonus = equipped.Sum(i => Math.Max(0, i.DamagePercent)) / 100.0;
                        sessionToUpdate.ResistPercent = equipped.Sum(i => Math.Max(0, i.UniversalResistPercent)) / 100.0;
                        sessionToUpdate.PiercePercent = equipped.Sum(i => Math.Max(0, i.PiercePercent));
                        sessionToUpdate.CriticalRating = equipped.Sum(i => Math.Max(0, i.CriticalRating));
                        if (equipped.Any(i => i.Name.Contains("Sky Iron Hasta", StringComparison.OrdinalIgnoreCase)))
                            sessionToUpdate.HasSkyIronHasta = true;
                    }
                }

                runtime.Hub?.PublishResources(r =>
                {
                    var next = r with
                    {
                        GoldCurrent = Math.Max(0, ui.CurrentGold),
                        GoldMax = Math.Max(50_000, ui.MaxGold),
                        BackpackUsed = Math.Max(0, ui.Items.Count),
                        BackpackMax = Math.Max(1, ui.BackpackCapacity),
                    };
                    if (sessionToUpdate is not null)
                    {
                        next = next with
                        {
                            GearDamageBonus = sessionToUpdate.GearDamageBonus,
                            ResistPercent = sessionToUpdate.ResistPercent,
                            PiercePercent = sessionToUpdate.PiercePercent,
                            CriticalRating = sessionToUpdate.CriticalRating,
                            HasSkyIronHasta = sessionToUpdate.HasSkyIronHasta,
                        };
                    }
                    return next;
                });
            }

            if (ui.BackpackOpen && Ready() && context.Input?.RecoveryRequired != true)
            {
                var close = await runtime.SendKeyPulse(context, "B", Ready, token).ConfigureAwait(false);
                if (!close.InputReleased)
                    context.Input!.RequireRecovery("Backpack close key release unconfirmed.");
                else
                {
                    await runtime.Delay(80, token).ConfigureAwait(false);
                    ui = await ReadVerifiedAsync().ConfigureAwait(false);
                    if (ui.BackpackOpen)
                    {
                        state = OperationState.Failed;
                        reason = "backpack-close-unverified";
                    }
                }
            }
        }
        catch (OperationCanceledException)
        {
            state = deadline.IsCancellationRequested ? OperationState.TimedOut : OperationState.Cancelled;
            reason = deadline.IsCancellationRequested ? "inventory-cleanup-deadline-exceeded" : "inventory-cleanup-cancelled";
        }
        catch (Exception ex)
        {
            state = executedSteps.Count > 0 ? OperationState.Unknown : OperationState.Failed;
            reason = ex.Message.Length <= 300 ? ex.Message : ex.Message[..300];
        }

        if (context.Input?.RecoveryRequired == true)
        {
            state = OperationState.CleanupFailed;
            reason = "inventory-cleanup-recovery-required";
        }

        bool cleanupConfirmed = context.Input?.RecoveryRequired != true;
        runtime.Hub?.PublishActions(a => a with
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
            state,
            reason,
            executedSteps,
            cleanupConfirmed,
            elapsedMs = runtime.Clock() - started,
        });

        return new OperationOutcome(state, reason, [reportPath]);
    }
}
