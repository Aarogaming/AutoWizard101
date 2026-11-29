using System;
using System.Collections.Generic;
using System.Linq;
using System.Text.Json;

namespace ProjectMaelstrom.Utilities;

/// <summary>
/// Bridges telemetry snapshots (from memory observation or mock providers) into high-level combat models
/// such as CombatantState and CombatCardState used by CombatMctsSimulator and ActiveCombatCard.
/// </summary>
public static class W101TelemetryBridge
{
    /// <summary>
    /// Builds a combatant model representing the player using telemetry data.
    /// </summary>
    /// <param name="telemetry">Telemetry snapshot containing player stats.</param>
    /// <param name="name">Display name for the combatant (default "Player").</param>
    /// <param name="school">Wizard school (default "Storm").</param>
    /// <param name="damageBonus">Damage bonus multiplier (default 0.50).</param>
    /// <param name="resistPercent">Base resist percent (default 0.20).</param>
    /// <param name="piercePercent">Pierce percent (default 15.0).</param>
    /// <param name="criticalRating">Critical rating (default 300.0).</param>
    /// <returns>A fully populated CombatantState for the player.</returns>
    public static CombatantState BuildPlayerCombatant(
        W101TelemetryData telemetry,
        string name = "Player",
        string school = "Storm",
        double damageBonus = 0.50,
        double resistPercent = 0.20,
        double piercePercent = 15.0,
        double criticalRating = 300.0)
    {
        int pips = telemetry.Pips ?? 0;
        int powerPips = telemetry.PowerPips ?? 0;
        int shadowPips = telemetry.ShadowPips ?? 0;
        int health = telemetry.CurrentHealth ?? 1000;
        int maxHealth = telemetry.MaxHealth ?? 1000;

        return new CombatantState(
            Name: name,
            School: school,
            CurrentHp: health,
            MaxHp: maxHealth,
            NormalPips: pips,
            PowerPips: powerPips,
            ShadowPips: shadowPips,
            IsBoss: false,
            IsClient: true,
            BattleSlot: 4,
            GearDamageBonus: damageBonus,
            ResistPercent: resistPercent,
            SchoolPips: 0,
            PiercePercent: piercePercent,
            CriticalRating: criticalRating);
    }

    /// <summary>
    /// Constructs an enemy combatant model for simulation or live combat mapping.
    /// </summary>
    /// <param name="name">Enemy name.</param>
    /// <param name="battleSlot">Slot index (0‑3) where the enemy appears.</param>
    /// <param name="currentHp">Current health points.</param>
    /// <param name="maxHp">Maximum health points.</param>
    /// <param name="school">Wizard school (default "Myth").</param>
    /// <param name="resistPercent">Base resist percent (default 0.10).</param>
    /// <param name="isBoss">Whether the enemy is a boss (default false).</param>
    /// <returns>A fully populated CombatantState for the enemy.</returns>
    public static CombatantState BuildEnemyCombatant(
        string name,
        int battleSlot,
        int currentHp,
        int maxHp,
        string school = "Myth",
        double resistPercent = 0.10,
        bool isBoss = false)
    {
        return new CombatantState(
            Name: name,
            School: school,
            CurrentHp: currentHp,
            MaxHp: maxHp,
            NormalPips: 2,
            PowerPips: 0,
            ShadowPips: 0,
            IsBoss: isBoss,
            IsClient: false,
            BattleSlot: battleSlot,
            ResistPercent: resistPercent);
    }

