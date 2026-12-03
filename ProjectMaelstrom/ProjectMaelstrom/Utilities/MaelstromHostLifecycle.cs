using System.Collections.Concurrent;

namespace ProjectMaelstrom.Utilities;

internal enum HostLifecycleStatus
{
    WaitingForClient,
    TargetPickerRequired,
    AttachedReadOnly,
    PlanningHandActive,
    Paused,
    Stopped,
}

internal enum ObservationCadenceMode
{
    WaitingIdle,
    PlanningHandVisualFrame,
}

internal sealed record DiscoveredClientCandidate(
    string GameId,
    long Handle,
    int ProcessId,
    long StartedUtcTicks,
    string BuildHash,
    string WindowTitle,
    bool IsFocused);

internal sealed record ClientSessionIdentity(
    string SessionId,
    string GameId,
    long Handle,
    int ProcessId,
    long StartedUtcTicks,
    string BuildHash);

internal sealed record PublishedSessionFact(
    string FactId,
    string Source,
    string ClientSessionId,
    DateTimeOffset ObservedUtc,
    double FreshnessSeconds,
    string ValueJson);

internal sealed record CardFactSubscription(
    string SubscriberId,
    IReadOnlyList<string> RequiredFactIds,
    bool CombatCoachOnly = false);

internal sealed record HostLifecycleSnapshot(
    HostLifecycleStatus Status,
    string StatusMessage,
    ObservationCadenceMode CadenceMode,
    TimeSpan PollInterval,
    ClientSessionIdentity? ActiveClient,
    IReadOnlyList<DiscoveredClientCandidate> PickerCandidates,
    bool ExplicitPausePreserved,
    bool ExplicitStopPreserved,
    bool InputLeaseHeld,
    int ActiveFactCount,
    int RetiredFactCount,
    long SessionGeneration);

/// <summary>
/// Adapter-supplied discovery and planning-hand rules consumed by <see cref="MaelstromHostLifecycle"/>.
/// Maelstrom owns lifecycle, subscriptions, freshness, and action authority; adapters supply matching rules.
/// </summary>
internal interface ILifecycleGameAdapter
{
    string GameId { get; }
    bool IsBuildSupported(string buildHash);
    IReadOnlyList<DiscoveredClientCandidate> DiscoverMatchingClients();
    bool IsPlanningHandOpen(ClientSessionIdentity client);
}

/// <summary>
/// Game-neutral host lifecycle coordinator:
/// single-host guard, 0/1/2+ read-only discovery without stealing focus, session-scoped fact
/// freshness &amp; immediate retirement on close/restart/patch, idle vs planning-hand cadence,
/// read-only advice vs lease-gated action, and Pause/Stop preservation across reconnects.
/// </summary>
internal sealed class MaelstromHostLifecycle
{
    internal static readonly TimeSpan DefaultIdleCadence = TimeSpan.FromSeconds(6);
    internal static readonly TimeSpan DefaultPlanningHandCadence = TimeSpan.FromMilliseconds(33);

    private readonly object _gate = new();
    private readonly List<ILifecycleGameAdapter> _adapters = [];
    private readonly ConcurrentDictionary<string, PublishedSessionFact> _activeFacts = new(StringComparer.Ordinal);
    private readonly List<PublishedSessionFact> _retiredFacts = [];
    private readonly Dictionary<string, CardFactSubscription> _subscriptions = new(StringComparer.Ordinal);

    private ClientSessionIdentity? _activeClient;
    private IReadOnlyList<DiscoveredClientCandidate> _pickerCandidates = [];
    private bool _explicitPause;
    private bool _explicitStop;
    private bool _inputLeaseHeld;
    private long _sessionGeneration;
    private string _statusMessage = "Waiting for a supported game client.";

    internal MaelstromHostLifecycle(IEnumerable<ILifecycleGameAdapter>? adapters = null)
    {
        if (adapters is not null)
            _adapters.AddRange(adapters);
    }

    internal void RegisterAdapter(ILifecycleGameAdapter adapter)
    {
        ArgumentNullException.ThrowIfNull(adapter);
        lock (_gate)
            _adapters.Add(adapter);
    }

    internal void SubscribeCard(CardFactSubscription subscription)
    {
        ArgumentNullException.ThrowIfNull(subscription);
        ArgumentException.ThrowIfNullOrWhiteSpace(subscription.SubscriberId);
        lock (_gate)
            _subscriptions[subscription.SubscriberId] = subscription;
    }

