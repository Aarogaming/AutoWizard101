namespace ProjectMaelstrom.Utilities;

/// <summary>
/// A bounded Maelstrom operation that uses an IGameAdapter + W101PackActionBinder as its
/// runtime home: observes via IGamePerceptionProvider (candidate facts), then dispatches a
/// bound pack action via IGameActionProvider (receipts), both through the shared scheduler
/// + GameInputLease. Binds the G10 adapter seams to the scheduler; receipts report what was
/// sent, not verified outcomes. Submit binds to the application's shared scheduler
/// (ApplicationOperations.For); RunOnceAsync is the offline one-shot variant.
/// </summary>
internal static class W101PackAdapterOperation
{
    internal const string Id = "w101.pack-adapter";
    internal const string Version = "w101-pack-adapter-v1";

    /// <summary>Bind one adapter run to a shared scheduler (the G10 adoption point).
    /// Read-only by default: WritesGame=false acquires no input lease, so dispatch stays
    /// rejected (Sent=false) until an authorized live path admits the lease.</summary>
    internal static OperationTicket Submit(OperationScheduler scheduler, IGameAdapter adapter, W101PackActionBinder binder)
    {
        var request = new OperationRequest(Guid.NewGuid().ToString("N"), Id, Version, 10,
            WritesGame: false, Target: "Wizard101", Pins: new Dictionary<string, string>());
        return scheduler.Submit(request, (ctx, t) => RunAsync(adapter, binder, ctx, t));
    }

    internal static async Task<OperationReceipt> RunOnceAsync(
        W101Adapter adapter, W101PackActionBinder binder, string directory, CancellationToken token)
    {
        await using var scheduler = new OperationScheduler(directory);
        var ticket = Submit(scheduler, adapter, binder);
        return await ticket.Completion.ConfigureAwait(false);
    }

    internal static async Task<OperationOutcome> RunAsync(
        IGameAdapter adapter, W101PackActionBinder binder, OperationContext context, CancellationToken token)
    {
        var perception = await adapter.Perception.ReadAsync(context, token).ConfigureAwait(false);
        var first = binder.Bound.FirstOrDefault();
        var dispatch = first is null ? null : await binder.DispatchAsync(first, context, token).ConfigureAwait(false);
        return new OperationOutcome(OperationState.Completed,
            $"adapter-read:{perception.Source} facts={perception.Facts.Count}; dispatched={dispatch?.Sent}",
            Array.Empty<string>());
    }
}