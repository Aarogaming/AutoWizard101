namespace ProjectMaelstrom.Utilities;

internal sealed record W101CombatPlanningParticipant(string SubjectId, CombatantState Model);
internal sealed record W101CombatPlanningCard(string SubjectId, CombatCardState Model, W101CombatControlRole TargetRole);

/// <summary>Explicit, complete facts supplied by a trusted replay or observation binding for one
/// snapshot. An empty modifier list means confirmed absent; null means unknown. This contract
/// cannot be populated from source-layout candidates or snapshot planner JSON by the adapter.</summary>
internal sealed record W101CombatPlanningFacts(string SnapshotId, W101CombatPlanningParticipant Player,
    IReadOnlyList<W101CombatPlanningParticipant> Enemies, IReadOnlyList<W101CombatPlanningCard> Hand);

/// <summary>Translates a supported evaluator decision to semantic controls without input or game access.
/// The initial scope is ordinary, aimed, same-school direct attacks and targeted self heals.</summary>
internal static class W101CombatPlanning
{
    internal static W101CombatTurnPlan? Plan(W101CombatSnapshot snapshot, W101CombatPlanningFacts? facts)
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
            if (controls[card.SubjectId].Enabled && SupportedCard(card, player))
                playable.Add(card);
        }
        if (playable.Count == 0)
            return null;

        // The evaluator prefers the first viable lethal. Use stable identities so a
        // differently ordered read does not invalidate an otherwise unchanged plan.
        var decision = W101TelemetryBridge.PlanTurnFromState(player,
            facts.Enemies.OrderBy(enemy => enemy.SubjectId, StringComparer.Ordinal).Select(enemy => enemy.Model).ToArray(),
            playable.OrderBy(card => card.SubjectId, StringComparer.Ordinal).Select(card => card.Model).ToArray());
        if (decision.PrimaryCard is null || decision.SecondaryEnchantCard is not null || !double.IsFinite(decision.ExpectedDamage))
            return null;

        var selected = playable.SingleOrDefault(card => card.Model == decision.PrimaryCard);
        if (selected is null)
            return null;

        string? target = null;
        if (decision.ActionType == "LethalStrike" && selected.TargetRole == W101CombatControlRole.Enemy)
            enemySlots.TryGetValue(decision.TargetSlot, out target);
        else if (decision.ActionType == "EmergencyHeal" && selected.TargetRole == W101CombatControlRole.Self &&
            decision.TargetSlot == player.BattleSlot)
            target = facts.Player.SubjectId;
        return target is null ? null : new(snapshot.Id, W101CombatPlanKind.Card, selected.SubjectId, target);
    }

    private static bool SupportedParticipant(W101CombatPlanningParticipant participant, bool self)
    {
        if (participant?.Model is not { } model || model.IsClient != self || model.IsBoss ||
            string.IsNullOrWhiteSpace(model.Name) || string.IsNullOrWhiteSpace(model.School) ||
            model.CurrentHp <= 0 || model.MaxHp < model.CurrentHp || model.NormalPips is < 0 or > 7 ||
            model.PowerPips is < 0 or > 7 || model.NormalPips + model.PowerPips > 7 ||
            model.SchoolPips != 0 || model.ShadowPips is < 0 or > 2 ||
            !ValidPercent(model.GearDamageBonus) || !ValidPercent(model.ResistPercent) ||
            !ValidPercent(model.PiercePercent) || model.FlatDamageBonus != 0 || model.FlatResist != 0 ||
            model.ActiveBlades is not { Count: 0 } || model.ActiveShields is not { Count: 0 } ||
            model.ActiveTraps is not { Count: 0 } || model.ActiveWeaknesses is not { Count: 0 })
            return false;
        return self ? model.BattleSlot is >= 4 and <= 7 : model.BattleSlot is >= 0 and <= 3;
    }

    private static bool SupportedCard(W101CombatPlanningCard card, CombatantState player)
    {
        var model = card.Model;
        return model.IsCastable && !model.IsAoe && !model.IsDpp && model.DoTDamage == 0 && model.DoTRounds == 0 &&
            model.SchoolPipCost == 0 && model.ShadowPipCost == 0 && model.PipCost is >= 0 and <= 14 &&
            ValidPercent(model.PiercePercent) && !string.IsNullOrWhiteSpace(model.Name) && model.School == player.School &&
            (model.SpellType == "Attack" && card.TargetRole == W101CombatControlRole.Enemy &&
                double.IsFinite(model.BaseDamage) && model.BaseDamage > 0 && model.HealAmount == 0 ||
             model.SpellType == "Heal" && card.TargetRole == W101CombatControlRole.Self &&
                double.IsFinite(model.HealAmount) && model.HealAmount > 0 && model.BaseDamage == 0);
    }

    private static bool ValidPercent(double value) => double.IsFinite(value) && value >= 0;
}
