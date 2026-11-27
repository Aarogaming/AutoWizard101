using System.Text;
using System.Text.Json;

namespace ProjectMaelstrom.Utilities;

/// <summary>
/// Pre-offered planner clock tiers controlling cadence and resource budget.
/// </summary>
internal enum PlannerTier
{
    Reflex = 0,
    ShortTerm = 1,
    LongTerm = 2
}

/// <summary>
/// Pre-offered clock intervals (ms) and staleness limits for tiered observation &amp; grounding.
/// </summary>
internal sealed record TierClockConfig(
    int ReflexMs = 16,
    int ShortTermMs = 250,
    int LongTermMs = 2000,
    int MaxGroundingStalenessMs = 5000);

/// <summary>
/// Result returned by an on-demand or post-transition "where am I" grounding probe
/// (UI-tree cross-check and/or pure-C#/Python ROI image recognition).
/// </summary>
internal sealed record GroundingProbeResult(
    string Location,
    string Source,
    IReadOnlyList<string> MetaTags,
    long SourceObservedUtcTicks);

/// <summary>
/// Epoch-fenced, staleness-checked snapshot of the current "where am I" grounding state
/// and trigger-gated background monitor activity.
/// </summary>
internal sealed record GroundingSnapshot(
    int SchemaVersion,
    long TransitionEpoch,
    bool Grounded,
    bool PendingPostTransition,
    string? Location,
    string? Source,
    IReadOnlyList<string> MetaTags,
    long SourceObservedUtcTicks,
    long GroundedUtcTicks,
    bool IsStale,
    bool EnergyRegenMonitorActive,
    double? EnergyPercent,
    int ReflexRuns,
    int ShortTermRuns,
    int LongTermRuns);

/// <summary>
/// Pure-C# (no-Rust), lock-free tiered subscriber for low-frequency Maelstrom data input
/// and on-demand / post-transition "where am I" grounding.
/// Checks run on pre-offered clock tiers (<see cref="PlannerTier"/>) and automatically
/// go quiet when their trigger/demand condition is already satisfied (e.g. energy at 100%).
/// </summary>
internal sealed class W101GroundingSubscriber
{
    private sealed class TieredCheckSlot
    {
        internal string Name { get; }
        internal PlannerTier Tier { get; }
        internal int IntervalMs { get; }
        internal double LastRunMs { get; private set; } = double.NegativeInfinity;
        internal bool ForceWake { get; private set; }
        internal bool IsQuiet { get; private set; }
        internal int ExecutionCount { get; private set; }
        private readonly Func<bool> _shouldRun;
        private readonly Action<double> _execute;

        internal TieredCheckSlot(string name, PlannerTier tier, int intervalMs, Func<bool> shouldRun, Action<double> execute)
        {
            Name = name;
            Tier = tier;
            IntervalMs = Math.Max(1, intervalMs);
            _shouldRun = shouldRun;
            _execute = execute;
        }

        internal void Wake() => ForceWake = true;

        internal bool TryRun(double nowMs)
        {
            if (!ForceWake && nowMs - LastRunMs < IntervalMs)
                return false;

            if (!_shouldRun())
            {
                IsQuiet = true;
                ForceWake = false;
                return false;
            }

            IsQuiet = false;
            ForceWake = false;
            LastRunMs = nowMs;
            ExecutionCount++;
            _execute(nowMs);
            return true;
        }
    }

    private readonly W101ObservationSubscriber _subscriber;
    private readonly TierClockConfig _clock;
    private readonly Func<W101UiTreeResult?, GroundingProbeResult?> _groundingProbe;
    private readonly Action<double, double?>? _energyRegenTick;
    private readonly List<TieredCheckSlot> _slots = new();

    private long _transitionEpoch = 1;
    private bool _wasLoading;
    private bool _pendingPostTransition;
    private bool _onDemandRequested;
    private W101UiTreeResult? _latestTree;
    private double? _energyPercent;

    private long _groundedEpoch;
    private bool _grounded;
    private string? _groundedLocation;
    private string? _groundedSource;
    private IReadOnlyList<string> _groundedTags = Array.Empty<string>();
    private long _groundedSourceTicks;
    private long _groundedAtTicks;

    private int _reflexRuns;
    private int _shortTermRuns;
    private int _longTermRuns;

    internal long TransitionEpoch => _transitionEpoch;
    internal bool EnergyRegenMonitorQuiet => _energyPercent is >= 100.0;

