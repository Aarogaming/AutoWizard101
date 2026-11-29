using System;
using System.Collections.Generic;
using System.Linq;

namespace ProjectMaelstrom.Utilities;

/// <summary>
/// Resolution output of a quest step evaluation.
/// </summary>
internal sealed record QuestExecutionResolution(
    W101QuestIntent Intent,
    string TargetZoneCode,
    bool IsInTargetZone,
    IReadOnlyList<string> ZonePath,
    string? NextTransitZone,
    string? ImmediateAction,
    CardExecutionMode? RecommendedMode,
    string Summary);

/// <summary>
/// Versioned Modular Quest Execution Engine.
/// Bridges tracked quest intent (W101QuestIntent) with world zone topology (ZoneTopologyService)
/// to determine immediate transit directions, dialogue interactions, or combat engagements.
/// </summary>
internal static class QuestExecutionEngine
{
    private static readonly Dictionary<string, string> AreaToZoneMap = new(StringComparer.OrdinalIgnoreCase)
    {
        { "Commons", "COMMONS" },
        { "The Commons", "COMMONS" },
        { "Ravenwood", "RAVENWOOD" },
        { "Unicorn Way", "UNICORN_WAY" },
        { "Olde Town", "OLDE_TOWN" },
        { "Shopping District", "SHOPPING_DISTRICT" },
        { "Golem Court", "GOLEM_COURT" },
        { "Pet Pavilion", "PET_PAVILION" },
        { "Colossus Boulevard", "COLOSSUS_BOULEVARD" },
        { "Nightside", "NIGHTSIDE" },
        { "Bazaar", "BAZAAR" },
        { "Hedge Maze", "HEDGE_MAZE" },
        { "Library", "LIBRARY" },
        { "Arena", "ARENA" },
        { "Drains", "DRAINS" },
        { "Catacombs", "CATACOMBS" }
    };

    // Named zone-entry goals require explicit archive and objective evidence.
    // Their final links are advisory until a live entrance is qualified.
    private static readonly (string Area, string[] Names, string Zone)[] ZoneEntryGoals =
    [
        ("FIRECAT_ALLEY", ["Fireglobe Theatre", "Fire Globe Theater"],
            "WizardCity/WC_Streets/Interiors/WC_Firecat_Theatre")
    ];

    /// <summary>
    /// Normalizes natural language quest area names to standardized zone topology codenames.
    /// </summary>
    public static string NormalizeAreaToZoneCode(string areaName)
    {
        if (string.IsNullOrWhiteSpace(areaName))
        {
            return "UNKNOWN";
        }

        var trimmed = areaName.Trim();
        if (AreaToZoneMap.TryGetValue(trimmed, out var code))
        {
            return code;
        }

        // Fallback: uppercase with underscores
        return trimmed.ToUpperInvariant().Replace(' ', '_');
    }

