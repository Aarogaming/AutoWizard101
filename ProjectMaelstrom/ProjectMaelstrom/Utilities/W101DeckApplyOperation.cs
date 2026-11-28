using System.Text.Json;
using ProjectMaelstrom.Data;

namespace ProjectMaelstrom.Utilities;

/// <summary>
/// Observed Spellbook Deck UI state read from the live/test client.
/// </summary>
internal sealed record W101DeckUiCardSlot(
    string SpellName,
    int CopiesEquipped,
    RectangleF? AddTileBounds = null,
    RectangleF? RemoveSlotBounds = null);

internal sealed record W101DeckUiSnapshot(
    string Id,
    long ObservedUtcTicks,
    bool CleanupConfirmed,
    bool SpellbookOpen,
    string? ActiveArchmasterySchool,
    IReadOnlyList<W101DeckUiCardSlot> Cards,
    IReadOnlyDictionary<string, RectangleF>? ArchmasteryPipButtons = null);

internal sealed record W101DeckDiffStep(
    string Kind, // "RemoveCard", "AddCard", "SetArchmasterySchool"
    string SpellOrSchool,
    int Copies = 1);

internal sealed record W101DeckBuildPlanView(
    string TargetTag,
    IReadOnlyList<CombatCardState> TargetCombatCards,
    IReadOnlyList<W101DeckDiffStep> DiffSteps,
    string RawJson);

internal sealed record W101DeckApplyRuntime(
    Func<WizwalkerTarget, bool> IsCurrent,
    Func<uint> Activity,
    Func<WizwalkerTarget, uint, bool> Ready,
    Func<OperationContext, CancellationToken, Task<W101DeckUiSnapshot>> ReadUi,
    Func<OperationContext, string, Func<bool>, CancellationToken, Task<RoutineReceipt>> SendKeyPulse,
    Func<OperationContext, RectangleF, Func<bool>, CancellationToken, Task<RoutineReceipt>> ClickControl,
    Func<double> Clock,
    Func<int, CancellationToken, Task> Delay,
    MaelstromDataHub? Hub = null);

/// <summary>
/// Bounded Spellbook Deck Applier (<c>w101.deck-apply</c>).
/// Synthesizes a lean combat <c>DeckProfile</c> + removal-first <c>DeckDiffOp[]</c> via Rust
/// <c>CombatDeckBuilder</c> (<c>deck.build-profile</c>), executes verified UI removals/additions
/// under the single <see cref="GameInputLease"/>, closes the Spellbook cleanly, and updates
/// <see cref="W101ProgressionSessionState.ActiveDeckCards"/> so combat hypergeometric draw-odds
/// immediately match the equipped deck.
/// </summary>
internal static class W101DeckApplyOperation
{
    internal const string Id = "w101.deck-apply";
    internal const string Version = "w101-deck-apply-v1";