    internal IReadOnlyList<CardFactSubscription> GetActiveSubscriptions()
    {
        lock (_gate)
        {
            bool planningHand = false;
            if (_activeClient is { } active)
            {
                var adapter = _adapters.FirstOrDefault(a =>
                    string.Equals(a.GameId, active.GameId, StringComparison.OrdinalIgnoreCase));
                planningHand = adapter is not null && adapter.IsPlanningHandOpen(active);
            }

            return _subscriptions.Values
                .Where(s => !s.CombatCoachOnly || planningHand)
                .OrderBy(s => s.SubscriberId, StringComparer.Ordinal)
                .ToArray();
        }
    }

    /// <summary>True while an operator pause or stop is in force.</summary>
    internal bool ExplicitlyHalted
    {
        get { lock (_gate) return _explicitPause || _explicitStop; }
    }

    internal void SetExplicitPause(bool paused)
    {
        lock (_gate)
        {
            _explicitPause = paused;
            if (paused)
                _inputLeaseHeld = false;
        }
    }

    internal void SetExplicitStop(bool stopped)
    {
        lock (_gate)
        {
            _explicitStop = stopped;
            if (stopped)
                _inputLeaseHeld = false;
        }
    }

    /// <summary>
    /// Runs one bounded host discovery &amp; lifecycle tick (zero desktop input).
    /// </summary>
    internal HostLifecycleSnapshot Tick(DateTimeOffset? nowUtc = null)
    {
        var now = nowUtc ?? DateTimeOffset.UtcNow;
        lock (_gate)
        {
            var allMatches = new List<(ILifecycleGameAdapter Adapter, DiscoveredClientCandidate Candidate)>();
            foreach (var adapter in _adapters)
            {
                foreach (var candidate in adapter.DiscoverMatchingClients())
                {
                    if (string.Equals(candidate.GameId, adapter.GameId, StringComparison.OrdinalIgnoreCase))
                        allMatches.Add((adapter, candidate));
                }
            }

            if (_activeClient is { } current)
            {
                var stillAlive = allMatches.FirstOrDefault(m =>
                    m.Candidate.Handle == current.Handle &&
                    m.Candidate.ProcessId == current.ProcessId &&
                    m.Candidate.StartedUtcTicks == current.StartedUtcTicks &&
                    string.Equals(m.Candidate.BuildHash, current.BuildHash, StringComparison.Ordinal));

                if (stillAlive.Candidate is null)
                {
                    RetireCurrentClientLocked("Client closed, restarted, or patched; retired stale session facts.");
                }
                else if (!stillAlive.Adapter.IsBuildSupported(stillAlive.Candidate.BuildHash))
                {
                    RetireCurrentClientLocked($"Adapter rejected unsupported build '{stillAlive.Candidate.BuildHash}'.");
                }
            }

            if (_activeClient is null)
            {
                if (allMatches.Count == 0)
                {
                    _pickerCandidates = [];
                    _statusMessage = _explicitStop
                        ? "Stopped; waiting for user resume before attaching."
                        : _explicitPause
                            ? "Paused; waiting for a supported game client."
                            : "Waiting for a supported game client.";
                }
                else if (allMatches.Count == 1)
                {
                    var (adapter, c) = allMatches[0];
                    if (!adapter.IsBuildSupported(c.BuildHash))
                    {
                        _pickerCandidates = [];
                        _statusMessage = $"Detected {c.GameId} PID {c.ProcessId}, but build '{c.BuildHash}' is unsupported by adapter.";
                    }
                    else
                    {
                        _pickerCandidates = [];
                        AttachReadOnlyLocked(c);
                    }
                }
                else
                {
                    _pickerCandidates = allMatches.Select(m => m.Candidate).ToArray();
                    _statusMessage = $"Multiple matching clients detected ({allMatches.Count}); target picker required.";
                }
            }

            return BuildSnapshotLocked(now);
        }
    }

    internal bool SelectPickerTarget(long handle, int processId)
    {
        lock (_gate)
        {
            var chosen = _pickerCandidates.FirstOrDefault(c => c.Handle == handle && c.ProcessId == processId);
            if (chosen is null)
                return false;

            var adapter = _adapters.FirstOrDefault(a =>
                string.Equals(a.GameId, chosen.GameId, StringComparison.OrdinalIgnoreCase));
            if (adapter is null || !adapter.IsBuildSupported(chosen.BuildHash))
                return false;

            _pickerCandidates = [];
            AttachReadOnlyLocked(chosen);
            return true;
        }
    }

