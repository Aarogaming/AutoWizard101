using Xunit;
using ProjectMaelstrom.Utilities;

namespace ProjectMaelstrom.Tests;

/// <summary>M1 comparison: engine-semantics tests for the C# combat engines
/// (ModernCombatCalculator / CombatMctsSimulator). Scenarios S1–S3 are shared with the
/// Rust parity tests in crates/maelstrom-w51/src/combat_turn_evaluator.rs.
/// Read-only: calculator invariants, no live or game process.
/// </summary>
public class W101CombatEngineComparisonTests
{
    private static CombatCardState FireCat()
        => new("Firecat", "Fire", "Attack", PipCost: 4, BaseDamage: 60, HandIndex: 0);

    private static CombatCardState ExpensiveCard()
        => new("Dis Integrate", "Fire", "Attack", PipCost: 10, BaseDamage: 400, HandIndex: 0);

    private static CombatantState Player(CombatModifier[]? blades = null)
        => new("Pyromancer", "Fire", CurrentHp: 100, MaxHp: 100, NormalPips: 5, PowerPips: 1,
            BattleSlot: 4, ActiveBlades: blades);

    private static CombatantState Enemy()
        => new("Hubert", "Life", CurrentHp: 120, MaxHp: 120, NormalPips: 2, PowerPips: 0, BattleSlot: 0);

    [Fact]
    public void S1_FireCat_IsCastable_AndDealsDamageToThe120HpEnemy()
    {
        var player = Player();
        Assert.True(ModernCombatCalculator.CanCastSpell(player, FireCat()));
        var (_, _, total, _) = ModernCombatCalculator.CalculateDetailedDamage(player, Enemy(), FireCat());
        Assert.True(total >= 60, "Firecat base damage should be present");
    }

    [Fact]
    public void S2_Blades_IncreaseExpectedDamageOverS1()
    {
        var withoutBlades = ModernCombatCalculator.CalculateDetailedDamage(Player(), Enemy(), FireCat()).FinalTotalDamage;
        var blades = new[] { new CombatModifier("BladeA", "Fire", 2.0, "Blade") };
        var withBlades = ModernCombatCalculator.CalculateDetailedDamage(Player(blades), Enemy(), FireCat()).FinalTotalDamage;
        Assert.True(withBlades > withoutBlades, "player blades should multiply spell damage");
    }

    [Fact]
    public void S3_HighCostCard_IsNotCastableWith5EffectivePips()
    {
        Assert.False(ModernCombatCalculator.CanCastSpell(Player(), ExpensiveCard()));
    }

    [Fact]
    public void DamageSoftCap_Above150_DampsButSaturates()
    {
        var capped = ModernCombatCalculator.ApplyDamageSoftCap(200);
        Assert.True(capped > 150 && capped < 200, $"soft cap should keep damage above 150, below 200: {capped}");
    }

    // M3 engine-settle dump: prints the same three shared scenarios as the Rust parity dump
    // so both engines' numbers can be compared side by side. Prints only; no assertions.
    [Fact]
    public void M3_DumpScenariosForComparison()
    {
        var s1 = ModernCombatCalculator.CalculateDetailedDamage(Player(), Enemy(), FireCat());
        Console.WriteLine($"M3-CSHARP S1 total={s1.FinalTotalDamage:F1} lethal={s1.IsLethal} castable={ModernCombatCalculator.CanCastSpell(Player(), FireCat())}");
        var blades = new[] { new CombatModifier("BladeA", "Fire", 2.0, "Blade") };
        var s2 = ModernCombatCalculator.CalculateDetailedDamage(Player(blades), Enemy(), FireCat());
        Console.WriteLine($"M3-CSHARP S2 total={s2.FinalTotalDamage:F1} lethal={s2.IsLethal}");
        Console.WriteLine($"M3-CSHARP S3 castable={ModernCombatCalculator.CanCastSpell(Player(), ExpensiveCard())}");
    }

    // M3 unit contract: C# blades store PERCENT (35.0 == +35%). The Rust engine stores the
    // same blade as a fraction (0.35). Values crossing the boundary must be converted, never
    // copied — a raw 0.35 here would be +0.35%. See docs/W101_COMBAT_EVAL_COMPARE.md (M3).
    [Fact]
    public void M3_PinningBladeUnitIsPercent()
    {
        var baseDamage = ModernCombatCalculator.CalculateDetailedDamage(Player(), Enemy(), FireCat()).FinalTotalDamage;
        var blade = new[] { new CombatModifier("Fire Blade", "Fire", 35.0, "Blade") };
        var withBlade = ModernCombatCalculator.CalculateDetailedDamage(Player(blade), Enemy(), FireCat()).FinalTotalDamage;
        Assert.Equal(60.0, baseDamage, 3);
        Assert.Equal(81.0, withBlade, 3);
    }

    // M3 follow-up: same defense scenarios as the Rust dump, for side-by-side comparison.
    [Fact]
    public void M3_DumpDefenseScenariosForComparison()
    {
        var card = new CombatCardState("Firecat", "Fire", "Attack", PipCost: 4, BaseDamage: 100, HandIndex: 0);
        var player = Player();
        var enemy = Enemy();
        var geared = player with { GearDamageBonus = 25.0 };
        var trapped = enemy with { ActiveTraps = new[] { new CombatModifier("TrapA", "Fire", 25.0, "Trap") } };
        var resisted = enemy with { ResistPercent = 20.0 };
        var values = new[]
        {
            ("base", ModernCombatCalculator.CalculateDetailedDamage(player, enemy, card).FinalTotalDamage, 100.0),
            ("gear_25", ModernCombatCalculator.CalculateDetailedDamage(geared, enemy, card).FinalTotalDamage, 125.0),
            ("trap_25", ModernCombatCalculator.CalculateDetailedDamage(player, trapped, card).FinalTotalDamage, 125.0),
            ("resist_20", ModernCombatCalculator.CalculateDetailedDamage(player, resisted, card).FinalTotalDamage, 80.0),
            ("crit_true", ModernCombatCalculator.CalculateDetailedDamage(player, enemy, card, isCritical: true).FinalTotalDamage, 125.0),
        };
        foreach (var (name, value, expected) in values)
        {
            Console.WriteLine($"M3-CSHARP {name}={value:F1}");
            Assert.Equal(expected, value, 3);
        }
    }

    // M3 DoT comparison: C# reports initial hit and DoT sum separately; DoTRounds is not applied.
    [Fact]
    public void M3_DumpDotScenarioForComparison()
    {
        var card = new CombatCardState("Fire Dragon", "Fire", "Attack", PipCost: 7,
            BaseDamage: 0, DoTDamage: 100, DoTRounds: 3, HandIndex: 1);
        var values = ModernCombatCalculator.CalculateDetailedDamage(Player(), Enemy(), card);
        Console.WriteLine($"M3-CSHARP dot_initial={values.InitialHit:F1} dot_sum={values.TotalDotDamage:F1} total={values.FinalTotalDamage:F1}");
        Assert.Equal(0.0, values.InitialHit, 3);
        Assert.Equal(100.0, values.TotalDotDamage, 3);
        Assert.Equal(100.0, values.FinalTotalDamage, 3);
    }
}