    internal W101GroundingSubscriber(
        string operationDirectory,
        TierClockConfig? clock = null,
        Func<W101UiTreeResult?, GroundingProbeResult?>? groundingProbe = null,
        Action<double, double?>? energyRegenTick = null)
    {
        _subscriber = new W101ObservationSubscriber(operationDirectory);
        _clock = clock ?? new TierClockConfig();
        _groundingProbe = groundingProbe ?? DefaultUiTreeGroundingProbe;
        _energyRegenTick = energyRegenTick;

        // Tier 1 (Reflex): fast lock-free tail poll + immediate epoch invalidation on loading transitions.
        _slots.Add(new TieredCheckSlot(
            "reflex-stream-tail",
            PlannerTier.Reflex,
            _clock.ReflexMs,
            shouldRun: () => true,
            execute: _ =>
            {
                _reflexRuns++;
                PollReflexTail();
            }));

        // Tier 2 (ShortTerm): event-driven / on-demand "where am I" grounding validator.
        // Goes quiet once current TransitionEpoch is grounded and fresh.
        _slots.Add(new TieredCheckSlot(
            "short-term-where-am-i",
            PlannerTier.ShortTerm,
            _clock.ShortTermMs,
            shouldRun: () => _pendingPostTransition || _onDemandRequested || IsGroundedStale(DateTime.UtcNow.Ticks),
            execute: _ =>
            {
                _shortTermRuns++;
                RunWhereAmIValidation();
            }));

        // Tier 3 (LongTerm): low-frequency energy regen monitor.
        // Automatically goes quiet when energy reaches 100%, wakes when energy drops below 100%.
        _slots.Add(new TieredCheckSlot(
            "long-term-energy-regen",
            PlannerTier.LongTerm,
            _clock.LongTermMs,
            shouldRun: () => _energyPercent is null || _energyPercent < 100.0,
            execute: nowMs =>
            {
                _longTermRuns++;
                _energyRegenTick?.Invoke(nowMs, _energyPercent);
            }));
    }

    /// <summary>
    /// Requests an immediate on-demand "where am I" grounding validation on the next step.
    /// </summary>
    internal void RequestWhereAmI()
    {
        _onDemandRequested = true;
        _slots[1].Wake();
    }

    /// <summary>
    /// Updates observed energy percentage (0-100) from resource telemetry; when &gt;= 100%,
    /// the LongTerm energy regen monitor automatically goes quiet until energy drops below 100%.
    /// </summary>
    internal void UpdateEnergyPercent(double? energyPercent)
    {
        bool wasFull = _energyPercent is >= 100.0;
        _energyPercent = energyPercent;
        if (wasFull && energyPercent is < 100.0)
            _slots[2].Wake();
    }

    /// <summary>
    /// Advances the tiered clock scheduler by one step at <paramref name="nowMs"/>,
    /// executing only due, non-quiet checks and returning the current <see cref="GroundingSnapshot"/>.
    /// </summary>
    internal GroundingSnapshot Step(double nowMs, JobDeckHost? host = null, string? jsonlSinkPath = null, ProjectMaelstrom.Data.MaelstromDataHub? hub = null)
    {
        foreach (var slot in _slots)
            slot.TryRun(nowMs);

        var snapshot = Snapshot(DateTime.UtcNow.Ticks);
        if (host is not null && _latestTree is not null)
            host.IngestUiTreeObservation(_latestTree, "w101-grounding-subscriber");

        hub?.PublishGrounding(snapshot);

        if (!string.IsNullOrWhiteSpace(jsonlSinkPath))
            AppendSnapshot(jsonlSinkPath, snapshot);

        return snapshot;
    }

    internal GroundingSnapshot Snapshot(long nowUtcTicks)
    {
        bool stale = IsGroundedStale(nowUtcTicks);
        bool validGrounded = _grounded && _groundedEpoch == _transitionEpoch && !stale;
        return new GroundingSnapshot(
            SchemaVersion: 1,
            TransitionEpoch: _transitionEpoch,
            Grounded: validGrounded,
            PendingPostTransition: _pendingPostTransition,
            Location: validGrounded ? _groundedLocation : null,
            Source: validGrounded ? _groundedSource : null,
            MetaTags: validGrounded ? _groundedTags : Array.Empty<string>(),
            SourceObservedUtcTicks: _groundedSourceTicks,
            GroundedUtcTicks: _groundedAtTicks,
            IsStale: stale,
            EnergyRegenMonitorActive: !EnergyRegenMonitorQuiet,
            EnergyPercent: _energyPercent,
            ReflexRuns: _reflexRuns,
            ShortTermRuns: _shortTermRuns,
            LongTermRuns: _longTermRuns);
    }

