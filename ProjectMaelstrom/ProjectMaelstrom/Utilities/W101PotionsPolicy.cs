namespace ProjectMaelstrom.Utilities;

/// <summary>Pure trigger/safe-state decision for the HUD potion flask. No session,
/// capture or input: callers supply already-observed values and get back a block
/// reason, or null when a click is warranted.</summary>
internal static class W101PotionsPolicy
{
    internal static bool TryThreshold(string? text, out double value)
    {
        value = 50;
        return double.TryParse(text ?? "50", System.Globalization.NumberStyles.Float,
            System.Globalization.CultureInfo.InvariantCulture, out value) && double.IsFinite(value) && value is >= 0 and <= 100;
    }

    internal static string? ShouldBlock(double? healthPercent, double? manaPercent, double? potionsCurrent,
        double healthThreshold, double manaThreshold, bool loading, bool dialogue, bool inCombat)
    {
        if (loading) return "Waiting for the loading screen to clear.";
        if (dialogue) return "Potions are not dispatched during dialogue.";
        if (inCombat) return "Potions are not dispatched during combat.";
        if (potionsCurrent is not { } potions || potions < 1.0) return "No full potion is available to use.";
        if (healthPercent is null && manaPercent is null) return "No verified health or mana telemetry is available.";
        if (!(healthPercent is { } hp && hp < healthThreshold) && !(manaPercent is { } mp && mp < manaThreshold))
            return "Health and mana are both above the configured threshold.";
        return null;
    }
}
