namespace ProjectMaelstrom.Utilities;

/// <summary>
/// Softcoded context options carried into live combat fact translation from
/// <see cref="W101ProgressionSessionState"/> and <see cref="ProjectMaelstrom.Data.DataBorrow"/>.
/// </summary>
internal sealed record W101LiveCombatOptions(
    string? CombatKnowledgePackJson = null,
    bool UseDefaultW101Pack = true,
    IReadOnlyList<CombatCardState>? ActiveDeckCards = null,
    IReadOnlyList<string>? SpentCardNames = null,
    double GearDamageBonus = 0.0,
    double ResistPercent = 0.0,
    double PiercePercent = 0.0,
    double CriticalRating = 0.0,
    IReadOnlyDictionary<string, IReadOnlyList<CombatModifier>>? ActiveBladesByOwner = null,
    IReadOnlyDictionary<string, IReadOnlyList<CombatModifier>>? ActiveTrapsByOwner = null,
    IReadOnlyDictionary<string, IReadOnlyList<CombatModifier>>? ActiveShieldsByOwner = null,
    IReadOnlyDictionary<string, IReadOnlyList<CombatModifier>>? ActiveWeaknessesByOwner = null,
    IReadOnlyDictionary<string, string>? ParticipantNamesByOwner = null,
    IReadOnlyList<MaelstromHandSlotObservation>? VisionHandSlots = null,
    bool AllowDiscard = false,
    bool AllowTargetedSelf = true,
    bool AllowTargetedEnemy = true);

/// <summary>
/// General, school-agnostic live combat fact translator (<c>W101CombatUiContext</c> -&gt;
/// <see cref="W101CombatPlanningFacts"/> -&gt; <see cref="W101CombatPlanning"/>).
/// Replaces the 6-card Fire-only ceiling by mapping reviewed <c>W101CombatCardCandidate.Effects</c>,
/// Wizard101 school hashes, 7-school Archmastery pip breakdowns, active buffs/wards/prisms,
/// remaining deck draw-pile deduction, vision hand corroboration, and softcoded
/// <c>CombatKnowledgePack</c> rules for any wizard from Level 1 through Level 170+.
/// </summary>
internal static class W101LiveCombatFactAdapter
{
    // Wizard101 canonical school string-hash IDs (verified in W101WizardFacts.cs & W101LiveBattlePlanning.cs)
    internal const uint FireSchool = 2343174;
    internal const uint IceSchool = 72777;
    internal const uint StormSchool = 83375795;
    internal const uint MythSchool = 2448141;
    internal const uint LifeSchool = 2330892;
    internal const uint DeathSchool = 78318724;
    internal const uint BalanceSchool = 1027491821;
    internal const uint SunSchool = 78483;
    internal const uint StarSchool = 2625203;
    internal const uint MoonSchool = 2403477;
    internal const uint ShadowSchool = 1429009184;
    internal const uint UniversalSchool = 80289;

    // SpellEffect EffectType constants
    private const int EffectDamage = 1;
    private const int EffectDrain = 2;
    private const int EffectHeal = 3;
    private const int EffectCharm = 28;
    private const int EffectModifyIncomingDamage = 23;
    private const int EffectTrap = 30;
    private const int EffectPrism = 31;
    private const int EffectDamageEnchant = 53;
    private const int EffectBuffEnchant = 60;
    private const int EffectDamageOverTime = 76;

    // SpellEffect Target constants
    private const int TargetEnchantCard = 1;
    private const int TargetEnemyTeam = 4;
    private const int TargetEnemyTeamAllAtOnce = 5;
    private const int TargetSingleEnemy = 8;
    private const int TargetSelectFriendly = 9;
    private const int TargetSelf = 11;

    internal static string MapSchoolId(uint schoolId, string fallback = "Balance") => schoolId switch
    {
        FireSchool => "Fire",
        IceSchool => "Ice",
        StormSchool => "Storm",
        MythSchool => "Myth",
        LifeSchool => "Life",
        DeathSchool => "Death",
        BalanceSchool => "Balance",
        SunSchool => "Sun",
        StarSchool => "Star",
        MoonSchool => "Moon",
        ShadowSchool => "Shadow",
        _ => fallback,
    };

