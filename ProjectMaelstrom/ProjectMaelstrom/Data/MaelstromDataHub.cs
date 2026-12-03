using System.Diagnostics;
using System.Globalization;
using System.Text.Json;
using System.Threading.Channels;
using ProjectMaelstrom.Utilities;
using ProjectMaelstrom.Vision;

namespace ProjectMaelstrom.Data;

internal sealed class IsolatedTopicSubscription : IDisposable
{
    internal sealed record Envelope(DataServiceEvent Event, long EnqueuedStopwatchTicks);

    private readonly Channel<Envelope> _channel;
    private readonly IDisposable _upstream;
    private readonly CancellationTokenSource _cts = new();
    private readonly Task _worker;
    private readonly double? _maxFreshnessMs;
    private long _enqueuedCount;
    private long _processedCount;
    private long _droppedCount;
    private long _staleRejectedCount;
    private double _maxQueueAgeMs;
    private long _disposed;

    internal IsolatedTopicSubscription(
        Func<Action<DataServiceEvent>, IDisposable> subscribeUpstream,
        Func<DataServiceEvent, CancellationToken, Task> asyncHandler,
        int capacity = 64,
        double? maxFreshnessMs = null)
    {
        ArgumentNullException.ThrowIfNull(subscribeUpstream);
        ArgumentNullException.ThrowIfNull(asyncHandler);

        _maxFreshnessMs = maxFreshnessMs;
        var opts = new BoundedChannelOptions(Math.Max(1, capacity))
        {
            SingleReader = true,
            SingleWriter = false,
            FullMode = BoundedChannelFullMode.DropOldest,
        };
        _channel = Channel.CreateBounded<Envelope>(opts, _ => Interlocked.Increment(ref _droppedCount));
        _worker = Task.Run(() => ConsumeLoopAsync(asyncHandler));
        _upstream = subscribeUpstream(evt =>
        {
            if (Volatile.Read(ref _disposed) != 0)
                return;
            if (_channel.Writer.TryWrite(new Envelope(evt, Stopwatch.GetTimestamp())))
            {
                Interlocked.Increment(ref _enqueuedCount);
            }
            else
            {
                Interlocked.Increment(ref _droppedCount);
            }
        });
    }

    internal long EnqueuedCount => Interlocked.Read(ref _enqueuedCount);
    internal long ProcessedCount => Interlocked.Read(ref _processedCount);
    internal long DroppedCount => Interlocked.Read(ref _droppedCount);
    internal long StaleRejectedCount => Interlocked.Read(ref _staleRejectedCount);
    internal double MaxQueueAgeMs => Volatile.Read(ref _maxQueueAgeMs);

    private async Task ConsumeLoopAsync(Func<DataServiceEvent, CancellationToken, Task> asyncHandler)
    {
        try
        {
            while (await _channel.Reader.WaitToReadAsync(_cts.Token).ConfigureAwait(false))
            {
                while (_channel.Reader.TryRead(out var env))
                {
                    double ageMs = (Stopwatch.GetTimestamp() - env.EnqueuedStopwatchTicks) * 1000.0 / Stopwatch.Frequency;
                    double currentMax = Volatile.Read(ref _maxQueueAgeMs);
                    if (ageMs > currentMax)
                        Volatile.Write(ref _maxQueueAgeMs, ageMs);

                    if (_maxFreshnessMs is { } limit && ageMs > limit)
                    {
                        Interlocked.Increment(ref _staleRejectedCount);
                        continue;
                    }

                    await asyncHandler(env.Event, _cts.Token).ConfigureAwait(false);
                    Interlocked.Increment(ref _processedCount);
                }
            }
        }
        catch (OperationCanceledException) when (_cts.IsCancellationRequested)
        {
        }
    }

    internal async Task<bool> DrainAsync(TimeSpan timeout)
    {
        long deadline = Stopwatch.GetTimestamp() + (long)(timeout.TotalSeconds * Stopwatch.Frequency);
        while (Stopwatch.GetTimestamp() < deadline)
        {
            if (_channel.Reader.Count == 0 &&
                ProcessedCount + StaleRejectedCount + DroppedCount >= EnqueuedCount)
            {
                return true;
            }
            await Task.Delay(5).ConfigureAwait(false);
        }
        return _channel.Reader.Count == 0;
    }

    public void Dispose()
    {
        if (Interlocked.Exchange(ref _disposed, 1) == 0)
        {
            _upstream.Dispose();
            _channel.Writer.TryComplete();
            _cts.Cancel();
            try { _worker.Wait(TimeSpan.FromMilliseconds(250)); } catch { }
            _cts.Dispose();
        }
    }
}

[Flags]
internal enum MissingWizardVitals
{
    None = 0,
    Health = 1,
    Mana = 2,
    Potions = 4,
    All = Health | Mana | Potions
}

/// <summary>
/// Read-only borrowed view of the current truth owned by <see cref="MaelstromDataHub"/>.
/// Output modules (Navigation, Actions, Learning) borrow truth via this snapshot and
/// cannot mutate hub state.
/// </summary>
internal sealed record DataBorrow(
    long Sequence,
    long TransitionEpoch,
    long ObservedUtcTicks,
    int MaxStalenessMs,
    bool Loading,
    bool Grounded,
    string? Location,
    IReadOnlyList<string> MetaTags,
    VisionObservationEvent? LatestVision,
    JobFacts? LatestFacts,
    string? CombatKnowledgePackJson = null,
    string? WorldTopologyPackJson = null,
    long? LatestFactsEpoch = null,
    string? SynthesizedCardsJson = null,
    DataContextSnapshot? ContextDomain = null,
    DataKnowledgeSnapshot? KnowledgeDomain = null,
    DataIntentSnapshot? IntentDomain = null,
    DataResourcesSnapshot? ResourcesDomain = null,
    DataActionsSnapshot? ActionsDomain = null,
    DataGovernanceSnapshot? GovernanceDomain = null,
    DataTopic LastChangedTopics = DataTopic.None,
    MissingWizardVitals? MissingOwnerVitals = null,
    long? CombatObservedUtcTicks = null)
{
    internal Func<bool>? FactsBindingCurrent { get; init; }
    internal bool InCombat => ContextDomain?.InCombat == true ||
        (CombatObservedUtcTicks is null && MetaTags.Any(MaelstromDataHub.IsCombatTag));
    internal bool IsStale(long nowUtcTicks) =>
        ObservedUtcTicks <= 0 ||
        nowUtcTicks - ObservedUtcTicks > TimeSpan.FromMilliseconds(MaxStalenessMs).Ticks;

    internal bool CanAct(long nowUtcTicks, long expectedEpoch) =>
        !Loading && TransitionEpoch == expectedEpoch && !IsStale(nowUtcTicks);
}

/// <summary>
/// Single-owner Input/Data truth hub. Owns writes from <see cref="MaelstromVisionEngine"/>,
/// telemetry subscribers, and <see cref="MaelstromRustBridge"/>, and issues immutable,
/// epoch-fenced <see cref="DataBorrow"/> snapshots to output modules.
/// </summary>
internal sealed class MaelstromDataHub : IDisposable
{
    internal static readonly JsonSerializerOptions DataDomainJsonOptions = new()
    {
        PropertyNameCaseInsensitive = true,
        DefaultIgnoreCondition = System.Text.Json.Serialization.JsonIgnoreCondition.WhenWritingNull,
    };

    private static readonly Lazy<string?> DefaultCombatKnowledgeLazy = new(() =>
    {
        string json = MaelstromRustBridge.DefaultCombatKnowledgePackJson();
        return string.IsNullOrWhiteSpace(json) ? null : json;
    });

    private static readonly Lazy<string?> DefaultWorldTopologyLazy = new(() =>
    {
        string json = MaelstromRustBridge.DefaultWorldTopologyPackJson();
        return string.IsNullOrWhiteSpace(json) ? null : json;
    });

    private static readonly Lazy<int> DefaultWorldTopologyAnchorCountLazy =
        new(() => CountTopologyAnchors(DefaultWorldTopologyLazy.Value));

    private sealed record TopicSubscription(long Id, DataTopic Topics, Action<DataServiceEvent> Listener);

    private sealed class SubscriptionToken(MaelstromDataHub owner, long id) : IDisposable
    {
        private long _disposed;

        public void Dispose()
        {
            if (Interlocked.Exchange(ref _disposed, 1) == 0)
            {
                owner.UnsubscribeTopic(id);
            }
        }
    }

    private readonly object _ownerGate = new();
    private readonly List<Action<DataBorrow>> _borrowers = [];
    private readonly List<TopicSubscription> _topicSubscribers = [];
    private readonly int _maxStalenessMs;

    private long _nextSubscriptionId;
    private long _sequence;
    private long _transitionEpoch = 1;
    private long _observedUtcTicks;
    private bool _loading;
    private bool _grounded;
    private string? _location;
    private IReadOnlyList<string> _metaTags = Array.Empty<string>();
    private VisionObservationEvent? _latestVision;
    private JobFacts? _latestFacts;
    private Func<bool>? _factsBindingCurrent;
    internal readonly AsyncLocal<Func<bool>?> PublishingBinding = new();
    // Parallel card reads stage partial observations until the whole dependency set is available.
    internal readonly AsyncLocal<Action<JobFacts>?> StageProviderFacts = new();
    private long? _latestFactsEpoch;
    private W101WizardSubject? _factWizard;
    private MissingWizardVitals? _missingOwnerVitals;
    private long _ownerBoundaryUtcTicks;
    private enum CombatSource { Tag, Panel, Confirmed }
    private (long Ticks, bool Active, CombatSource Source)? _combatObservation;
    private string? _combatTarget;
    private string? _combatKnowledgePackJson;
    private string? _worldTopologyPackJson;
    private string? _synthesizedCardsJson;

