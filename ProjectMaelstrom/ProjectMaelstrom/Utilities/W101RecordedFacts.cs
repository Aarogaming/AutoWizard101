using System.Text.Json;

namespace ProjectMaelstrom.Utilities;

/// <summary>Pure projection of recorded UI evidence into the shared condition vocabulary.
/// Unknown, conflicting and unavailable readings are omitted, never guessed from scenes.</summary>
internal static class W101RecordedFacts
{
    private static readonly JsonSerializerOptions ReaderOptions = new() { PropertyNameCaseInsensitive = true };

    internal static Dictionary<string, JsonElement> Read(JsonElement reading)
    {
        var facts = new Dictionary<string, JsonElement>();
        if (reading.TryGetProperty("loading", out var loading) && loading.ValueKind == JsonValueKind.True) return facts;
        if (reading.TryGetProperty("stableStates", out var stable) && stable.ValueKind == JsonValueKind.Object &&
            reading.TryGetProperty("states", out var current) && current.ValueKind == JsonValueKind.Object)
            foreach (var name in new[] { "nativeIdle", "dialogue", "menu", "interactionPrompt" })
                if (stable.TryGetProperty(name, out var value) && value.ValueKind is JsonValueKind.True or JsonValueKind.False &&
                    current.TryGetProperty(name, out var latest) && latest.ValueKind == value.ValueKind)
                    facts[name] = value.Clone();
        if (reading.TryGetProperty("stableQuestContext", out var quest) && quest.ValueKind == JsonValueKind.Object &&
            quest.TryGetProperty("objectiveText", out var objective) && objective.ValueKind == JsonValueKind.String)
        {
            facts["quest.objective"] = objective.Clone();
            var intent = W101QuestIntent.Parse(objective.GetString());
            if (intent.IsRecognized)
            {
                facts["quest.action"] = JsonSerializer.SerializeToElement(intent.Action.ToString());
                facts["quest.area"] = JsonSerializer.SerializeToElement(intent.Area);
                facts["quest.target"] = JsonSerializer.SerializeToElement(intent.Target);
            }
        }
        if (TryReadTicks(reading, "statesObservedUtcTicks", out long ticks))
        {
            if (reading.TryGetProperty("resources", out var resources) && resources.ValueKind == JsonValueKind.Object)
                W101ResourceFacts.Add(facts, resources.Deserialize<W101ResourceReading>(ReaderOptions), ticks);
            AddCombatPanels(facts, reading, ticks);
        }
        return facts;
    }

    private static bool TryReadTicks(JsonElement reading, string name, out long ticks)
    {
        ticks = 0;
        return reading.TryGetProperty(name, out var stamp) && stamp.ValueKind == JsonValueKind.Number && stamp.TryGetInt64(out ticks);
    }

    private static void AddCombatPanels(Dictionary<string, JsonElement> facts, JsonElement reading, long acquired)
    {
        if (!reading.TryGetProperty("combatContext", out var context) || context.ValueKind != JsonValueKind.Object ||
            !TryReadTicks(reading, "observedUtcTicks", out var emitted) || emitted > DateTime.MaxValue.Ticks) return;

        bool IsTrue(string name) => reading.TryGetProperty(name, out var flag) && flag.ValueKind == JsonValueKind.True;
        bool hasLoading = reading.TryGetProperty("loading", out var loading);
        if (hasLoading && loading.ValueKind != JsonValueKind.False) return;
        if (reading.TryGetProperty("kind", out var kind))
        {
            if (kind.ValueKind != JsonValueKind.String || !kind.ValueEquals("tree") || !IsTrue("complete") || !IsTrue("combatContextIncluded")) return;
        }
        else if (!hasLoading || !IsTrue("cleanupConfirmed") || !IsTrue("hookRestored") ||
            !reading.TryGetProperty("status", out var status) || status.ValueKind != JsonValueKind.String || !status.ValueEquals("observed")) return;

        // A recording's emission time is its clock. Candidate spell/duel fields do not establish panel visibility.
        W101CombatPanels? panels;
        try { panels = context.Deserialize<W101CombatPanels>(ReaderOptions); }
        catch (JsonException) { return; }
        if (panels is null || !W101UiTreeOperation.ValidCombatPanels(panels, acquired, emitted, emitted)) return;
        facts["combat.hand_visible"] = JsonSerializer.SerializeToElement(panels.HandVisible);
        facts["combat.planning_visible"] = JsonSerializer.SerializeToElement(panels.PlanningVisible);
    }
}
