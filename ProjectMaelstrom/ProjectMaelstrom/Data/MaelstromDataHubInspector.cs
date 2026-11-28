using System.Text;
using System.Text.Json;
using System.Text.Json.Serialization;

namespace ProjectMaelstrom.Data;

internal sealed record DataHubEventRecord(
    [property: JsonPropertyName("sequence")] long Sequence,
    [property: JsonPropertyName("timestamp_utc")] DateTime TimestampUtc,
    [property: JsonPropertyName("changed_topics")] string ChangedTopics,
    [property: JsonPropertyName("transition_epoch")] long TransitionEpoch,
    [property: JsonPropertyName("zone")] string Zone,
    [property: JsonPropertyName("active_quest_target")] string? ActiveQuestTarget,
    [property: JsonPropertyName("active_action_kind")] string? ActiveActionKind,
    [property: JsonPropertyName("dispatch_state")] string DispatchState,
    [property: JsonPropertyName("last_receipt_action")] string? LastReceiptAction,
    [property: JsonPropertyName("anchor_count")] int AnchorCount);

internal sealed record DataHubTopicCounters(
    [property: JsonPropertyName("total_events")] long TotalEvents,
    [property: JsonPropertyName("context_events")] long ContextEvents,
    [property: JsonPropertyName("knowledge_events")] long KnowledgeEvents,
    [property: JsonPropertyName("intent_events")] long IntentEvents,
    [property: JsonPropertyName("resources_events")] long ResourcesEvents,
    [property: JsonPropertyName("actions_events")] long ActionsEvents,
    [property: JsonPropertyName("governance_events")] long GovernanceEvents);

internal sealed record DataHubInspectionReport(
    [property: JsonPropertyName("sequence")] long Sequence,
    [property: JsonPropertyName("transition_epoch")] long TransitionEpoch,
    [property: JsonPropertyName("stale")] bool Stale,
    [property: JsonPropertyName("loading")] bool Loading,
    [property: JsonPropertyName("grounded")] bool Grounded,
    [property: JsonPropertyName("zone")] string Zone,
    [property: JsonPropertyName("counters")] DataHubTopicCounters Counters,
    [property: JsonPropertyName("context")] DataContextSnapshot? Context,
    [property: JsonPropertyName("knowledge_summary")] object KnowledgeSummary,
    [property: JsonPropertyName("intent")] DataIntentSnapshot? Intent,
    [property: JsonPropertyName("resources")] DataResourcesSnapshot? Resources,
    [property: JsonPropertyName("actions")] DataActionsSnapshot? Actions,
    [property: JsonPropertyName("governance")] DataGovernanceSnapshot? Governance,
    [property: JsonPropertyName("recent_events")] IReadOnlyList<DataHubEventRecord> RecentEvents);

/// <summary>
/// Thread-safe, bounded <see cref="DataTopic.All"/> subscriber that tracks categorized
/// Maelstrom Data Service revisions, topic event counts, and recent transitions without
/// modifying Hub freshness timestamps.
/// </summary>
internal sealed class MaelstromDataHubInspector : IDisposable
{
    private readonly object _sync = new();
    private readonly Queue<DataHubEventRecord> _recentEvents = new();
    private readonly int _capacity;
    private readonly IDisposable _subscription;
    private long _totalEvents;
    private long _contextEvents;
    private long _knowledgeEvents;
    private long _intentEvents;
    private long _resourcesEvents;
    private long _actionsEvents;
    private long _governanceEvents;
    private bool _disposed;

    internal MaelstromDataHubInspector(MaelstromDataHub hub, int capacity = 64)
    {
        ArgumentNullException.ThrowIfNull(hub);
        if (capacity is < 1 or > 512)
            throw new ArgumentOutOfRangeException(nameof(capacity), "Inspector capacity must be 1..512.");

        _capacity = capacity;
        _subscription = hub.SubscribeTopics(DataTopic.All, OnDataServiceEvent);
    }