    private DataContextSnapshot _contextDomain = new();
    private DataKnowledgeSnapshot _knowledgeDomain = new();
    private DataIntentSnapshot _intentDomain = new();
    private DataResourcesSnapshot _resourcesDomain = new();
    private DataActionsSnapshot _actionsDomain = new();
    private DataGovernanceSnapshot _governanceDomain = new();
    private DataTopic _lastChangedTopics = DataTopic.None;
    private MaelstromSessionRecorder? _sessionRecorder;
    private IsolatedTopicSubscription? _recorderSubscription;

    internal MaelstromVisionEngine Vision { get; }
    internal MaelstromRustBridge? Bridge { get; }
    internal MaelstromUnifiedHost.MaelstromDataSubscriber? Subscriber { get; }

    internal MaelstromDataHub(
        MaelstromVisionEngine? vision = null,
        MaelstromRustBridge? bridge = null,
        MaelstromUnifiedHost.MaelstromDataSubscriber? subscriber = null,
        int maxStalenessMs = 5000,
        bool seedDefaultW101Packs = true)
    {
        _maxStalenessMs = Math.Max(50, maxStalenessMs);
        Bridge = bridge;
        Subscriber = subscriber;
        Vision = vision ?? new MaelstromVisionEngine(dataService: bridge, dataSubscriber: subscriber);

        if (seedDefaultW101Packs)
        {
            _combatKnowledgePackJson = DefaultCombatKnowledgeLazy.Value;
            _worldTopologyPackJson = DefaultWorldTopologyLazy.Value;
            _knowledgeDomain = new DataKnowledgeSnapshot(
                Revision: 1,
                GameId: "wizard101",
                PackVersion: 1,
                WorldTopologyJson: _worldTopologyPackJson,
                CombatKnowledgeJson: _combatKnowledgePackJson,
                AnchorCount: DefaultWorldTopologyAnchorCountLazy.Value);

            if (Bridge is { IsCreated: true })
            {
                SyncDomainToBridge(Bridge, DataTopic.Knowledge, _knowledgeDomain);
                SyncDomainToBridge(Bridge, DataTopic.Governance, _governanceDomain);
            }
        }

        Vision.Subscribe(OnVisionEvent);
        Subscriber?.Subscribe(OnDataServiceFacts);
    }

    /// <summary>
    /// Registers a read-only borrower callback notified whenever the owner publishes new truth.
    /// </summary>
    internal void RegisterBorrower(Action<DataBorrow> borrower)
    {
        ArgumentNullException.ThrowIfNull(borrower);
        lock (_ownerGate) _borrowers.Add(borrower);
    }

    /// <summary>
    /// Subscribes to categorized domain updates matching <paramref name="topics"/>.
    /// </summary>
    internal IDisposable SubscribeTopics(
        DataTopic topics,
        Action<DataServiceEvent> listener,
        bool replayCurrent = false)
    {
        ArgumentNullException.ThrowIfNull(listener);

        long id;
        DataBorrow currentBorrow;
        lock (_ownerGate)
        {
            id = ++_nextSubscriptionId;
            _topicSubscribers.Add(new TopicSubscription(id, topics, listener));
            currentBorrow = BuildBorrowLocked();
        }

        if (replayCurrent)
        {
            listener(new DataServiceEvent(currentBorrow.Sequence, topics, currentBorrow));
        }

        return new SubscriptionToken(this, id);
    }

    /// <summary>
    /// Registers an isolated async subscriber backed by a bounded <c>DropOldest</c> channel so slow
    /// OCR/recording consumers never stall <c>DataHub</c> publication, while tracking queue age,
    /// dropped events, and freshness at decision time.
    /// </summary>
    internal IsolatedTopicSubscription SubscribeTopicsIsolated(
        DataTopic topics,
        Func<DataServiceEvent, CancellationToken, Task> asyncListener,
        int capacity = 64,
        double? maxFreshnessMs = null,
        bool replayCurrent = false)
    {
        ArgumentNullException.ThrowIfNull(asyncListener);
        return new IsolatedTopicSubscription(
            syncCb => SubscribeTopics(topics, syncCb, replayCurrent),
            asyncListener,
            capacity,
            maxFreshnessMs);
    }

    /// <summary>
    /// Attaches an opt-in, bounded, sanitized JSONL session recorder off the inline publication
    /// hot path via <see cref="SubscribeTopicsIsolated"/>. Passing null detaches and disposes the subscription.
    /// </summary>
    internal void AttachSessionRecorder(MaelstromSessionRecorder? recorder, int channelCapacity = 128)
    {
        IsolatedTopicSubscription? oldSub;
        lock (_ownerGate)
        {
            oldSub = _recorderSubscription;
            _recorderSubscription = null;
            _sessionRecorder = recorder;
            if (recorder is not null)
            {
                _recorderSubscription = SubscribeTopicsIsolated(
                    DataTopic.All,
                    (ev, _) =>
                    {
                        recorder.WriteDomainEvent(
                            ev.ChangedTopics.ToString(),
                            ev.Sequence,
                            ev.Borrow.TransitionEpoch,
                            ev.Borrow.ObservedUtcTicks,
                            ev.Borrow.Location,
                            ev.Borrow.Loading);
                        return Task.CompletedTask;
                    },
                    capacity: channelCapacity,
                    replayCurrent: false);
            }
        }
        oldSub?.Dispose();
    }

    /// <summary>
    /// Emits a versioned <see cref="MaelstromDecisionRecordDto"/> to the attached session recorder
    /// when active (validated against Rust FFI when available).
    /// </summary>
    internal bool RecordDecision(MaelstromDecisionRecordDto record, bool requireFfiValidation = false)
    {
        MaelstromSessionRecorder? rec;
        lock (_ownerGate)
            rec = _sessionRecorder;
        return rec is not null && rec.WriteDecisionRecord(record, requireFfiValidation);
    }

    /// <summary>
    /// Issues an immutable, read-only <see cref="DataBorrow"/> of the current hub truth.
    /// </summary>
    internal DataBorrow Borrow()
    {
        lock (_ownerGate)
            return BuildBorrowLocked();
    }

    internal DataBorrow PublishLoadingTransition(bool loading, long observedUtcTicks)
    {
        DataBorrow borrow;
        Action<DataBorrow>[] listeners;
        Action<DataServiceEvent>[] topicListeners;
        DataContextSnapshot contextSnapshot;
        lock (_ownerGate)
        {
            if (loading != _loading)
            {
                _transitionEpoch++;
                if (loading) _grounded = false;
            }
            _loading = loading;
            _observedUtcTicks = Math.Max(_observedUtcTicks, observedUtcTicks);
            _contextDomain = _contextDomain with
            {
                Revision = _contextDomain.Revision + 1,
                TransitionEpoch = _transitionEpoch,
                ObservedMs = TicksToMs(_observedUtcTicks),
                Loading = _loading,
                Grounded = _grounded,
            };
            _sequence++;
            _lastChangedTopics = DataTopic.Context;
            contextSnapshot = _contextDomain;
            borrow = BuildBorrowLocked();
            listeners = _borrowers.ToArray();
            topicListeners = SnapshotTopicListenersLocked(DataTopic.Context);
        }

        SyncDomainToBridge(Bridge, DataTopic.Context, contextSnapshot);
        NotifyAll(borrow, DataTopic.Context, topicListeners, listeners);
        return borrow;
    }

    internal DataBorrow PublishGrounding(GroundingSnapshot grounding)
    {
        ArgumentNullException.ThrowIfNull(grounding);
        DataBorrow borrow;
        Action<DataBorrow>[] listeners;
        Action<DataServiceEvent>[] topicListeners;
        DataContextSnapshot contextSnapshot;
        lock (_ownerGate)
        {
            if (_ownerBoundaryUtcTicks > 0 && grounding.SourceObservedUtcTicks < _ownerBoundaryUtcTicks)
                return BuildBorrowLocked();
            var metaTags = grounding.MetaTags ?? Array.Empty<string>();
            bool inCombat = ResolveTaggedCombat(ref metaTags, grounding.SourceObservedUtcTicks);
            _transitionEpoch = Math.Max(_transitionEpoch, grounding.TransitionEpoch);
            _grounded = grounding.Grounded;
            _location = grounding.Location;
            _metaTags = metaTags;
            _observedUtcTicks = Math.Max(
                _observedUtcTicks,
                grounding.SourceObservedUtcTicks > 0 ? grounding.SourceObservedUtcTicks : DateTime.UtcNow.Ticks);

            string? tutorialPrompt = ReadTagSuffix(metaTags, "tutorial:");
            bool tutorialActive = HasTag(metaTags, "tutorial") || !string.IsNullOrWhiteSpace(tutorialPrompt);

            _contextDomain = _contextDomain with
            {
                Revision = _contextDomain.Revision + 1,
                TransitionEpoch = _transitionEpoch,
                ObservedMs = TicksToMs(_observedUtcTicks),
                Loading = _loading,
                Grounded = _grounded,
                Zone = !string.IsNullOrWhiteSpace(grounding.Location) ? grounding.Location! : _contextDomain.Zone,
                InCombat = inCombat,
                InDungeonInstance = HasTag(metaTags, "dungeon", "instance"),
                TutorialActive = tutorialActive,
                TutorialPromptId = tutorialPrompt,
                MetaTags = metaTags,
            };
            _sequence++;
            _lastChangedTopics = DataTopic.Context;
            contextSnapshot = _contextDomain;
            borrow = BuildBorrowLocked();
            listeners = _borrowers.ToArray();
            topicListeners = SnapshotTopicListenersLocked(DataTopic.Context);
        }

        SyncDomainToBridge(Bridge, DataTopic.Context, contextSnapshot);
        NotifyAll(borrow, DataTopic.Context, topicListeners, listeners);
        return borrow;
    }

