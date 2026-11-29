namespace ProjectMaelstrom.Utilities;

/// <summary>First solo policy for a paired planning hand. Uses reviewed spell effects and
/// verified semantic controls. Neither metadata nor proposed damage grants input authority.</summary>
internal static class W101LiveBattlePlanning
{
    private const uint FireSchool = 2343174;
    private const uint FireDragon = 921541606;
    private const uint Scald = 73862227;
    private const uint RainOfFire = 1078540257;
    private const uint Fireblade = 603748810, WildBlade = 1143725836, Satyr = 84793363, LifeSchool = 2330892;
    private const int Damage = 1, DamageOverTime = 76, EnemyTeam = 4, EnemyTeamAllAtOnce = 5;
    private const int Heal = 3, DamageCharm = 28, SelectFriendly = 9;

    internal static W101CombatTurnPlan? Plan(W101CombatSnapshot snapshot, W101CombatUiContext context,
        bool allowTargetedSelf = false, bool fireCharmOutstanding = false, bool allowPassAfterDiscard = false,
        bool allowTargetedEnemy = false)
    {
        if (snapshot is not { Phase: W101CombatPhase.Planning, Round: > 0, CleanupConfirmed: true, PlayerSubjectId: { } wizard,
                SelectedCardSubjectId: null, Controls.Length: > 0 and <= 32 } ||
            context is not { SchemaVersion: 1, PlanningVisible: true, HandVisible: true, Controls.Length: > 0 and <= 64,
                DuelCandidates: { Status: "matched", Phase: "planning", Round: > 0, DuelId: { } encounter } duel,
                FieldCandidates: { } fields } || snapshot.EncounterId != encounter || snapshot.Round != duel.Round ||
            snapshot.Controls.Any(control => control is null || string.IsNullOrWhiteSpace(control.SubjectId)) ||
            context.Controls.Any(control => control is null) || !W101CombatRuntime.ValidCandidates(context))
            return null;

        var controls = snapshot.Controls.ToLookup(control => control.SubjectId, StringComparer.Ordinal);
        if (controls.Any(group => group.Count() != 1) ||
            snapshot.Controls.Where(control => control.Role == W101CombatControlRole.Self).ToArray() is not
                [{ Alive: true } self] || self.SubjectId != wizard ||
            fields.Participants.Length != duel.ParticipantOwnerIds.Length ||
            fields.Participants.Where(participant => participant.IsPlayer).ToArray() is not
                [{ Health: > 0, HealthHidden: false } player] || player.OwnerId != wizard ||
            fields.Participants.Any(participant => participant.OwnerId != wizard &&
                (participant.TeamId == player.TeamId || participant.HealthHidden || participant.Health is null)))
            return null;

        var livingEnemies = fields.Participants.Where(participant => participant.OwnerId != wizard && participant.Health > 0).ToArray();
        var enemies = livingEnemies.Select(participant => participant.Health!.Value).ToArray();
        if (enemies.Length == 0 || !W101CombatSelectionPrompt.CanChoose(context) || fields.Cards.Any(card => card.SpellId == 0) ||
            fields.Cards.Select(card => card.SpellId).Distinct().Count() != fields.Cards.Length)
            return null;

        var cards = fields.Cards.ToDictionary(card => FormattableString.Invariant($"spell:{card.SpellId}"), StringComparer.Ordinal);
        var available = snapshot.Controls.Where(control => control.Role == W101CombatControlRole.Card).ToArray();
        if (available.Any(control => !cards.ContainsKey(control.SubjectId))) return null;

        var reviewed = available.Select(control => (Control: control, Card: cards[control.SubjectId]))
            .Select(entry => (entry.Control, entry.Card, Impact: ReviewedImpact(entry.Card)))
            .Where(entry => entry.Impact.HasValue)
            .Select(entry => (entry.Control, entry.Card, Impact: entry.Impact.GetValueOrDefault())).ToArray();
        if (reviewed.Any(entry => entry.Control.Enabled != entry.Card.CastableCandidate)) return null;

        if (allowTargetedSelf && player.Health <= player.MaxHealth * .62 &&
            TargetedCard(Satyr, IsSatyr) is { } heal)
            return new(snapshot.Id, W101CombatPlanKind.Card, heal.SubjectId, wizard);
        var soleEnemy = allowTargetedEnemy && livingEnemies is [var only] && controls[only.OwnerId].SingleOrDefault() is
            { Alive: true, Role: W101CombatControlRole.Enemy } ? only.OwnerId : null;
        var aimed = soleEnemy is null ? null : TargetedCard(84605331, IsPowerLink);

        // Compare only observed base amounts against known health, without predicting buffs,
        // resistance, criticals or that damage over time will have time to finish.
        var attack = reviewed.Where(entry => entry.Control.Enabled)
            .OrderByDescending(entry => enemies.Count(health => entry.Impact.Direct >= health))
            .ThenByDescending(entry => enemies.Sum(health => Math.Min(health, entry.Impact.Direct + entry.Impact.Delayed)))
            .ThenByDescending(entry => entry.Impact.Direct)
            .ThenByDescending(entry => entry.Card.Accuracy)
            .ThenBy(entry => entry.Card.SpellId)
            .FirstOrDefault();
        var atPipCapacity = AtPipCapacity(player);
        if (allowTargetedSelf && !atPipCapacity && !fireCharmOutstanding && (reviewed.Length > 0 || aimed is not null) &&
            player.Health > player.MaxHealth * .5 && (attack.Control is null || enemies.Any(health => health > attack.Impact.Direct)) &&
            (TargetedCard(WildBlade, IsWildBlade) ?? TargetedCard(Fireblade, IsFireblade)) is { } charm)
            return new(snapshot.Id, W101CombatPlanKind.Card, charm.SubjectId, wizard);
        if (attack.Control is not null) return new(snapshot.Id, W101CombatPlanKind.Card, attack.Control.SubjectId);
        if (aimed is not null) return new(snapshot.Id, W101CombatPlanKind.Card, aimed.SubjectId, soleEnemy);

        // At capacity, a supported discard opens a draw slot before passing.
        if (atPipCapacity && !allowPassAfterDiscard && available.Any(control => control.Enabled &&
            CanCycle(cards[control.SubjectId], fields.Cards, atPipCapacity: true))) return null;
        return (reviewed.Length > 0 || allowPassAfterDiscard) &&
            snapshot.Controls.Where(control => control.Role == W101CombatControlRole.Pass).ToArray() is [{ Enabled: true } pass]
            ? new(snapshot.Id, W101CombatPlanKind.Pass, pass.SubjectId) : null;

        W101CombatControl? TargetedCard(uint template, Func<W101CombatCardCandidate, bool> verify) => available
            .Where(control => control.Enabled && cards[control.SubjectId] is { CastableCandidate: true } candidate &&
                candidate.TemplateId == template && verify(candidate))
            .OrderBy(control => cards[control.SubjectId].SpellId).FirstOrDefault();
    }

