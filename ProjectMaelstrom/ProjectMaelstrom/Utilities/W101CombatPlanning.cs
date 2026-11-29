using System.Text.Json;

namespace ProjectMaelstrom.Utilities;

internal sealed record W101CombatPlanningParticipant(string SubjectId, CombatantState Model);
internal sealed record W101CombatPlanningCard(string SubjectId, CombatCardState Model, W101CombatControlRole TargetRole);

/// <summary>
/// Advisory free/auxiliary combat action recommendation backed by Rust <c>combat.evaluate-aux</c>
/// (<c>TcDrawEvaluator</c>, <c>DiscardSelector</c>, Reshuffle readiness, and <c>PetAndCantripArbiter</c>).
/// </summary>
internal sealed record W101CombatAuxRecommendation(
    bool HasPetWillCast,
    string? PetWillCastSpellName,
    string? TcDemandReason,
    string? RecommendedTcName,
    string? DiscardForTcSubjectId,
    bool ReshuffleNeeded,
    bool HasReshuffleTc);

/// <summary>Explicit, complete facts supplied by a trusted replay or observation binding for one
/// snapshot. An empty modifier list means confirmed absent; null means unknown. This contract
/// cannot be populated from source-layout candidates or snapshot planner JSON by the adapter.</summary>
internal sealed record W101CombatPlanningFacts(string SnapshotId, W101CombatPlanningParticipant Player,
    IReadOnlyList<W101CombatPlanningParticipant> Enemies, IReadOnlyList<W101CombatPlanningCard> Hand,
    IReadOnlyList<CombatCardState>? RemainingDeck = null, string? KnowledgePackJson = null,
    bool UseDefaultW101Pack = false);