    internal DataBorrow PublishFacts(JobFacts facts)
    {
        ArgumentNullException.ThrowIfNull(facts);
        OnDataServiceFacts(facts);
        return Borrow();
    }

    internal DataBorrow PublishCombatKnowledgePack(string? combatKnowledgeJson)
    {
        DataBorrow borrow;
        Action<DataBorrow>[] listeners;
        Action<DataServiceEvent>[] topicListeners;
        DataKnowledgeSnapshot knowledgeSnapshot;
        lock (_ownerGate)
        {
            _combatKnowledgePackJson = string.IsNullOrWhiteSpace(combatKnowledgeJson) ? null : combatKnowledgeJson;
            _knowledgeDomain = _knowledgeDomain with
            {
                Revision = _knowledgeDomain.Revision + 1,
                CombatKnowledgeJson = _combatKnowledgePackJson,
            };
            _sequence++;
            _lastChangedTopics = DataTopic.Knowledge;
            knowledgeSnapshot = _knowledgeDomain;
            borrow = BuildBorrowLocked();
            listeners = _borrowers.ToArray();
            topicListeners = SnapshotTopicListenersLocked(DataTopic.Knowledge);
        }

        SyncDomainToBridge(Bridge, DataTopic.Knowledge, knowledgeSnapshot);
        NotifyAll(borrow, DataTopic.Knowledge, topicListeners, listeners);
        return borrow;
    }

    internal DataBorrow PublishWorldTopologyPack(string? worldTopologyJson)
    {
        DataBorrow borrow;
        Action<DataBorrow>[] listeners;
        Action<DataServiceEvent>[] topicListeners;
        DataKnowledgeSnapshot knowledgeSnapshot;
        int anchorCount = string.IsNullOrWhiteSpace(worldTopologyJson) ? 0 : CountTopologyAnchors(worldTopologyJson);
        lock (_ownerGate)
        {
            _worldTopologyPackJson = string.IsNullOrWhiteSpace(worldTopologyJson) ? null : worldTopologyJson;
            _knowledgeDomain = _knowledgeDomain with
            {
                Revision = _knowledgeDomain.Revision + 1,
                WorldTopologyJson = _worldTopologyPackJson,
                AnchorCount = anchorCount,
            };
            _sequence++;
            _lastChangedTopics = DataTopic.Knowledge;
            knowledgeSnapshot = _knowledgeDomain;
            borrow = BuildBorrowLocked();
            listeners = _borrowers.ToArray();
            topicListeners = SnapshotTopicListenersLocked(DataTopic.Knowledge);
        }

        SyncDomainToBridge(Bridge, DataTopic.Knowledge, knowledgeSnapshot);
        NotifyAll(borrow, DataTopic.Knowledge, topicListeners, listeners);
        return borrow;
    }

    internal DataBorrow PublishSynthesizedCards(string? synthesizedCardsJson)
    {
        DataBorrow borrow;
        Action<DataBorrow>[] listeners;
        Action<DataServiceEvent>[] topicListeners;
        DataKnowledgeSnapshot knowledgeSnapshot;
        lock (_ownerGate)
        {
            _synthesizedCardsJson = string.IsNullOrWhiteSpace(synthesizedCardsJson) ? null : synthesizedCardsJson;
            _knowledgeDomain = _knowledgeDomain with
            {
                Revision = _knowledgeDomain.Revision + 1,
                SynthesizedCardsJson = _synthesizedCardsJson,
            };
            _sequence++;
            _lastChangedTopics = DataTopic.Knowledge;
            knowledgeSnapshot = _knowledgeDomain;
            borrow = BuildBorrowLocked();
            listeners = _borrowers.ToArray();
            topicListeners = SnapshotTopicListenersLocked(DataTopic.Knowledge);
        }

        SyncDomainToBridge(Bridge, DataTopic.Knowledge, knowledgeSnapshot);
        NotifyAll(borrow, DataTopic.Knowledge, topicListeners, listeners);
        return borrow;
    }

    internal DataBorrow PublishContext(Func<DataContextSnapshot, DataContextSnapshot> update) => PublishContext(update, null);

    /// <summary>Publish an already verified Battle observation using its acquisition time and client binding.</summary>
    internal DataBorrow PublishCombatObservation(WizwalkerTarget target, long ticks, bool active) =>
        PublishContext(c => c, (W101QuestStep.TargetBinding(target), ticks, active));

    private DataBorrow PublishContext(Func<DataContextSnapshot, DataContextSnapshot> update,
        (string Target, long Ticks, bool Active)? combat)
    {
        ArgumentNullException.ThrowIfNull(update);
        DataBorrow borrow;
        Action<DataBorrow>[] listeners;
        Action<DataServiceEvent>[] topicListeners;
        DataContextSnapshot snapshot;
        lock (_ownerGate)
        {
            if (combat is { } observation)
            {
                if ((_latestFacts is { } facts && (facts.GameId != "wizard101" || facts.TargetId != observation.Target)) ||
                    (_combatTarget is not null && _combatTarget != observation.Target) ||
                    !AcceptCombat(observation.Ticks, observation.Active, CombatSource.Confirmed))
                    return BuildBorrowLocked();
                _combatTarget = observation.Target;
            }
            var next = WithObservedCombat(update(_contextDomain));
            if (next.Revision <= _contextDomain.Revision)
            {
                next = next with { Revision = _contextDomain.Revision + 1 };
            }

            _contextDomain = next;
            _loading = next.Loading;
            _grounded = next.Grounded;
            _transitionEpoch = Math.Max(_transitionEpoch, next.TransitionEpoch);
            if (!string.IsNullOrWhiteSpace(next.Zone) && !next.Zone.Equals("Unknown", StringComparison.OrdinalIgnoreCase))
            {
                _location = next.Zone;
            }
            if (next.MetaTags is { } tags)
            {
                _metaTags = tags;
            }

            if (next.ObservedMs > 0)
            {
                _observedUtcTicks = Math.Max(_observedUtcTicks, DateTime.UtcNow.Ticks);
            }
            _sequence++;
            _lastChangedTopics = DataTopic.Context;
            snapshot = next;
            borrow = BuildBorrowLocked();
            listeners = _borrowers.ToArray();
            topicListeners = SnapshotTopicListenersLocked(DataTopic.Context);
        }

        SyncDomainToBridge(Bridge, DataTopic.Context, snapshot);
        NotifyAll(borrow, DataTopic.Context, topicListeners, listeners);
        return borrow;
    }

    internal DataBorrow PublishKnowledge(Func<DataKnowledgeSnapshot, DataKnowledgeSnapshot> update)
    {
        ArgumentNullException.ThrowIfNull(update);
        DataBorrow borrow;
        Action<DataBorrow>[] listeners;
        Action<DataServiceEvent>[] topicListeners;
        DataKnowledgeSnapshot snapshot;
        lock (_ownerGate)
        {
            var prev = _knowledgeDomain;
            var next = update(prev);
            if (next.Revision <= prev.Revision)
            {
                next = next with { Revision = prev.Revision + 1 };
            }

            string? topology = string.IsNullOrWhiteSpace(next.WorldTopologyJson) ? null : next.WorldTopologyJson;
            string? combat = string.IsNullOrWhiteSpace(next.CombatKnowledgeJson) ? null : next.CombatKnowledgeJson;
            string? cards = string.IsNullOrWhiteSpace(next.SynthesizedCardsJson) ? null : next.SynthesizedCardsJson;

            int anchorCount = next.AnchorCount;
            if (!string.Equals(topology, prev.WorldTopologyJson, StringComparison.Ordinal) && anchorCount == prev.AnchorCount)
            {
                anchorCount = topology is null ? 0 : CountTopologyAnchors(topology);
            }

            next = next with
            {
                WorldTopologyJson = topology,
                CombatKnowledgeJson = combat,
                SynthesizedCardsJson = cards,
                AnchorCount = anchorCount,
            };

            _knowledgeDomain = next;
            _worldTopologyPackJson = topology;
            _combatKnowledgePackJson = combat;
            _synthesizedCardsJson = cards;

            _sequence++;
            _lastChangedTopics = DataTopic.Knowledge;
            snapshot = next;
            borrow = BuildBorrowLocked();
            listeners = _borrowers.ToArray();
            topicListeners = SnapshotTopicListenersLocked(DataTopic.Knowledge);
        }

        SyncDomainToBridge(Bridge, DataTopic.Knowledge, snapshot);
        NotifyAll(borrow, DataTopic.Knowledge, topicListeners, listeners);
        return borrow;
    }