    internal bool PublishFact(
        string factId,
        string source,
        string clientSessionId,
        DateTimeOffset observedUtc,
        double freshnessSeconds,
        string valueJson)
    {
        ArgumentException.ThrowIfNullOrWhiteSpace(factId);
        ArgumentException.ThrowIfNullOrWhiteSpace(source);
        ArgumentException.ThrowIfNullOrWhiteSpace(clientSessionId);

        lock (_gate)
        {
            if (_activeClient is null ||
                !string.Equals(_activeClient.SessionId, clientSessionId, StringComparison.Ordinal))
            {
                return false;
            }

            _activeFacts[factId] = new PublishedSessionFact(
                factId,
                source,
                clientSessionId,
                observedUtc,
                freshnessSeconds,
                valueJson);
            return true;
        }
    }

    internal IReadOnlyList<PublishedSessionFact> ReadFreshFacts(DateTimeOffset nowUtc)
    {
        lock (_gate)
        {
            if (_activeClient is null)
                return [];

            return _activeFacts.Values
                .Where(f => (nowUtc - f.ObservedUtc).TotalSeconds <= f.FreshnessSeconds)
                .OrderBy(f => f.FactId, StringComparer.Ordinal)
                .ToArray();
        }
    }

    internal IReadOnlyList<PublishedSessionFact> GetRetiredFacts()
    {
        lock (_gate)
            return _retiredFacts.ToArray();
    }

    /// <summary>
    /// Advice/help requests stay strictly read-only and never acquire the input lease.
    /// Action requests acquire the input lease only when attached, not paused/stopped, and authorized.
    /// </summary>
    internal bool RequestHelp(bool actionRequested, out string reason)
    {
        lock (_gate)
        {
            if (!actionRequested)
            {
                reason = _activeClient is null
                    ? "Read-only advice: no active client attached."
                    : $"Read-only advice served from session '{_activeClient.SessionId}' without acquiring input lease.";
                return true;
            }

            if (_explicitStop || _explicitPause)
            {
                _inputLeaseHeld = false;
                reason = "Action blocked: explicit Pause or Stop latch is active.";
                return false;
            }

            if (_activeClient is null)
            {
                _inputLeaseHeld = false;
                reason = "Action blocked: no client attached.";
                return false;
            }

            _inputLeaseHeld = true;
            reason = $"Action lease acquired for session '{_activeClient.SessionId}'.";
            return true;
        }
    }

    /// <summary>
    /// Resolves a subscribed card's required facts, refreshing only missing or stale entries
    /// via <paramref name="refreshMissingOrStale"/>. Keeps advice strictly read-only and
    /// acquires the input lease only when <paramref name="actionRequested"/> is true.
    /// </summary>
    internal bool RequestHelpWithRefresh(
        string subscriberId,
        bool actionRequested,
        Func<IReadOnlyList<string>, ClientSessionIdentity, IReadOnlyList<PublishedSessionFact>>? refreshMissingOrStale,
        DateTimeOffset? nowUtc,
        out IReadOnlyDictionary<string, PublishedSessionFact> resolvedFacts,
        out string reason)
    {
        ArgumentException.ThrowIfNullOrWhiteSpace(subscriberId);
        var now = nowUtc ?? DateTimeOffset.UtcNow;

        lock (_gate)
        {
            var result = new Dictionary<string, PublishedSessionFact>(StringComparer.Ordinal);
            if (_activeClient is null)
            {
                _inputLeaseHeld = false;
                resolvedFacts = result;
                reason = "No active client attached.";
                return false;
            }

            IReadOnlyList<string> required = _subscriptions.TryGetValue(subscriberId, out var sub)
                ? sub.RequiredFactIds
                : [];

            var staleOrMissing = new List<string>();
            foreach (var factId in required)
            {
                if (_activeFacts.TryGetValue(factId, out var existing) &&
                    (now - existing.ObservedUtc).TotalSeconds <= existing.FreshnessSeconds)
                {
                    result[factId] = existing;
                }
                else
                {
                    staleOrMissing.Add(factId);
                }
            }

            if (staleOrMissing.Count > 0 && refreshMissingOrStale is not null)
            {
                foreach (var refreshed in refreshMissingOrStale(staleOrMissing, _activeClient))
                {
                    if (string.Equals(refreshed.ClientSessionId, _activeClient.SessionId, StringComparison.Ordinal))
                    {
                        _activeFacts[refreshed.FactId] = refreshed;
                        result[refreshed.FactId] = refreshed;
                    }
                }
            }

            resolvedFacts = result;
            if (!actionRequested)
            {
                reason = $"Read-only advice served for '{subscriberId}' ({result.Count}/{required.Count} facts fresh).";
                return true;
            }

            if (_explicitStop || _explicitPause)
            {
                _inputLeaseHeld = false;
                reason = "Action blocked: explicit Pause or Stop latch is active.";
                return false;
            }

            _inputLeaseHeld = true;
            reason = $"Action lease acquired for '{subscriberId}' on session '{_activeClient.SessionId}'.";
            return true;
        }
    }

