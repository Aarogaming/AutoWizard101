namespace ProjectMaelstrom.Utilities;

internal enum AdapterBindingStatus
{
    Unbound,
    Provisional,
    Candidate,
    Verified,
    RolledBack,
}

internal enum ReversibilityTier
{
    Reversible,
    Costly,
    Irreversible,
}

internal sealed record AdapterControlBinding(
    string SemanticAction,
    string InputKind, // "key", "mouse"
    string InputToken, // e.g., "W", "UP", "X", "MOUSE_RIGHT"
    int Revision,
    AdapterBindingStatus Status,
    string EvidenceNote);

internal sealed record AdapterBindingFailure(
    int FailedRevision,
    string FailedToken,
    string Reason,
    long ObservedUtcTicks);

internal sealed record AdapterRollbackResult(
    string SemanticAction,
    int FailedRevision,
    int? RestoredRevision,
    IReadOnlyList<string> DependentCards);

internal sealed class AdapterBindingSlot
{
    internal string SemanticAction { get; }
    internal AdapterControlBinding Active { get; set; }
    internal AdapterControlBinding? LastKnownGood { get; set; }
    internal List<AdapterBindingFailure> FailedObservations { get; } = [];
    internal HashSet<string> DependentCards { get; } = new(StringComparer.Ordinal);

    internal AdapterBindingSlot(string semanticAction, AdapterControlBinding initial, IEnumerable<string>? dependents = null)
    {
        SemanticAction = semanticAction;
        Active = initial;
        if (dependents is not null)
        {
            foreach (var d in dependents)
                DependentCards.Add(d);
        }
    }
}

/// <summary>
/// Self-describing game adapter manifest declaring inherited reusable skills, typed data
/// providers, function/control bindings, and versioned skeleton slots with last-known-good
/// rollback. Keeps Maelstrom core game-neutral while each adapter supplies environment semantics.
/// </summary>
internal sealed class GameAdapterManifest
{
    internal string GameId { get; }
    internal IReadOnlyList<string> InheritsSkills { get; }
    internal IReadOnlyDictionary<string, Func<string>> ProvidesData { get; }
    internal Dictionary<string, AdapterBindingSlot> Bindings { get; } = new(StringComparer.Ordinal);

    internal GameAdapterManifest(
        string gameId,
        IReadOnlyList<string> inheritsSkills,
        IReadOnlyDictionary<string, Func<string>> providesData)
    {
        ArgumentException.ThrowIfNullOrWhiteSpace(gameId);
        GameId = gameId;
        InheritsSkills = inheritsSkills ?? [];
        ProvidesData = providesData ?? new Dictionary<string, Func<string>>(StringComparer.Ordinal);
    }

    internal int ProposeBinding(
        string semanticAction,
        string inputKind,
        string inputToken,
        string evidenceNote,
        params string[] dependentCards)
    {
        if (Bindings.TryGetValue(semanticAction, out var slot))
        {
            int nextRev = slot.Active.Revision + 1;
            slot.Active = new AdapterControlBinding(
                semanticAction, inputKind, inputToken, nextRev, AdapterBindingStatus.Candidate, evidenceNote);
            foreach (var card in dependentCards)
                slot.DependentCards.Add(card);
            return nextRev;
        }

        var initial = new AdapterControlBinding(
            semanticAction, inputKind, inputToken, 1, AdapterBindingStatus.Candidate, evidenceNote);
        Bindings[semanticAction] = new AdapterBindingSlot(semanticAction, initial, dependentCards);
        return 1;
    }

    internal bool PromoteBinding(string semanticAction)
    {
        if (!Bindings.TryGetValue(semanticAction, out var slot))
            return false;
        slot.Active = slot.Active with { Status = AdapterBindingStatus.Verified };
        slot.LastKnownGood = slot.Active;
        return true;
    }

    /// <summary>
    /// Retains the failed observation, restores the last-known-good verified binding revision,
    /// and reports every card that depended on this binding.
    /// </summary>
    internal AdapterRollbackResult? RecordFailureAndRollback(
        string semanticAction,
        string reason,
        long utcTicks)
    {
        if (!Bindings.TryGetValue(semanticAction, out var slot))
            return null;

        int failedRev = slot.Active.Revision;
        slot.FailedObservations.Add(new AdapterBindingFailure(failedRev, slot.Active.InputToken, reason, utcTicks));

        int? restoredRev = null;
        if (slot.LastKnownGood is { } lkg)
        {
            slot.Active = lkg;
            restoredRev = lkg.Revision;
        }
        else
        {
            slot.Active = slot.Active with { Status = AdapterBindingStatus.RolledBack };
        }

        return new AdapterRollbackResult(
            semanticAction,
            failedRev,
            restoredRev,
            slot.DependentCards.OrderBy(c => c, StringComparer.Ordinal).ToArray());
    }

    internal AdapterControlBinding? ResolveVerifiedBinding(string semanticAction) =>
        Bindings.TryGetValue(semanticAction, out var slot) && slot.Active.Status == AdapterBindingStatus.Verified
            ? slot.Active
            : null;

    internal IReadOnlyDictionary<string, string> ReadAllData() =>
        ProvidesData.ToDictionary(
            kv => kv.Key,
            kv => kv.Value(),
            StringComparer.Ordinal);
}