    internal DataBorrow PublishIntent(Func<DataIntentSnapshot, DataIntentSnapshot> update)
    {
        ArgumentNullException.ThrowIfNull(update);
        DataBorrow borrow;
        Action<DataBorrow>[] listeners;
        Action<DataServiceEvent>[] topicListeners;
        DataIntentSnapshot snapshot;
        lock (_ownerGate)
        {
            var next = update(_intentDomain);
            if (next.Revision <= _intentDomain.Revision)
            {
                next = next with { Revision = _intentDomain.Revision + 1 };
            }

            _intentDomain = next;
            _sequence++;
            _lastChangedTopics = DataTopic.Intent;
            snapshot = next;
            borrow = BuildBorrowLocked();
            listeners = _borrowers.ToArray();
            topicListeners = SnapshotTopicListenersLocked(DataTopic.Intent);
        }

        SyncDomainToBridge(Bridge, DataTopic.Intent, snapshot);
        NotifyAll(borrow, DataTopic.Intent, topicListeners, listeners);
        return borrow;
    }

    internal DataBorrow PublishResources(Func<DataResourcesSnapshot, DataResourcesSnapshot> update)
    {
        ArgumentNullException.ThrowIfNull(update);
        DataBorrow borrow;
        Action<DataBorrow>[] listeners;
        Action<DataServiceEvent>[] topicListeners;
        DataResourcesSnapshot snapshot;
        lock (_ownerGate)
        {
            var previous = _resourcesDomain;
            var updated = update(previous);
            if (updated.ObservedVitals == previous.ObservedVitals &&
                (!updated.HealthRatio.Equals(previous.HealthRatio) || !updated.ManaRatio.Equals(previous.ManaRatio)))
            {
                double? nextObsHealth = !updated.HealthRatio.Equals(previous.HealthRatio)
                    ? updated.HealthRatio
                    : previous.ObservedVitals?.HealthRatio;
                double? nextObsMana = !updated.ManaRatio.Equals(previous.ManaRatio)
                    ? updated.ManaRatio
                    : previous.ObservedVitals?.ManaRatio;
                updated = updated with
                {
                    ObservedVitals = new DataObservedVitalsSnapshot(nextObsHealth, nextObsMana, previous.ObservedVitals?.EnergyRatio),
                };
            }

            updated = updated with { ObservedVitals = StampNewReadings(updated.ObservedVitals, previous.ObservedVitals, DateTime.UtcNow.Ticks) };

            var next = PreserveOwnerVitals(updated);
            if (next.Revision <= _resourcesDomain.Revision)
            {
                next = next with { Revision = _resourcesDomain.Revision + 1 };
            }

            _resourcesDomain = next;
            _sequence++;
            _lastChangedTopics = DataTopic.Resources;
            snapshot = next;
            borrow = BuildBorrowLocked();
            listeners = _borrowers.ToArray();
            topicListeners = SnapshotTopicListenersLocked(DataTopic.Resources);
        }

        SyncDomainToBridge(Bridge, DataTopic.Resources, snapshot);
        NotifyAll(borrow, DataTopic.Resources, topicListeners, listeners);
        return borrow;
    }

    internal DataBorrow PublishActions(Func<DataActionsSnapshot, DataActionsSnapshot> update)
    {
        ArgumentNullException.ThrowIfNull(update);
        DataBorrow borrow;
        Action<DataBorrow>[] listeners;
        Action<DataServiceEvent>[] topicListeners;
        DataActionsSnapshot snapshot;
        lock (_ownerGate)
        {
            var next = update(_actionsDomain);
            if (next.Revision <= _actionsDomain.Revision)
            {
                next = next with { Revision = _actionsDomain.Revision + 1 };
            }

            _actionsDomain = next;
            _sequence++;
            _lastChangedTopics = DataTopic.Actions;
            snapshot = next;
            borrow = BuildBorrowLocked();
            listeners = _borrowers.ToArray();
            topicListeners = SnapshotTopicListenersLocked(DataTopic.Actions);
        }

        SyncDomainToBridge(Bridge, DataTopic.Actions, snapshot);
        NotifyAll(borrow, DataTopic.Actions, topicListeners, listeners);
        return borrow;
    }

    internal DataBorrow PublishGovernance(Func<DataGovernanceSnapshot, DataGovernanceSnapshot> update)
    {
        ArgumentNullException.ThrowIfNull(update);
        DataBorrow borrow;
        Action<DataBorrow>[] listeners;
        Action<DataServiceEvent>[] topicListeners;
        DataGovernanceSnapshot snapshot;
        lock (_ownerGate)
        {
            var next = update(_governanceDomain);
            if (next.Revision <= _governanceDomain.Revision)
            {
                next = next with { Revision = _governanceDomain.Revision + 1 };
            }

            _governanceDomain = next;
            _sequence++;
            _lastChangedTopics = DataTopic.Governance;
            snapshot = next;
            borrow = BuildBorrowLocked();
            listeners = _borrowers.ToArray();
            topicListeners = SnapshotTopicListenersLocked(DataTopic.Governance);
        }

        SyncDomainToBridge(Bridge, DataTopic.Governance, snapshot);
        NotifyAll(borrow, DataTopic.Governance, topicListeners, listeners);
        return borrow;
    }

    /// <summary>
    /// Publishes a synchronized PROP-RECORDING-ENV-01 recorded encounter frame through normal
    /// <see cref="DataTopic.Context"/> subscriptions while locking <see cref="DataTopic.Governance"/>
    /// to <c>ReplayReadOnly</c> (<c>MayDispatch = false</c>) so recorded facts can never trigger physical input.
    /// </summary>
    internal DataBorrow PublishRecordedObservation(
        string replayNamespace,
        double virtualTimeMs,
        bool inCombat,
        string recordedObservationJson)
    {
        if (string.IsNullOrWhiteSpace(replayNamespace) || !replayNamespace.StartsWith("replay::", StringComparison.Ordinal))
        {
            throw new ArgumentException("Replay namespace must start with 'replay::'.", nameof(replayNamespace));
        }

        if (string.IsNullOrWhiteSpace(recordedObservationJson))
        {
            throw new ArgumentException("Recorded observation JSON must be non-empty.", nameof(recordedObservationJson));
        }

        PublishGovernance(gov => gov with
        {
            OperatingMode = "ReplayReadOnly",
            DispatchState = "ReplayBlocked",
            MayDispatch = false,
        });

        return PublishContext(ctx => ctx with
        {
            ObservedMs = virtualTimeMs,
            InCombat = inCombat,
            ReplayNamespace = replayNamespace,
            RecordedObservationJson = recordedObservationJson,
        });
    }

    internal DataBorrow PullFromRustDataServer()
    {
        if (Bridge is not { IsCreated: true })
        {
            return Borrow();
        }

        string snapshotJson = Bridge.SnapshotDataDomainsJson((uint)DataTopic.All);
        if (string.IsNullOrWhiteSpace(snapshotJson))
        {
            return Borrow();
        }

        DataContextSnapshot? pulledContext;
        DataKnowledgeSnapshot? pulledKnowledge;
        DataIntentSnapshot? pulledIntent;
        DataResourcesSnapshot? pulledResources;
        DataActionsSnapshot? pulledActions;
        DataGovernanceSnapshot? pulledGovernance;
        try
        {
            using var doc = JsonDocument.Parse(snapshotJson);
            if (doc.RootElement.ValueKind != JsonValueKind.Object)
            {
                return Borrow();
            }

            var root = doc.RootElement;
            pulledContext = TryDeserializeDomain<DataContextSnapshot>(root, "context");
            pulledKnowledge = TryDeserializeDomain<DataKnowledgeSnapshot>(root, "knowledge");
            pulledIntent = TryDeserializeDomain<DataIntentSnapshot>(root, "intent");
            pulledResources = TryDeserializeDomain<DataResourcesSnapshot>(root, "resources");
            pulledActions = TryDeserializeDomain<DataActionsSnapshot>(root, "actions");
            pulledGovernance = TryDeserializeDomain<DataGovernanceSnapshot>(root, "governance");
        }
        catch (JsonException)
        {
            return Borrow();
        }

        DataTopic changed = DataTopic.None;
        DataBorrow borrow;
        Action<DataBorrow>[] listeners;
        Action<DataServiceEvent>[] topicListeners;

        lock (_ownerGate)
        {
            if (pulledContext is not null && pulledContext.Revision > _contextDomain.Revision)
            {
                pulledContext = WithObservedCombat(pulledContext);
                _contextDomain = pulledContext;
                _loading = pulledContext.Loading;
                _grounded = pulledContext.Grounded;
                _transitionEpoch = Math.Max(_transitionEpoch, pulledContext.TransitionEpoch);
                if (!string.IsNullOrWhiteSpace(pulledContext.Zone) &&
                    !pulledContext.Zone.Equals("Unknown", StringComparison.OrdinalIgnoreCase))
                {
                    _location = pulledContext.Zone;
                }
                if (pulledContext.MetaTags is { } tags)
                {
                    _metaTags = tags;
                }
                changed |= DataTopic.Context;
            }

            if (pulledKnowledge is not null && pulledKnowledge.Revision > _knowledgeDomain.Revision)
            {
                _knowledgeDomain = pulledKnowledge;
                _worldTopologyPackJson = string.IsNullOrWhiteSpace(pulledKnowledge.WorldTopologyJson)
                    ? null
                    : pulledKnowledge.WorldTopologyJson;
                _combatKnowledgePackJson = string.IsNullOrWhiteSpace(pulledKnowledge.CombatKnowledgeJson)
                    ? null
                    : pulledKnowledge.CombatKnowledgeJson;
                _synthesizedCardsJson = string.IsNullOrWhiteSpace(pulledKnowledge.SynthesizedCardsJson)
                    ? null
                    : pulledKnowledge.SynthesizedCardsJson;
                changed |= DataTopic.Knowledge;
            }

            if (pulledIntent is not null && pulledIntent.Revision > _intentDomain.Revision)
            {
                _intentDomain = pulledIntent;
                changed |= DataTopic.Intent;
            }

            if (pulledResources is not null && pulledResources.Revision > _resourcesDomain.Revision)
            {
                _resourcesDomain = PreserveOwnerVitals(pulledResources);
                changed |= DataTopic.Resources;
            }

            if (pulledActions is not null && pulledActions.Revision > _actionsDomain.Revision)
            {
                _actionsDomain = pulledActions;
                changed |= DataTopic.Actions;
            }

            if (pulledGovernance is not null && pulledGovernance.Revision > _governanceDomain.Revision)
            {
                _governanceDomain = pulledGovernance;
                changed |= DataTopic.Governance;
            }

            if (changed == DataTopic.None)
            {
                return BuildBorrowLocked();
            }

            if (pulledContext is not null && pulledContext.ObservedMs > 0)
            {
                _observedUtcTicks = Math.Max(_observedUtcTicks, DateTime.UtcNow.Ticks);
            }
            _sequence++;
            _lastChangedTopics = changed;
            borrow = BuildBorrowLocked();
            listeners = _borrowers.ToArray();
            topicListeners = SnapshotTopicListenersLocked(changed);
        }

        // Do not loop pulled revisions back into Bridge.
        NotifyAll(borrow, changed, topicListeners, listeners);
        return borrow;
    }