/// <summary>Translates a supported evaluator decision to semantic controls without input or game access.
/// Supports aimed attacks, AoE attacks, DoTs, self-heals, blades, shields, traps, prisms, enchants, and Pass.</summary>
internal static class W101CombatPlanning
{
    internal static W101CombatTurnPlan? Plan(W101CombatSnapshot snapshot, W101CombatPlanningFacts? facts, bool allowDiscard = true)
    {
        if (facts is null || snapshot.Phase != W101CombatPhase.Planning || !snapshot.CleanupConfirmed ||
            string.IsNullOrWhiteSpace(snapshot.Id) || facts.SnapshotId != snapshot.Id ||
            string.IsNullOrWhiteSpace(snapshot.EncounterId) || snapshot.Round is null or < 1 ||
            snapshot.SelectedCardSubjectId is not null || snapshot.Controls is not { Length: > 0 and <= 32 } ||
            facts.Enemies is not { Count: > 0 and <= 4 } || facts.Hand is not { Count: > 0 and <= 16 })
            return null;

        var controls = new Dictionary<string, W101CombatControl>(StringComparer.Ordinal);
        foreach (var control in snapshot.Controls)
        {
            if (control is null || string.IsNullOrWhiteSpace(control.SubjectId) || !controls.TryAdd(control.SubjectId, control))
                return null;
        }

        bool Bound(string subject, W101CombatControlRole role, bool living) =>
            !string.IsNullOrWhiteSpace(subject) && controls.TryGetValue(subject, out var control) &&
            control.Role == role && (!living || control is { Enabled: true, Alive: true });

        if (!SupportedParticipant(facts.Player, self: true) ||
            facts.Player.SubjectId != snapshot.PlayerSubjectId ||
            !Bound(facts.Player.SubjectId, W101CombatControlRole.Self, living: true))
            return null;
        var player = facts.Player.Model;
        var enemySlots = new Dictionary<int, string>();
        var enemySubjects = new HashSet<string>(StringComparer.Ordinal);
        foreach (var enemy in facts.Enemies)
        {
            if (!SupportedParticipant(enemy, self: false) ||
                !Bound(enemy.SubjectId, W101CombatControlRole.Enemy, living: true) ||
                !enemySlots.TryAdd(enemy.Model.BattleSlot, enemy.SubjectId) || !enemySubjects.Add(enemy.SubjectId))
                return null;
        }

        var cardSlots = new HashSet<int>();
        var cardSubjects = new HashSet<string>(StringComparer.Ordinal);
        var playable = new List<W101CombatPlanningCard>();
        foreach (var card in facts.Hand)
        {
            if (card is null || card.Model is null || card.Model.HandIndex is < 0 or > 15 ||
                !Bound(card.SubjectId, W101CombatControlRole.Card, living: false) ||
                !cardSlots.Add(card.Model.HandIndex) || !cardSubjects.Add(card.SubjectId))
                return null;
            if (controls[card.SubjectId].Enabled && SupportedCard(card))
                playable.Add(card);
        }

        // A partial hand cannot establish the best play or justify passing.
        if (cardSubjects.Count != snapshot.Controls.Count(c => c.Role == W101CombatControlRole.Card))
            return null;

        W101CombatTurnPlan? TryPassOrCyclePlan()
        {
            if (allowDiscard && facts.Hand.Count >= 6)
            {
                var aux = EvaluateAux(snapshot, facts);
                if (aux?.DiscardForTcSubjectId is { } rustDiscardId && controls.ContainsKey(rustDiscardId))
                    return new(snapshot.Id, W101CombatPlanKind.Discard, rustDiscardId,
                        Rationale: $"Cycle hand card via Rust DiscardSelector ({rustDiscardId})");

                int effectivePips = player.NormalPips + (player.PowerPips * 2);
                var discardCandidate = facts.Hand
                    .Where(c => !string.Equals(c.Model.SpellType, "Heal", StringComparison.OrdinalIgnoreCase) &&
                                !string.Equals(c.Model.Name, "Feint", StringComparison.OrdinalIgnoreCase) &&
                                (!controls[c.SubjectId].Enabled || !c.Model.IsCastable || c.Model.PipCost > effectivePips))
                    .OrderByDescending(c => c.Model.PipCost)
                    .ThenBy(c => c.Model.HandIndex)
                    .FirstOrDefault();
                if (discardCandidate is not null)
                    return new(snapshot.Id, W101CombatPlanKind.Discard, discardCandidate.SubjectId,
                        Rationale: $"Cycle clogged hand card {discardCandidate.Model.Name} (cost={discardCandidate.Model.PipCost})");
            }

            var passes = snapshot.Controls.Where(c => c.Role == W101CombatControlRole.Pass && c.Enabled).Take(2).ToArray();
            var pass = passes.Length == 1 ? passes[0] : null;
            return pass is null ? null : new(snapshot.Id, W101CombatPlanKind.Pass, pass.SubjectId,
                Rationale: "Pass to accumulate pips");
        }

        if (playable.Count == 0)
            return facts.Hand.Any(c => controls[c.SubjectId].Enabled && c.Model.IsCastable) ? null : TryPassOrCyclePlan();

        // Use stable identities so a differently ordered read does not invalidate an otherwise unchanged plan.
        var options = W101TelemetryBridge.PlanTurnOptionsFromState(
            player,
            facts.Enemies.OrderBy(enemy => enemy.SubjectId, StringComparer.Ordinal).Select(enemy => enemy.Model).ToArray(),
            playable.OrderBy(card => card.SubjectId, StringComparer.Ordinal).Select(card => card.Model).ToArray(),
            remainingDeck: facts.RemainingDeck,
            activeRound: snapshot.Round,
            knowledgePackJson: facts.KnowledgePackJson,
            useDefaultW101Pack: facts.UseDefaultW101Pack || !string.IsNullOrWhiteSpace(facts.KnowledgePackJson));

        var decision = options.OrderByDescending(option => option.WinScore)
            .ThenBy(option => option.PrimaryCard is null ? 1 : 0)
            .ThenBy(option => playable.Find(card => card.Model == option.PrimaryCard)?.SubjectId, StringComparer.Ordinal)
            .ThenBy(option => enemySlots.GetValueOrDefault(option.TargetSlot), StringComparer.Ordinal)
            .First();
        if (decision.ActionType == "Pass")
            return TryPassOrCyclePlan();

        if (decision.PrimaryCard is null || !double.IsFinite(decision.ExpectedDamage))
            return null;

        var selected = playable.SingleOrDefault(card => card.Model == decision.PrimaryCard);
        if (selected is null)
            return null;

        string? secondaryEnchantId = null;
        if (decision.ActionType == "EnchantCast")
        {
            if (decision.SecondaryEnchantCard is null)
                return null;
            var enchant = playable.SingleOrDefault(card => card.Model == decision.SecondaryEnchantCard);
            if (enchant is null || enchant.SubjectId == selected.SubjectId)
                return null;
            secondaryEnchantId = enchant.SubjectId;
        }
        else if (decision.SecondaryEnchantCard is not null)
        {
            return null;
        }

        if (decision.ActionType is "LethalStrike" or "EnchantCast" && selected.Model.IsAoe &&
            selected.TargetRole == W101CombatControlRole.Enemy)
            return new(snapshot.Id, W101CombatPlanKind.Card, selected.SubjectId, null, secondaryEnchantId, decision.Reasoning);

        string? target = null;
        if (decision.ActionType is "LethalStrike" or "EnchantCast" && selected.TargetRole == W101CombatControlRole.Enemy)
            enemySlots.TryGetValue(decision.TargetSlot, out target);
        else if (decision.ActionType == "EnchantCast" && selected.Model.SpellType is "Blade" or "Shield" or "Aura" or "Global" or "Cleanse" or "Reshuffle" &&
            selected.TargetRole == W101CombatControlRole.Self && decision.TargetSlot == player.BattleSlot)
            target = facts.Player.SubjectId;
        else if (decision.ActionType == "EmergencyHeal" && selected.TargetRole == W101CombatControlRole.Self &&
            decision.TargetSlot == player.BattleSlot)
            target = facts.Player.SubjectId;
        else if (decision.ActionType == "BuffSetup")
        {
            if (selected.Model.SpellType is "Blade" or "Shield" or "Aura" or "Global" or "Cleanse" or "Reshuffle" &&
                selected.TargetRole == W101CombatControlRole.Self && decision.TargetSlot == player.BattleSlot)
                target = facts.Player.SubjectId;
            else if (selected.Model.SpellType is "Trap" or "Pierce" && selected.TargetRole == W101CombatControlRole.Enemy)
                enemySlots.TryGetValue(decision.TargetSlot, out target);
        }

        return target is null ? null : new(snapshot.Id, W101CombatPlanKind.Card, selected.SubjectId, target, secondaryEnchantId, decision.Reasoning);
    }