    internal static W101CombatTurnPlan? Plan(
        W101CombatSnapshot snapshot,
        W101CombatUiContext context,
        string wizardOwnerId,
        W101LiveCombatOptions? options = null)
    {
        options ??= new W101LiveCombatOptions();
        if (!TryBuildFacts(snapshot, context, wizardOwnerId, options, out var facts) || facts is null)
            return null;

        // BindPlanning marks Self/Enemy controls Enabled=false during the Planning phase because
        // live targeting happens in the follow-up ReadTargetingAsync step after card selection.
        var planningSnapshot = snapshot with
        {
            Controls = snapshot.Controls.Select(c => c switch
            {
                { Role: W101CombatControlRole.Self, Alive: true } when options.AllowTargetedSelf => c with { Enabled = true },
                { Role: W101CombatControlRole.Enemy, Alive: true } when options.AllowTargetedEnemy => c with { Enabled = true },
                _ => c,
            }).ToArray(),
        };

        return W101CombatPlanning.Plan(planningSnapshot, facts, allowDiscard: options.AllowDiscard);
    }

    internal static bool TryBuildFacts(
        W101CombatSnapshot snapshot,
        W101CombatUiContext context,
        string wizardOwnerId,
        W101LiveCombatOptions? options,
        out W101CombatPlanningFacts? facts)
    {
        facts = null;
        options ??= new W101LiveCombatOptions();

        if (snapshot is not
            {
                Phase: W101CombatPhase.Planning,
                Round: > 0,
                CleanupConfirmed: true,
                PlayerSubjectId: { } playerSubj,
                SelectedCardSubjectId: null,
                Controls.Length: > 0 and <= 32,
            } ||
            playerSubj != wizardOwnerId ||
            context is not
            {
                SchemaVersion: 1,
                PlanningVisible: true,
                HandVisible: true,
                DuelCandidates: { Status: "matched", Phase: "planning", Round: > 0, DuelId: { } duelId } duel,
                FieldCandidates: { } fields,
            } ||
            snapshot.EncounterId != duelId ||
            snapshot.Round != duel.Round ||
            !W101CombatRuntime.ValidCandidates(context) || !W101CombatSelectionPrompt.CanChoose(context) ||
            fields.Rejected.Length > 0)
        {
            return false;
        }

        if (fields.Participants.Where(p => p.IsPlayer && p.OwnerId == wizardOwnerId).ToArray() is not
            [{ Health: > 0, MaxHealth: > 0, HealthHidden: false } selfCand])
        {
            return false;
        }

        var livingEnemyCands = fields.Participants
            .Where(p => p.OwnerId != wizardOwnerId && p.TeamId != selfCand.TeamId && p.Health is > 0 && !p.HealthHidden)
            .OrderBy(p => p.ControlIndex)
            .ToArray();
        if (livingEnemyCands.Length is 0 or > 4)
            return false;

        string playerSchool = MapSchoolId(selfCand.SchoolId, "Fire");
        var playerParticipant = new W101CombatPlanningParticipant(
            wizardOwnerId,
            BuildParticipantModel(selfCand, battleSlot: 4, isClient: true, playerSchool, options));

        var enemies = new List<W101CombatPlanningParticipant>(livingEnemyCands.Length);
        for (int i = 0; i < livingEnemyCands.Length; i++)
        {
            var eCand = livingEnemyCands[i];
            string eSchool = MapSchoolId(eCand.SchoolId, "Balance");
            enemies.Add(new W101CombatPlanningParticipant(
                eCand.OwnerId,
                BuildParticipantModel(eCand, battleSlot: i, isClient: false, eSchool, options)));
        }

        var cardBySubject = fields.Cards.ToDictionary(
            c => FormattableString.Invariant($"spell:{c.SpellId}"),
            StringComparer.Ordinal);
        var snapshotCardControls = snapshot.Controls.Where(c => c.Role == W101CombatControlRole.Card).ToArray();
        if (snapshotCardControls.Length == 0 || snapshotCardControls.Length != fields.Cards.Length)
            return false;

        var rawHand = new List<(string SubjectId, CombatCardState Model, W101CombatControlRole TargetRole)>(snapshotCardControls.Length);
        for (int slotIdx = 0; slotIdx < snapshotCardControls.Length; slotIdx++)
        {
            var ctrl = snapshotCardControls[slotIdx];
            if (!cardBySubject.TryGetValue(ctrl.SubjectId, out var cand))
                return false;
            var mapped = MapCandidateCard(cand, slotIdx, playerSchool, ctrl.Enabled);
            if (mapped is null)
                return false;
            rawHand.Add((ctrl.SubjectId, mapped.Value.Model, mapped.Value.TargetRole));
        }

        // Optional Rust combat_hand_vision slot corroboration
        if (options.VisionHandSlots is { Count: > 0 } visionSlots)
        {
            var models = rawHand.Select(h => h.Model).ToArray();
            var corroborated = W101TelemetryBridge.CorroborateHandWithVision(models, visionSlots)
                .ToDictionary(m => m.HandIndex);
            for (int i = 0; i < rawHand.Count; i++)
            {
                if (corroborated.TryGetValue(rawHand[i].Model.HandIndex, out var updatedModel))
                    rawHand[i] = (rawHand[i].SubjectId, updatedModel, rawHand[i].TargetRole);
                else
                    rawHand[i] = (rawHand[i].SubjectId, rawHand[i].Model with { IsCastable = false }, rawHand[i].TargetRole);
            }
        }

        var planningHand = rawHand
            .Select(h => new W101CombatPlanningCard(h.SubjectId, h.Model, h.TargetRole))
            .ToArray();

        // Compute RemainingDeck by deducting current hand + verified spent cards from ActiveDeckCards
        IReadOnlyList<CombatCardState>? remainingDeck = ComputeRemainingDeck(
            options.ActiveDeckCards,
            rawHand.Select(h => h.Model.Name),
            options.SpentCardNames);

        facts = new W101CombatPlanningFacts(
            SnapshotId: snapshot.Id,
            Player: playerParticipant,
            Enemies: enemies,
            Hand: planningHand,
            RemainingDeck: remainingDeck,
            KnowledgePackJson: options.CombatKnowledgePackJson,
            UseDefaultW101Pack: options.UseDefaultW101Pack);
        return true;
    }