    private void OnVisionEvent(VisionObservationEvent ev)
    {
        DataBorrow borrow;
        Action<DataBorrow>[] listeners;
        Action<DataServiceEvent>[] topicListeners;
        DataContextSnapshot contextSnapshot;
        lock (_ownerGate)
        {
            if (ev.ObservedUtcTicks < _ownerBoundaryUtcTicks)
                return;
            _latestVision = ev;
            // Unknown/idle-world are vision fallbacks, not grounded location facts.
            var location = ev.Location;
            if (!string.IsNullOrWhiteSpace(location) &&
                !location.Equals("unknown", StringComparison.OrdinalIgnoreCase) &&
                !location.Equals("idle-world", StringComparison.OrdinalIgnoreCase))
            {
                _location = location;
                _grounded = true;
            }
            var metaTags = ev.MetaTags ?? Array.Empty<string>();
            bool inCombat = ResolveTaggedCombat(ref metaTags, ev.ObservedUtcTicks);
            _metaTags = metaTags;
            _observedUtcTicks = Math.Max(_observedUtcTicks, ev.ObservedUtcTicks);

            string? tutorialPrompt = ReadTagSuffix(metaTags, "tutorial:");
            bool tutorialActive = HasTag(metaTags, "tutorial") || !string.IsNullOrWhiteSpace(tutorialPrompt);

            _contextDomain = _contextDomain with
            {
                Revision = _contextDomain.Revision + 1,
                TransitionEpoch = _transitionEpoch,
                ObservedMs = TicksToMs(_observedUtcTicks),
                Loading = _loading,
                Grounded = _grounded,
                Zone = !string.IsNullOrWhiteSpace(_location) ? _location! : _contextDomain.Zone,
                InCombat = inCombat,
                InDungeonInstance = HasTag(metaTags, "dungeon", "instance"),
                TutorialActive = tutorialActive,
                TutorialPromptId = tutorialPrompt,
                ActiveUiPrompt = !string.IsNullOrWhiteSpace(ev.OcrText) ? ev.OcrText : _contextDomain.ActiveUiPrompt,
                MetaTags = metaTags,
            };

            _sequence++;
            _lastChangedTopics = DataTopic.Context;
            contextSnapshot = _contextDomain;
            borrow = BuildBorrowLocked();
            listeners = _borrowers.ToArray();
            topicListeners = SnapshotTopicListenersLocked(DataTopic.Context);
        }

        SyncDomainToBridge(Bridge, DataTopic.Context, contextSnapshot);
        NotifyAll(borrow, DataTopic.Context, topicListeners, listeners);
    }

    private void OnDataServiceFacts(JobFacts facts)
        => AcceptFacts(facts, null);

    internal void AcceptFacts(JobFacts facts, DataBorrow? expected)
    {
        if (StageProviderFacts.Value is { } stage)
        {
            stage(facts);
            return;
        }
        DataBorrow borrow;
        Action<DataBorrow>[] listeners;
        Action<DataServiceEvent>[] topicListeners;
        DataContextSnapshot? updatedContext = null;
        DataResourcesSnapshot? updatedResources = null;
        DataTopic changed = DataTopic.None;

        lock (_ownerGate)
        {
            if (expected != null && (_loading || _transitionEpoch != expected.TransitionEpoch ||
                _latestFacts?.GameId != facts.GameId || _latestFacts?.TargetId != facts.TargetId ||
                _latestFacts?.WizardSubject != expected.LatestFacts?.WizardSubject ||
                _latestFacts != expected.LatestFacts || PublishingBinding.Value?.Invoke() != true)) return;
            var wizard = W101WizardFacts.ValidSubject(facts.WizardSubject) ? facts.WizardSubject : null;
            bool targetChanged = _latestFacts is { } prior
                ? prior.GameId != facts.GameId || prior.TargetId != facts.TargetId
                : _combatTarget is not null && (facts.GameId != "wizard101" || _combatTarget != facts.TargetId);
            // Keep the last identified wizard across sparse HUD or journal frames on this client.
            bool identityChanged = facts.GameId == "wizard101" && (targetChanged ||
                (_factWizard is not null && wizard is not null && WizardChanged(_factWizard, wizard)) ||
                (_latestFacts is not null && _factWizard is null && wizard is not null && _resourcesDomain.Revision > 0));
            if (facts.ObservedUtc.Ticks < _ownerBoundaryUtcTicks ||
                (targetChanged && _combatObservation is { } duel && facts.ObservedUtc.Ticks <= duel.Ticks) ||
                (identityChanged && _latestFacts is { } latest && facts.ObservedUtc <= latest.ObservedUtc))
                return;
            if (targetChanged || identityChanged)
            {
                _factWizard = null;
                _combatObservation = null;
                _combatTarget = null;
            }
            if (wizard is not null && (_factWizard?.VerifiedCharacterId is null || wizard.VerifiedCharacterId is not null))
                _factWizard = wizard;
            if (identityChanged)
            {
                _ownerBoundaryUtcTicks = facts.ObservedUtc.Ticks;
                _missingOwnerVitals = MissingWizardVitals.All;
                _resourcesDomain = _resourcesDomain with
                {
                    Revision = _resourcesDomain.Revision + 1,
                    HealthRatio = 1.0,
                    ManaRatio = 1.0,
                    ObservedVitals = null,
                    Potions = 0
                };
                if (_latestVision?.ObservedUtcTicks < _ownerBoundaryUtcTicks)
                    _latestVision = null;
                _metaTags = WithoutCombatTags(_metaTags);
            }
            else if (targetChanged)
            {
                _missingOwnerVitals = null;
                _ownerBoundaryUtcTicks = facts.ObservedUtc.Ticks;
            }
            bool acceptVitals = _missingOwnerVitals is null || _factWizard is null ||
                (wizard is not null && _factWizard.VerifiedCharacterId == wizard.VerifiedCharacterId);
            _observedUtcTicks = Math.Max(_observedUtcTicks, facts.ObservedUtc.Ticks);
            changed = ProjectFactsLocked(facts, identityChanged, acceptVitals, out updatedContext, out updatedResources);
            _latestFacts = facts;
            _factsBindingCurrent = PublishingBinding.Value;
            _latestFactsEpoch = _transitionEpoch;

            _sequence++;
            if (changed != DataTopic.None)
            {
                _lastChangedTopics = changed;
            }
            borrow = BuildBorrowLocked();
            listeners = _borrowers.ToArray();
            topicListeners = changed != DataTopic.None ? SnapshotTopicListenersLocked(changed) : [];
        }

        if (updatedContext is not null)
        {
            SyncDomainToBridge(Bridge, DataTopic.Context, updatedContext);
        }
        if (updatedResources is not null)
        {
            SyncDomainToBridge(Bridge, DataTopic.Resources, updatedResources);
        }

        NotifyAll(borrow, changed, topicListeners, listeners);
    }

    private DataTopic ProjectFactsLocked(
        JobFacts facts,
        bool identityChanged,
        bool acceptVitals,
        out DataContextSnapshot? updatedContext,
        out DataResourcesSnapshot? updatedResources)
    {
        updatedContext = null;
        updatedResources = null;
        DataTopic changed = DataTopic.None;
        var values = facts.Values;

        if (TryProjectContextFromFactsLocked(facts, identityChanged, out var nextContext))
        {
            _contextDomain = nextContext;
            updatedContext = nextContext;
            changed |= DataTopic.Context;
        }

        if (TryProjectResourcesFromFacts(values, facts.WizardSubject, _resourcesDomain, acceptVitals, facts.ObservedUtc.Ticks, out var nextResources) || identityChanged)
        {
            _resourcesDomain = nextResources;
            updatedResources = nextResources;
            changed |= DataTopic.Resources;
        }

        return changed;
    }

