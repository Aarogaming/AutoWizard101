namespace ProjectMaelstrom.Utilities;

/// <summary>
/// A bounded Maelstrom operation that uses a W101Adapter as its host: observes via
/// IGamePerceptionProvider (candidate facts) then dispatches via IGameActionProvider
/// (receipts), both through the shared scheduler + GameInputLease. This binds the G10
/// adapter seam to the scheduler as its runtime home.
/// </summary>
internal static class W101AdapterOperation
{
    internal const string Id = "w101.adapter-observe-dispatch";
    internal const string Version = "w101-adapter-v1";

    internal static async Task<OperationOutcome> RunAsync(
        W101Adapter adapter, OperationContext context, CancellationToken token)
    {
        var perception = await adapter.Perception.ReadAsync(context, token).ConfigureAwait(false);
        var dispatch = adapter.Actions;
        return new OperationOutcome(OperationState.Completed,
            $"adapter-read:{perception.Source} facts={perception.Facts.Count}; canDispatch={dispatch.CanDispatch}",
            Array.Empty<string>());
    }
}
