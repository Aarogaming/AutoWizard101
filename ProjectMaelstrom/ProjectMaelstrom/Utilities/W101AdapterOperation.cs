namespace ProjectMaelstrom.Utilities;

/// <summary>
/// A bounded Maelstrom operation that uses an IGameAdapter + W101PackActionBinder as its
/// runtime home: observes via IGamePerceptionProvider (candidate facts), then dispatches a
/// bound pack action via IGameActionProvider (receipts), both through the shared scheduler
/// + GameInputLease. Binds the G10 adapter seams to the scheduler; receipts report what was
/// sent, not verified outcomes. Submit is read-only (no lease); SubmitWrite is the write-capable
/// admission shape for an owner-scoped live run.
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

    /// <summary>Write-capable admission shape. The target is the selected process instance, so a
    /// lease cannot be bound to a replaced window. Caller owns the owner-scoped live decision.</summary>
    internal static OperationRequest PrepareWrite(GameTargetIdentity target, int timeoutSeconds = 10)
    {
        ArgumentNullException.ThrowIfNull(target);
        if (target.ProcessId <= 0 || target.StartedUtcTicks <= 0)
            throw new InvalidDataException("A write target needs a process id and start ticks.");
        var window = new GameWindow((nint)target.Handle, target.ProcessId, target.StartedUtcTicks,
            target.ProcessName, target.ImagePath);
        return OperationRequestSnapshot.Freeze(new OperationRequest(Guid.NewGuid().ToString("N"),
            Id + ".write", Version, timeoutSeconds, WritesGame: true,
            Target: ModuleOwnedInput.TargetId(window), Pins: new Dictionary<string, string>()));
    }

    internal static OperationTicket SubmitWrite(OperationScheduler scheduler, IGameAdapter adapter,
        W101PackActionBinder binder, GameTargetIdentity target, int timeoutSeconds = 10)
    {
        var request = PrepareWrite(target, timeoutSeconds);
        return scheduler.Submit(request, (ctx, t) => RunWriteAsync(adapter, binder, ctx, t));
    }

    /// <summary>Write path. No dispatch unless the single input owner is admitted; the gate can
    /// be injected for offline tests. Receipts report what was sent, never a verified outcome.</summary>
    internal static async Task<OperationOutcome> RunWriteAsync(IGameAdapter adapter,
        W101PackActionBinder binder, OperationContext context, CancellationToken token, Func<bool>? gate = null)
    {
        token.ThrowIfCancellationRequested();
        var admitted = gate?.Invoke() ?? (context.Input is { CanDispatch: true } &&
            ReferenceEquals(context.Input, GameInputLease.Current));
        if (!admitted)
            return new(OperationState.Failed, "write-capability-not-admitted: no admitted input owner", []);
        var perception = await adapter.Perception.ReadAsync(context, token).ConfigureAwait(false);
        var first = binder.Bound.FirstOrDefault();
        if (first is null)
            return new(OperationState.Completed, $"adapter-read:{perception.Source} facts={perception.Facts.Count}; no-bound-action", []);
        var receipt = await binder.DispatchAsync(first, context, token).ConfigureAwait(false);
        return new(OperationState.Completed,
            $"adapter-read:{perception.Source} facts={perception.Facts.Count}; dispatched={receipt.Sent}; source={receipt.Source}", []);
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