    private bool TryProjectContextFromFactsLocked(
        JobFacts facts,
        bool identityChanged,
        out DataContextSnapshot nextContext)
    {
        nextContext = _contextDomain;
        var values = facts.Values;
        if (values is null)
        {
            return false;
        }

        bool touched = false;
        bool loading = _contextDomain.Loading;
        if (ReadBoolFact(values, "loading") is { } loadingVal)
        {
            loading = loadingVal;
            touched = true;
        }

        bool grounded = _contextDomain.Grounded;
        if (ReadBoolFact(values, "grounded") is { } groundedVal)
        {
            grounded = groundedVal;
            touched = true;
        }

        string zone = _contextDomain.Zone;
        if ((ReadStringFact(values, "zone") ?? ReadStringFact(values, "area") ?? ReadStringFact(values, "zone.candidate")) is { } zoneFact)
        {
            zone = zoneFact;
            touched = true;
        }

        double[]? position = _contextDomain.Position;
        if (ReadDoubleArrayFact(values, "position") is { Length: >= 2 } posArray)
        {
            position = posArray.Length >= 3 ? [posArray[0], posArray[1], posArray[2]] : [posArray[0], posArray[1], 0.0];
            touched = true;
        }
        else
        {
            double? px = ReadDoubleFact(values, "player.x");
            double? py = ReadDoubleFact(values, "player.y");
            double? pz = ReadDoubleFact(values, "player.z");
            if (px.HasValue || py.HasValue || pz.HasValue)
            {
                position =
                [
                    px ?? (position is { Length: >= 1 } ? position[0] : 0.0),
                    py ?? (position is { Length: >= 2 } ? position[1] : 0.0),
                    pz ?? (position is { Length: >= 3 } ? position[2] : 0.0),
                ];
                touched = true;
            }
        }

        double yawRad = _contextDomain.YawRad;
        if ((ReadDoubleFact(values, "player.yaw") ?? ReadDoubleFact(values, "yaw_rad")) is { } yawVal && double.IsFinite(yawVal))
        {
            yawRad = yawVal;
            touched = true;
        }

        bool inCombat = _contextDomain.InCombat;
        if (inCombat && facts.GameId == "wizard101" && (identityChanged ||
            (_latestFacts is { } previous && CombatTargetChanged(previous, facts))))
        {
            inCombat = false;
            touched = true;
        }
        bool? handVisible = ReadBoolFact(values, "combat.hand_visible");
        bool? planningVisible = ReadBoolFact(values, "combat.planning_visible");
        bool? explicitCombat = ReadBoolFact(values, "in_combat") ?? ReadBoolFact(values, "combat.in_combat");
        if (facts.GameId == "wizard101" && (explicitCombat.HasValue || handVisible == true || planningVisible == true))
        {
            if (AcceptCombat(facts.ObservedUtc.Ticks, explicitCombat ?? true, explicitCombat.HasValue ? CombatSource.Confirmed : CombatSource.Panel))
                _combatTarget = facts.TargetId;
            inCombat = _combatObservation?.Active ?? inCombat;
            if (!inCombat) _metaTags = WithoutCombatTags(_metaTags);
            touched = true;
        }
        else if (explicitCombat.HasValue)
        {
            inCombat = explicitCombat.Value;
            touched = true;
        }
        else if (handVisible == true || planningVisible == true)
        {
            inCombat = true;
            touched = true;
        }
        // W101 hides both panels during spell animations. A verified exit or a new target clears combat.
        else if ((handVisible.HasValue || planningVisible.HasValue) && facts.GameId != "wizard101")
        {
            inCombat = false;
            touched = true;
        }

        bool inDungeon = _contextDomain.InDungeonInstance;
        if ((ReadBoolFact(values, "in_dungeon_instance") ?? ReadBoolFact(values, "dungeon.in_instance") ?? ReadBoolFact(values, "dungeon.active")) is { } dungeonVal)
        {
            inDungeon = dungeonVal;
            touched = true;
        }

        bool dialogueOpen = _contextDomain.DialogueOpen;
        if ((ReadBoolFact(values, "dialogue") ?? ReadBoolFact(values, "dialogue_open")) is { } dialogueVal)
        {
            dialogueOpen = dialogueVal;
            touched = true;
        }

        string? tutorialPrompt = _contextDomain.TutorialPromptId;
        if ((ReadStringFact(values, "tutorial_prompt_id") ?? ReadStringFact(values, "tutorial.prompt_id")) is { } tutPromptVal)
        {
            tutorialPrompt = tutPromptVal;
            touched = true;
        }

        bool tutorialActive = _contextDomain.TutorialActive;
        if ((ReadBoolFact(values, "tutorial") ?? ReadBoolFact(values, "tutorial_active")) is { } tutActiveVal)
        {
            tutorialActive = tutActiveVal;
            touched = true;
        }
        else if (!string.IsNullOrWhiteSpace(tutorialPrompt) && touched)
        {
            tutorialActive = true;
        }

        string? activeUiPrompt = _contextDomain.ActiveUiPrompt;
        if ((ReadStringFact(values, "ui.interactionTitle") ??
             ReadStringFact(values, "ui.prompt_text") ??
             ReadStringFact(values, "interactionTitle") ??
             ReadStringFact(values, "active_ui_prompt")) is { } promptVal)
        {
            activeUiPrompt = promptVal;
            touched = true;
        }
        else if (ReadBoolFact(values, "interactionPrompt") == false)
        {
            activeUiPrompt = null;
            touched = true;
        }

        bool silverChestOpen = _contextDomain.SilverChestOpen;
        if ((ReadBoolFact(values, "silver_chest_open") ?? ReadBoolFact(values, "silver_chest.open") ?? ReadBoolFact(values, "minigame.silver_chest")) is { } chestVal)
        {
            silverChestOpen = chestVal;
            touched = true;
        }

        bool fishingPondActive = _contextDomain.FishingPondActive;
        if ((ReadBoolFact(values, "fishing_pond_active") ?? ReadBoolFact(values, "fishing.pond_active") ?? ReadBoolFact(values, "fishing.active")) is { } fishingVal)
        {
            fishingPondActive = fishingVal;
            touched = true;
        }

        string? sensorVoteState = _contextDomain.SensorVoteState;
        if ((ReadStringFact(values, "sensor_vote_state") ?? ReadStringFact(values, "sensor.vote_state")) is { } voteVal)
        {
            sensorVoteState = voteVal;
            touched = true;
        }

        if (!touched)
        {
            return false;
        }

        nextContext = _contextDomain with
        {
            Revision = _contextDomain.Revision + 1,
            TransitionEpoch = _transitionEpoch,
            ObservedMs = TicksToMs(_observedUtcTicks),
            Loading = loading,
            Grounded = grounded,
            Zone = zone,
            Position = position,
            YawRad = yawRad,
            InCombat = inCombat,
            InDungeonInstance = inDungeon,
            DialogueOpen = dialogueOpen,
            TutorialActive = tutorialActive,
            TutorialPromptId = tutorialPrompt,
            ActiveUiPrompt = activeUiPrompt,
            SilverChestOpen = silverChestOpen,
            FishingPondActive = fishingPondActive,
            MetaTags = _metaTags,
            SensorVoteState = sensorVoteState,
        };
        return true;
    }

    private static bool CombatTargetChanged(JobFacts previous, JobFacts current)
    {
        if (previous.GameId != current.GameId || previous.TargetId != current.TargetId) return true;
        if (previous.WizardSubject is not { } earlier || current.WizardSubject is not { } later) return false;
        return WizardChanged(earlier, later);
    }

    private static bool WizardChanged(W101WizardSubject earlier, W101WizardSubject later) =>
        earlier.ProfileId != later.ProfileId || earlier.Generation != later.Generation ||
        (earlier.VerifiedCharacterId is { } oldId && later.VerifiedCharacterId is { } newId && oldId != newId);

    internal static bool IsCombatTag(string tag) =>
        string.Equals(tag, "combat", StringComparison.OrdinalIgnoreCase) || string.Equals(tag, "in_combat", StringComparison.OrdinalIgnoreCase);

    private static IReadOnlyList<string> WithoutCombatTags(IReadOnlyList<string> tags) =>
        tags.Any(IsCombatTag) ? tags.Where(tag => !IsCombatTag(tag)).ToArray() : tags;

    private bool AcceptCombat(long ticks, bool active, CombatSource source)
    {
        if (ticks <= 0 || ticks < _ownerBoundaryUtcTicks) return false;
        if (_combatObservation is { } current && (ticks < current.Ticks ||
            (ticks == current.Ticks && (source < current.Source || (source == current.Source && !current.Active)))))
            return false;
        _combatObservation = (ticks, active, source);
        return true;
    }

    private bool ResolveTaggedCombat(ref IReadOnlyList<string> tags, long ticks)
    {
        bool tagged = tags.Any(IsCombatTag);
        if (_combatObservation is null) return tagged;
        if (tagged) AcceptCombat(ticks, true, CombatSource.Tag);
        bool active = _combatObservation.Value.Active;
        if (!active && tagged) tags = WithoutCombatTags(tags);
        return active;
    }

    private DataContextSnapshot WithObservedCombat(DataContextSnapshot snapshot) =>
        _combatObservation is { } combat
            ? snapshot with { InCombat = combat.Active, MetaTags = !combat.Active && snapshot.MetaTags is { } tags ? WithoutCombatTags(tags) : snapshot.MetaTags }
            : snapshot;

    // A generic domain revision carries no character identity. Fresh JobFacts own these fields after a switch.
    private DataResourcesSnapshot PreserveOwnerVitals(DataResourcesSnapshot next) =>
        _missingOwnerVitals.HasValue
            ? next with
            {
                HealthRatio = _resourcesDomain.HealthRatio,
                ManaRatio = _resourcesDomain.ManaRatio,
                ObservedVitals = _resourcesDomain.ObservedVitals,
                Potions = _resourcesDomain.Potions
            }
            : next;