    internal static bool AtPipCapacity(W101CombatParticipantCandidate player) =>
        player is { SchoolPipsKnown: true, Pips: { } pips } &&
        pips.Where(pip => pip.Key != "shadow").Sum(pip => pip.Value) == 7;

    internal static bool IsFireCharm(W101CombatCardCandidate card) => IsFireblade(card) || IsWildBlade(card);

    internal static bool IsFireblade(W101CombatCardCandidate card) => card is
    {
        TemplateId: Fireblade, TemplateName: "Fireblade", SpellType: "Charm", SchoolId: FireSchool,
        Treasure: false, EnchantmentId: 0, Accuracy: > 0,
        Effects: [{ EffectType: DamageCharm, Target: SelectFriendly, Parameter: 35, Rounds: 0, SchoolId: FireSchool,
            Disposition: 0, ParameterPerRound: 0, Cloaked: false }]
    };

    private static bool IsWildBlade(W101CombatCardCandidate card) => card is
    {
        TemplateId: WildBlade, TemplateName: "Wild Blade", SpellType: "Charm", SchoolId: LifeSchool,
        Treasure: false, EnchantmentId: 0, Accuracy: 100, Effects: { Length: 2 }
    } && card.Effects.Where(effect => effect is
    {
        EffectType: DamageCharm, Target: SelectFriendly, Parameter: 45, Rounds: 0, Disposition: 0,
        ParameterPerRound: 0, Cloaked: false
    }).Select(effect => effect.SchoolId).ToHashSet().SetEquals([FireSchool, LifeSchool]);

