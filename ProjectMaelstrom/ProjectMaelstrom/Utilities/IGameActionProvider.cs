namespace ProjectMaelstrom.Utilities;

/// <summary>
/// Game-neutral action surface: dispatch bounded player actions through the single-owner
/// game-control lease. The seam between the scheduler and a specific game's dispatch path.
/// Actions here are input/proposals executed while holding the verified lease + authority;
/// every dispatch is receipt-tracked and cancellable. See IGameAdapter for the composition.
/// </summary>
internal interface IGameActionProvider
{
    /// <summary>Whether input dispatch is currently permitted (lease held, current identity,
    /// verified geometry/freshness). Never bypasses recovery or focus gates.</summary>
    bool CanDispatch { get; }

    /// <summary>Dispatch one bounded key action (game-neutral key + bounded hold duration).
    /// Throws when not CanDispatch or when recovery latches require a pause/stop.</summary>
    Task<ActionReceipt> DispatchKeyAsync(OperationContext context, string key, int holdMs, CancellationToken cancellation);

    /// <summary>Dispatch one bounded click at the game-neutral (x, y) within the verified geometry.
    /// Throws when not CanDispatch or identity/geometry is not fresh.</summary>
    Task<ActionReceipt> DispatchClickAsync(OperationContext context, int x, int y, CancellationToken cancellation);
}

/// <summary>Receipt of a bounded action dispatch (per the receipt discipline: what was sent,
/// when, and the verification state; no fabrications of outcomes — see Routines for outcomes).</summary>
internal sealed record ActionReceipt(string KeyOrClick, int AtMs, string Source, bool Sent);