    internal IReadOnlyList<DataHubEventRecord> RecentEvents
    {
        get
        {
            lock (_sync)
            {
                return _recentEvents.ToArray();
            }
        }
    }

    internal DataHubTopicCounters SnapshotCounters()
    {
        lock (_sync)
        {
            return new DataHubTopicCounters(
                TotalEvents: _totalEvents,
                ContextEvents: _contextEvents,
                KnowledgeEvents: _knowledgeEvents,
                IntentEvents: _intentEvents,
                ResourcesEvents: _resourcesEvents,
                ActionsEvents: _actionsEvents,
                GovernanceEvents: _governanceEvents);
        }
    }

    internal DataHubInspectionReport BuildInspectionReport(
        DataBorrow borrow,
        int maxRecentEvents = 16,
        long? nowUtcTicks = null)
    {
        ArgumentNullException.ThrowIfNull(borrow);
        int boundedEvents = Math.Clamp(maxRecentEvents, 1, _capacity);
        long nowTicks = nowUtcTicks ?? DateTime.UtcNow.Ticks;

        DataHubTopicCounters counters;
        DataHubEventRecord[] recent;
        lock (_sync)
        {
            counters = new DataHubTopicCounters(
                TotalEvents: _totalEvents,
                ContextEvents: _contextEvents,
                KnowledgeEvents: _knowledgeEvents,
                IntentEvents: _intentEvents,
                ResourcesEvents: _resourcesEvents,
                ActionsEvents: _actionsEvents,
                GovernanceEvents: _governanceEvents);
            recent = _recentEvents.TakeLast(boundedEvents).ToArray();
        }

        var knowledge = borrow.KnowledgeDomain;
        var knowledgeSummary = new
        {
            revision = knowledge?.Revision ?? 0,
            game_id = knowledge?.GameId ?? "wizard101",
            pack_version = knowledge?.PackVersion ?? 1,
            anchor_count = knowledge?.AnchorCount ?? 0,
            has_world_topology = !string.IsNullOrWhiteSpace(knowledge?.WorldTopologyJson ?? borrow.WorldTopologyPackJson),
            has_combat_knowledge = !string.IsNullOrWhiteSpace(knowledge?.CombatKnowledgeJson ?? borrow.CombatKnowledgePackJson),
            has_synthesized_cards = !string.IsNullOrWhiteSpace(knowledge?.SynthesizedCardsJson ?? borrow.SynthesizedCardsJson),
            distilled_anchors = knowledge?.DistilledAnchors ?? Array.Empty<string>(),
            distilled_encounters = knowledge?.DistilledEncounters ?? Array.Empty<string>(),
        };

        return new DataHubInspectionReport(
            Sequence: borrow.Sequence,
            TransitionEpoch: borrow.TransitionEpoch,
            Stale: borrow.IsStale(nowTicks),
            Loading: borrow.Loading,
            Grounded: borrow.Grounded,
            Zone: borrow.ContextDomain?.Zone ?? borrow.Location ?? "Unknown",
            Counters: counters,
            Context: borrow.ContextDomain,
            KnowledgeSummary: knowledgeSummary,
            Intent: borrow.IntentDomain,
            Resources: borrow.ResourcesDomain,
            Actions: borrow.ActionsDomain,
            Governance: borrow.GovernanceDomain,
            RecentEvents: recent);
    }

    internal string BuildReportJson(
        DataBorrow borrow,
        int maxRecentEvents = 16,
        long? nowUtcTicks = null)
    {
        var report = BuildInspectionReport(borrow, maxRecentEvents, nowUtcTicks);
        return JsonSerializer.Serialize(report, MaelstromDataHub.DataDomainJsonOptions);
    }