    private static bool IsSatyr(W101CombatCardCandidate card) => card is
    {
        TemplateId: Satyr, TemplateName: "Satyr", SpellType: "Heal", SchoolId: LifeSchool,
        Treasure: false, EnchantmentId: 0, Accuracy: > 0,
        Effects: [{ EffectType: Heal, Target: SelectFriendly, Parameter: 860, Rounds: 0, SchoolId: LifeSchool,
            Disposition: 0, ParameterPerRound: 0, Cloaked: false }]
    };

    internal static bool IsPowerLink(W101CombatCardCandidate card) => card is
    {
        TemplateId: 84605331, TemplateName: "Power Link", SpellType: "Damage", SchoolId: FireSchool,
        Treasure: false, EnchantmentId: 0, Accuracy: > 0,
        Effects:
        [
            { EffectType: Damage, Target: 8, Parameter: 55, Rounds: 0, SchoolId: FireSchool, Disposition: 0, ParameterPerRound: 0, Cloaked: false },
            { EffectType: DamageOverTime, Target: 8, Parameter: 345, Rounds: 3, SchoolId: FireSchool, Disposition: 0, ParameterPerRound: 0, Cloaked: false },
            { EffectType: Heal, Target: 11, Parameter: 40, Rounds: 0, SchoolId: LifeSchool, Disposition: 0, ParameterPerRound: 0, Cloaked: false },
            { EffectType: 77, Target: 11, Parameter: 240, Rounds: 3, SchoolId: LifeSchool, Disposition: 0, ParameterPerRound: 0, Cloaked: false }
        ]
    };

    // These exact unenchanted wand hits occupied unchanged slots across the
    // recorded drought. Preserve healing, charms and any unfamiliar card.
    internal static bool LowImpactWand(W101CombatCardCandidate card) => card is
    {
        TemplateId: 322641447 or 1177639027,
        TemplateName: "Wand-Fire-T8-Blade-006" or "Wand-Shadow-T8-Blade-140",
        SpellType: "Damage", Treasure: false, EnchantmentId: 0,
        Effects: [{ EffectType: Damage, Target: 8, Parameter: 140, Rounds: 0, Disposition: 0, ParameterPerRound: 0, Cloaked: false }]
    };

    internal static bool CanCycle(W101CombatCardCandidate card, IReadOnlyList<W101CombatCardCandidate> hand,
        bool atPipCapacity = false)
    {
        if (LowImpactWand(card)) return true;
        if (card is { TemplateId: 1596035799, TemplateName: "Primordial", SpellType: "Enchantment", SchoolId: 78483,
                Treasure: false, EnchantmentId: 0,
                Effects: [{ EffectType: 53, Target: 1, Parameter: 100, Rounds: 0, SchoolId: 80289, Disposition: 0,
                    ParameterPerRound: 0, Cloaked: false }] })
            return hand.Count(candidate => candidate.TemplateId == card.TemplateId) > 1 || !hand.Any(IsSatyr);
        if (card is { TemplateId: 966810308, TemplateName: "Sharpened Blade", SpellType: "Enchantment", SchoolId: 78483,
                Treasure: false, EnchantmentId: 0,
                Effects: [{ EffectType: 60, Target: 1, Parameter: 10, Rounds: 0, Disposition: 1,
                    SchoolId: 80289, ParameterPerRound: 0, Cloaked: false }] })
            return !hand.Any(IsFireCharm) || hand.Count(candidate => candidate.TemplateId == card.TemplateId) > 1;
        return card is { TemplateId: 235884281, TemplateName: "Empowerment", SpellType: "Aura", SchoolId: 2625203,
                Treasure: false, EnchantmentId: 0,
                Effects: [{ EffectType: 46, Target: 11, Parameter: 1, Rounds: 4, SchoolId: 80289, Disposition: 0,
                    ParameterPerRound: 0, Cloaked: false }] } &&
            (atPipCapacity || hand.Count(candidate => candidate.TemplateId == card.TemplateId) > 1);
    }