    internal static (CombatCardState Model, W101CombatControlRole TargetRole)? MapCandidateCard(
        W101CombatCardCandidate cand,
        int handIndex,
        string wizardSchool,
        bool controlEnabled)
    {
        if (cand.SpellId == 0 || string.IsNullOrWhiteSpace(cand.TemplateName))
            return null;

        string cardSchool = cand.SchoolId == UniversalSchool
            ? wizardSchool
            : MapSchoolId(cand.SchoolId, wizardSchool);
        string displayName = cand.Treasure && !cand.TemplateName.StartsWith("TC:", StringComparison.OrdinalIgnoreCase)
            ? $"TC:{cand.TemplateName}"
            : cand.TemplateName;
        bool castable = controlEnabled && cand.CastableCandidate && !cand.GrayedCandidate;
        double accuracy = Math.Clamp(cand.Accuracy > 0 ? cand.Accuracy : 100, 1, 100);

        double directDamage = 0;
        double dotDamage = 0;
        int dotRounds = 0;
        double healAmount = 0;
        double buffPercent = 0;
        double trapPercent = 0;
        bool isAoe = string.Equals(cand.SpellType, "AOE", StringComparison.OrdinalIgnoreCase);
        bool targetsEnemy = false;
        bool targetsSelf = false;
        bool isEnchant = string.Equals(cand.SpellType, "Enchantment", StringComparison.OrdinalIgnoreCase);

        foreach (var eff in cand.Effects)
        {
            if (eff.Target is TargetEnemyTeam or TargetEnemyTeamAllAtOnce)
            {
                isAoe = true;
                targetsEnemy = true;
            }
            else if (eff.Target == TargetSingleEnemy)
            {
                targetsEnemy = true;
            }
            else if (eff.Target is TargetSelectFriendly or TargetSelf)
            {
                targetsSelf = true;
            }
            else if (eff.Target == TargetEnchantCard)
            {
                isEnchant = true;
            }

            switch (eff.EffectType)
            {
                case EffectDamage or EffectDrain:
                    directDamage += Math.Max(0, eff.Parameter);
                    break;
                case EffectDamageOverTime:
                    dotDamage += Math.Max(0, eff.Parameter);
                    dotRounds = Math.Max(dotRounds, eff.Rounds > 0 ? eff.Rounds : 3);
                    break;
                // HealAmount is usable this turn. Later ticks have separate timing in the round resolver.
                case EffectHeal when eff is { Target: TargetSelf or TargetSelectFriendly, Rounds: 0,
                        ParameterPerRound: 0, Cloaked: false }:
                    healAmount += Math.Max(0, eff.Parameter);
                    break;
                case EffectCharm:
                    if (eff.Parameter > 0)
                        buffPercent = Math.Max(buffPercent, eff.Parameter);
                    break;
                case EffectTrap:
                    trapPercent = Math.Max(trapPercent, Math.Abs(eff.Parameter));
                    targetsEnemy = true;
                    break;
                case EffectPrism:
                    targetsEnemy = true;
                    break;
                case EffectDamageEnchant:
                    isEnchant = true;
                    directDamage = Math.Max(directDamage, Math.Max(0, eff.Parameter));
                    break;
                case EffectBuffEnchant:
                    isEnchant = true;
                    buffPercent = Math.Max(buffPercent, Math.Max(0, eff.Parameter));
                    break;
            }
        }

        string spellType;
        W101CombatControlRole targetRole;

        if (isEnchant)
        {
            spellType = "Enchant";
            targetRole = W101CombatControlRole.Card;
        }
        else if (cand.TemplateName.Contains("Prism", StringComparison.OrdinalIgnoreCase))
        {
            spellType = "Trap";
            targetRole = W101CombatControlRole.Enemy;
        }
        else if (directDamage > 0 || dotDamage > 0 ||
                 cand.SpellType is "Damage" or "AOE" or "Drain" or "StealHealth")
        {
            spellType = "Attack";
            targetRole = W101CombatControlRole.Enemy;
            healAmount = 0; // Attack+heal hybrids (e.g. Power Link / Drains) score via Attack + softcoded drain_ratio
            if (directDamage <= 0 && dotDamage <= 0)
                directDamage = 65; // Conservative fallback for unrecognized effect encodings
        }
        else if (healAmount > 0)
        {
            spellType = "Heal";
            targetRole = W101CombatControlRole.Self;
        }
        else if (string.Equals(cand.SpellType, "Ward", StringComparison.OrdinalIgnoreCase) && targetsSelf && !targetsEnemy)
        {
            // The planner has a single, school-independent shield value. Only a universal
            // reduction can populate it without knowing which school will attack next.
            if (cand.Effects is not [{ EffectType: EffectModifyIncomingDamage, SchoolId: UniversalSchool,
                Target: TargetSelectFriendly or TargetSelf, Parameter: >= -100 and < 0,
                Rounds: 0, ParameterPerRound: 0, Cloaked: false } ward]) return null;
            spellType = "Shield";
            targetRole = W101CombatControlRole.Self;
            buffPercent = -ward.Parameter;
        }
        else if (trapPercent > 0 || (targetsEnemy && cand.SpellType is "Ward" or "Trap" or "Jinx"))
        {
            spellType = "Trap";
            targetRole = W101CombatControlRole.Enemy;
            if (trapPercent <= 0) trapPercent = 30;
            buffPercent = Math.Max(buffPercent, trapPercent);
        }
        else if (buffPercent > 0 || cand.SpellType is "Charm" or "Aura" or "Global")
        {
            spellType = "Blade";
            targetRole = W101CombatControlRole.Self;
            if (buffPercent <= 0) buffPercent = 25;
        }
        else
        {
            return null;
        }

        var model = new CombatCardState(
            Name: displayName,
            School: cardSchool,
            SpellType: spellType,
            PipCost: 0, // Castability is already verified from live UI control + CastableCandidate
            BaseDamage: directDamage,
            HealAmount: healAmount,
            BuffPercent: buffPercent,
            IsAoe: isAoe,
            IsEnchanted: cand.EnchantmentId != 0,
            IsCastable: castable,
            HandIndex: handIndex,
            DoTDamage: dotDamage,
            DoTRounds: dotRounds,
            TrapPercent: trapPercent,
            Accuracy: accuracy);

        return (model, targetRole);
    }