    private void PollReflexTail()
    {
        var events = _subscriber.PollStructured();
        foreach (var ev in events)
        {
            if (string.Equals(ev.Kind, "loading", StringComparison.OrdinalIgnoreCase))
            {
                bool nowLoading = ev.Loading == true;
                if (nowLoading && !_wasLoading)
                {
                    _transitionEpoch++;
                    _grounded = false;
                    _pendingPostTransition = false;
                }
                else if (!nowLoading && _wasLoading)
                {
                    // Loading just exited: increment epoch, invalidate prior location, and wake Tier 2.
                    _transitionEpoch++;
                    _grounded = false;
                    _pendingPostTransition = true;
                    _slots[1].Wake();
                }
                _wasLoading = nowLoading;
            }
            else if (string.Equals(ev.Kind, "tree", StringComparison.OrdinalIgnoreCase))
            {
                _latestTree = new W101UiTreeResult(
                    SchemaVersion: 1,
                    RunId: ev.RunId,
                    Operation: W101UiTreeOperation.Version,
                    SourceSha256: string.Empty,
                    Target: new WizwalkerTarget(0, 0, 0, "WizardGraphicalClient", string.Empty, string.Empty),
                    Status: "observed",
                    Code: "grounding-subscriber",
                    Loading: ev.Loading,
                    States: ev.States ?? new Dictionary<string, bool?>(),
                    ObservedUtcTicks: ev.SourceObservedUtcTicks,
                    StatesObservedUtcTicks: ev.StatesObservedUtcTicks ?? ev.SourceObservedUtcTicks,
                    DurationMs: 0,
                    CleanupConfirmed: false,
                    HookRestored: false,
                    LoadingSamples: _subscriber.LoadingSamples,
                    TreeSamples: _subscriber.TreeSamples,
                    TreeFailures: 0,
                    StableStates: ev.StableStates ?? new Dictionary<string, bool?>(),
                    QuestContext: ev.QuestContext,
                    StableQuestContext: ev.StableQuestContext,
                    CombatContext: ev.CombatContext,
                    InteractionTitle: ev.InteractionTitle,
                    StableInteractionTitle: ev.StableInteractionTitle,
                    PoseCandidate: ev.PoseCandidate,
                    Resources: ev.Resources,
                    ResourceCandidate: ev.ResourceCandidate,
                    WizardSubject: ev.WizardSubject,
                    WizardReference: ev.WizardReference,
                    DanceEntryContext: ev.DanceEntryContext,
                    PoseFailure: ev.PoseFailure);
            }
        }
    }

    private void RunWhereAmIValidation()
    {
        long capturedEpoch = _transitionEpoch;
        var probe = _groundingProbe(_latestTree);
        _onDemandRequested = false;

        // Epoch fence: discard probe if a loading transition occurred while probing.
        if (probe is null || capturedEpoch != _transitionEpoch)
            return;

        long nowTicks = DateTime.UtcNow.Ticks;
        if (probe.SourceObservedUtcTicks > 0 &&
            nowTicks - probe.SourceObservedUtcTicks > TimeSpan.FromMilliseconds(_clock.MaxGroundingStalenessMs).Ticks)
            return;

        _groundedEpoch = capturedEpoch;
        _grounded = true;
        _pendingPostTransition = false;
        _groundedLocation = probe.Location;
        _groundedSource = probe.Source;
        _groundedTags = probe.MetaTags;
        _groundedSourceTicks = probe.SourceObservedUtcTicks;
        _groundedAtTicks = nowTicks;
    }

    private bool IsGroundedStale(long nowUtcTicks)
    {
        if (!_grounded || _groundedEpoch != _transitionEpoch) return true;
        if (_groundedSourceTicks <= 0) return false;
        return nowUtcTicks - _groundedSourceTicks > TimeSpan.FromMilliseconds(_clock.MaxGroundingStalenessMs).Ticks;
    }

    private static GroundingProbeResult? DefaultUiTreeGroundingProbe(W101UiTreeResult? tree)
    {
        if (tree is null || tree.Loading == true) return null;
        var tags = new List<string>();
        foreach (var (state, val) in tree.States)
            if (val == true) tags.Add($"state:{state}");

        var intent = W101QuestIntent.Parse(tree.StableQuestContext?.ObjectiveText ?? tree.QuestContext?.ObjectiveText);
        string? location = !string.IsNullOrWhiteSpace(intent.Area)
            ? intent.Area
            : tree.StableInteractionTitle ?? tree.InteractionTitle;

        if (string.IsNullOrWhiteSpace(location))
        {
            location = tree.States.GetValueOrDefault("nativeIdle") == true ? "idle-world" : "unknown";
        }
        else
        {
            tags.Add($"location:{location}");
        }

        return new GroundingProbeResult(
            Location: location,
            Source: "ui-tree-cross-check",
            MetaTags: tags,
            SourceObservedUtcTicks: tree.StatesObservedUtcTicks > 0 ? tree.StatesObservedUtcTicks : tree.ObservedUtcTicks);
    }

    private static void AppendSnapshot(string path, GroundingSnapshot snapshot)
    {
        var full = Path.GetFullPath(path);
        var dir = Path.GetDirectoryName(full);
        if (!string.IsNullOrWhiteSpace(dir)) Directory.CreateDirectory(dir);
        using var stream = new FileStream(full, FileMode.Append, FileAccess.Write, FileShare.ReadWrite | FileShare.Delete);
        using var writer = new StreamWriter(stream, new UTF8Encoding(encoderShouldEmitUTF8Identifier: false));
        writer.WriteLine(JsonSerializer.Serialize(snapshot, WizwalkerOperation.Json));
    }
}