    private static bool SupportedParticipant(W101CombatPlanningParticipant participant, bool self)
    {
        if (participant?.Model is not { } model || model.IsClient != self || (self && model.IsBoss) ||
            string.IsNullOrWhiteSpace(model.Name) || string.IsNullOrWhiteSpace(model.School) ||
            model.CurrentHp <= 0 || model.MaxHp < model.CurrentHp || model.NormalPips is < 0 or > 7 ||
            model.PowerPips is < 0 or > 7 || model.NormalPips + model.PowerPips > 7 ||
            model.SchoolPips is < 0 or > 7 || model.ShadowPips is < 0 or > 2 ||
            !ValidPercent(model.GearDamageBonus) || !ValidPercent(model.ResistPercent) ||
            !ValidPercent(model.PiercePercent) || !ValidPercent(model.FlatDamageBonus) || !ValidPercent(model.FlatResist) ||
            !ValidModifiers(model.ActiveBlades) || !ValidModifiers(model.ActiveShields) ||
            !ValidModifiers(model.ActiveTraps) || !ValidModifiers(model.ActiveWeaknesses))
            return false;
        return self ? model.BattleSlot is >= 4 and <= 7 : model.BattleSlot is >= 0 and <= 3;
    }

    private static bool SupportedCard(W101CombatPlanningCard card)
    {
        var model = card.Model;
        if (!model.IsCastable || model.IsDpp || model.DoTDamage < 0 || model.DoTRounds < 0 ||
            model.SchoolPipCost < 0 || model.ShadowPipCost < 0 || model.PipCost is < 0 or > 14 ||
            !ValidPercent(model.PiercePercent) || string.IsNullOrWhiteSpace(model.Name) ||
            string.IsNullOrWhiteSpace(model.School))
            return false;

        return model.SpellType switch
        {
            "Attack" => card.TargetRole == W101CombatControlRole.Enemy &&
                        ((double.IsFinite(model.BaseDamage) && model.BaseDamage > 0) || model.DoTDamage > 0) &&
                        model.HealAmount == 0,
            "Heal" => card.TargetRole == W101CombatControlRole.Self &&
                      double.IsFinite(model.HealAmount) && model.HealAmount > 0 && model.BaseDamage == 0,
            "Blade" or "Shield" or "Aura" or "Global" => card.TargetRole == W101CombatControlRole.Self &&
                                                       double.IsFinite(model.BuffPercent) && model.BuffPercent > 0,
            "Cleanse" or "Reshuffle" => card.TargetRole == W101CombatControlRole.Self,
            "Trap" or "Pierce" => card.TargetRole == W101CombatControlRole.Enemy &&
                                  ((double.IsFinite(model.BuffPercent) && model.BuffPercent > 0) ||
                                   (double.IsFinite(model.TrapPercent) && model.TrapPercent > 0) ||
                                   (double.IsFinite(model.PiercePercent) && model.PiercePercent > 0) ||
                                   model.Name.Contains("Prism", StringComparison.OrdinalIgnoreCase) ||
                                   model.Name.Contains("Pierce", StringComparison.OrdinalIgnoreCase)),
            "Enchant" => (double.IsFinite(model.BaseDamage) && model.BaseDamage > 0) ||
                         (double.IsFinite(model.BuffPercent) && model.BuffPercent > 0),
            _ => false,
        };
    }

    private static bool ValidModifiers(IReadOnlyList<CombatModifier>? modifiers) =>
        modifiers is not null && modifiers.All(m => m is not null && double.IsFinite(m.Percent));

    private static bool ValidPercent(double value) => double.IsFinite(value) && value >= 0;