    private static CombatantState BuildParticipantModel(
        W101CombatParticipantCandidate cand,
        int battleSlot,
        bool isClient,
        string school,
        W101LiveCombatOptions options)
    {
        int normalPips = cand.Pips.GetValueOrDefault("generic", 0);
        int powerPips = cand.Pips.GetValueOrDefault("power", 0);
        int shadowPips = cand.Pips.GetValueOrDefault("shadow", 0);

        var schoolBreakdown = new Dictionary<string, int>(StringComparer.OrdinalIgnoreCase)
        {
            ["Fire"] = cand.Pips.GetValueOrDefault("fire", 0),
            ["Ice"] = cand.Pips.GetValueOrDefault("ice", 0),
            ["Storm"] = cand.Pips.GetValueOrDefault("storm", 0),
            ["Myth"] = cand.Pips.GetValueOrDefault("myth", 0),
            ["Life"] = cand.Pips.GetValueOrDefault("life", 0),
            ["Death"] = cand.Pips.GetValueOrDefault("death", 0),
            ["Balance"] = cand.Pips.GetValueOrDefault("balance", 0),
        };
        int totalSchoolPips = schoolBreakdown.Values.Sum();

        // Ensure NormalPips + PowerPips stays within [0, 7] contract when school pips are counted separately
        if (normalPips + powerPips > 7)
            normalPips = Math.Max(0, 7 - powerPips);

        var blades = options.ActiveBladesByOwner?.GetValueOrDefault(cand.OwnerId) ?? Array.Empty<CombatModifier>();
        var traps = options.ActiveTrapsByOwner?.GetValueOrDefault(cand.OwnerId) ?? Array.Empty<CombatModifier>();
        var shields = options.ActiveShieldsByOwner?.GetValueOrDefault(cand.OwnerId) ?? Array.Empty<CombatModifier>();
        var weaknesses = options.ActiveWeaknessesByOwner?.GetValueOrDefault(cand.OwnerId) ?? Array.Empty<CombatModifier>();

        int curHp = Math.Max(1, cand.Health ?? 1);
        int maxHp = Math.Max(curHp, cand.MaxHealth ?? curHp);
        string displayName = options.ParticipantNamesByOwner?.GetValueOrDefault(cand.OwnerId) is { Length: > 0 } customName
            ? customName
            : cand.TemplateId;

        return new CombatantState(
            Name: displayName,
            School: school,
            CurrentHp: curHp,
            MaxHp: maxHp,
            NormalPips: normalPips,
            PowerPips: powerPips,
            ShadowPips: shadowPips,
            IsBoss: !isClient && maxHp >= 1500,
            IsClient: isClient,
            BattleSlot: battleSlot,
            GearDamageBonus: isClient ? Math.Max(0, options.GearDamageBonus) : 0.0,
            ResistPercent: isClient ? Math.Max(0, options.ResistPercent) : 0.0,
            SchoolPips: totalSchoolPips,
            PiercePercent: isClient ? Math.Max(0, options.PiercePercent) : 0.0,
            CriticalRating: isClient ? Math.Max(0, options.CriticalRating) : 0.0,
            ActiveBlades: blades,
            ActiveShields: shields,
            ActiveTraps: traps,
            ActiveWeaknesses: weaknesses,
            SchoolPipBreakdown: schoolBreakdown);
    }

    private static IReadOnlyList<CombatCardState>? ComputeRemainingDeck(
        IReadOnlyList<CombatCardState>? activeDeck,
        IEnumerable<string> handNames,
        IReadOnlyList<string>? spentNames)
    {
        if (activeDeck is null || activeDeck.Count == 0)
            return null;

        var remaining = activeDeck.ToList();
        foreach (var consumed in handNames.Concat(spentNames ?? Array.Empty<string>()))
        {
            int idx = remaining.FindIndex(c => string.Equals(c.Name, consumed, StringComparison.OrdinalIgnoreCase));
            if (idx >= 0)
                remaining.RemoveAt(idx);
        }
        return remaining;
    }
}
