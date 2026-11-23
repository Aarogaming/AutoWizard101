using System.Text.Json;
using System.Text.Json.Serialization;

namespace ProjectMaelstrom.Utilities;

/// <summary>One observed energy/growth-stage sample. Values are optional because
/// a given reading may only have one of them available; the caller supplies
/// whatever was actually observed, nothing here is inferred or defaulted.</summary>
internal sealed record W101EnergyGrowthSample(
    long ObservedUtcTicks,
    double? EnergyCurrent = null,
    double? EnergyMax = null,
    double? EnergyPercent = null,
    string? PlantId = null,
    string? GrowthStage = null);

/// <summary>Append-only JSONL research log for energy and plant-growth-stage
/// observations. This exists to let community-sourced claims (energy regen
/// rate, growth-stage duration, per-cast coverage) be checked against real
/// collected data instead of trusted as published. It never reads or infers a
/// value itself -- callers supply only facts they already observed elsewhere,
/// and a bad sample throws rather than silently writing a wrong one.</summary>
internal static class W101EnergyGrowthLog
{
    // The five stage names are the official wording from the Wizard101
    // player's guide (gardening4): "seed, seedling, young plant, mature
    // plant, elder plant" -- not a guessed enum.
    private static readonly string[] GrowthStages =
        ["seed", "seedling", "young plant", "mature plant", "elder plant"];
    private const int MaximumLineBytes = 4096;
    private const int MaximumPlantIdLength = 128;

    private static readonly JsonSerializerOptions Json = new()
    {
        PropertyNamingPolicy = JsonNamingPolicy.SnakeCaseLower,
        DefaultIgnoreCondition = JsonIgnoreCondition.WhenWritingNull
    };

    internal static bool Valid(W101EnergyGrowthSample sample) =>
        sample.ObservedUtcTicks > 0 && sample.ObservedUtcTicks <= DateTime.MaxValue.Ticks &&
        ValidEnergy(sample.EnergyCurrent, sample.EnergyMax, sample.EnergyPercent) &&
        (sample.PlantId is null || (sample.PlantId.Length is > 0 and <= MaximumPlantIdLength && !sample.PlantId.Any(char.IsControl))) &&
        (sample.GrowthStage is null || GrowthStages.Contains(sample.GrowthStage, StringComparer.Ordinal)) &&
        (sample.EnergyCurrent is not null || sample.EnergyMax is not null || sample.EnergyPercent is not null ||
            sample.GrowthStage is not null);

    private static bool ValidEnergy(double? current, double? max, double? percent) =>
        (current is null || (double.IsFinite(current.Value) && current.Value >= 0)) &&
        (max is null || (double.IsFinite(max.Value) && max.Value > 0)) &&
        (percent is null || (double.IsFinite(percent.Value) && percent.Value is >= 0 and <= 100)) &&
        (current is null || max is null || current.Value <= max.Value);

    /// <summary>Appends one validated sample as a single JSONL line. Throws on
    /// an invalid sample or a line over budget rather than writing a partial
    /// or malformed research record.</summary>
    internal static void Append(string path, W101EnergyGrowthSample sample)
    {
        ArgumentNullException.ThrowIfNull(sample);
        if (string.IsNullOrWhiteSpace(path)) throw new ArgumentException("Provide a log file path.", nameof(path));
        if (!Valid(sample)) throw new InvalidDataException("Invalid or empty energy/growth sample.");
        var line = JsonSerializer.Serialize(sample, Json);
        if (line.Length > MaximumLineBytes) throw new InvalidDataException("Sample exceeds the line size budget.");
        var fullPath = Path.GetFullPath(path);
        var directory = Path.GetDirectoryName(fullPath);
        if (!string.IsNullOrEmpty(directory)) Directory.CreateDirectory(directory);
        File.AppendAllText(fullPath, line + "\n");
    }

    /// <summary>Reads every valid JSONL line back for analysis. Skips (does not
    /// throw on) a blank or malformed line, since a research log may span many
    /// sessions and a half-written final line from a prior crash is expected.</summary>
    internal static IReadOnlyList<W101EnergyGrowthSample> ReadAll(string path)
    {
        var results = new List<W101EnergyGrowthSample>();
        if (!File.Exists(path)) return results;
        foreach (var line in File.ReadLines(path))
        {
            if (string.IsNullOrWhiteSpace(line)) continue;
            try
            {
                if (JsonSerializer.Deserialize<W101EnergyGrowthSample>(line, Json) is { } sample && Valid(sample))
                    results.Add(sample);
            }
            catch (JsonException) { }
        }
        return results;
    }
}
