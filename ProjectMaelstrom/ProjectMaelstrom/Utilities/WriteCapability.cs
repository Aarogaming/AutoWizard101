namespace ProjectMaelstrom.Utilities;

/// <summary>Typestate for write authority. `Unadmitted` has no dispatch surface; only
/// `Admitted` can reach the injected dispatch core. The runtime is a game-neutral seam: the
/// host supplies evidence and the actual key-pulse delegate under its own scheduler/lease.</summary>
internal interface IWriteState;
internal readonly struct Unadmitted : IWriteState;
internal readonly struct Admitted : IWriteState;

internal sealed record WriteAdmissionEvidence(bool WritesGame, bool DelegatedInput,
    bool LeaseCanDispatch, bool SameOwner, bool RecoveryRequired, bool OwnerVerified);

internal sealed record WriteInvocation(string KeyOrClick, int HoldMs, string Source);

internal sealed class WriteCapability<TState> where TState : struct, IWriteState
{
    internal Func<WriteInvocation, CancellationToken, Task<ActionReceipt>> DispatchCore { get; }

    internal WriteCapability(Func<WriteInvocation, CancellationToken, Task<ActionReceipt>> core)
        => DispatchCore = core ?? throw new ArgumentNullException(nameof(core));
}

internal static class WriteCapability
{
    internal static WriteCapability<Unadmitted> Create(
        Func<WriteInvocation, CancellationToken, Task<ActionReceipt>> core) => new(core);

    /// <summary>Fail-closed admission: every ownership and recovery flag must be satisfied before
    /// an Admitted instance exists. No exception is swallowed into a partial capability.</summary>
    internal static WriteCapability<Admitted> Admit(WriteCapability<Unadmitted> source,
        WriteAdmissionEvidence evidence)
    {
        ArgumentNullException.ThrowIfNull(source);
        ArgumentNullException.ThrowIfNull(evidence);
        if (!evidence.WritesGame || evidence.DelegatedInput || !evidence.LeaseCanDispatch ||
            !evidence.SameOwner || evidence.RecoveryRequired || !evidence.OwnerVerified)
            throw new InvalidOperationException("write-capability-not-admitted");
        return new(source.DispatchCore);
    }
}

/// <summary>Dispatch exists only for the Admitted typestate. Keeping it an extension method means
/// `WriteCapability&lt;Unadmitted&gt;` has no callable dispatch surface at all.</summary>
internal static class AdmittedWriteExtensions
{
    internal static Task<ActionReceipt> DispatchAsync(this WriteCapability<Admitted> capability,
        WriteInvocation invocation, CancellationToken token = default)
    {
        ArgumentNullException.ThrowIfNull(capability);
        ArgumentNullException.ThrowIfNull(invocation);
        return capability.DispatchCore(invocation, token);
    }
}