    /// <summary>
    /// Resolves turn action intent from current combat cards and targets.
    /// Prefers the canonical Rust <c>CombatTurnEvaluator</c> via FFI and falls back to
    /// <see cref="CombatMctsSimulator"/> when the native library is unavailable or an enchant pairing is present.
    /// </summary>
    /// <param name="player">The player combatant state.</param>
    /// <param name="enemies">List of enemy combatant states.</param>
    /// <param name="handCards">List of combat card states in hand.</param>
    /// <returns>The selected turn result.</returns>
    public static SimulationTurnResult PlanTurnFromState(
        CombatantState player,
        IReadOnlyList<CombatantState> enemies,
        IReadOnlyList<CombatCardState> handCards,
        IReadOnlyList<CombatCardState>? remainingDeck = null,
        int? activeRound = null,
        double? planningSecondsRemaining = null,
        string? knowledgePackJson = null,
        bool useDefaultW101Pack = false)
    {
        ArgumentNullException.ThrowIfNull(player);
        ArgumentNullException.ThrowIfNull(enemies);
        ArgumentNullException.ThrowIfNull(handCards);

        if (TryPlanTurnViaRustFfi(
                player,
                enemies,
                handCards,
                remainingDeck,
                activeRound,
                planningSecondsRemaining,
                knowledgePackJson,
                useDefaultW101Pack,
                out var rustResult) && rustResult is not null)
        {
            return rustResult;
        }

        var simulator = new CombatMctsSimulator();
        return simulator.SelectBestAction(player, enemies, handCards);
    }

    /// <summary>
    /// Evaluates and ranks every legal combat turn option using the Rust <c>CombatTurnEvaluator</c> FFI,
    /// returning a single-element fallback list from <see cref="PlanTurnFromState"/> when FFI is unavailable.
    /// </summary>
    public static IReadOnlyList<SimulationTurnResult> PlanTurnOptionsFromState(
        CombatantState player,
        IReadOnlyList<CombatantState> enemies,
        IReadOnlyList<CombatCardState> handCards,
        IReadOnlyList<CombatCardState>? remainingDeck = null,
        int? activeRound = null,
        double? planningSecondsRemaining = null,
        string? knowledgePackJson = null,
        bool useDefaultW101Pack = false)
    {
        ArgumentNullException.ThrowIfNull(player);
        ArgumentNullException.ThrowIfNull(enemies);
        ArgumentNullException.ThrowIfNull(handCards);

        var options = TryPlanOptionsViaRustFfi(
            player,
            enemies,
            handCards,
            remainingDeck,
            activeRound,
            planningSecondsRemaining,
            knowledgePackJson,
            useDefaultW101Pack);
        return options.Count > 0
            ? options
            : [PlanTurnFromState(player, enemies, handCards, remainingDeck, activeRound, planningSecondsRemaining, knowledgePackJson, useDefaultW101Pack)];
    }

    /// <summary>
    /// Corroborates candidate hand cards against Rust <c>combat_hand_vision</c> slot observations
    /// (<c>"combat.inspect-hand"</c>) so visually greyed-out/empty slots cannot be treated as castable
    /// and gold-bordered slots mark <c>IsEnchanted</c>.
    /// </summary>
    public static IReadOnlyList<CombatCardState> CorroborateHandWithVision(
        IReadOnlyList<CombatCardState> handCards,
        IReadOnlyList<MaelstromHandSlotObservation> visionSlots)
    {
        ArgumentNullException.ThrowIfNull(handCards);
        if (visionSlots is null || visionSlots.Count == 0)
            return handCards;

        var bySlot = visionSlots.ToDictionary(s => (int)s.SlotIndex);
        var fused = new List<CombatCardState>(handCards.Count);
        foreach (var card in handCards)
        {
            if (!bySlot.TryGetValue(card.HandIndex, out var obs))
            {
                fused.Add(card);
                continue;
            }
            if (obs.IsOccupied == 0)
                continue;
            fused.Add(card with
            {
                IsCastable = card.IsCastable && obs.IsCastable != 0,
                IsEnchanted = card.IsEnchanted || obs.IsEnchanted != 0,
            });
        }
        return fused;
    }

    /// <summary>
    /// Evaluates Sideboard Treasure Card demand, deck-exhaustion Reshuffle readiness, and
    /// Pet Will-Cast synergy via <c>maelstrom_evaluate_combat_aux_json</c>.
    /// </summary>
    public static string EvaluateAuxiliaryTurnJson(
        CombatantState player,
        IReadOnlyList<CombatantState> enemies,
        IReadOnlyList<CombatCardState> handCards,
        int currentRound = 1,
        int? remainingDeckCount = null,
        string? plannedCardType = null,
        bool useStarterQuiver = false,
        object? petState = null)
    {
        ArgumentNullException.ThrowIfNull(player);
        ArgumentNullException.ThrowIfNull(enemies);
        ArgumentNullException.ThrowIfNull(handCards);

