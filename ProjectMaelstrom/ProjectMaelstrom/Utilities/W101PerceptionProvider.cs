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
        var result = await read(cancellation).ConfigureAwait(false);
        var facts = new Dictionary<string, string>(StringComparer.OrdinalIgnoreCase);
        if (result != null)
        {
            foreach (var kv in result.States) facts[kv.Key] = kv.Value?.ToString() ?? "";
            foreach (var kv in result.StableStates) facts["stable." + kv.Key] = kv.Value?.ToString() ?? "";
        }
        return new GamePerceptionResult(Source: "w101.ui-tree", Facts: facts, RejectedReason: result?.Code);
    }
}
