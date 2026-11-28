using System.Text.Json;

namespace ProjectMaelstrom.Utilities;

/// <summary>
/// Input state describing a single observed combat frame before normalization into
/// <see cref="W101CombatSnapshot"/> and <see cref="W101CombatPlanningFacts"/>.
/// </summary>
internal sealed record W101ObservedCombatFrame(
    string SnapshotId,
    WizwalkerTarget Target,
    string EncounterId,
    int Round,
    string GeometryId,
    long ObservedUtcTicks,
    W101CombatPhase Phase,
    string PlayerSubjectId,
    CombatantState Player,
    IReadOnlyList<W101CombatPlanningParticipant> Enemies,
    IReadOnlyList<W101CombatPlanningCard> Hand,
    IReadOnlyList<W101CombatControl> Controls,
    IReadOnlyList<CombatCardState>? FullDeck = null,
    IReadOnlyCollection<string>? SpentCardSubjects = null,
    string? KnowledgePackJson = null,
    bool UseDefaultW101Pack = true,
    string? SelectedCardSubjectId = null,
    W101CombatActionObservation? ActionObserved = null,
    byte[]? FrameBgra = null,
    int FrameWidth = 0,
    int FrameHeight = 0);

/// <summary>
/// Bridges raw UI/telemetry combat readings + Rust BGRA hand-slot inspection (<c>combat.inspect-hand</c>)
/// into verified <see cref="W101CombatSnapshot"/> + <see cref="W101CombatPlanningFacts"/>, tracks
/// remaining deck draw-odds after spent cards, and distills live boss cheats/resists into
/// <c>combat.distill-encounter</c>.
/// </summary>
internal static class W101CombatPerceptionBridge
{
    internal static (W101CombatSnapshot Snapshot, W101CombatPlanningFacts Facts) BuildSnapshotAndFacts(
        W101ObservedCombatFrame observed)
    {
        ArgumentNullException.ThrowIfNull(observed);

        IReadOnlyList<W101CombatPlanningCard> hand = observed.Hand;
        IReadOnlyList<W101CombatControl> controls = observed.Controls;

        // If a live BGRA screenshot is present, corroborate card castability/enchant status
        // via Rust combat_hand_vision so greyed/empty slots are never treated as castable.
        if (observed.FrameBgra is { Length: > 0 } bgra &&
            observed.FrameWidth > 0 &&
            observed.FrameHeight > 0 &&
            hand.Count > 0)
        {
            var cardCtrlsBySubject = controls
                .Where(c => c.Role == W101CombatControlRole.Card)
                .ToDictionary(c => c.SubjectId, StringComparer.Ordinal);

            var rectFloats = new List<float>(hand.Count * 4);
            var orderedHand = hand.OrderBy(h => h.Model.HandIndex).ToList();
            var slotSubjects = new List<string>(hand.Count);
            foreach (var h in orderedHand)
            {
                if (cardCtrlsBySubject.TryGetValue(h.SubjectId, out var ctrl))
                {
                    rectFloats.Add(ctrl.Bounds.X);
                    rectFloats.Add(ctrl.Bounds.Y);
                    rectFloats.Add(ctrl.Bounds.Width);
                    rectFloats.Add(ctrl.Bounds.Height);
                    slotSubjects.Add(h.SubjectId);
                }
            }

            if (rectFloats.Count >= 4)
            {
                var visionSlots = MaelstromRustBridge.InspectCombatHandSlots(
                    bgra,
                    observed.FrameWidth,
                    observed.FrameHeight,
                    rectFloats.ToArray());

                if (visionSlots.Length > 0)
                {
                    var visionMap = new Dictionary<string, MaelstromHandSlotObservation>(StringComparer.Ordinal);
                    for (int i = 0; i < Math.Min(visionSlots.Length, slotSubjects.Count); i++)
                    {
                        visionMap[slotSubjects[i]] = visionSlots[i];
                    }

                    hand = hand.Select(h =>
                    {
                        if (!visionMap.TryGetValue(h.SubjectId, out var obs))
                            return h;
                        return h with
                        {
                            Model = h.Model with
                            {
                                IsCastable = h.Model.IsCastable && obs.IsOccupied != 0 && obs.IsCastable != 0,
                                IsEnchanted = h.Model.IsEnchanted || obs.IsEnchanted != 0,
                            },
                        };
                    }).ToArray();

                    controls = controls.Select(c =>
                    {
                        if (c.Role != W101CombatControlRole.Card || !visionMap.TryGetValue(c.SubjectId, out var obs))
                            return c;
                        return c with
                        {
                            Enabled = c.Enabled && obs.IsOccupied != 0 && obs.IsCastable != 0,
                        };
                    }).ToArray();
                }
            }
        }

        // Remove already-spent subjects/names from RemainingDeck so hypergeometric draw-odds reflect live draw pile.
        IReadOnlyList<CombatCardState>? remainingDeck = observed.FullDeck;
        if (observed.FullDeck is { Count: > 0 } full && observed.SpentCardSubjects is { Count: > 0 } spent)
        {
            var spentSet = new HashSet<string>(spent, StringComparer.OrdinalIgnoreCase);
            var filtered = new List<CombatCardState>(full.Count);
            foreach (var card in full)
            {
                if (spentSet.Remove(card.Name))
                    continue;
                filtered.Add(card);
            }
            remainingDeck = filtered;
        }

        var snapshot = new W101CombatSnapshot(
            Id: observed.SnapshotId,
            Target: observed.Target,
            EncounterId: observed.EncounterId,
            Round: observed.Round,
            GeometryId: observed.GeometryId,
            ObservedUtcTicks: observed.ObservedUtcTicks,
            Phase: observed.Phase,
            Controls: [.. controls],
            SelectedCardSubjectId: observed.SelectedCardSubjectId,
            CleanupConfirmed: true,
            PlayerSubjectId: observed.PlayerSubjectId,
            ActionObserved: observed.ActionObserved);

        var facts = new W101CombatPlanningFacts(
            SnapshotId: observed.SnapshotId,
            Player: new W101CombatPlanningParticipant(observed.PlayerSubjectId, observed.Player),
            Enemies: observed.Enemies,
            Hand: hand,
            RemainingDeck: remainingDeck,
            KnowledgePackJson: observed.KnowledgePackJson,
            UseDefaultW101Pack: observed.UseDefaultW101Pack);

        return (snapshot, facts);
    }

