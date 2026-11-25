namespace ProjectMaelstrom.Utilities;

/// <summary>G3 slice: bind a pack's named actions (schema 2: id/title/key/duration_ms,
/// tools/game_packs.py:185–218) to IGameActionProvider dispatches. Data-driven: the pack
/// schema is the catalog; the binder maps ids → (key, duration) for dispatch.
/// </summary>
internal sealed record PackBoundAction(string Id, string Key, int DurationMs);

internal sealed class W101PackActionBinder
{
    private readonly IGameActionProvider _actions;
    internal W101PackActionBinder(IGameActionProvider actions) => _actions = actions;
    internal IReadOnlyList<PackBoundAction> Bound { get; private set; } = Array.Empty<PackBoundAction>();

    /// <summary>Bind a pack action list to dispatch handles (id → bounds). Pure mapping; no dispatch.
    /// Sets Bound so the scheduler-bound operation (W101PackAdapterOperation) dispatches what was bound.</summary>
    internal IReadOnlyList<PackBoundAction> Bind(IEnumerable<(string Id, string Key, int DurationMs)> packActions)
    {
        Bound = packActions.Select(a => new PackBoundAction(a.Id, a.Key, a.DurationMs)).ToList();
        return Bound;
    }

    /// <summary>Dispatch one bound action via the adapter (guarded by CanDispatch).</summary>
    internal Task<ActionReceipt> DispatchAsync(PackBoundAction action, OperationContext context, CancellationToken token)
    {
        if (!_actions.CanDispatch)
            return Task.FromResult(new ActionReceipt(action.Key, 0, "w101.pack-binder", Sent: false));
        return _actions.DispatchKeyAsync(context, action.Key, action.DurationMs, token);
    }
}