    internal string BuildSummaryText(DataBorrow borrow, long? nowUtcTicks = null)
    {
        var report = BuildInspectionReport(borrow, maxRecentEvents: 4, nowUtcTicks: nowUtcTicks);
        var sb = new StringBuilder();
        sb.AppendLine($"DataHub seq={report.Sequence} epoch={report.TransitionEpoch} stale={report.Stale} loading={report.Loading} zone={report.Zone}");
        sb.AppendLine($"Events total={report.Counters.TotalEvents} [ctx={report.Counters.ContextEvents}, know={report.Counters.KnowledgeEvents}, intent={report.Counters.IntentEvents}, res={report.Counters.ResourcesEvents}, act={report.Counters.ActionsEvents}, gov={report.Counters.GovernanceEvents}]");
        if (report.Intent is { } intent)
        {
            sb.AppendLine($"Intent stage={intent.ProgressionStage} questTarget={intent.ActiveQuestTarget ?? "-"} deck={intent.TargetDeckTag} stalls={intent.ConsecutiveNavStalls}");
        }
        if (report.Resources is { } res)
        {
            sb.AppendLine($"Resources hp={res.HealthRatio:P0} mana={res.ManaRatio:P0} energy={res.EnergyCurrent}/{res.EnergyMax} gold={res.GoldCurrent}/{res.GoldMax} bag={res.BackpackUsed}/{res.BackpackMax}");
        }
        if (report.Governance is { } gov)
        {
            sb.AppendLine($"Governance mode={gov.OperatingMode} dispatch={gov.DispatchState} mayDispatch={gov.MayDispatch} crownBlocked={gov.CrownPromptsBlocked} snacksAuth={gov.SnackFeedingAuthorized}");
        }
        if (report.Actions is { } act)
        {
            sb.AppendLine($"Actions active={act.ActiveActionKind ?? "-"} lastReceipt={act.LastReceiptAction ?? "-"} ({act.LastReceiptSummary ?? "-"})");
        }
        return sb.ToString().TrimEnd();
    }

    private void OnDataServiceEvent(DataServiceEvent ev)
    {
        lock (_sync)
        {
            if (_disposed)
            {
                return;
            }

            _totalEvents++;
            if ((ev.ChangedTopics & DataTopic.Context) != 0) _contextEvents++;
            if ((ev.ChangedTopics & DataTopic.Knowledge) != 0) _knowledgeEvents++;
            if ((ev.ChangedTopics & DataTopic.Intent) != 0) _intentEvents++;
            if ((ev.ChangedTopics & DataTopic.Resources) != 0) _resourcesEvents++;
            if ((ev.ChangedTopics & DataTopic.Actions) != 0) _actionsEvents++;
            if ((ev.ChangedTopics & DataTopic.Governance) != 0) _governanceEvents++;

            var borrow = ev.Borrow;
            var record = new DataHubEventRecord(
                Sequence: ev.Sequence,
                TimestampUtc: DateTime.UtcNow,
                ChangedTopics: ev.ChangedTopics.ToString(),
                TransitionEpoch: borrow.TransitionEpoch,
                Zone: borrow.ContextDomain?.Zone ?? borrow.Location ?? "Unknown",
                ActiveQuestTarget: borrow.IntentDomain?.ActiveQuestTarget,
                ActiveActionKind: borrow.ActionsDomain?.ActiveActionKind,
                DispatchState: borrow.GovernanceDomain?.DispatchState ?? "Idle",
                LastReceiptAction: borrow.ActionsDomain?.LastReceiptAction,
                AnchorCount: borrow.KnowledgeDomain?.AnchorCount ?? 0);

            _recentEvents.Enqueue(record);
            while (_recentEvents.Count > _capacity)
            {
                _recentEvents.Dequeue();
            }
        }
    }

    public void Dispose()
    {
        lock (_sync)
        {
            if (_disposed)
            {
                return;
            }
            _disposed = true;
            _recentEvents.Clear();
        }
        _subscription.Dispose();
    }
}
