using ProjectMaelstrom.Utilities;

namespace ProjectMaelstrom.Tests;

public sealed class CombatGroupMatrixTests
{
    public static IEnumerable<object[]> Hands()
    {
        for (int count = 1; count <= 4; count++)
            foreach (bool reverse in new[] { false, true })
                foreach (bool shield in new[] { false, true })
                    foreach (string scenario in new[] { "area", "target", "heal", "setup", "pass", "partial" })
                        yield return [count, reverse, shield, scenario];
    }

    [Theory]
    [MemberData(nameof(Hands))]
    public void ResolvesOnlyAnIdentifiedHand(int count, bool reverse, bool shield, string scenario)
    {
        var player = new CombatantState("Luke", "Fire", scenario == "heal" ? 10 : 800, 1000, 2, 1,
            IsClient: true, BattleSlot: 4, ActiveBlades: [], ActiveShields: [], ActiveTraps: [], ActiveWeaknesses: []);
        var enemies = Enumerable.Range(0, count).Select(slot => new W101CombatPlanningParticipant($"enemy-{slot}",
            new("Pirate", "Ice", slot == count - 1 ? 1 : 1000, 1000, 0, 0, BattleSlot: slot,
                ActiveBlades: [], ActiveShields: shield ? [new("Tower Shield", "Universal", 50, "Shield")] : [],
                ActiveTraps: [], ActiveWeaknesses: []))).ToArray();
        if (reverse) Array.Reverse(enemies);
        var spell = scenario switch
        {
            "heal" => new CombatCardState("Fairy", "Fire", "Heal", 1, HealAmount: 500),
            "setup" => new CombatCardState("Wild Blade", "Fire", "Blade", 0, BuffPercent: 45),
            _ => new CombatCardState("Fire", "Fire", "Attack", 2, BaseDamage: 320,
                IsAoe: scenario == "area", IsCastable: scenario != "pass")
        };
        var targetRole = scenario is "heal" or "setup" ? W101CombatControlRole.Self : W101CombatControlRole.Enemy;
        static W101CombatControl Control(string id, W101CombatControlRole role) =>
            new(id, id, role, new(.1f, .1f, .1f, .1f), true, true);
        var controls = enemies.Select(e => Control(e.SubjectId, W101CombatControlRole.Enemy)).ToList();
        controls.AddRange([Control("wizard", W101CombatControlRole.Self), Control("pass", W101CombatControlRole.Pass),
            Control("spell", W101CombatControlRole.Card)]);
        if (scenario == "partial") controls.Add(Control("unread", W101CombatControlRole.Card));
        if (reverse) controls.Reverse();
        var snap = new W101CombatSnapshot("hand", new(1, 2, 3, "game", "fixture", "offline"), "duel", 2,
            "geometry", 1000, W101CombatPhase.Planning, [.. controls], CleanupConfirmed: true, PlayerSubjectId: "wizard");
        var plan = W101CombatPlanning.Plan(snap, new("hand", new("wizard", player), enemies, [new("spell", spell, targetRole)]));
        if (scenario == "partial") { Assert.Null(plan); return; }
        var target = scenario switch { "heal" or "setup" => "wizard", "target" => $"enemy-{count - 1}", _ => null };
        // The decision is compared without its telemetry explanation (Rationale, added for runtime reports);
        // a card play must still say why it was chosen.
        Assert.NotNull(plan);
        Assert.Equal(new W101CombatTurnPlan("hand", scenario == "pass" ? W101CombatPlanKind.Pass : W101CombatPlanKind.Card,
            scenario == "pass" ? "pass" : "spell", target), plan with { Rationale = null });
        if (plan.Kind == W101CombatPlanKind.Card) Assert.False(string.IsNullOrWhiteSpace(plan.Rationale));
    }

