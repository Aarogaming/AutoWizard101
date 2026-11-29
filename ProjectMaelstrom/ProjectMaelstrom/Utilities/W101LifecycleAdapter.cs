using System.Collections.Concurrent;
using System.Security.Cryptography;

namespace ProjectMaelstrom.Utilities;

/// <summary>
/// Wizard101 adapter for <see cref="MaelstromHostLifecycle"/>.
/// Supplies W101 client matching rules, build-hash verification, planning-hand detection,
/// and combat-coach fact subscriptions while Maelstrom owns lifecycle and action authority.
/// </summary>
internal sealed class W101LifecycleAdapter : ILifecycleGameAdapter
{
    internal const string DefaultProcessName = "WizardGraphicalClient";

    internal static readonly CardFactSubscription CombatCoachSubscription = new(
        SubscriberId: "w101.combat-coach",
        RequiredFactIds:
        [
            "wizard.identity",
            "combat.duel",
            "combat.hand",
            "combat.card_instances",
            "combat.hover_target",
        ],
        CombatCoachOnly: true);

    private readonly Func<IReadOnlyList<GameWindow>> _windowSource;
    private readonly Func<GameWindow, string> _buildHashResolver;
    private readonly Func<ClientSessionIdentity, bool> _planningHandProbe;
    private readonly HashSet<string>? _supportedBuildHashes;
    private static readonly ConcurrentDictionary<(int ProcessId, long StartedUtcTicks), string> BuildHashCache = new();

    internal W101LifecycleAdapter(
        Func<IReadOnlyList<GameWindow>>? windowSource = null,
        Func<GameWindow, string>? buildHashResolver = null,
        Func<ClientSessionIdentity, bool>? planningHandProbe = null,
        IEnumerable<string>? supportedBuildHashes = null)
    {
        _windowSource = windowSource ?? GameWindows.List;
        _buildHashResolver = buildHashResolver ?? DefaultBuildHashResolver;
        _planningHandProbe = planningHandProbe ?? (_ => false);
        _supportedBuildHashes = supportedBuildHashes is null
            ? null
            : new HashSet<string>(supportedBuildHashes, StringComparer.OrdinalIgnoreCase);
    }

    public string GameId => "w101";

    public bool IsBuildSupported(string buildHash)
    {
        if (string.IsNullOrWhiteSpace(buildHash))
            return false;
        if (_supportedBuildHashes is null)
            return buildHash.Length == 64 && buildHash.All(Uri.IsHexDigit);
        return _supportedBuildHashes.Contains(buildHash);
    }

    public IReadOnlyList<DiscoveredClientCandidate> DiscoverMatchingClients()
    {
        var matches = new List<DiscoveredClientCandidate>();
        foreach (var w in _windowSource())
        {
            if (!string.Equals(w.ProcessName, DefaultProcessName, StringComparison.OrdinalIgnoreCase))
                continue;
            if (w.Handle == 0 || w.ProcessId <= 0 || w.StartedUtcTicks <= 0)
                continue;

            string buildHash = _buildHashResolver(w);
            matches.Add(new DiscoveredClientCandidate(
                GameId,
                w.Handle,
                w.ProcessId,
                w.StartedUtcTicks,
                buildHash,
                w.Title,
                IsFocused: false));
        }
        return matches;
    }

    public bool IsPlanningHandOpen(ClientSessionIdentity client) => _planningHandProbe(client);

    private static string DefaultBuildHashResolver(GameWindow window)
    {
        var key = (window.ProcessId, window.StartedUtcTicks);
        if (BuildHashCache.TryGetValue(key, out var cached))
            return cached;

        try
        {
            using var proc = System.Diagnostics.Process.GetProcessById(window.ProcessId);
            string? exe = proc.MainModule?.FileName;
            if (string.IsNullOrWhiteSpace(exe) || !File.Exists(exe))
                return string.Empty;
            using var stream = File.OpenRead(exe);
            string hash = Convert.ToHexString(SHA256.HashData(stream)).ToLowerInvariant();
            if (BuildHashCache.Count > 32)
                BuildHashCache.Clear();
            BuildHashCache[key] = hash;
            return hash;
        }
        catch
        {
            return string.Empty;
        }
    }
}

/// <summary>
/// Disposable desktop app adapter (e.g. Notepad or test harness) used to qualify
/// <c>start -&gt; discover -&gt; attach read-only -&gt; lose client -&gt; reattach</c>
/// independently of Wizard101.
/// </summary>
internal sealed class DisposableWindowLifecycleAdapter : ILifecycleGameAdapter
{
    private readonly string _processName;
    private readonly Func<IReadOnlyList<GameWindow>> _windowSource;

    internal DisposableWindowLifecycleAdapter(
        string gameId,
        string processName,
        Func<IReadOnlyList<GameWindow>>? windowSource = null)
    {
        ArgumentException.ThrowIfNullOrWhiteSpace(gameId);
        ArgumentException.ThrowIfNullOrWhiteSpace(processName);
        GameId = gameId;
        _processName = processName;
        _windowSource = windowSource ?? GameWindows.List;
    }

    public string GameId { get; }

    public bool IsBuildSupported(string buildHash) => !string.IsNullOrWhiteSpace(buildHash);

    public IReadOnlyList<DiscoveredClientCandidate> DiscoverMatchingClients()
    {
        var matches = new List<DiscoveredClientCandidate>();
        foreach (var w in _windowSource())
        {
            if (!string.Equals(w.ProcessName, _processName, StringComparison.OrdinalIgnoreCase))
                continue;
            if (w.Handle == 0 || w.ProcessId <= 0 || w.StartedUtcTicks <= 0)
                continue;

            matches.Add(new DiscoveredClientCandidate(
                GameId,
                w.Handle,
                w.ProcessId,
                w.StartedUtcTicks,
                "disposable-v1",
                w.Title,
                IsFocused: false));
        }
        return matches;
    }

    public bool IsPlanningHandOpen(ClientSessionIdentity client) => false;
}
