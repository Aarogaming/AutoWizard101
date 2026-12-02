using System;
using System.Collections.Generic;

namespace ProjectMaelstrom.Utilities;

/// <summary>Growth stages the legacy teacher tracked; harvest/elder timing is not in its data.</summary>
public enum PlantGrowthStage
{
    Seedling,
    Young,
    Mature,
}

/// <summary>
/// One plant's sourced facts. Stage hours and like boosts come from the legacy teacher's
/// <c>config/plant_info.json</c>; the care order from its <c>config/orderings.json</c>.
/// </summary>
public sealed record PlantTypeInfo(
    string Name,
    double SeedlingHours,
    double YoungHours,
    double MatureHours,
    IReadOnlyDictionary<string, double> LikeBoosts,
    IReadOnlyList<string> CareOrder);

/// <summary>
/// Gardening growth-time lookup (GARDEN-DATA-RECONCILE-01 part A).
///
/// Values and the growth rule are the legacy gardening-bot-main configuration (zip SHA-256
/// <c>ff395a78…937a</c>, see <c>docs/W101_LEGACY_QUALIFICATION.md</c>). Each value's source is
/// recorded in <c>ProjectMaelstrom.Tests/TestData/Gardening/plant-facts.json</c>, and a test
/// keeps this table equal to it. They are the teacher's configuration, not measured game facts.
///
/// Deliberately absent, because nothing sources them: other plants, need-to-spell mapping and
/// spell energy costs. Callers get <c>null</c>/empty for anything unknown instead of a guessed
/// default. Live care decisions belong to <see cref="W101GardeningCareVisit"/>, which works from
/// observed needs and costs.
/// </summary>
public static class GardeningCareEngine
{
    /// <summary>Like that the legacy rule applies only while the plant is mature.</summary>
    public const string MatureOnlyLike = "pixie";

    public static readonly IReadOnlyDictionary<string, PlantTypeInfo> Catalog =
        new Dictionary<string, PlantTypeInfo>(StringComparer.OrdinalIgnoreCase)
        {
            ["Couch Potatoes"] = new PlantTypeInfo(
                "Couch Potatoes",
                SeedlingHours: 13.0,
                YoungHours: 29.0,
                MatureHours: 216.0,
                LikeBoosts: new Dictionary<string, double>(StringComparer.OrdinalIgnoreCase)
                {
                    ["tropical_garden_gnome"] = 0.25,
                    ["pixie"] = 0.20,
                    ["sandwich_station"] = 0.20,
                    ["red_barn_farm"] = 0.15,
                    ["litter"] = 0.10,
                    ["king_parsley"] = 0.10,
                },
                CareOrder: ["Downpour", "Flute Ensemble", "Gusty Winds"]),
        };

    /// <summary>
    /// Factor applied to a stage's base hours: the product of (1 - boost) over the plant's likes
    /// that are present, skipping <see cref="MatureOnlyLike"/> outside the mature stage (legacy
    /// <c>core/gardener.py calculate_transition_time</c>). Returns <c>null</c> for an unknown plant.
    /// </summary>
    public static double? StageTimeFactor(string plantName, PlantGrowthStage stage, IEnumerable<string> presentLikes)
    {
        if (!Catalog.TryGetValue(plantName, out var plant))
        {
            return null;
        }

        var present = new HashSet<string>(presentLikes, StringComparer.OrdinalIgnoreCase);
        double factor = 1.0;
        foreach (var (like, boost) in plant.LikeBoosts)
        {
            if (!present.Contains(like))
            {
                continue;
            }
            if (string.Equals(like, MatureOnlyLike, StringComparison.OrdinalIgnoreCase) && stage != PlantGrowthStage.Mature)
            {
                continue;
            }
            factor *= 1.0 - boost;
        }
        return factor;
    }

    /// <summary>Effective hours to leave <paramref name="stage"/>, or <c>null</c> for an unknown plant.</summary>
    public static double? StageHours(string plantName, PlantGrowthStage stage, IEnumerable<string> presentLikes)
    {
        if (!Catalog.TryGetValue(plantName, out var plant))
        {
            return null;
        }
        double baseHours = stage switch
        {
            PlantGrowthStage.Seedling => plant.SeedlingHours,
            PlantGrowthStage.Young => plant.YoungHours,
            _ => plant.MatureHours,
        };
        return Math.Round(baseHours * StageTimeFactor(plantName, stage, presentLikes)!.Value, 2);
    }

    /// <summary>Legacy cast order for the plant, or empty when unknown. Not a need-to-spell mapping.</summary>
    public static IReadOnlyList<string> CareOrder(string plantName) =>
        Catalog.TryGetValue(plantName, out var plant) ? plant.CareOrder : [];
}