    public static IEnumerable<object[]> DuelFixtures()
    {
        for (int enemies = 1; enemies <= 4; enemies++)
            foreach (int initialPips in new[] { 0, 2 })
                foreach (bool injured in new[] { false, true })
                    yield return [enemies, initialPips, injured];
    }

    // Scripted opponent: surviving pirates each deal 10 per round; Luke gains one pip.
    // The fixture supplies repeat draws of one area spell and one heal, with no fizzles.
    [Theory]
    [MemberData(nameof(DuelFixtures))]
    public void ReplansFromEveryRoundUntilTheGroupIsDefeated(int count, int initialPips, bool injured)
    {
        int hp = injured ? 150 : 1000, pips = initialPips;
        var remaining = Enumerable.Range(0, count).Select(i => 120 + 70 * i).ToArray();
        bool healed = false, hit = false;
        for (int round = 1; round <= 12 && hp > 0 && remaining.Any(value => value > 0); round++)
        {
            var actor = new CombatantState("Luke", "Fire", hp, 1000, pips, 0, IsClient: true, BattleSlot: 4,
                ActiveBlades: [], ActiveShields: [], ActiveTraps: [], ActiveWeaknesses: []);
            var roster = Enumerable.Range(0, count).Where(i => remaining[i] > 0)
                .Select(i => new W101CombatPlanningParticipant($"pirate-{i}", new("Pirate", "Ice", remaining[i],
                    120 + 70 * i, 0, 0, BattleSlot: i, ActiveBlades: [], ActiveShields: [], ActiveTraps: [], ActiveWeaknesses: []))).ToArray();
            if (round % 2 == 0) Array.Reverse(roster);
            static W101CombatControl Control(string id, W101CombatControlRole role, bool enabled = true) =>
                new(id, id, role, new(.1f, .1f, .1f, .1f), enabled, true);
            var spell = new CombatCardState("Area", "Fire", "Attack", 2, BaseDamage: 170, IsAoe: true, IsCastable: pips >= 2);
            var heal = new CombatCardState("Heal", "Fire", "Heal", 1, HealAmount: 450, IsCastable: pips >= 1, HandIndex: 1);
            var snap = new W101CombatSnapshot($"round-{round}", new(1, 2, 3, "fixture", "fixture", "offline"),
                "group", round, "geometry", round * 1000L, W101CombatPhase.Planning,
                [Control("self", W101CombatControlRole.Self), Control("attack", W101CombatControlRole.Card, spell.IsCastable),
                    Control("heal", W101CombatControlRole.Card, heal.IsCastable), Control("pass", W101CombatControlRole.Pass),
                    .. roster.Select(e => Control(e.SubjectId, W101CombatControlRole.Enemy))],
                CleanupConfirmed: true, PlayerSubjectId: "self");
            var choice = W101CombatPlanning.Plan(snap, new(snap.Id, new("self", actor), roster,
                [new("attack", spell, W101CombatControlRole.Enemy), new("heal", heal, W101CombatControlRole.Self)]));
            Assert.NotNull(choice);
            Assert.Equal(snap.Id, choice.SnapshotId);
            switch (choice.ControlSubjectId)
            {
                case "heal":
                    Assert.Equal("self", choice.TargetSubjectId);
                    Assert.True(pips >= 1);
                    hp = Math.Min(1000, hp + 450);
                    pips--;
                    healed = true;
                    break;
                case "attack":
                    Assert.Null(choice.TargetSubjectId);
                    Assert.True(pips >= 2);
                    for (int i = 0; i < count; i++) remaining[i] = Math.Max(0, remaining[i] - 170);
                    pips -= 2;
                    hit = true;
                    break;
                default:
                    Assert.Equal(W101CombatPlanKind.Pass, choice.Kind);
                    break;
            }
            hp -= 10 * remaining.Count(value => value > 0);
            pips = Math.Min(7, pips + 1);
        }
        Assert.True(hit && hp > 0);
        Assert.All(remaining, value => Assert.Equal(0, value));
        if (injured) Assert.True(healed);
    }
}