    // With a partially decoded hand, a second ordinary copy is positive evidence.
    // An unseen slot cannot establish that a heal or enchantment target is absent.
    internal static W101CombatCardCandidate? DuplicateUtility(W101CombatUiContext hand, string wizard,
        Func<uint, bool>? placed = null)
    {
        if (hand is not { PlanningVisible: true, HandVisible: true, Controls.Length: > 0 and <= 64,
                DuelCandidates: { Status: "matched", Phase: "planning", Round: > 0 },
                FieldCandidates: { Cards.Length: >= 2, Participants.Length: >= 2 } fields } ||
            hand.Controls.Any(c => c is null) || !W101CombatRuntime.ValidCandidates(hand) ||
            !W101CombatSelectionPrompt.CanChoose(hand) || fields.Rejected.Any(r => r.Kind != "card") ||
            !W101BattleRescue.OwnsSoloHand(hand, wizard) ||
            fields.Cards.Any(c => c.SpellId == 0) || fields.Cards.Select(c => c.SpellId).Distinct().Count() != fields.Cards.Length)
            return null;
        var self = fields.Participants.Single(p => p.IsPlayer);
        if (self.Health <= self.MaxHealth * .45 || !fields.Participants.Any(p => p.TeamId != self.TeamId && p.Health > 0))
            return null;

        var eligible = fields.Cards.Where(c => c is { Treasure: false, EnchantmentId: 0, CheckedCandidate: false,
                CastableCandidate: true, GrayedCandidate: false, SpellType: "Enchantment" or "Aura" } &&
            hand.Controls.Any(control => control.Index == c.ControlIndex && control.Visible == true && control.Enabled == true) &&
            (placed?.Invoke(c.SpellId) ?? true) && CanCycle(c, fields.Cards)).ToArray();
        return eligible.Where(c => eligible.Any(other => other.SpellId != c.SpellId &&
                other.TemplateId == c.TemplateId && other.Effects.SequenceEqual(c.Effects)))
            .OrderBy(c => c.SpellId).FirstOrDefault();
    }

    private static (int Direct, int Delayed)? ReviewedImpact(W101CombatCardCandidate card) => card switch
    {
        { TemplateId: FireDragon, TemplateName: "Fire Dragon", SpellType: "Damage", SchoolId: FireSchool,
            Treasure: false, EnchantmentId: 0, Accuracy: > 0, Effects:
            [
                { EffectType: Damage, Parameter: 540, Target: EnemyTeamAllAtOnce, Rounds: 0,
                    SchoolId: FireSchool, Disposition: 0, ParameterPerRound: 0, Cloaked: false } hit,
                { EffectType: DamageOverTime, Parameter: 435, Target: EnemyTeamAllAtOnce, Rounds: 3,
                    SchoolId: FireSchool, Disposition: 0, ParameterPerRound: 0, Cloaked: false } dot
            ] } => (hit.Parameter, dot.Parameter),
        { TemplateId: Scald, TemplateName: "Scald", SpellType: "AOE", SchoolId: FireSchool,
            Treasure: false, EnchantmentId: 0, Accuracy: > 0, Effects:
            [
                { EffectType: DamageOverTime, Parameter: 525, Target: EnemyTeam, Rounds: 3,
                    SchoolId: FireSchool, Disposition: 0, ParameterPerRound: 0, Cloaked: false } dot
            ] } => (0, dot.Parameter),
        { TemplateId: RainOfFire, TemplateName: "Rain of Fire - T02 - A", SchoolId: FireSchool,
            Treasure: false, EnchantmentId: 0, Accuracy: > 0, Effects:
            [
                { EffectType: Damage, Parameter: 130, Target: EnemyTeamAllAtOnce, Rounds: 3,
                    SchoolId: FireSchool, Disposition: 0, ParameterPerRound: 0, Cloaked: false } hit,
                { EffectType: DamageOverTime, Parameter: 825, Target: EnemyTeamAllAtOnce, Rounds: 3,
                    SchoolId: FireSchool, Disposition: 0, ParameterPerRound: 0, Cloaked: false } dot
            ] } => (hit.Parameter, dot.Parameter),
        _ => null
    };
}