    /// <summary>
    /// Proposes a quest step from the supplied zone and static topology.
    /// A topology route does not verify a walkable connector or grant input authority.
    /// </summary>
    public static QuestExecutionResolution ResolveQuestStep(
        string currentZoneCode,
        W101QuestIntent intent,
        ZoneTopologyService? topology = null)
    {
        ArgumentNullException.ThrowIfNull(currentZoneCode);
        ArgumentNullException.ThrowIfNull(intent);

        var areaZone = NormalizeAreaToZoneCode(intent.Area ?? string.Empty);
        string? interior = intent.Action == W101QuestIntentAction.Destination && intent.Target is { } name
            ? ZoneEntryGoals.FirstOrDefault(goal => goal.Area == areaZone && goal.Names.Contains(name, StringComparer.OrdinalIgnoreCase)).Zone
            : null;
        var targetZone = interior ?? areaZone;
        var sourceZone = currentZoneCode.Trim();
        if (interior is not null && sourceZone.Equals(interior, StringComparison.OrdinalIgnoreCase))
            return new(intent, interior, true, [interior], null, null, null,
                $"In the destination zone for '{intent.Target}'. Verify quest progress from a fresh observation.");
        sourceZone = ZoneTopologyService.GetCodename(sourceZone) ?? sourceZone.ToUpperInvariant();
        bool isInArea = sourceZone == areaZone;

        QuestExecutionResolution WithoutAction(string summary, bool sameZone = false) =>
            new(intent, targetZone, sameZone, [], null, null, null, summary);

        if (!intent.IsRecognized)
            return WithoutAction("A recognized quest objective is required before planning a route.");
        if (intent.Action == W101QuestIntentAction.Rescue)
            return WithoutAction($"Awaiting interaction evidence for '{intent.Target}' in '{intent.Area}'.", isInArea);
        if (intent.Action == W101QuestIntentAction.Find)
        {
            return WithoutAction(
                $"Find '{intent.Item}' in '{intent.Area}'. Review the Find pointer for location evidence.", isInArea);
        }
        if (ZoneTopologyService.GetZonePath(sourceZone) is null || ZoneTopologyService.GetZonePath(areaZone) is null)
            return WithoutAction($"The static topology does not identify both '{sourceZone}' and '{areaZone}'.");

        if (intent.CurrentCount is { } count && intent.RequiredCount == count)
            return WithoutAction($"The displayed objective count is {count}/{count}. Wait for a fresh objective before planning another action.", isInArea);

        if (interior is not null && isInArea)
            return new(intent, targetZone, false, [sourceZone, interior], null, null, null,
                $"The route to '{intent.Target}' requires entering its interior. The entrance still needs live verification.");

        if (!isInArea)
        {
            var path = (topology ?? new ZoneTopologyService()).FindShortestZonePath(sourceZone, areaZone);
            if (path.Count < 2)
                return WithoutAction($"No static topology route connects '{sourceZone}' to '{areaZone}'.");
            var nextTransit = path[1];

            return new QuestExecutionResolution(
                Intent: intent,
                TargetZoneCode: targetZone,
                IsInTargetZone: false,
                ZonePath: interior is null ? path : [.. path, interior],
                NextTransitZone: nextTransit,
                ImmediateAction: $"TransitToZone:{nextTransit}",
                RecommendedMode: CardExecutionMode.ContainedLoop,
                Summary: $"Static route from {sourceZone} to {targetZone}. Next zone: {nextTransit}.");
        }

        // Case 2: Wizard is in the destination zone -> Execute the specific action verb
        switch (intent.Action)
        {
            case W101QuestIntentAction.Talk:
                return new QuestExecutionResolution(
                    Intent: intent,
                    TargetZoneCode: targetZone,
                    IsInTargetZone: true,
                    ZonePath: [sourceZone],
                    NextTransitZone: sourceZone,
                    ImmediateAction: $"ApproachAndTalk:{intent.Target}",
                    RecommendedMode: CardExecutionMode.ContainedLoop,
                    Summary: $"In target zone {targetZone}. Approaching NPC '{intent.Target}' to engage in dialogue.");

            case W101QuestIntentAction.Defeat:
            case W101QuestIntentAction.DefeatAndCollect:
                string enemyName = intent.Enemy ?? intent.Target ?? "Enemy";
                string progress = intent.RequiredCount.HasValue
                    ? $" ({intent.CurrentCount ?? 0}/{intent.RequiredCount})"
                    : "";

                return new QuestExecutionResolution(
                    Intent: intent,
                    TargetZoneCode: targetZone,
                    IsInTargetZone: true,
                    ZonePath: [sourceZone],
                    NextTransitZone: sourceZone,
                    ImmediateAction: $"SeekAndDefeat:{enemyName}",
                    RecommendedMode: CardExecutionMode.ContainedLoop,
                    Summary: $"In target zone {targetZone}. Seeking mob '{enemyName}' for battle{progress}.");

            case W101QuestIntentAction.UseObject:
                return new(intent, targetZone, true, [sourceZone], sourceZone,
                    $"InteractWithObject:{intent.Target}", CardExecutionMode.OneShot,
                    $"Locate the named object '{intent.Target}' and verify the journal after interaction.");

            case W101QuestIntentAction.Collect:
                return new QuestExecutionResolution(
                    Intent: intent,
                    TargetZoneCode: targetZone,
                    IsInTargetZone: true,
                    ZonePath: [sourceZone],
                    NextTransitZone: sourceZone,
                    ImmediateAction: $"CollectItem:{intent.Item ?? intent.Target}",
                    RecommendedMode: CardExecutionMode.OneShot,
                    Summary: $"In target zone {targetZone}. Intercepting and collecting quest node '{intent.Item ?? intent.Target}'.");

            case W101QuestIntentAction.Destination:
            case W101QuestIntentAction.Explore:
            default:
                return new QuestExecutionResolution(
                    Intent: intent,
                    TargetZoneCode: targetZone,
                    IsInTargetZone: true,
                    ZonePath: [sourceZone],
                    NextTransitZone: sourceZone,
                    ImmediateAction: $"ExploreLandmark:{intent.Target}",
                    RecommendedMode: CardExecutionMode.ContainedLoop,
                    Summary: $"In target zone {targetZone}. Reaching destination landmark '{intent.Target}'.");
        }
    }
}
