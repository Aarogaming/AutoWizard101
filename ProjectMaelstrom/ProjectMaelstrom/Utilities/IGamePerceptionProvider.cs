namespace ProjectMaelstrom.Utilities;

/// <summary>
/// Game-neutral observation surface: observe a game's observable state (UI tree, combat
/// fields, pose, quest, inventory, facts) through a bounded, read-only read path with
/// candidate-facts discipline. One owner (the shared game-control owner) reads at a time;
/// observations return candidate values, not action authority.
/// The seam between the scheduler/host and a specific game's observation path.
/// </summary>
internal interface IGamePerceptionProvider
{
    /// <summary>Target identity this provider observes.</summary>
    GameTargetIdentity Identity { get; }

    /// <summary>
    /// Read the game's observable state into a candidate-fact snapshot. Bounded by
    /// <paramref name="budgetMs"/>; throws when the target is not current, the build is
    /// unqualified, or the budget is exceeded. Read-only: never dispatches input.
    /// </summary>
    Task<GamePerceptionResult> ReadAsync(OperationContext context, CancellationToken cancellation);
}

/// <summary>Candidate observation output. Not action authority; qualified only by an
/// independently observed receipt (see IGameActionProvider / Routines).</summary>
internal sealed record GamePerceptionResult(
    string Source,                 // e.g. "w101.ui-tree"
    IReadOnlyDictionary<string, string> Facts,
    string? RejectedReason = null);
