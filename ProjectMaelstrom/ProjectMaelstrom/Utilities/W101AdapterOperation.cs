namespace ProjectMaelstrom.Utilities;

/// <summary>
/// A bounded Maelstrom operation that uses a W101Adapter + W101PackActionBinder as its
/// runtime home: observes via IGamePerceptionProvider (candidate facts), then dispatches a
/// bound pack action via IGameActionProvider (receipts), both through the shared scheduler
/// + GameInputLease. Binds the G10 adapter seams to the scheduler; receipts report what was
/// sent, not verified outcomes.
/// </summary>
internal static class W101PackAdapterOperation
{
    internal const string Id = "w101.pack-adapter";
    internal const string Version = "w101-pack-adapter-v1";

    internal static async Task<OperationOutcome> RunAsync(
        W101Adapter adapter, W101PackActionBinder binder, OperationContext context, CancellationToken token)
    {
        var perception = await adapter.Perception.ReadAsync(context, token).ConfigureAwait(false);
        var first = binder.Bound.FirstOrDefault();
        var dispatch = first is null ? null : await binder.DispatchAsync(first, context, token).ConfigureAwait(false);
        return new OperationOutcome(OperationState.Completed,
            $"adapter-read:{perception.Source} facts={perception.Facts.Count}; dispatched={dispatch?.Sent}",
            Array.Empty<string>());
    }

    /// <summary>Scheduler binding (G2 runtime home): submit the pack-adapter op through the
    /// shared scheduler (OperationScheduler.Submit). The op runs via the adapter's providers
    /// and the pack binder; no input dispatched outside the verified lease.</summary>
    internal static OperationTicket Submit(W101Adapter adapter, W101PackActionBinder binder, string directory, CancellationToken token)
    {
        var request = new OperationRequest(Guid.NewGuid().ToString("N"), Id, Version, 10,
            WritesGame: false, Target: adapter.Identity.ProcessName, Pins: new Dictionary<string, string>());
        using var scheduler = new OperationScheduler(directory);
        return scheduler.Submit(request, (ctx, t) => RunAsync(adapter, binder, ctx, t));
    }
}