    // A publisher that changes a reading without saying when it was read gets the publish time.
    private static DataObservedVitalsSnapshot? StampNewReadings(
        DataObservedVitalsSnapshot? next,
        DataObservedVitalsSnapshot? previous,
        long nowUtcTicks)
    {
        if (next is null)
            return null;
        static long Stamp(double? value, long ticks, double? oldValue, long oldTicks, long now) =>
            value is null ? 0 : ticks == 0 || (value != oldValue && ticks == oldTicks) ? now : ticks;
        return next with
        {
            HealthObservedUtcTicks = Stamp(next.HealthRatio, next.HealthObservedUtcTicks,
                previous?.HealthRatio, previous?.HealthObservedUtcTicks ?? 0, nowUtcTicks),
            ManaObservedUtcTicks = Stamp(next.ManaRatio, next.ManaObservedUtcTicks,
                previous?.ManaRatio, previous?.ManaObservedUtcTicks ?? 0, nowUtcTicks),
        };
    }

    private bool TryProjectResourcesFromFacts(
        IReadOnlyDictionary<string, JsonElement>? values,
        W101WizardSubject? wizardSubject,
        DataResourcesSnapshot current,
        bool acceptVitals,
        long observedUtcTicks,
        out DataResourcesSnapshot nextResources)
    {
        nextResources = current;
        bool hasSubjectSchool = !string.IsNullOrWhiteSpace(wizardSubject?.School);
        if ((values is null || values.Count == 0) && !hasSubjectSchool)
        {
            return false;
        }

        bool touched = false;

        string school = current.WizardSchool;
        if (values is not null && (ReadStringFact(values, "wizard.school") ?? ReadStringFact(values, "school")) is { } schoolFact)
        {
            school = schoolFact;
            touched = true;
        }
        else if (hasSubjectSchool && !string.Equals(school, wizardSubject!.School, StringComparison.Ordinal))
        {
            school = wizardSubject.School;
            touched = true;
        }

        int level = current.WizardLevel;
        if (values is not null && ReadIntFact(values, "wizard.level") is { } levelVal)
        {
            level = Math.Max(1, levelVal);
            touched = true;
        }

        double healthRatio = current.HealthRatio;
        double? observedHealth = current.ObservedVitals?.HealthRatio;
        long healthTicks = current.ObservedVitals?.HealthObservedUtcTicks ?? 0;
        if (acceptVitals && ReadVitalRatio(values, "health") is { } hpRatio)
        {
            healthRatio = hpRatio;
            observedHealth = hpRatio;
            healthTicks = observedUtcTicks;
            _missingOwnerVitals &= ~MissingWizardVitals.Health;
            touched = true;
        }

        double manaRatio = current.ManaRatio;
        double? observedMana = current.ObservedVitals?.ManaRatio;
        long manaTicks = current.ObservedVitals?.ManaObservedUtcTicks ?? 0;
        if (acceptVitals && ReadVitalRatio(values, "mana") is { } mpRatio)
        {
            manaRatio = mpRatio;
            observedMana = mpRatio;
            manaTicks = observedUtcTicks;
            _missingOwnerVitals &= ~MissingWizardVitals.Mana;
            touched = true;
        }

        int energyCurrent = current.EnergyCurrent;
        if (values is not null && (ReadIntFact(values, "energy") ?? ReadIntFact(values, "energy_current")) is { } energyCurVal)
        {
            energyCurrent = Math.Max(0, energyCurVal);
            touched = true;
        }

        int energyMax = current.EnergyMax;
        if (values is not null && (ReadIntFact(values, "energy.max") ?? ReadIntFact(values, "energy_max")) is { } energyMaxVal)
        {
            energyMax = Math.Max(1, energyMaxVal);
            touched = true;
        }

        int potions = current.Potions;
        if (acceptVitals && ReadUsablePotions(values) is { } potionsVal)
        {
            potions = potionsVal;
            _missingOwnerVitals &= ~MissingWizardVitals.Potions;
            touched = true;
        }

        int goldCurrent = current.GoldCurrent;
        if (values is not null && (ReadIntFact(values, "gold.current") ?? ReadIntFact(values, "gold_current") ?? ReadIntFact(values, "gold")) is { } goldVal)
        {
            goldCurrent = Math.Max(0, goldVal);
            touched = true;
        }

        int goldMax = current.GoldMax;
        if (values is not null && (ReadIntFact(values, "gold.max") ?? ReadIntFact(values, "gold_max")) is { } goldMaxVal)
        {
            goldMax = Math.Max(1, goldMaxVal);
            touched = true;
        }

        int backpackMax = current.BackpackMax;
        if (values is not null && (ReadIntFact(values, "inventory.capacity") ?? ReadIntFact(values, "backpack_max")) is { } bpMaxVal)
        {
            backpackMax = Math.Max(1, bpMaxVal);
            touched = true;
        }

        int backpackUsed = current.BackpackUsed;
        if (values is not null && (ReadIntFact(values, "inventory") ?? ReadIntFact(values, "backpack_used")) is { } bpUsedVal)
        {
            backpackUsed = Math.Max(0, bpUsedVal);
            touched = true;
        }
        else if (values is not null && ReadBoolFact(values, "inventory.full") is { } bpFull)
        {
            backpackUsed = bpFull ? backpackMax : current.BackpackUsed;
            touched = true;
        }

        bool homeTpReady = current.HomeTeleportReady;
        if (values is not null && (ReadBoolFact(values, "home_teleport_ready") ?? ReadBoolFact(values, "teleport.home_ready")) is { } homeReadyVal)
        {
            homeTpReady = homeReadyVal;
            touched = true;
        }

        bool commonsTpReady = current.CommonsTeleportReady;
        if (values is not null && (ReadBoolFact(values, "commons_teleport_ready") ?? ReadBoolFact(values, "teleport.commons_ready")) is { } commonsReadyVal)
        {
            commonsTpReady = commonsReadyVal;
            touched = true;
        }

        double sigilSec = current.SigilRemainingSec;
        if (values is not null && (ReadDoubleFact(values, "sigil_remaining_sec") ?? ReadDoubleFact(values, "sigil.remaining_sec")) is { } sigilVal && double.IsFinite(sigilVal))
        {
            sigilSec = Math.Max(0.0, sigilVal);
            touched = true;
        }

        string activeDeckTag = current.ActiveDeckTag;
        if (values is not null && (ReadStringFact(values, "active_deck_tag") ?? ReadStringFact(values, "deck.active_tag")) is { } deckTagVal)
        {
            activeDeckTag = deckTagVal;
            touched = true;
        }

        int activeDeckCardCount = current.ActiveDeckCardCount;
        if (values is not null && (ReadIntFact(values, "active_deck_card_count") ?? ReadIntFact(values, "deck.card_count")) is { } deckCountVal)
        {
            activeDeckCardCount = Math.Max(0, deckCountVal);
            touched = true;
        }

        if (!touched)
        {
            return false;
        }

        DataObservedVitalsSnapshot? observedVitals = (observedHealth.HasValue || observedMana.HasValue || current.ObservedVitals?.EnergyRatio is not null)
            ? new DataObservedVitalsSnapshot(observedHealth, observedMana, current.ObservedVitals?.EnergyRatio, healthTicks, manaTicks)
            : null;

        nextResources = current with
        {
            Revision = current.Revision + 1,
            WizardSchool = school,
            WizardLevel = level,
            HealthRatio = healthRatio,
            ManaRatio = manaRatio,
            ObservedVitals = observedVitals,
            EnergyCurrent = energyCurrent,
            EnergyMax = energyMax,
            Potions = potions,
            GoldCurrent = goldCurrent,
            GoldMax = goldMax,
            BackpackUsed = backpackUsed,
            BackpackMax = backpackMax,
            HomeTeleportReady = homeTpReady,
            CommonsTeleportReady = commonsTpReady,
            SigilRemainingSec = sigilSec,
            ActiveDeckTag = activeDeckTag,
            ActiveDeckCardCount = activeDeckCardCount,
        };
        return true;
    }

    private DataBorrow BuildBorrowLocked() =>
        new(
            Sequence: _sequence,
            TransitionEpoch: _transitionEpoch,
            ObservedUtcTicks: _observedUtcTicks,
            MaxStalenessMs: _maxStalenessMs,
            Loading: _loading,
            Grounded: _grounded,
            Location: _location,
            MetaTags: _metaTags,
            LatestVision: _latestVision,
            LatestFacts: _latestFacts,
            CombatKnowledgePackJson: _combatKnowledgePackJson,
            WorldTopologyPackJson: _worldTopologyPackJson,
            LatestFactsEpoch: _latestFactsEpoch,
            SynthesizedCardsJson: _synthesizedCardsJson,
            ContextDomain: _contextDomain,
            KnowledgeDomain: _knowledgeDomain,
            IntentDomain: _intentDomain,
            ResourcesDomain: _resourcesDomain,
            ActionsDomain: _actionsDomain,
            GovernanceDomain: _governanceDomain,
            LastChangedTopics: _lastChangedTopics,
            MissingOwnerVitals: _missingOwnerVitals,
            CombatObservedUtcTicks: _combatObservation?.Ticks) { FactsBindingCurrent = _factsBindingCurrent };

