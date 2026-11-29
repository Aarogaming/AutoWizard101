using System.Security.Cryptography;
using System.Text;
using System.Text.Json;

namespace ProjectMaelstrom.Utilities;

/// <summary>
/// A single callable entry inside a game-neutral <see cref="SubDeckDefinition"/>:
/// either a leaf action card or a by-reference call to another deck (<see cref="SubDeckId"/>).
/// </summary>
internal sealed record SubDeckEntry(
    string EntryId,
    string Label,
    string? LeafActionId = null,
    string? SubDeckId = null,
    int CostUnits = 1)
{
    internal bool IsSubDeck => !string.IsNullOrWhiteSpace(SubDeckId);
}

internal sealed record SubDeckDefinition(
    string DeckId,
    string Title,
    IReadOnlyList<SubDeckEntry> Entries,
    string DeckRevision = "rev-1");

internal sealed record SubDeckCallFrame(
    string DeckId,
    int EntryIndex,
    long InvocationId);

internal sealed record SubDeckLeafReceipt(
    string DeckId,
    string EntryId,
    string LeafActionId,
    long InvocationId,
    int CostUnits);

/// <summary>
/// Write-ahead record persisted BEFORE invoking a leaf action so that if the host exits or crashes
/// after a side effect (e.g., consuming a potion) and before saving the post-action receipt, resume
/// can re-observe and credit the original action once instead of repeating the input.
/// </summary>
internal sealed record SubDeckInFlightAttempt(
    string DeckId,
    string EntryId,
    string LeafActionId,
    long InvocationId,
    int CostUnits);

/// <summary>
/// Serializable resumable cursor persisted atomically across scheduler runs so pausing or crashing
/// inside a nested child resumes safely, enforces deck revision parity, prevents double-execution of
/// in-flight leaves, and credits the parent once per child.
/// </summary>
internal sealed record SubDeckCheckpoint(
    string RootDeckId,
    string CatalogRevisionHash,
    List<SubDeckCallFrame> Frames,
    long NextInvocationId,
    HashSet<long> CreditedInvocations,
    List<SubDeckLeafReceipt> LeafReceipts,
    int ParentAdvances,
    int TotalCostUnits,
    bool Completed,
    int DuplicateReceiptsRejected = 0,
    SubDeckInFlightAttempt? InFlightAttempt = null,
    int ReconciledInFlightCount = 0);

/// <summary>
/// Game-neutral stacked-card (<c>SubDeck</c>) executor wired directly into the ordinary
/// <see cref="OperationScheduler.Submit"/> entry point. Preserves non-flattened child inspection,
/// single-counted leaf costs, true recursion/cycle detection (unlimited sibling calls),
/// pause/resume mid-child, cancellation, duplicate-receipt deduplication, write-ahead in-flight
/// leaf reconciliation, and deck revision pinning.
/// </summary>
internal static class SubDeckOperation
{
    internal const string OperationName = "core.subdeck";
    internal const string Version = "core-subdeck-v1";
    internal const int MaxNestingDepth = 8;

    internal static string ComputeCatalogRevisionHash(
        string rootDeckId,
        IReadOnlyDictionary<string, SubDeckDefinition> catalog)
    {
        var sb = new StringBuilder();
        sb.Append(rootDeckId).Append('|');
        foreach (var pair in catalog.OrderBy(p => p.Key, StringComparer.Ordinal))
        {
            var d = pair.Value;
            sb.Append(d.DeckId).Append('@').Append(d.DeckRevision).Append(':');
            foreach (var e in d.Entries)
            {
                sb.Append(e.EntryId).Append('=').Append(e.LeafActionId ?? e.SubDeckId ?? e.Label)
                  .Append('#').Append(e.CostUnits).Append(';');
            }
            sb.Append('|');
        }
        return Convert.ToHexString(SHA256.HashData(Encoding.UTF8.GetBytes(sb.ToString()))).ToLowerInvariant();
    }