    /// <summary>
    /// Calls Rust <c>CombatDeckBuilder</c> over FFI and parses both the removal-first UI diff steps
    /// and the resulting <see cref="CombatCardState"/> draw-pile list for combat planning.
    /// </summary>
    internal static W101DeckBuildPlanView? SynthesizePlan(
        string wizardSchool,
        int wizardLevel,
        string targetTag,
        IReadOnlyList<(string SpellName, int Copies)>? currentEquipped = null,
        bool hasFeint = false,
        int sunEnchantBonus = 0)
    {
        var currentEntries = (currentEquipped ?? [])
            .Where(e => !string.IsNullOrWhiteSpace(e.SpellName) && e.Copies > 0)
            .Select(e => new
            {
                name = e.SpellName,
                school = wizardSchool,
                card_type = "DamageSingle",
                copies = e.Copies,
                pip_cost = 1,
                base_damage = 0.0,
                buff_percentage = 0.0,
                heal_amount = 0.0,
                is_treasure_card = false,
            })
            .ToArray();

        // When unlocked is empty, CombatDeckBuilder::synthesize_from_unlocked builds a complete
        // school/level starter deck (blades + AoE/hits + level-gated Sun enchants & Feint) and
        // computes the exact removal-first DeckDiffOp[] against current_deck!
        var requestPayload = new
        {
            profile = new
            {
                level = Math.Max(1, wizardLevel),
                school = wizardSchool,
                crafting_rank = "Novice",
                has_tartarus_unlocked = wizardLevel >= 90,
                has_olympus_unlocked = wizardLevel >= 30,
                has_marleybone_unlocked = wizardLevel >= 20,
                has_red_barn_farm = false,
            },
            tag = targetTag,
            unlocked = Array.Empty<object>(),
            current_deck = currentEntries,
        };

        string rawJson = MaelstromRustBridge.PlanDeckJson(JsonSerializer.Serialize(requestPayload));
        if (string.IsNullOrWhiteSpace(rawJson))
            return null;

        try
        {
            using var doc = JsonDocument.Parse(rawJson);
            var root = doc.RootElement;
            if (root.TryGetProperty("error", out _))
                return null;

            var combatCards = new List<CombatCardState>();
            if (root.TryGetProperty("target_deck", out var targetDeckEl) &&
                targetDeckEl.TryGetProperty("main_deck", out var cardsEl) &&
                cardsEl.ValueKind == JsonValueKind.Array)
            {
                int slotIdx = 0;
                foreach (var entry in cardsEl.EnumerateArray())
                {
                    string name = entry.GetProperty("name").GetString() ?? "Unknown";
                    int copies = entry.GetProperty("copies").GetInt32();
                    int pipCost = entry.GetProperty("pip_cost").GetInt32();
                    string school = entry.GetProperty("school").GetString() ?? wizardSchool;
                    string cardType = entry.GetProperty("card_type").GetString() ?? "DamageSingle";
                    double baseDmg = entry.TryGetProperty("base_damage", out var bd) ? bd.GetDouble() : 0.0;
                    double buffFrac = entry.TryGetProperty("buff_percentage", out var bf) ? bf.GetDouble() : 0.0;
                    double healAmt = entry.TryGetProperty("heal_amount", out var ha) ? ha.GetDouble() : 0.0;

                    var (spellType, isAoe, doTDamage, doTRounds) = MapFromRustCardType(cardType, baseDmg);
                    for (int c = 0; c < copies; c++)
                    {
                        combatCards.Add(new CombatCardState(
                            Name: name,
                            School: school,
                            SpellType: spellType,
                            PipCost: pipCost,
                            BaseDamage: baseDmg,
                            HealAmount: healAmt,
                            BuffPercent: buffFrac * 100.0,
                            IsAoe: isAoe,
                            HandIndex: slotIdx++,
                            DoTDamage: doTDamage,
                            DoTRounds: doTRounds,
                            TrapPercent: spellType == "Trap" ? buffFrac * 100.0 : 0.0,
                            Accuracy: 100.0));
                    }
                }
            }

            var diffSteps = new List<W101DeckDiffStep>();
            if (root.TryGetProperty("diff_ops", out var diffsEl) && diffsEl.ValueKind == JsonValueKind.Array)
            {
                foreach (var op in diffsEl.EnumerateArray())
                {
                    if (op.TryGetProperty("RemoveCard", out var rem))
                    {
                        diffSteps.Add(new W101DeckDiffStep(
                            "RemoveCard",
                            rem.GetProperty("name").GetString() ?? string.Empty,
                            rem.GetProperty("copies").GetInt32()));
                    }
                    else if (op.TryGetProperty("AddCard", out var add) && add.TryGetProperty("entry", out var entryEl))
                    {
                        diffSteps.Add(new W101DeckDiffStep(
                            "AddCard",
                            entryEl.GetProperty("name").GetString() ?? string.Empty,
                            entryEl.GetProperty("copies").GetInt32()));
                    }
                }
            }

            return new W101DeckBuildPlanView(targetTag, combatCards, diffSteps, rawJson);
        }
        catch (JsonException)
        {
            return null;
        }
    }

    internal static PreparedDeckJob Prepare(
        WizwalkerTarget target,
        bool enableActions,
        W101DeckApplyRuntime runtime,
        W101DeckBuildPlanView plan,
        W101ProgressionSessionState? sessionToUpdate = null,
        int timeoutSeconds = 45,
        IReadOnlyDictionary<string, string>? sourcePins = null)
    {
        if (!enableActions)
            throw new InvalidOperationException("Deck editing actions are disabled; enable explicitly.");
        ArgumentNullException.ThrowIfNull(runtime);
        ArgumentNullException.ThrowIfNull(plan);
        if (timeoutSeconds is < 5 or > 120)
            throw new InvalidDataException("Deck apply timeout must be 5–120 seconds.");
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
        return new(request, (context, token) => RunAsync(context, target, runtime, plan, sessionToUpdate, timeoutSeconds, token));
    }

