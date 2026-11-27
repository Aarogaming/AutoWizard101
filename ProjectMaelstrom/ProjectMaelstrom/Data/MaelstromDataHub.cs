using ProjectMaelstrom.Utilities;
using ProjectMaelstrom.Vision;

namespace ProjectMaelstrom.Data;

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
    string? WorldTopologyPackJson = null)
{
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
    private readonly object _ownerGate = new();
    private readonly List<Action<DataBorrow>> _borrowers = [];
    private readonly int _maxStalenessMs;

    private long _sequence;
    private long _transitionEpoch = 1;
    private long _observedUtcTicks;
    private bool _loading;
    private bool _grounded;
    private string? _location;
    private IReadOnlyList<string> _metaTags = Array.Empty<string>();
    private VisionObservationEvent? _latestVision;
    private JobFacts? _latestFacts;
    private string? _combatKnowledgePackJson;
    private string? _worldTopologyPackJson;

    internal MaelstromVisionEngine Vision { get; }
    internal MaelstromRustBridge? Bridge { get; }
    internal MaelstromUnifiedHost.MaelstromDataSubscriber? Subscriber { get; }

    internal MaelstromDataHub(
        MaelstromVisionEngine? vision = null,
        MaelstromRustBridge? bridge = null,
        MaelstromUnifiedHost.MaelstromDataSubscriber? subscriber = null,
        int maxStalenessMs = 5000)
    {
        _maxStalenessMs = Math.Max(50, maxStalenessMs);
        Bridge = bridge;
        Subscriber = subscriber;
        Vision = vision ?? new MaelstromVisionEngine(dataService: bridge, dataSubscriber: subscriber);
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
        lock (_ownerGate)
        {
            if (loading != _loading)
            {
                _transitionEpoch++;
                if (loading) _grounded = false;
            }
            _loading = loading;
            _observedUtcTicks = Math.Max(_observedUtcTicks, observedUtcTicks);
            _sequence++;
            borrow = BuildBorrowLocked();
            listeners = _borrowers.ToArray();
        }
        NotifyBorrowers(borrow, listeners);
        return borrow;
    }

    internal DataBorrow PublishGrounding(GroundingSnapshot grounding)
    {
        ArgumentNullException.ThrowIfNull(grounding);
        DataBorrow borrow;
        Action<DataBorrow>[] listeners;
        lock (_ownerGate)
        {
            _transitionEpoch = Math.Max(_transitionEpoch, grounding.TransitionEpoch);
            _grounded = grounding.Grounded;
            _location = grounding.Location;
            _metaTags = grounding.MetaTags;
            _observedUtcTicks = Math.Max(_observedUtcTicks, grounding.SourceObservedUtcTicks > 0 ? grounding.SourceObservedUtcTicks : DateTime.UtcNow.Ticks);
            _sequence++;
            borrow = BuildBorrowLocked();
            listeners = _borrowers.ToArray();
        }
        NotifyBorrowers(borrow, listeners);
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
        lock (_ownerGate)
        {
            _combatKnowledgePackJson = string.IsNullOrWhiteSpace(combatKnowledgeJson) ? null : combatKnowledgeJson;
            _observedUtcTicks = Math.Max(_observedUtcTicks, DateTime.UtcNow.Ticks);
            _sequence++;
            borrow = BuildBorrowLocked();
            listeners = _borrowers.ToArray();
        }
        NotifyBorrowers(borrow, listeners);
        return borrow;
    }

    internal DataBorrow PublishWorldTopologyPack(string? worldTopologyJson)
    {
        DataBorrow borrow;
        Action<DataBorrow>[] listeners;
        lock (_ownerGate)
        {
            _worldTopologyPackJson = string.IsNullOrWhiteSpace(worldTopologyJson) ? null : worldTopologyJson;
            _observedUtcTicks = Math.Max(_observedUtcTicks, DateTime.UtcNow.Ticks);
            _sequence++;
            borrow = BuildBorrowLocked();
            listeners = _borrowers.ToArray();
        }
        NotifyBorrowers(borrow, listeners);
        return borrow;
    }

    private void OnVisionEvent(VisionObservationEvent ev)
    {
        DataBorrow borrow;
        Action<DataBorrow>[] listeners;
        lock (_ownerGate)
        {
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
            _metaTags = ev.MetaTags;
            _observedUtcTicks = Math.Max(_observedUtcTicks, ev.ObservedUtcTicks);
            _sequence++;
            borrow = BuildBorrowLocked();
            listeners = _borrowers.ToArray();
        }
        NotifyBorrowers(borrow, listeners);
    }

    private void OnDataServiceFacts(JobFacts facts)
    {
        DataBorrow borrow;
        Action<DataBorrow>[] listeners;
        lock (_ownerGate)
        {
            _latestFacts = facts;
            _observedUtcTicks = Math.Max(_observedUtcTicks, facts.ObservedUtc.Ticks);
            _sequence++;
            borrow = BuildBorrowLocked();
            listeners = _borrowers.ToArray();
        }
        NotifyBorrowers(borrow, listeners);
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
            WorldTopologyPackJson: _worldTopologyPackJson);

    private static void NotifyBorrowers(DataBorrow borrow, Action<DataBorrow>[] listeners)
    {
        foreach (var listener in listeners) listener(borrow);
    }

    public void Dispose()
    {
        lock (_ownerGate) _borrowers.Clear();
    }
}