    internal static PreparedDeckJob Prepare(
        string rootDeckId,
        IReadOnlyDictionary<string, SubDeckDefinition> catalog,
        Func<SubDeckEntry, OperationContext, CancellationToken, Task<int>> executeLeaf,
        string checkpointPath,
        Func<SubDeckCheckpoint, bool>? shouldPause = null,
        bool writesGame = false,
        string target = "generic-environment",
        int timeoutSeconds = 60,
        IEnumerable<long>? injectDuplicateReceipts = null,
        Func<SubDeckInFlightAttempt, OperationContext, CancellationToken, Task<bool>>? reconcileInFlight = null)
    {
        ArgumentException.ThrowIfNullOrWhiteSpace(rootDeckId);
        ArgumentNullException.ThrowIfNull(catalog);
        ArgumentNullException.ThrowIfNull(executeLeaf);
        ArgumentException.ThrowIfNullOrWhiteSpace(checkpointPath);

        var request = new OperationRequest(
            Id: Guid.NewGuid().ToString("N"),
            Operation: OperationName,
            Version: Version,
            TimeoutSeconds: Math.Clamp(timeoutSeconds, 1, 600),
            WritesGame: writesGame,
            Target: target,
            Pins: new Dictionary<string, string>(StringComparer.OrdinalIgnoreCase));

        return new PreparedDeckJob(request, (context, token) =>
            RunAsync(context, rootDeckId, catalog, executeLeaf, checkpointPath, shouldPause, injectDuplicateReceipts, reconcileInFlight, token));
    }

    internal static SubDeckCheckpoint LoadOrCreateCheckpoint(
        string checkpointPath,
        string rootDeckId,
        string? expectedRevisionHash = null)
    {
        if (File.Exists(checkpointPath))
        {
            var loaded = JsonSerializer.Deserialize<SubDeckCheckpoint>(File.ReadAllText(checkpointPath));
            if (loaded is not null && string.Equals(loaded.RootDeckId, rootDeckId, StringComparison.Ordinal))
            {
                if (!string.IsNullOrWhiteSpace(expectedRevisionHash) &&
                    !string.Equals(loaded.CatalogRevisionHash, expectedRevisionHash, StringComparison.Ordinal))
                {
                    throw new InvalidOperationException(
                        $"SubDeck checkpoint revision mismatch for '{rootDeckId}' (saved={loaded.CatalogRevisionHash[..Math.Min(8, loaded.CatalogRevisionHash.Length)]}, current={expectedRevisionHash[..Math.Min(8, expectedRevisionHash.Length)]}).");
                }
                return loaded;
            }
        }

        return new SubDeckCheckpoint(
            RootDeckId: rootDeckId,
            CatalogRevisionHash: expectedRevisionHash ?? string.Empty,
            Frames: [new SubDeckCallFrame(rootDeckId, 0, 1)],
            NextInvocationId: 2,
            CreditedInvocations: [],
            LeafReceipts: [],
            ParentAdvances: 0,
            TotalCostUnits: 0,
            Completed: false);
    }

    internal static bool TryCreditChildReceipt(SubDeckCheckpoint checkpoint, long invocationId) =>
        checkpoint.CreditedInvocations.Add(invocationId);