    /// <summary>
    /// Detects an unmapped live boss cheat or high school resistance anomaly across consecutive combat
    /// snapshots and returns a <c>combat.distill-encounter</c> observation JSON payload (or <c>null</c>
    /// when combat behaved normally).
    /// </summary>
    internal static string? DetectDistillableAnomalyJson(
        string bossName,
        int round,
        W101CombatPlanningFacts beforeFacts,
        W101CombatPlanningFacts afterFacts,
        W101CombatTurnPlan? executedPlan)
    {
        if (string.IsNullOrWhiteSpace(bossName))
            return null;

        int preBlades = beforeFacts.Player.Model.ActiveBlades?.Count ?? 0;
        int postBlades = afterFacts.Player.Model.ActiveBlades?.Count ?? 0;
        string? castSpellType = null;
        if (executedPlan is { Kind: W101CombatPlanKind.Card })
        {
            var castCard = beforeFacts.Hand.FirstOrDefault(c => c.SubjectId == executedPlan.ControlSubjectId)?.Model;
            castSpellType = castCard?.SpellType switch
            {
                "Blade" => "BladeSelf",
                "Trap" => "TrapEnemy",
                "Heal" => "HealSelf",
                "Shield" => "ShieldSelf",
                "Attack" => castCard.IsAoe ? "DamageAoE" : "DamageSingle",
                _ => null,
            };

            // If we did NOT cast an attack that consumes blades yet all player blades vanished, a boss cheat stripped blades.
            if (preBlades > 0 && postBlades == 0 && castCard?.SpellType != "Attack")
            {
                return JsonSerializer.Serialize(new
                {
                    observation = new
                    {
                        boss_name = bossName,
                        active_round = Math.Max(1, round),
                        trigger_spell_type = castSpellType,
                        anomaly = "RemovedPlayerBlades",
                    },
                });
            }

            // If traps were placed on the boss prior to non-Attack spell resolution and vanished cleanly, cheat removed traps.
            int preTraps = beforeFacts.Enemies.Sum(e => e.Model.ActiveTraps?.Count ?? 0);
            int postTraps = afterFacts.Enemies.Sum(e => e.Model.ActiveTraps?.Count ?? 0);
            if (preTraps > 0 && postTraps == 0 && castCard?.SpellType != "Attack")
            {
                return JsonSerializer.Serialize(new
                {
                    observation = new
                    {
                        boss_name = bossName,
                        active_round = Math.Max(1, round),
                        trigger_spell_type = castSpellType,
                        anomaly = "RemovedEnemyTraps",
                    },
                });
            }

            // Unexpected >50% school resist inferred from heavily reduced direct attack damage.
            if (castCard?.SpellType == "Attack" && castCard.BaseDamage >= 100 && executedPlan.TargetSubjectId is { } tid)
            {
                var preEnemy = beforeFacts.Enemies.FirstOrDefault(e => e.SubjectId == tid)?.Model;
                var postEnemy = afterFacts.Enemies.FirstOrDefault(e => e.SubjectId == tid)?.Model;
                if (preEnemy is not null && postEnemy is not null)
                {
                    double dealt = preEnemy.CurrentHp - postEnemy.CurrentHp;
                    if (dealt >= 0 && dealt < castCard.BaseDamage * 0.35 && preEnemy.ResistPercent < 0.50)
                    {
                        return JsonSerializer.Serialize(new
                        {
                            observation = new
                            {
                                boss_name = bossName,
                                active_round = Math.Max(1, round),
                                trigger_spell_type = castSpellType,
                                anomaly = new
                                {
                                    ObservedSchoolResist = new
                                    {
                                        attack_school = castCard.School,
                                        resist_fraction = 0.80,
                                    },
                                },
                            },
                        });
                    }
                }
            }
        }

        return null;
    }
}