    /// <summary>
    /// Consults Rust <c>combat.evaluate-aux</c> (<c>TcDrawEvaluator</c>, <c>DiscardSelector</c>,
    /// Reshuffle check, and <c>PetAndCantripArbiter</c>) without mutating input controls.
    /// </summary>
    internal static W101CombatAuxRecommendation? EvaluateAux(
        W101CombatSnapshot snapshot,
        W101CombatPlanningFacts? facts,
        string? plannedCardType = null,
        bool useStarterQuiver = true,
        bool includeStarterSpritePet = false)
    {
        if (facts is null || facts.Hand is not { Count: > 0 })
            return null;

        try
        {
            object? petState = includeStarterSpritePet
                ? new
                {
                    equipped = true,
                    pet_name = "Daisy",
                    current_morale = 100,
                    max_morale = 100,
                    will_cast_talent = new
                    {
                        name = "Sprite",
                        school = "Life",
                        card_type = "HealSelf",
                        base_damage = 0.0,
                        heal_amount = 240.0,
                        buff_percentage = 0.0,
                        cooldown_rounds = 2,
                        morale_cost = 10,
                    },
                    last_cast_round = (object?)null,
                    total_will_casts = 0,
                }
                : null;

            string auxJson = W101TelemetryBridge.EvaluateAuxiliaryTurnJson(
                facts.Player.Model,
                facts.Enemies.Select(e => e.Model).ToArray(),
                facts.Hand.Select(h => h.Model).ToArray(),
                currentRound: Math.Max(1, snapshot.Round ?? 1),
                remainingDeckCount: facts.RemainingDeck?.Count,
                plannedCardType: plannedCardType,
                useStarterQuiver: useStarterQuiver,
                petState: petState);

            if (string.IsNullOrWhiteSpace(auxJson) || auxJson.Contains("\"error\"", StringComparison.Ordinal))
                return null;

            using var doc = JsonDocument.Parse(auxJson);
            var root = doc.RootElement;

            bool hasPet = false;
            string? petSpell = null;
            if (root.TryGetProperty("pet_will_cast", out var petEl) &&
                petEl.ValueKind == JsonValueKind.Object)
            {
                var firstProp = petEl.EnumerateObject().FirstOrDefault();
                if (!string.IsNullOrWhiteSpace(firstProp.Name) &&
                    !string.Equals(firstProp.Name, "Hold", StringComparison.OrdinalIgnoreCase) &&
                    !string.Equals(firstProp.Name, "None", StringComparison.OrdinalIgnoreCase))
                {
                    hasPet = true;
                    if (firstProp.Value.ValueKind == JsonValueKind.Object &&
                        firstProp.Value.TryGetProperty("talent_name", out var tlEl) &&
                        tlEl.ValueKind == JsonValueKind.String)
                    {
                        petSpell = tlEl.GetString();
                    }
                    else
                    {
                        petSpell = firstProp.Name;
                    }
                }
            }

            string? demandReason = null;
            if (root.TryGetProperty("tc_demand", out var demEl) &&
                demEl.ValueKind == JsonValueKind.Object &&
                demEl.TryGetProperty("reason", out var reasonEl))
            {
                demandReason = reasonEl.ValueKind switch
                {
                    JsonValueKind.String => reasonEl.GetString(),
                    JsonValueKind.Object => reasonEl.EnumerateObject().FirstOrDefault().Name,
                    _ => null,
                };
            }

            string? recTcName = null;
            if (root.TryGetProperty("recommended_tc", out var tcEl) &&
                tcEl.ValueKind == JsonValueKind.Object &&
                tcEl.TryGetProperty("name", out var tcNameEl))
            {
                recTcName = tcNameEl.GetString();
            }

            string? discardSubject = null;
            if (root.TryGetProperty("discard_slot_for_tc", out var discEl) &&
                discEl.ValueKind == JsonValueKind.Number &&
                discEl.TryGetInt32(out int discIdx))
            {
                var matched = facts.Hand.FirstOrDefault(h => h.Model.HandIndex == discIdx)
                    ?? (discIdx >= 0 && discIdx < facts.Hand.Count ? facts.Hand[discIdx] : null);
                discardSubject = matched?.SubjectId;
            }

            bool reshuffleNeeded = root.TryGetProperty("reshuffle_needed", out var rEl) && rEl.ValueKind == JsonValueKind.True;
            bool hasReshuffleTc = root.TryGetProperty("has_reshuffle_tc", out var rtEl) && rtEl.ValueKind == JsonValueKind.True;

            return new W101CombatAuxRecommendation(
                HasPetWillCast: hasPet,
                PetWillCastSpellName: petSpell,
                TcDemandReason: demandReason,
                RecommendedTcName: recTcName,
                DiscardForTcSubjectId: discardSubject,
                ReshuffleNeeded: reshuffleNeeded,
                HasReshuffleTc: hasReshuffleTc);
        }
        catch
        {
            return null;
        }
    }
}