    private Action<DataServiceEvent>[] SnapshotTopicListenersLocked(DataTopic changedTopics)
    {
        if (changedTopics == DataTopic.None || _topicSubscribers.Count == 0)
        {
            return [];
        }

        return _topicSubscribers
            .Where(s => (s.Topics & changedTopics) != DataTopic.None)
            .Select(s => s.Listener)
            .ToArray();
    }

    private void UnsubscribeTopic(long id)
    {
        lock (_ownerGate)
        {
            _topicSubscribers.RemoveAll(s => s.Id == id);
        }
    }

    private static void SyncDomainToBridge<T>(MaelstromRustBridge? bridge, DataTopic topic, T snapshot)
    {
        if (bridge is not { IsCreated: true })
        {
            return;
        }

        string json = JsonSerializer.Serialize(snapshot, DataDomainJsonOptions);
        bridge.PublishDataDomainJson((uint)topic, json);
    }

    private static void NotifyAll(
        DataBorrow borrow,
        DataTopic changedTopics,
        Action<DataServiceEvent>[] topicListeners,
        Action<DataBorrow>[] legacyListeners)
    {
        if (changedTopics != DataTopic.None && topicListeners.Length > 0)
        {
            var ev = new DataServiceEvent(borrow.Sequence, changedTopics, borrow);
            foreach (var listener in topicListeners)
            {
                listener(ev);
            }
        }

        foreach (var listener in legacyListeners)
        {
            listener(borrow);
        }
    }

    private static int CountTopologyAnchors(string? topologyJson)
    {
        if (string.IsNullOrWhiteSpace(topologyJson))
        {
            return 0;
        }

        try
        {
            using var doc = JsonDocument.Parse(topologyJson);
            if (doc.RootElement.ValueKind == JsonValueKind.Object &&
                doc.RootElement.TryGetProperty("anchors", out var anchorsEl) &&
                anchorsEl.ValueKind == JsonValueKind.Array)
            {
                return anchorsEl.GetArrayLength();
            }
        }
        catch (JsonException)
        {
        }

        return 0;
    }

    private static T? TryDeserializeDomain<T>(JsonElement root, string propertyName) where T : class
    {
        if (!root.TryGetProperty(propertyName, out var el) || el.ValueKind != JsonValueKind.Object)
        {
            return null;
        }

        return el.Deserialize<T>(DataDomainJsonOptions);
    }

    private static double TicksToMs(long utcTicks) =>
        utcTicks > 0 ? utcTicks / (double)TimeSpan.TicksPerMillisecond : 0.0;

    private static bool HasTag(IReadOnlyList<string> tags, params string[] candidates)
    {
        for (int i = 0; i < tags.Count; i++)
        {
            string tag = tags[i];
            for (int j = 0; j < candidates.Length; j++)
            {
                if (tag.Equals(candidates[j], StringComparison.OrdinalIgnoreCase))
                {
                    return true;
                }
            }
        }
        return false;
    }

    private static bool HasTagPrefix(IReadOnlyList<string> tags, string prefix)
    {
        for (int i = 0; i < tags.Count; i++)
        {
            if (tags[i].StartsWith(prefix, StringComparison.OrdinalIgnoreCase))
            {
                return true;
            }
        }
        return false;
    }

    private static string? ReadTagSuffix(IReadOnlyList<string> tags, string prefix)
    {
        for (int i = 0; i < tags.Count; i++)
        {
            if (tags[i].StartsWith(prefix, StringComparison.OrdinalIgnoreCase))
            {
                string suffix = tags[i].Substring(prefix.Length);
                if (!string.IsNullOrWhiteSpace(suffix))
                {
                    return suffix;
                }
            }
        }
        return null;
    }

    private static string? ReadStringFact(IReadOnlyDictionary<string, JsonElement> values, string key) =>
        values.TryGetValue(key, out var el) && el.ValueKind == JsonValueKind.String && !string.IsNullOrWhiteSpace(el.GetString())
            ? el.GetString()
            : null;

    private static bool? ReadBoolFact(IReadOnlyDictionary<string, JsonElement> values, string key) =>
        values.TryGetValue(key, out var el)
            ? el.ValueKind switch
            {
                JsonValueKind.True => true,
                JsonValueKind.False => false,
                _ => null,
            }
            : null;

    internal static double? ReadDoubleFact(IReadOnlyDictionary<string, JsonElement>? values, string key, bool allowNumericText = false)
    {
        if (values is null || !values.TryGetValue(key, out var el))
            return null;
        if (el.ValueKind == JsonValueKind.Number && el.TryGetDouble(out double number) && double.IsFinite(number))
            return number;
        if (allowNumericText && el.ValueKind == JsonValueKind.String &&
            double.TryParse(el.GetString(), NumberStyles.Float, CultureInfo.InvariantCulture, out number) && double.IsFinite(number))
            return number;
        return null;
    }

    private static int? ReadIntFact(IReadOnlyDictionary<string, JsonElement> values, string key) =>
        ReadDoubleFact(values, key) is { } d ? (int)Math.Round(d) : null;

    private static double[]? ReadDoubleArrayFact(IReadOnlyDictionary<string, JsonElement> values, string key)
    {
        if (!values.TryGetValue(key, out var el) || el.ValueKind != JsonValueKind.Array)
        {
            return null;
        }

        var list = new List<double>();
        foreach (var item in el.EnumerateArray())
        {
            if (item.ValueKind != JsonValueKind.Number || !item.TryGetDouble(out double d) || !double.IsFinite(d))
            {
                return null;
            }
            list.Add(d);
        }
        return list.ToArray();
    }

    /// <summary>
    /// Owner 2026-12-03 rule: a briefly lost gauge reading may carry for at most 5 seconds before
    /// being treated as unread. Matches <c>VITALS_CARRY_MS</c> in Rust <c>autonomous_game_engine.rs</c>.
    /// </summary>
    internal const int VitalsCarryMs = 5000;

    /// <summary>
    /// Returns recently observed health and mana ratios in <c>[0, 1]</c>, or <c>null</c> for any
    /// gauge that is unread, expired past <paramref name="carryMs"/>, non-finite, or invalidated by
    /// a wizard/target owner switch. Never defaults unread vitals to full (<c>1.0</c>).
    /// </summary>
    internal static (double? HealthRatio, double? ManaRatio) ReadRecentObservedVitals(
        DataBorrow borrow,
        long nowUtcTicks,
        int carryMs = VitalsCarryMs)
    {
        long windowTicks = TimeSpan.FromMilliseconds(Math.Max(0, carryMs)).Ticks;
        bool Recent(long ticks) => ticks > 0 && Math.Abs(nowUtcTicks - ticks) <= windowTicks;

        var missing = borrow.MissingOwnerVitals.GetValueOrDefault();
        bool healthMissingForOwner = (missing & MissingWizardVitals.Health) != 0;
        bool manaMissingForOwner = (missing & MissingWizardVitals.Mana) != 0;
        // After an owner switch, raw LatestFacts may belong to an unverified or former owner;
        // only the hub's owner-bound ObservedVitals projection may supply vitals.
        bool ownerScoped = borrow.MissingOwnerVitals.HasValue;

        var observed = borrow.ResourcesDomain?.ObservedVitals;
        var recentFacts = !ownerScoped && borrow.LatestFacts is { } latest && Recent(latest.ObservedUtc.Ticks)
            ? latest.Values
            : null;

        double? rawHp = healthMissingForOwner
            ? null
            : (Recent(observed?.HealthObservedUtcTicks ?? 0) ? observed!.HealthRatio : null)
                ?? ReadVitalRatio(recentFacts, "health");
        double? rawMana = manaMissingForOwner
            ? null
            : (Recent(observed?.ManaObservedUtcTicks ?? 0) ? observed!.ManaRatio : null)
                ?? ReadVitalRatio(recentFacts, "mana");

        double? hp = rawHp is { } h && double.IsFinite(h) ? Math.Clamp(h, 0.0, 1.0) : null;
        double? mp = rawMana is { } m && double.IsFinite(m) ? Math.Clamp(m, 0.0, 1.0) : null;
        return (hp, mp);
    }

    /// <summary>Prefer a current/maximum pair, then an explicit fraction, then percentage points.</summary>
    internal static double? ReadVitalRatio(IReadOnlyDictionary<string, JsonElement>? values, string resource)
    {
        if (values is null)
            return null;
        if (ReadDoubleFact(values, resource, true) is { } current &&
            ReadDoubleFact(values, resource + ".max", true) is > 0.0 and var maximum)
            return Math.Clamp(current / maximum, 0.0, 1.0);
        if ((ReadDoubleFact(values, resource + "_ratio", true) ?? ReadDoubleFact(values, "vital." + resource + "_ratio", true)) is { } fraction)
            return Math.Clamp(fraction, 0.0, 1.0);
        return ReadDoubleFact(values, resource + ".percent", true) is { } percent ? Math.Clamp(percent / 100.0, 0.0, 1.0) : null;
    }

    /// <summary>Only whole bottles of observed potion charge are available to the planner.</summary>
    internal static int? ReadUsablePotions(IReadOnlyDictionary<string, JsonElement>? values) =>
        ReadDoubleFact(values, "potions", true) is { } charge ? (int)Math.Floor(Math.Clamp(charge, 0.0, int.MaxValue)) : null;

    public void Dispose()
    {
        IsolatedTopicSubscription? recorderSub;
        lock (_ownerGate)
        {
            recorderSub = _recorderSubscription;
            _recorderSubscription = null;
            _sessionRecorder = null;
            _borrowers.Clear();
            _topicSubscribers.Clear();
        }
        recorderSub?.Dispose();
    }
}