    private static async Task<OperationOutcome> RunAsync(
        OperationContext context,
        WizwalkerTarget target,
        W101DeckApplyRuntime runtime,
        W101DeckBuildPlanView plan,
        W101ProgressionSessionState? sessionToUpdate,
        int timeoutSeconds,
        CancellationToken cancellation)
    {
        using var deadline = new CancellationTokenSource(TimeSpan.FromSeconds(timeoutSeconds));
        using var bounded = CancellationTokenSource.CreateLinkedTokenSource(cancellation, deadline.Token);
        var token = bounded.Token;

        double started = runtime.Clock();
        uint baseline = runtime.Activity();
        string reportPath = Path.Combine(context.Directory, "deck-apply.json");
        var executedOps = new List<object>();
        var state = OperationState.Completed;
        string reason = "deck-apply-verified";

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

        async Task<W101DeckUiSnapshot> ReadVerifiedUiAsync()
        {
            if (!Ready()) throw new InvalidOperationException("deck-apply-target-or-lease-lost");
            var snap = await runtime.ReadUi(context, token).ConfigureAwait(false);
            if (!snap.CleanupConfirmed)
            {
                context.Input!.RequireRecovery("Deck UI reader did not confirm disconnect.");
                throw new InvalidDataException("deck-ui-cleanup-unconfirmed");
            }
            return snap;
        }

        runtime.Hub?.PublishActions(a => a with
        {
            ActiveOperationId = context.Request.Id,
            ActiveActionKind = Id,
            InputLeaseHeld = true,
        });

        try
        {
            var ui = await ReadVerifiedUiAsync().ConfigureAwait(false);
            if (!ui.SpellbookOpen)
            {
                var openReceipt = await runtime.SendKeyPulse(context, "P", Ready, token).ConfigureAwait(false);
                if (!openReceipt.InputReleased)
                {
                    context.Input!.RequireRecovery("Spellbook open key release unconfirmed.");
                    throw new InvalidDataException("deck-open-key-release-unconfirmed");
                }
                await runtime.Delay(120, token).ConfigureAwait(false);
                ui = await ReadVerifiedUiAsync().ConfigureAwait(false);
                if (!ui.SpellbookOpen)
                {
                    state = OperationState.Failed;
                    reason = "spellbook-did-not-open";
                }
            }

            if (state == OperationState.Completed)
            {
                foreach (var step in plan.DiffSteps)
                {
                    if (step.Kind == "SetArchmasterySchool")
                    {
                        if (string.Equals(ui.ActiveArchmasterySchool, step.SpellOrSchool, StringComparison.OrdinalIgnoreCase))
                            continue;
                        if (ui.ArchmasteryPipButtons is null ||
                            !ui.ArchmasteryPipButtons.TryGetValue(step.SpellOrSchool, out var pipBounds))
                        {
                            state = OperationState.Failed;
                            reason = $"archmastery-button-missing:{step.SpellOrSchool}";
                            break;
                        }
                        var click = await runtime.ClickControl(context, pipBounds, Ready, token).ConfigureAwait(false);
                        if (!click.InputReleased) context.Input!.RequireRecovery("Archmastery click release unconfirmed.");
                        await runtime.Delay(80, token).ConfigureAwait(false);
                        ui = await ReadVerifiedUiAsync().ConfigureAwait(false);
                        if (!string.Equals(ui.ActiveArchmasterySchool, step.SpellOrSchool, StringComparison.OrdinalIgnoreCase))
                        {
                            state = OperationState.Failed;
                            reason = $"archmastery-school-unverified:{step.SpellOrSchool}";
                            break;
                        }
                        executedOps.Add(new { step.Kind, target = step.SpellOrSchool, verified = true });
                        continue;
                    }

                    for (int i = 0; i < step.Copies; i++)
                    {
                        var slot = ui.Cards.FirstOrDefault(c =>
                            string.Equals(c.SpellName, step.SpellOrSchool, StringComparison.OrdinalIgnoreCase));
                        int beforeCopies = slot?.CopiesEquipped ?? 0;
                        RectangleF? bounds = step.Kind == "RemoveCard" ? slot?.RemoveSlotBounds : slot?.AddTileBounds;
                        if (bounds is not { } rect)
                        {
                            state = OperationState.Failed;
                            reason = $"deck-card-control-missing:{step.Kind}:{step.SpellOrSchool}";
                            break;
                        }

                        var click = await runtime.ClickControl(context, rect, Ready, token).ConfigureAwait(false);
                        if (!click.InputReleased)
                        {
                            context.Input!.RequireRecovery("Deck card click release unconfirmed.");
                            state = OperationState.CleanupFailed;
                            reason = "deck-click-release-unconfirmed";
                            break;
                        }
                        await runtime.Delay(80, token).ConfigureAwait(false);
                        ui = await ReadVerifiedUiAsync().ConfigureAwait(false);
                        int afterCopies = ui.Cards
                            .FirstOrDefault(c => string.Equals(c.SpellName, step.SpellOrSchool, StringComparison.OrdinalIgnoreCase))
                            ?.CopiesEquipped ?? 0;
                        int expectedCopies = step.Kind == "RemoveCard" ? beforeCopies - 1 : beforeCopies + 1;
                        if (afterCopies != expectedCopies)
                        {
                            state = OperationState.Failed;
                            reason = $"deck-copy-delta-unverified:{step.Kind}:{step.SpellOrSchool}:{beforeCopies}->{afterCopies}";
                            break;
                        }
                        executedOps.Add(new { step.Kind, spell = step.SpellOrSchool, beforeCopies, afterCopies });
                    }

                    if (state != OperationState.Completed)
                        break;
                }
            }

            // Close Spellbook to restore clean world state
            if (ui.SpellbookOpen && Ready() && context.Input?.RecoveryRequired != true)
            {
                var closeReceipt = await runtime.SendKeyPulse(context, "P", Ready, token).ConfigureAwait(false);
                if (!closeReceipt.InputReleased)
                    context.Input!.RequireRecovery("Spellbook close key release unconfirmed.");
                else
                {
                    await runtime.Delay(100, token).ConfigureAwait(false);
                    ui = await ReadVerifiedUiAsync().ConfigureAwait(false);
                    if (ui.SpellbookOpen)
                    {
                        state = OperationState.Failed;
                        reason = "spellbook-close-unverified";
                    }
                }
            }
        }
        catch (OperationCanceledException)
        {
            state = deadline.IsCancellationRequested ? OperationState.TimedOut : OperationState.Cancelled;
            reason = deadline.IsCancellationRequested ? "deck-apply-deadline-exceeded" : "deck-apply-cancelled";
        }
        catch (Exception ex)
        {
            state = executedOps.Count > 0 ? OperationState.Unknown : OperationState.Failed;
            reason = ex.Message.Length <= 300 ? ex.Message : ex.Message[..300];
        }

        if (context.Input?.RecoveryRequired == true)
        {
            state = OperationState.CleanupFailed;
            reason = "deck-apply-recovery-required";
        }

        if (state == OperationState.Completed && sessionToUpdate is not null)
        {
            sessionToUpdate.ActiveDeckTag = plan.TargetTag;
            sessionToUpdate.ActiveDeckCards = plan.TargetCombatCards;
        }

        if (runtime.Hub is not null)
        {
            if (state == OperationState.Completed)
            {
                runtime.Hub.PublishResources(r => r with
                {
                    ActiveDeckTag = plan.TargetTag,
                    ActiveDeckCardCount = plan.TargetCombatCards.Count,
                });
                runtime.Hub.PublishIntent(i => i with
                {
                    TargetDeckTag = plan.TargetTag,
                });
            }

            if (context.Input?.RecoveryRequired == true)
            {
                runtime.Hub.PublishGovernance(g => g with
                {
                    RecoveryRequired = true,
                    DispatchState = "RecoveryHold",
                });
            }

            runtime.Hub.PublishActions(a => a with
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
            targetTag = plan.TargetTag,
            state,
            reason,
            executedOps,
            targetCardCount = plan.TargetCombatCards.Count,
            cleanupConfirmed = context.Input?.RecoveryRequired != true,
            elapsedMs = runtime.Clock() - started,
        });

        return new OperationOutcome(state, reason, [reportPath]);
    }

    private static (string SpellType, bool IsAoe, double DoTDamage, int DoTRounds) MapFromRustCardType(string rustType, double baseDamage) =>
        rustType switch
        {
            "DamageAoE" => ("Attack", true, 0.0, 0),
            "DamageOverTime" => ("Attack", false, baseDamage, 3),
            "BladeSelf" => ("Blade", false, 0.0, 0),
            "TrapEnemy" => ("Trap", false, 0.0, 0),
            "HealSelf" => ("Heal", false, 0.0, 0),
            "ShieldSelf" => ("Shield", false, 0.0, 0),
            "EnchantDamage" => ("Enchant", false, 0.0, 0),
            _ => ("Attack", false, 0.0, 0),
        };
}
