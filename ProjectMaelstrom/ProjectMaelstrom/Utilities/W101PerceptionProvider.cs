namespace ProjectMaelstrom.Utilities;

/// <summary>
/// Read-only IGamePerceptionProvider for the registered W101 build. Runs the bounded
/// facts-watch observation pipeline (shared owner, no input) via W101FactsCycle and maps
/// the observed states to a GamePerceptionResult. Never dispatches input; values are
/// candidates (see IGamePerceptionProvider doc).
/// </summary>
internal sealed class W101PerceptionProvider : IGamePerceptionProvider
{
    private readonly string _workspace;
    private readonly string _dataRoot;

    internal W101PerceptionProvider(GameTargetIdentity identity, string workspace, string dataRoot)
    {
        Identity = identity;
        _workspace = workspace;
        _dataRoot = dataRoot;
    }

    public GameTargetIdentity Identity { get; }

    public async Task<GamePerceptionResult> ReadAsync(OperationContext context, CancellationToken cancellation)
    {
        cancellation.ThrowIfCancellationRequested();
        var target = new WizwalkerTarget(Identity.Handle, Identity.ProcessId, Identity.StartedUtcTicks,
            Identity.ProcessName, Identity.ImagePath, Identity.ImageSha256);
        if (!GameWindows.IsCurrent(target.Window))
            throw new InvalidOperationException("The W101 perception target is no longer current.");
        var launch = WizwalkerLaunch.FromWorkspace(_workspace);
        await using var scheduler = new OperationScheduler(_dataRoot);
        var read = W101FactsCycle.Create(scheduler, target, launch, includePoseContext: false);
        return await ReadFromAsync(read, cancellation).ConfigureAwait(false);
    }

    /// <summary>The fixed diagnostic codes W101FactsCycle raises when the client no longer matches what the worker was
    /// reviewed against. They mean "this channel cannot speak", not "something crashed", so they become a rejected
    /// perception result the caller can act on (fallback ladder, verify-ui) instead of an exception that stops the caller.
    /// Any other exception still propagates.</summary>
    internal static readonly IReadOnlySet<string> CompatibilityCodes = new HashSet<string>(StringComparer.Ordinal)
    {
        "client-build-unreviewed", "root-signature-unavailable", "root-instruction-changed",
        "scratch-signature-unavailable", "dependency-unavailable", "ui-observation-unavailable",
    };

    internal static async Task<GamePerceptionResult> ReadFromAsync(
        Func<CancellationToken, Task<W101UiTreeResult?>> read, CancellationToken cancellation)
    {
        ArgumentNullException.ThrowIfNull(read);
        W101UiTreeResult? result;
        try
        {
            result = await read(cancellation).ConfigureAwait(false);
        }
        catch (InvalidOperationException ex) when (ex.Message is { } code && CompatibilityCodes.Contains(code))
        {
            return new GamePerceptionResult(Source: "w101.ui-tree", Facts: new Dictionary<string, string>(), RejectedReason: code);
        }
        var facts = new Dictionary<string, string>(StringComparer.OrdinalIgnoreCase);
        if (result != null)
        {
            foreach (var kv in result.States) facts[kv.Key] = kv.Value?.ToString() ?? "";
            foreach (var kv in result.StableStates) facts["stable." + kv.Key] = kv.Value?.ToString() ?? "";
        }
        return new GamePerceptionResult(Source: "w101.ui-tree", Facts: facts, RejectedReason: result?.Code);
    }
}
