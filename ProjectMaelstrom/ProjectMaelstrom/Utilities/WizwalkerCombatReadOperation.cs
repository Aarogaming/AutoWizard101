namespace ProjectMaelstrom.Utilities;

internal sealed record WizwalkerHandCard(string Name, string TypeName, long TemplateId, long SpellId, int Accuracy,
    bool TreasureCard, bool ItemCard);
internal sealed record WizwalkerCombatMember(string Name, bool IsPlayer, bool IsMonster, bool IsMinion, bool IsBoss,
    bool IsStunned, bool IsDead, long TemplateId, int NormalPips, int PowerPips, int ShadowPips, int Health,
    int MaxHealth, int Mana, int MaxMana, int Level);
internal sealed record WizwalkerCombatReadResult(int SchemaVersion, string RunId, string Operation,
    string SourceSha256, WizwalkerTarget Target, string Status, string Code, string? ErrorType,
    List<WizwalkerHandCard>? Hand, List<WizwalkerCombatMember>? Members, long ObservedUtcTicks,
    int DurationMs, bool CleanupConfirmed);
internal sealed record WizwalkerCombatReadRuntime(Func<WizwalkerTarget, bool> IsCurrent,
    Func<WizwalkerLaunch, WizwalkerRequest, OperationContext, CancellationToken, Task<WizwalkerCombatReadResult>> Execute);

/// <summary>Explicit one-shot read-only hand/member observation, under the same
/// scheduler control lane as <see cref="WizwalkerOperation"/>. Only the root-window
/// memory hook is activated by the reviewed adapter -- deliberately not the duel
/// hook, whose byte pattern no longer matches this client build and is unfixed
/// upstream; Maelstrom already has independent in-combat detection via its own
/// UI-tree facts, so this operation reports whatever cards/members are visible
/// right now (empty lists when there are none) rather than gating on wizwalker's
/// own in-battle check. No input, write, teleport or network API; never qualifies
/// a cast or any gameplay outcome.</summary>
internal static class WizwalkerCombatReadOperation
{
    internal const string Id = "w101.wizwalker-combat-read";
    internal const string Version = "wizwalker-combat-read-v1";
    internal const string SourceSha256 = WizwalkerOperation.SourceSha256;
    internal const string WorkerSha256 = WizwalkerOperation.WorkerSha256;
    private static readonly WizwalkerCombatReadRuntime Runtime = new(target => target.IsCurrent(),
        (launch, request, context, token) => WizwalkerWorker.ExecuteJsonAsync<WizwalkerCombatReadResult>(launch, request, context, token));

    internal static OperationTicket Submit(OperationScheduler scheduler, WizwalkerSession session, WizwalkerLaunch launch,
        WizwalkerCombatReadRuntime? runtime = null)
    {
        if (runtime is null && !GameExperiments.Digest(launch.Worker).Equals(WorkerSha256, StringComparison.OrdinalIgnoreCase))
            throw new InvalidOperationException("The reviewed client adapter changed. Use the adapter files matching this Maelstrom build.");
        var validation = runtime is null ? null : new WizwalkerRuntime(runtime.IsCurrent,
            (_, _, _, _) => throw new InvalidOperationException("Validation only."));
        var request = WizwalkerOperation.Prepare(session, launch, validation, Id, Version, WorkerSha256);
        return scheduler.Submit(request, (context, token) => ReadOwnedAsync(context, session.Target, launch, runtime, token));
    }

    /// <summary>Observe under an existing scheduler lease. A caller must use a new
    /// evidence directory for each read. No second scheduler or lease is acquired.</summary>
    internal static async Task<OperationOutcome> ReadOwnedAsync(OperationContext context, WizwalkerTarget target,
        WizwalkerLaunch launch, WizwalkerCombatReadRuntime? runtime, CancellationToken token)
    {
        if (!context.Request.WritesGame || context.Request.DelegatedInput || context.Input is not { CanDispatch: true } ||
            !ReferenceEquals(context.Input, GameInputLease.Current))
            throw new InvalidOperationException("Client observation requires the current scheduler control owner.");
        if (runtime is null && !GameExperiments.Digest(launch.Worker).Equals(WorkerSha256, StringComparison.OrdinalIgnoreCase))
            throw new InvalidOperationException("The reviewed client adapter changed.");
        var services = runtime ?? Runtime;
        var frozen = new WizwalkerRequest(1, context.Request.Id, Version, true, false, target, launch.SourceRoot, SourceSha256, 8);
        token.ThrowIfCancellationRequested();
        if (context.Input?.CanDispatch != true || !services.IsCurrent(target))
            throw new InvalidOperationException("The selected client or control ownership changed before connection.");
        var evidence = Path.Combine(context.Directory, "adapter-request.json");
        GameExperiments.WriteAtomic(evidence, frozen);
        WizwalkerCombatReadResult result;
        try { result = await services.Execute(launch, frozen, context, token).ConfigureAwait(false); }
        catch
        {
            // A worker exception must not silently certify child shutdown.
            context.Input.RequireRecovery("Wizwalker worker did not return verified disconnect evidence.");
            throw;
        }
        if (!result.CleanupConfirmed || result.RunId != context.Request.Id || result.Target != target ||
            result.Operation != Version || result.SourceSha256 != SourceSha256 || result.SchemaVersion != 1 ||
            result.Status is not ("observed" or "unavailable" or "cancelled"))
        {
            // Latch before optional report I/O; a failed evidence save cannot
            // turn an uncertain child disconnect into a clean control guard.
            context.Input.RequireRecovery("Wizwalker disconnect or result identity is unconfirmed.");
            return new(OperationState.CleanupFailed, "Client disconnect or result identity is unconfirmed. Review recovery before another run." +
                (result.ErrorType is { Length: > 0 } type ? $" ({type})" : ""), [evidence]);
        }
        var report = Path.Combine(context.Directory, "adapter-result.json");
        GameExperiments.WriteAtomic(report, result);
        if (result.Status == "cancelled") return new(OperationState.Cancelled, "Client check stopped; nothing was replayed.", [evidence, report]);
        if (result.Status == "unavailable" && result.Code == "dependency-unavailable")
            return new(OperationState.Failed, "The optional adapter's Python dependencies are unavailable. Repair its isolated environment before retrying. No client was opened.", [evidence, report]);
        if (result.Status != "observed" || result.Hand is null || result.Members is null || !services.IsCurrent(target) ||
            result.ObservedUtcTicks > DateTime.UtcNow.Ticks || DateTime.UtcNow.Ticks - result.ObservedUtcTicks > TimeSpan.FromSeconds(5).Ticks ||
            result.DurationMs is < 0 or > 15000)
            return new(OperationState.Failed, "No current combat-read observation was verified. Visual observation remains available." +
                (result.ErrorType is { Length: > 0 } type ? $" ({type})" : ""), [evidence, report]);
        return OperationOutcome.Completed(
            $"Client reports {result.Hand.Count} hand card(s) and {result.Members.Count} member(s) currently visible. " +
            "This is a single observation, not a cast or gameplay outcome, and does not by itself mean a duel is active.",
            evidence, report);
    }
}
