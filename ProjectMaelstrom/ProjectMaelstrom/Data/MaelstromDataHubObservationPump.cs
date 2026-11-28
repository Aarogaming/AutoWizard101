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

        string? zoneName = ExtractZoneName(reading.PoseCandidate);
        bool inCombat = reading.CombatContext?.PlanningVisible == true || reading.CombatContext?.HandVisible == true;
        long snapshotTicks = reading.StatesObservedUtcTicks > 0 ? reading.StatesObservedUtcTicks : nowTicks;

        PublishTreeSnapshot(
            nowTicks,
            epoch,
            snapshotTicks,
            W101QuestStep.TargetBinding(reading.Target),
            W101FactsMapper.UiProducer,
            zoneName,
            inCombat,
            reading.Resources,
            reading.StableStates,
            reading.StableQuestContext?.ObjectiveText,
            reading.PoseCandidate,
            extraFacts);

        return true;
    }

    internal bool IngestStreamEvent(
        StructuredObservationEvent ev,
        string targetBinding = "w101-subscribed-stream")
    {
        ArgumentNullException.ThrowIfNull(ev);
        long nowTicks = ev.SourceObservedUtcTicks > 0 ? ev.SourceObservedUtcTicks : DateTime.UtcNow.Ticks;

        if (string.Equals(ev.Kind, "loading", StringComparison.OrdinalIgnoreCase))
        {
            if (ev.Loading is not { } loadingState)
                return false;

            lock (_sync)
            {
                if (_wasLoading != loadingState)
                {
                    _wasLoading = loadingState;
                    _transitionEpoch++;
                }
            }
            _hub.PublishLoadingTransition(loadingState, nowTicks);
            return true;
        }

        if (!string.Equals(ev.Kind, "tree", StringComparison.OrdinalIgnoreCase))
            return false;

        long epoch;
        bool emitSettledLoading = false;
        lock (_sync)
        {
            if (ev.Loading == false && _wasLoading)
            {
                _wasLoading = false;
                _transitionEpoch++;
                emitSettledLoading = true;
            }
            epoch = _transitionEpoch;
        }
        if (emitSettledLoading)
            _hub.PublishLoadingTransition(false, nowTicks);

        string? zoneName = ExtractZoneName(ev.PoseCandidate);
        bool inCombat = ev.CombatContext?.PlanningVisible == true || ev.CombatContext?.HandVisible == true;
        long snapshotTicks = ev.StatesObservedUtcTicks is > 0 ? ev.StatesObservedUtcTicks.Value : nowTicks;

        PublishTreeSnapshot(
            nowTicks,
            epoch,
            snapshotTicks,
            string.IsNullOrWhiteSpace(targetBinding) ? "w101-subscribed-stream" : targetBinding,
            W101FactsMapper.UiProducer,
            zoneName,
            inCombat,
            ev.Resources,
            ev.StableStates,
            ev.StableQuestContext?.ObjectiveText,
            ev.PoseCandidate,
            ev.Facts);

        return true;
    }

    private void PublishTreeSnapshot(
        long nowTicks,
        long epoch,
        long snapshotTicks,
        string targetBinding,
        string producer,
        string? zoneName,
        bool inCombat,
        W101ResourceReading? resources,
        IReadOnlyDictionary<string, bool?>? stableStates,
        string? objectiveText,
        W101PoseCandidate? poseCandidate,
        IReadOnlyDictionary<string, JsonElement>? extraFacts)
    {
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
                Source: producer,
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
        W101ResourceFacts.Add(facts, resources, snapshotTicks);

        if (stableStates is not null)
        {
            foreach (var key in new[] { "interactionPrompt", "dialogue", "menu", "nativeIdle" })
            {
                if (stableStates.TryGetValue(key, out var val) && val is not null)
                {
                    facts[key] = JsonSerializer.SerializeToElement(val.Value);
                }
            }
        }

        if (!string.IsNullOrWhiteSpace(objectiveText))
            facts["quest.objective"] = JsonSerializer.SerializeToElement(objectiveText);

        if (poseCandidate?.Position is { } pos)
        {
            facts["player.x"] = JsonSerializer.SerializeToElement(pos.X);
            facts["player.y"] = JsonSerializer.SerializeToElement(pos.Y);
            facts["player.z"] = JsonSerializer.SerializeToElement(pos.Z);
        }
        if (poseCandidate?.YawRadians is { } yaw && double.IsFinite(yaw))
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
            targetBinding,
            new DateTime(snapshotTicks, DateTimeKind.Utc),
            facts,
            producer));
    }

    private static string? ExtractZoneName(W101PoseCandidate? poseCandidate)
    {
        if (poseCandidate?.ZoneCandidate is { ValueKind: JsonValueKind.Object } zObj)
        {
            if (zObj.TryGetProperty("zoneName", out var zn) && zn.ValueKind == JsonValueKind.String && !string.IsNullOrWhiteSpace(zn.GetString()))
                return zn.GetString();
            if (zObj.TryGetProperty("displayName", out var dn) && dn.ValueKind == JsonValueKind.String && !string.IsNullOrWhiteSpace(dn.GetString()))
                return dn.GetString();
        }
        return null;
    }
}
