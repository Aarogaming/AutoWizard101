using System.Text.Json;
using ProjectMaelstrom.Utilities;

namespace ProjectMaelstrom.Data;

/// <summary>
/// Read-only ingestion pump bridging <see cref="W101UiTreeResult"/> readings and
/// <see cref="W101TelemetryData"/> snapshots into <see cref="MaelstromDataHub"/> with
/// fail-closed hook/cleanup guards and monotonic <c>TransitionEpoch</c> tracking.
/// </summary>
internal sealed class MaelstromDataHubObservationPump
{
    private readonly MaelstromDataHub _hub;
    private readonly object _sync = new();
    private long _transitionEpoch = 1;
    private bool _wasLoading;

    internal MaelstromDataHubObservationPump(MaelstromDataHub hub, long initialEpoch = 1)
    {
        _hub = hub ?? throw new ArgumentNullException(nameof(hub));
        _transitionEpoch = Math.Max(1L, initialEpoch);
    }

    internal long CurrentEpoch
    {
        get
        {
            lock (_sync)
            {
                return _transitionEpoch;
            }
        }
    }

    internal bool PollW101TelemetryService(string targetBinding = "wizard101", TimeSpan? maxAge = null)
    {
        if (!W101TelemetryService.TryGetTelemetry(out var telemetry, maxAge) || telemetry is null)
        {
            return false;
        }

        return IngestTelemetry(telemetry, targetBinding, maxAge);
    }

    internal bool IngestTelemetry(
        W101TelemetryData telemetry,
        string targetBinding = "wizard101",
        TimeSpan? maxAge = null)
    {
        if (telemetry is null || !telemetry.IsValid)
        {
            return false;
        }

        var now = DateTime.UtcNow;
        var allowedAge = maxAge ?? TimeSpan.FromSeconds(5);
        if (telemetry.TimestampUtc == default ||
            telemetry.TimestampUtc > now.AddSeconds(2) ||
            now - telemetry.TimestampUtc > allowedAge)
        {
            return false;
        }

        long epoch;
        lock (_sync)
        {
            epoch = _transitionEpoch;
        }

        long observedTicks = telemetry.TimestampUtc.Ticks;
        var tags = new List<string>();
        if (telemetry.InCombat == true)
        {
            tags.Add("combat");
        }

        if (!string.IsNullOrWhiteSpace(telemetry.ZoneId))
        {
            _hub.PublishGrounding(new GroundingSnapshot(
                SchemaVersion: 1,
                TransitionEpoch: epoch,
                Grounded: true,
                PendingPostTransition: false,
                Location: telemetry.ZoneId,
                Source: "telemetry-pump",
                MetaTags: tags,
                SourceObservedUtcTicks: observedTicks,
                GroundedUtcTicks: observedTicks,
                IsStale: false,
                EnergyRegenMonitorActive: false,
                EnergyPercent: telemetry.CurrentEnergy.HasValue && telemetry.MaxEnergy is > 0
                    ? Math.Clamp(100.0 * telemetry.CurrentEnergy.Value / telemetry.MaxEnergy.Value, 0.0, 100.0)
                    : null,
                ReflexRuns: 0,
                ShortTermRuns: 0,
                LongTermRuns: 0));
        }

        var facts = new Dictionary<string, JsonElement>(StringComparer.OrdinalIgnoreCase);
        if (telemetry.CurrentHealth is { } hp)
            facts["health"] = JsonSerializer.SerializeToElement((double)hp);
        if (telemetry.MaxHealth is > 0 and var maxHp)
            facts["health.max"] = JsonSerializer.SerializeToElement((double)maxHp);
        if (telemetry.CurrentMana is { } mana)
            facts["mana"] = JsonSerializer.SerializeToElement((double)mana);
        if (telemetry.MaxMana is > 0 and var maxMana)
            facts["mana.max"] = JsonSerializer.SerializeToElement((double)maxMana);
        if (telemetry.CurrentEnergy is { } energy)
            facts["energy"] = JsonSerializer.SerializeToElement((double)energy);
        if (telemetry.MaxEnergy is > 0 and var maxEnergy)
            facts["energy.max"] = JsonSerializer.SerializeToElement((double)maxEnergy);
        if (telemetry.HasPosition)
        {
            facts["player.x"] = JsonSerializer.SerializeToElement(telemetry.X!.Value);
            facts["player.y"] = JsonSerializer.SerializeToElement(telemetry.Y!.Value);
            facts["player.z"] = JsonSerializer.SerializeToElement(telemetry.Z!.Value);
        }
        if (telemetry.Yaw is { } yaw && double.IsFinite(yaw))
            facts["player.yaw"] = JsonSerializer.SerializeToElement(yaw);
        if (!string.IsNullOrWhiteSpace(telemetry.ZoneId))
            facts["zone"] = JsonSerializer.SerializeToElement(telemetry.ZoneId);

        _hub.PublishFacts(new JobFacts(
            "wizard101",
            targetBinding,
            telemetry.TimestampUtc,
            facts,
            "telemetry-pump"));

        return true;
    }