    private static async Task<OperationOutcome> RunAsync(
        OperationContext context,
        string rootDeckId,
        IReadOnlyDictionary<string, SubDeckDefinition> catalog,
        Func<SubDeckEntry, OperationContext, CancellationToken, Task<int>> executeLeaf,
        string checkpointPath,
        Func<SubDeckCheckpoint, bool>? shouldPause,
        IEnumerable<long>? injectDuplicateReceipts,
        Func<SubDeckInFlightAttempt, OperationContext, CancellationToken, Task<bool>>? reconcileInFlight,
        CancellationToken token)
    {
        Directory.CreateDirectory(context.Directory);
        string? cpDir = Path.GetDirectoryName(Path.GetFullPath(checkpointPath));
        if (!string.IsNullOrWhiteSpace(cpDir))
            Directory.CreateDirectory(cpDir);

        string reportPath = Path.Combine(context.Directory, "subdeck-report.json");

        // Validate root exists before any work.
        if (!catalog.ContainsKey(rootDeckId))
        {
            GameExperiments.WriteAtomic(reportPath, new { status = "missing-root", rootDeckId });
            return new OperationOutcome(OperationState.Failed, $"Missing SubDeck '{rootDeckId}'.", [reportPath]);
        }

        string revisionHash = ComputeCatalogRevisionHash(rootDeckId, catalog);
        SubDeckCheckpoint checkpoint;
        try
        {
            checkpoint = LoadOrCreateCheckpoint(checkpointPath, rootDeckId, revisionHash);
        }
        catch (InvalidOperationException ex)
        {
            GameExperiments.WriteAtomic(reportPath, new { status = "revision-mismatch", error = ex.Message });
            return new OperationOutcome(OperationState.Failed, ex.Message, [reportPath]);
        }

        // Reconcile any write-ahead in-flight leaf left behind by an abrupt crash/exit before re-issuing input.
        if (checkpoint.InFlightAttempt is { } pending)
        {
            bool confirmed = reconcileInFlight is not null &&
                await reconcileInFlight(pending, context, token).ConfigureAwait(false);
            if (!confirmed)
            {
                GameExperiments.WriteAtomic(reportPath, new { status = "uncertain-in-flight", pending });
                return new OperationOutcome(
                    OperationState.Failed,
                    $"Uncertain in-flight leaf '{pending.LeafActionId}' on restart; refusing to repeat input without verified observation.",
                    [reportPath, checkpointPath]);
            }

            checkpoint.LeafReceipts.Add(new SubDeckLeafReceipt(
                pending.DeckId, pending.EntryId, pending.LeafActionId, pending.InvocationId, pending.CostUnits));
            if (checkpoint.Frames.Count > 0)
            {
                var topFrame = checkpoint.Frames[^1];
                checkpoint.Frames[^1] = topFrame with { EntryIndex = topFrame.EntryIndex + 1 };
                if (string.Equals(topFrame.DeckId, checkpoint.RootDeckId, StringComparison.Ordinal))
                    checkpoint = checkpoint with { ParentAdvances = checkpoint.ParentAdvances + 1 };
            }
            checkpoint = checkpoint with
            {
                InFlightAttempt = null,
                TotalCostUnits = checkpoint.TotalCostUnits + pending.CostUnits,
                ReconciledInFlightCount = checkpoint.ReconciledInFlightCount + 1,
            };
            SaveCheckpoint(checkpointPath, checkpoint);
        }

        while (checkpoint.Frames.Count > 0)
        {
            if (token.IsCancellationRequested)
            {
                SaveCheckpoint(checkpointPath, checkpoint);
                GameExperiments.WriteAtomic(reportPath, new { status = "cancelled", checkpoint });
                return new OperationOutcome(OperationState.Cancelled, "SubDeck execution cancelled inside active frame.", [reportPath, checkpointPath]);
            }

            if (shouldPause?.Invoke(checkpoint) == true)
            {
                SaveCheckpoint(checkpointPath, checkpoint);
                GameExperiments.WriteAtomic(reportPath, new { status = "paused", checkpoint });
                return new OperationOutcome(OperationState.Interrupted, "SubDeck paused cleanly; checkpoint preserved for resume.", [reportPath, checkpointPath]);
            }

            var top = checkpoint.Frames[^1];
            if (!catalog.TryGetValue(top.DeckId, out var deck))
            {
                SaveCheckpoint(checkpointPath, checkpoint);
                GameExperiments.WriteAtomic(reportPath, new { status = "missing-deck", missingDeckId = top.DeckId });
                return new OperationOutcome(OperationState.Failed, $"Missing SubDeck '{top.DeckId}'.", [reportPath]);
            }

            if (top.EntryIndex >= deck.Entries.Count)
            {
                checkpoint.Frames.RemoveAt(checkpoint.Frames.Count - 1);
                if (checkpoint.Frames.Count == 0)
                {
                    checkpoint.CreditedInvocations.Add(top.InvocationId);
                    checkpoint = checkpoint with { Completed = true };
                    break;
                }

                if (!TryCreditChildReceipt(checkpoint, top.InvocationId))
                {
                    checkpoint = checkpoint with { DuplicateReceiptsRejected = checkpoint.DuplicateReceiptsRejected + 1 };
                    continue;
                }

                if (injectDuplicateReceipts is not null)
                {
                    foreach (long dupId in injectDuplicateReceipts)
                    {
                        if (dupId == top.InvocationId && !TryCreditChildReceipt(checkpoint, dupId))
                            checkpoint = checkpoint with { DuplicateReceiptsRejected = checkpoint.DuplicateReceiptsRejected + 1 };
                    }
                }

                var parent = checkpoint.Frames[^1];
                checkpoint.Frames[^1] = parent with { EntryIndex = parent.EntryIndex + 1 };
                if (string.Equals(parent.DeckId, checkpoint.RootDeckId, StringComparison.Ordinal))
                {
                    checkpoint = checkpoint with { ParentAdvances = checkpoint.ParentAdvances + 1 };
                }

                SaveCheckpoint(checkpointPath, checkpoint);
                continue;
            }

            var entry = deck.Entries[top.EntryIndex];
            if (entry.IsSubDeck)
            {
                string childId = entry.SubDeckId!;
                if (!catalog.ContainsKey(childId))
                {
                    SaveCheckpoint(checkpointPath, checkpoint);
                    GameExperiments.WriteAtomic(reportPath, new { status = "missing-child", childId });
                    return new OperationOutcome(OperationState.Failed, $"Missing SubDeck '{childId}'.", [reportPath]);
                }

                if (checkpoint.Frames.Any(f => string.Equals(f.DeckId, childId, StringComparison.Ordinal)))
                {
                    SaveCheckpoint(checkpointPath, checkpoint);
                    GameExperiments.WriteAtomic(reportPath, new { status = "cyclic-subdeck", childId });
                    return new OperationOutcome(OperationState.Failed, $"Cyclic SubDeck reference detected for '{childId}'.", [reportPath]);
                }

                if (checkpoint.Frames.Count >= MaxNestingDepth)
                {
                    SaveCheckpoint(checkpointPath, checkpoint);
                    GameExperiments.WriteAtomic(reportPath, new { status = "depth-exceeded", childId });
                    return new OperationOutcome(OperationState.Failed, "SubDeck nesting depth exceeded.", [reportPath]);
                }

                long childInvocation = checkpoint.NextInvocationId;
                checkpoint = checkpoint with { NextInvocationId = childInvocation + 1 };
                checkpoint.Frames.Add(new SubDeckCallFrame(childId, 0, childInvocation));
                SaveCheckpoint(checkpointPath, checkpoint);
                continue;
            }

            // Write-ahead journal BEFORE firing the leaf so a crash right after side-effect is detectable on restart.
            checkpoint = checkpoint with
            {
                InFlightAttempt = new SubDeckInFlightAttempt(
                    top.DeckId, entry.EntryId, entry.LeafActionId ?? entry.Label, top.InvocationId, entry.CostUnits),
            };
            SaveCheckpoint(checkpointPath, checkpoint);

            int cost;
            try
            {
                cost = await executeLeaf(entry, context, token).ConfigureAwait(false);
            }
            catch (OperationCanceledException)
            {
                // Preserve InFlightAttempt if leaf was interrupted mid-execution so restart reconciles safely.
                SaveCheckpoint(checkpointPath, checkpoint);
                GameExperiments.WriteAtomic(reportPath, new { status = "cancelled", checkpoint });
                return new OperationOutcome(OperationState.Cancelled, "SubDeck leaf cancelled.", [reportPath, checkpointPath]);
            }

            checkpoint.LeafReceipts.Add(new SubDeckLeafReceipt(
                top.DeckId, entry.EntryId, entry.LeafActionId ?? entry.Label, top.InvocationId, cost));
            checkpoint.Frames[^1] = top with { EntryIndex = top.EntryIndex + 1 };
            checkpoint = checkpoint with
            {
                InFlightAttempt = null,
                TotalCostUnits = checkpoint.TotalCostUnits + cost,
                ParentAdvances = string.Equals(top.DeckId, checkpoint.RootDeckId, StringComparison.Ordinal)
                    ? checkpoint.ParentAdvances + 1
                    : checkpoint.ParentAdvances,
            };
            SaveCheckpoint(checkpointPath, checkpoint);
        }

        SaveCheckpoint(checkpointPath, checkpoint);
        GameExperiments.WriteAtomic(reportPath, new { status = "completed", checkpoint });
        return new OperationOutcome(
            OperationState.Completed,
            $"SubDeck '{rootDeckId}' completed ({checkpoint.LeafReceipts.Count} leaves, cost={checkpoint.TotalCostUnits}, parentAdvances={checkpoint.ParentAdvances}, dupRejected={checkpoint.DuplicateReceiptsRejected}, reconciled={checkpoint.ReconciledInFlightCount}).",
            [reportPath, checkpointPath]);
    }

    private static void SaveCheckpoint(string checkpointPath, SubDeckCheckpoint checkpoint) =>
        GameExperiments.WriteAtomic(checkpointPath, checkpoint);
}