    internal void ReleaseActionLease()
    {
        lock (_gate)
            _inputLeaseHeld = false;
    }

    private void AttachReadOnlyLocked(DiscoveredClientCandidate c)
    {
        _sessionGeneration++;
        string sid = $"{c.GameId}:{c.ProcessId}:{c.StartedUtcTicks}:g{_sessionGeneration}";
        _activeClient = new ClientSessionIdentity(sid, c.GameId, c.Handle, c.ProcessId, c.StartedUtcTicks, c.BuildHash);
        _inputLeaseHeld = false; // Always attach read-only; never steal focus or acquire input.
        _statusMessage = _explicitStop
            ? $"Attached read-only to {c.GameId} PID {c.ProcessId} (Stop latch preserved)."
            : _explicitPause
                ? $"Attached read-only to {c.GameId} PID {c.ProcessId} (Pause latch preserved)."
                : $"Attached read-only to {c.GameId} PID {c.ProcessId}; waiting for cards or advice.";
    }

    private void RetireCurrentClientLocked(string message)
    {
        foreach (var kv in _activeFacts)
            _retiredFacts.Add(kv.Value);
        _activeFacts.Clear();
        _activeClient = null;
        _inputLeaseHeld = false;
        _statusMessage = message;
    }

    private HostLifecycleSnapshot BuildSnapshotLocked(DateTimeOffset now)
    {
        var cadence = ObservationCadenceMode.WaitingIdle;
        var poll = DefaultIdleCadence;
        var status = HostLifecycleStatus.WaitingForClient;

        if (_explicitStop)
        {
            status = HostLifecycleStatus.Stopped;
        }
        else if (_explicitPause)
        {
            status = HostLifecycleStatus.Paused;
        }
        else if (_pickerCandidates.Count > 1)
        {
            status = HostLifecycleStatus.TargetPickerRequired;
        }
        else if (_activeClient is { } active)
        {
            var adapter = _adapters.FirstOrDefault(a =>
                string.Equals(a.GameId, active.GameId, StringComparison.OrdinalIgnoreCase));
            if (adapter is not null && adapter.IsPlanningHandOpen(active))
            {
                status = HostLifecycleStatus.PlanningHandActive;
                cadence = ObservationCadenceMode.PlanningHandVisualFrame;
                poll = DefaultPlanningHandCadence;
            }
            else
            {
                status = HostLifecycleStatus.AttachedReadOnly;
            }
        }

        return new HostLifecycleSnapshot(
            status,
            _statusMessage,
            cadence,
            poll,
            _activeClient,
            _pickerCandidates,
            _explicitPause,
            _explicitStop,
            _inputLeaseHeld,
            _activeFacts.Count,
            _retiredFacts.Count,
            _sessionGeneration);
    }
}

/// <summary>
/// Non-WTS Windows sign-in startup and single-host ownership helpers.
/// Uses per-user Startup folder / HKCU Run command generation (never Windows Task Scheduler)
/// paired with a named <see cref="Mutex"/> so opening the Spellbook or signing in cannot spawn two hosts.
/// </summary>
internal static class MaelstromSignInStartup
{
    internal const string SingleHostMutexName = @"Local\MaelstromDeckHostSingleOwner";

    internal static string BuildStartupShortcutTarget(string installedExePath, string dataRoot, string stopFilePath)
    {
        ArgumentException.ThrowIfNullOrWhiteSpace(installedExePath);
        ArgumentException.ThrowIfNullOrWhiteSpace(dataRoot);
        ArgumentException.ThrowIfNullOrWhiteSpace(stopFilePath);

        string exe = Path.GetFullPath(installedExePath);
        string root = Path.GetFullPath(dataRoot);
        string stop = Path.GetFullPath(stopFilePath);
        return $"\"{exe}\" --deck-host \"{root}\" \"{stop}\"";
    }

    internal static string GetUserStartupShortcutPath(string? startupFolderOverride = null)
    {
        string folder = !string.IsNullOrWhiteSpace(startupFolderOverride)
            ? startupFolderOverride
            : Environment.GetFolderPath(Environment.SpecialFolder.Startup);
        return Path.Combine(folder, "MaelstromDeckHost.lnk");
    }

    /// <summary>
    /// Attempts to claim single-owner host mutex. Returns null if another host already owns it.
    /// </summary>
    internal static Mutex? TryAcquireSingleHostOwnership(string mutexName = SingleHostMutexName)
    {
        var mutex = new Mutex(initiallyOwned: true, name: mutexName, out bool createdNew);
        if (!createdNew)
        {
            mutex.Dispose();
            return null;
        }
        return mutex;
    }
}