    internal bool IngestUiTree(
        W101UiTreeResult reading,
        IReadOnlyDictionary<string, JsonElement>? extraFacts = null)
    {
        ArgumentNullException.ThrowIfNull(reading);
        long nowTicks = reading.ObservedUtcTicks > 0 ? reading.ObservedUtcTicks : DateTime.UtcNow.Ticks;

        if (reading.Loading == true)
        {
            lock (_sync)
            {
                if (!_wasLoading)
                {
                    _wasLoading = true;
                    _transitionEpoch++;
                }
            }
            _hub.PublishLoadingTransition(true, nowTicks);
            return true;
        }

        // Fail closed if the UI reader did not verify hook restoration and disconnect cleanup.
        if (reading.Status != "observed" || !reading.CleanupConfirmed || !reading.HookRestored || reading.Loading != false)
        {
            return false;
        }

        long epoch;
        lock (_sync)
        {
            if (_wasLoading)
            {
                _wasLoading = false;
                _transitionEpoch++;
            }
            epoch = _transitionEpoch;
        }

        _hub.PublishLoadingTransition(false, nowTicks);

        string? zoneName = ExtractZoneName(reading);
        bool inCombat = reading.CombatContext?.PlanningVisible == true || reading.CombatContext?.HandVisible == true;
        var tags = new List<string>();
        if (inCombat)
        {
            tags.Add("combat");
        }

        if (!string.IsNullOrWhiteSpace(zoneName))
        {
            _hub.PublishGrounding(new GroundingSnapshot(
                SchemaVersion: 1,
                TransitionEpoch: epoch,
                Grounded: true,
                PendingPostTransition: false,
                Location: zoneName,
                Source: W101FactsMapper.UiProducer,
                MetaTags: tags,
                SourceObservedUtcTicks: nowTicks,
                GroundedUtcTicks: nowTicks,
                IsStale: false,
                EnergyRegenMonitorActive: false,
                EnergyPercent: null,
                ReflexRuns: 0,
                ShortTermRuns: 0,
                LongTermRuns: 0));
        }

        var facts = new Dictionary<string, JsonElement>(StringComparer.OrdinalIgnoreCase);
        long snapshotTicks = reading.StatesObservedUtcTicks > 0 ? reading.StatesObservedUtcTicks : nowTicks;
        W101ResourceFacts.Add(facts, reading.Resources, snapshotTicks);

        foreach (var key in new[] { "interactionPrompt", "dialogue", "menu", "nativeIdle" })
        {
            if (reading.StableStates.TryGetValue(key, out var val) && val is not null)
            {
                facts[key] = JsonSerializer.SerializeToElement(val.Value);
            }
        }

        if (!string.IsNullOrWhiteSpace(reading.StableQuestContext?.ObjectiveText))
            facts["quest.objective"] = JsonSerializer.SerializeToElement(reading.StableQuestContext.ObjectiveText);

        if (reading.PoseCandidate?.Position is { } pos)
        {
            facts["player.x"] = JsonSerializer.SerializeToElement(pos.X);
            facts["player.y"] = JsonSerializer.SerializeToElement(pos.Y);
            facts["player.z"] = JsonSerializer.SerializeToElement(pos.Z);
        }
        if (reading.PoseCandidate?.YawRadians is { } yaw && double.IsFinite(yaw))
            facts["player.yaw"] = JsonSerializer.SerializeToElement(yaw);
        if (!string.IsNullOrWhiteSpace(zoneName))
            facts["zone"] = JsonSerializer.SerializeToElement(zoneName);

        if (extraFacts is not null)
        {
            foreach (var kv in extraFacts)
            {
                facts[kv.Key] = kv.Value;
            }
        }

        _hub.PublishFacts(new JobFacts(
            "wizard101",
            W101QuestStep.TargetBinding(reading.Target),
            new DateTime(snapshotTicks, DateTimeKind.Utc),
            facts,
            W101FactsMapper.UiProducer));

        return true;
    }

    private static string? ExtractZoneName(W101UiTreeResult reading)
    {
        if (reading.PoseCandidate?.ZoneCandidate is { ValueKind: JsonValueKind.Object } zObj)
        {
            if (zObj.TryGetProperty("zoneName", out var zn) && zn.ValueKind == JsonValueKind.String && !string.IsNullOrWhiteSpace(zn.GetString()))
                return zn.GetString();
            if (zObj.TryGetProperty("displayName", out var dn) && dn.ValueKind == JsonValueKind.String && !string.IsNullOrWhiteSpace(dn.GetString()))
                return dn.GetString();
        }
        return null;
    }
}