        var schoolPips = BuildSchoolPipsArray(player);

        var payload = new
        {
            current_round = Math.Max(1, currentRound),
            use_starter_quiver = useStarterQuiver,
            remaining_deck_count = remainingDeckCount,
            planned_card_type = plannedCardType,
            gear_damage_multiplier = Math.Max(0.0, player.GearDamageBonus),
            pet_state = petState,
            pips = new
            {
                regular_pips = Math.Max(0, player.NormalPips),
                power_pips = Math.Max(0, player.PowerPips),
                shadow_pips = Math.Max(0, player.ShadowPips),
                school_pips = schoolPips,
                shadow_gauge = (object?)null,
            },
            hand = handCards.Select(c => new
            {
                slot_index = c.HandIndex,
                name = c.Name,
                school = NormalizeSchool(c.School),
                pip_cost = Math.Max(0, c.PipCost),
                shadow_pip_cost = Math.Max(0, c.ShadowPipCost),
                school_pip_cost = Math.Max(0, c.SchoolPipCost),
                card_type = MapSpellCardType(c),
                base_damage = Math.Max(0.0, c.BaseDamage),
                buff_percentage = Math.Max(0.0, (c.BuffPercent > 0 ? c.BuffPercent : c.TrapPercent) / 100.0),
                heal_amount = Math.Max(0.0, c.HealAmount),
                is_pet_will_cast = false,
                spellement_tier = (object?)null,
                pierce = Math.Clamp(c.PiercePercent / 100.0, 0.0, 1.0),
                accuracy = Math.Clamp(c.Accuracy / 100.0, 0.0, 1.0),
            }).ToArray(),
            player = ToRustCombatant(player),
            enemies = enemies.Select(ToRustCombatant).ToArray(),
        };

        return MaelstromRustBridge.EvaluateCombatAuxJson(JsonSerializer.Serialize(payload));
    }

    private static bool TryPlanTurnViaRustFfi(
        CombatantState player,
        IReadOnlyList<CombatantState> enemies,
        IReadOnlyList<CombatCardState> handCards,
        IReadOnlyList<CombatCardState>? remainingDeck,
        int? activeRound,
        double? planningSecondsRemaining,
        string? knowledgePackJson,
        bool useDefaultW101Pack,
        out SimulationTurnResult? result)
    {
        result = null;
        var options = TryPlanOptionsViaRustFfi(
            player,
            enemies,
            handCards,
            remainingDeck,
            activeRound,
            planningSecondsRemaining,
            knowledgePackJson,
            useDefaultW101Pack);
        if (options.Count > 0)
        {
            result = options[0];
            return true;
        }
        return false;
    }

    private static List<SimulationTurnResult> TryPlanOptionsViaRustFfi(
        CombatantState player,
        IReadOnlyList<CombatantState> enemies,
        IReadOnlyList<CombatCardState> handCards,
        IReadOnlyList<CombatCardState>? remainingDeck,
        int? activeRound = null,
        double? planningSecondsRemaining = null,
        string? knowledgePackJson = null,
        bool useDefaultW101Pack = false)
    {
        string? requestJson = BuildRustRequestJson(
            player,
            enemies,
            handCards,
            remainingDeck,
            activeRound,
            planningSecondsRemaining,
            knowledgePackJson,
            useDefaultW101Pack,
            out var castableCards);
        if (requestJson is null)
            return [];

        string optionsJson = MaelstromRustBridge.EvaluateCombatOptionsJson(requestJson);
        if (string.IsNullOrWhiteSpace(optionsJson))
            return [];

        try
        {
            using var doc = JsonDocument.Parse(optionsJson);
            if (doc.RootElement.ValueKind != JsonValueKind.Array)
                return [];

            var results = new List<SimulationTurnResult>();
            foreach (var item in doc.RootElement.EnumerateArray())
            {
                if (!item.TryGetProperty("decision", out var decisionEl))
                    continue;
                double? score = item.TryGetProperty("score", out var sEl) && sEl.TryGetDouble(out var sv) ? sv : null;
                string? rationale = item.TryGetProperty("rationale", out var rEl) ? rEl.GetString() : null;
                int? enchantSlot = item.TryGetProperty("enchant_slot_index", out var eEl) && eEl.ValueKind == JsonValueKind.Number
                    ? eEl.GetInt32()
                    : null;
                var mapped = MapRustDecision(decisionEl, player, enemies, castableCards, score, rationale, enchantSlot);
                if (mapped is not null)
                    results.Add(mapped);
            }
            return results;
        }
        catch (JsonException)
        {
            return [];
        }
    }

