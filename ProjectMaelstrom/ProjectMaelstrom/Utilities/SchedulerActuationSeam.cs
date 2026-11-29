namespace ProjectMaelstrom.Utilities;

/// <summary>
/// Safe replacement for direct lease-stealing actuation (<c>JobDeckHost.Actuate</c>):
/// submits every actuation request through <see cref="OperationScheduler.Submit"/> so execution
/// uses only its own scheduler-issued <see cref="OperationContext"/>, <see cref="GameInputLease"/>,
/// and cooperative <see cref="CancellationToken"/>.
/// </summary>
internal static class SchedulerActuationSeam
{
    internal static async Task<OperationReceipt> SubmitProposalAsync(
        OperationScheduler scheduler,
        MaelstromActuationProposal proposal,
        string target,
        bool writesGame,
        Func<MaelstromActuationProposal, OperationContext, CancellationToken, Task<OperationOutcome>> dispatch,
        int timeoutSeconds = 30,
        CancellationToken cancellationToken = default)
    {
        ArgumentNullException.ThrowIfNull(scheduler);
        ArgumentNullException.ThrowIfNull(proposal);
        ArgumentException.ThrowIfNullOrWhiteSpace(target);
        ArgumentNullException.ThrowIfNull(dispatch);

        var request = new OperationRequest(
            Id: Guid.NewGuid().ToString("N"),
            Operation: "core.actuate",
            Version: "core-actuate-v1",
            TimeoutSeconds: Math.Clamp(timeoutSeconds, 1, 300),
            WritesGame: writesGame,
            Target: target,
            Pins: new Dictionary<string, string>(StringComparer.OrdinalIgnoreCase));

        var ticket = scheduler.Submit(request, async (ctx, schedulerToken) =>
        {
            if (ctx.Request.WritesGame && (ctx.Input is null || !ctx.Input.CanDispatch || !ReferenceEquals(ctx.Input, GameInputLease.Current)))
            {
                return new OperationOutcome(
                    OperationState.Failed,
                    "Actuation rejected: scheduler-owned GameInputLease is not active.",
                    []);
            }

            using var linked = CancellationTokenSource.CreateLinkedTokenSource(schedulerToken, cancellationToken);
            return await dispatch(proposal, ctx, linked.Token).ConfigureAwait(false);
        });

        using var reg = cancellationToken.Register(ticket.Cancel);
        return await ticket.Completion.ConfigureAwait(false);
    }
}