    private static string? BuildRustRequestJson(
        CombatantState player,
        IReadOnlyList<CombatantState> enemies,
        IReadOnlyList<CombatCardState> handCards,
        IReadOnlyList<CombatCardState>? remainingDeck,
        int? activeRound,
        double? planningSecondsRemaining,
        string? knowledgePackJson,
        bool useDefaultW101Pack,
        out List<CombatCardState> castableCards)
    {
        castableCards = [];
        if (enemies.Count == 0 || handCards.Count == 0)
            return null;

        // An aggregate school-pip count without a per-school breakdown cannot populate the seven school-specific Rust fields.
        if (player.SchoolPips > 0 && player.SchoolPipBreakdown is null)
            return null;

        castableCards = handCards.Where(c => c.IsCastable).ToList();
        if (castableCards.Count == 0)
            return null;

        double flatDamageBonus = Math.Max(0.0, player.FlatDamageBonus);
        var schoolPips = BuildSchoolPipsArray(player);

        var remainingEntries = (remainingDeck ?? [])
            .GroupBy(c => (c.SpellType, c.IsAoe, c.DoTRounds > 0 && c.DoTDamage > 0, c.BaseDamage, c.PipCost))
            .Select(g => new
            {
                card_type = MapSpellCardType(g.First()),
                copies = g.Count(),
                base_damage = Math.Max(0.0, g.Key.BaseDamage),
                pip_cost = Math.Max(0, g.Key.PipCost),
            })
            .ToArray();

        var payload = new
        {
            use_default_w101_pack = useDefaultW101Pack,
            knowledge_pack = string.IsNullOrWhiteSpace(knowledgePackJson) ? null : knowledgePackJson,
            evaluator = new
            {
                player_school = NormalizeSchool(player.School),
                gear_damage_multiplier = Math.Max(0.0, player.GearDamageBonus),
                critical_chance = player.CriticalRating > 0 ? Math.Min(0.95, player.CriticalRating / 1000.0) : 0.0,
                critical_damage_bonus = 0.5,
                pierce = Math.Clamp(player.PiercePercent / 100.0, 0.0, 1.0),
                remaining_deck = remainingEntries,
                active_round = activeRound is > 0 ? activeRound : null,
                planning_seconds_remaining = planningSecondsRemaining,
            },
            pips = new
            {
                regular_pips = Math.Max(0, player.NormalPips),
                power_pips = Math.Max(0, player.PowerPips),
                shadow_pips = Math.Max(0, player.ShadowPips),
                school_pips = schoolPips,
                shadow_gauge = (object?)null,
            },
            hand = castableCards.Select(c =>
            {
                double baseDmg;
                if (c.SpellType == "Enchant")
                {
                    baseDmg = Math.Max(0.0, c.BaseDamage > 0 ? c.BaseDamage : c.BuffPercent);
                }
                else if (c.IsDpp && c.DppMultiplier > 0)
                {
                    bool sameSchool = string.Equals(c.School, player.School, StringComparison.OrdinalIgnoreCase);
                    int effectivePips = Math.Max(1, player.NormalPips + player.PowerPips * (sameSchool ? 2 : 1));
                    baseDmg = c.DppMultiplier * effectivePips;
                }
                else
                {
                    baseDmg = c.DoTRounds > 0 && c.DoTDamage > 0 ? c.DoTDamage : Math.Max(0.0, c.BaseDamage);
                }
                if (baseDmg > 0 && c.SpellType == "Attack")
                    baseDmg += flatDamageBonus;
                return new
                {
                    slot_index = c.HandIndex,
                    name = c.Name,
                    school = NormalizeSchool(c.School),
                    pip_cost = Math.Max(0, c.PipCost),
                    shadow_pip_cost = Math.Max(0, c.ShadowPipCost),
                    school_pip_cost = Math.Max(0, c.SchoolPipCost),
                    card_type = MapSpellCardType(c),
                    base_damage = baseDmg,
                    buff_percentage = Math.Max(0.0, (c.BuffPercent > 0 ? c.BuffPercent : c.TrapPercent) / 100.0),
                    heal_amount = Math.Max(0.0, c.HealAmount),
                    is_pet_will_cast = false,
                    spellement_tier = (object?)null,
                    pierce = Math.Clamp(c.PiercePercent / 100.0, 0.0, 1.0),
                    accuracy = Math.Clamp(c.Accuracy / 100.0, 0.0, 1.0),
                };
            }).ToArray(),
            player = ToRustCombatant(player),
            enemies = enemies.Select(ToRustCombatant).ToArray(),
        };

        return JsonSerializer.Serialize(payload);
    }

    private static SimulationTurnResult? MapRustDecision(
        JsonElement root,
        CombatantState player,
        IReadOnlyList<CombatantState> enemies,
        IReadOnlyList<CombatCardState> castableCards,
        double? scoreOverride,
        string? rationaleOverride,
        int? enchantSlotIndex = null)
    {
        if (root.TryGetProperty("PlayCard", out var play))
        {
            int slotIndex = play.GetProperty("slot_index").GetInt32();
            int targetIndex = play.GetProperty("target_index").GetInt32();
            double estimatedDamage = play.GetProperty("estimated_damage").GetDouble();
            bool isLethal = play.GetProperty("is_lethal").GetBoolean();

            var chosen = castableCards.FirstOrDefault(c => c.HandIndex == slotIndex);
            if (chosen is null)
                return null;

            CombatCardState? enchantCard = enchantSlotIndex is { } eIdx
                ? castableCards.FirstOrDefault(c => c.HandIndex == eIdx)
                : null;

            if (enchantSlotIndex.HasValue && enchantCard is null) return null;

            string actionType = enchantCard is not null
                ? "EnchantCast"
                : chosen.SpellType switch
                {
                    "Heal" or "Reshuffle" => "EmergencyHeal",
                    "Blade" or "Trap" or "Shield" or "Aura" or "Global" or "Cleanse" or "Pierce" => "BuffSetup",
                    _ => "LethalStrike",
                };

            int targetSlot = targetIndex;
            if (chosen.SpellType is "Heal" or "Blade" or "Shield" or "Aura" or "Global" or "Cleanse" or "Reshuffle")
            {
                if (targetSlot != player.BattleSlot) return null;
            }
            else if (!chosen.IsAoe && !enemies.Any(enemy => enemy.BattleSlot == targetSlot && enemy.CurrentHp > 0))
                return null;

            return new SimulationTurnResult(
                ActionType: actionType,
                PrimaryCard: chosen,
                SecondaryEnchantCard: enchantCard,
                TargetSlot: targetSlot,
                ExpectedDamage: estimatedDamage,
                WinScore: scoreOverride ?? (isLethal ? 100.0 : 50.0),
                EstimatedTurnsToWin: isLethal ? 1 : 2,
                Reasoning: rationaleOverride ?? $"Rust CombatTurnEvaluator selected {chosen.Name} (est={estimatedDamage:F1}, lethal={isLethal}).");
        }

        if (root.TryGetProperty("Pass", out var pass))
        {
            string reason = pass.TryGetProperty("reason", out var r) ? (r.GetString() ?? "Pass") : "Pass";
            return new SimulationTurnResult(
                ActionType: "Pass",
                PrimaryCard: null,
                SecondaryEnchantCard: null,
                TargetSlot: player.BattleSlot,
                ExpectedDamage: 0.0,
                WinScore: scoreOverride ?? 0.0,
                EstimatedTurnsToWin: 3,
                Reasoning: rationaleOverride ?? $"Rust CombatTurnEvaluator passed: {reason}");
        }

        return null;
    }

    private static object ToRustCombatant(CombatantState state)
    {
        var charms = (state.ActiveBlades ?? []).Select(m => m.Percent / 100.0)
            .Concat((state.ActiveWeaknesses ?? []).Select(m => -Math.Min(0.95, Math.Abs(m.Percent) / 100.0)))
            .ToArray();
        var activeBladeKeys = (state.ActiveBlades ?? [])
            .Where(m => !string.IsNullOrWhiteSpace(m.Name))
            .Select(m => m.Name)
            .ToArray();
        var activeTrapKeys = (state.ActiveTraps ?? [])
            .Where(m => !string.IsNullOrWhiteSpace(m.Name))
            .Select(m => m.Name)
            .ToArray();
        int enemyEffectivePips = state.IsClient ? 0 : Math.Max(0, state.NormalPips + state.PowerPips * 2);
        return new
        {
            pedestal_index = Math.Max(0, state.BattleSlot),
            name = state.Name,
            school = NormalizeSchool(state.School),
            current_health = Math.Max(0.0, (double)state.CurrentHp),
            max_health = Math.Max(1.0, (double)state.MaxHp),
            is_alive = state.CurrentHp > 0,
            blades = charms,
            traps = (state.ActiveTraps ?? []).Select(m => m.Percent / 100.0).ToArray(),
            wards = (state.ActiveShields ?? []).Select(m => m.Percent / 100.0).ToArray(),
            school_resistance = Math.Max(0.0, state.ResistPercent),
            critical_block_chance = state.BlockRating > 0 ? Math.Min(0.95, state.BlockRating / 1000.0) : 0.0,
            cheats = Array.Empty<object>(),
            shadow_transformation = (object?)null,
            active_blade_keys = activeBladeKeys,
            active_trap_keys = activeTrapKeys,
            enemy_effective_pips = enemyEffectivePips,
        };
    }

    private static string MapSpellCardType(CombatCardState card) => card.SpellType switch
    {
        "Attack" when card.DoTRounds > 0 && card.DoTDamage > 0 => "DamageOverTime",
        "Attack" when card.IsAoe => "DamageAoE",
        "Attack" => "DamageSingle",
        "Blade" or "Aura" or "Global" => "BladeSelf",
        "Trap" or "Pierce" => "TrapEnemy",
        "Heal" or "Reshuffle" => "HealSelf",
        "Shield" or "Cleanse" => "ShieldSelf",
        "Enchant" => "EnchantDamage",
        _ => "DamageSingle",
    };

    private static string NormalizeSchool(string? school) => school?.Trim() switch
    {
        "Fire" or "Ice" or "Storm" or "Myth" or "Life" or "Death" or "Balance" or "Sun" or "Star" or "Moon" or "Shadow" => school.Trim(),
        _ => "Balance",
    };

    private static int[] BuildSchoolPipsArray(CombatantState player)
    {
        var schoolPips = new int[7];
        if (player.SchoolPipBreakdown is { } breakdown)
        {
            foreach (var kv in breakdown)
            {
                int idx = SchoolPipIndex(kv.Key);
                if (idx >= 0 && kv.Value > 0)
                    schoolPips[idx] = Math.Min(255, schoolPips[idx] + kv.Value);
            }
            return schoolPips;
        }
        int schoolPipIdx = SchoolPipIndex(player.School);
        if (schoolPipIdx >= 0 && player.SchoolPips > 0)
            schoolPips[schoolPipIdx] = Math.Min(255, player.SchoolPips);
        return schoolPips;
    }

    private static int SchoolPipIndex(string? school) => school?.Trim() switch
    {
        "Fire" => 0,
        "Ice" => 1,
        "Storm" => 2,
        "Myth" => 3,
        "Life" => 4,
        "Death" => 5,
        "Balance" => 6,
        _ => -1,
    };
}
