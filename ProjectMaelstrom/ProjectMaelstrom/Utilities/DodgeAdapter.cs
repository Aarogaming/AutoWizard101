using System.Text.Json;

namespace ProjectMaelstrom.Utilities;

/// <summary>
/// Dodge implementation of the game-neutral adapter seams (G9 offline slice). Every
/// capability is an injected, trusted application binding: no auto-discovery, no implicit
/// input lease, no hook install and no client contact in this adapter itself. Resolution
/// fails closed for any window that is not a recognised Dodge window.
/// </summary>
internal sealed record DodgeAdapterRuntime(
    Func<GameWindow, bool> IsDodgeWindow,
    Func<GameWindow, bool> IsCurrent,
    Func<GameWindow, string> ImageDigest,
    Func<OperationContext, CancellationToken, Task<IReadOnlyDictionary<string, string>>> ReadFacts,
    Action<string, int> RecordPulse,
    GameTargetIdentity? Target = null);

internal sealed class DodgeIdentityProvider(DodgeAdapterRuntime runtime) : IGameIdentityProvider
{
    public GameTargetIdentity Resolve(GameWindow window)
    {
        ArgumentNullException.ThrowIfNull(window);
        if (!runtime.IsDodgeWindow(window))
            throw new InvalidOperationException("Select a current Dodge the Creeps window.");
        var digest = runtime.ImageDigest(window);
        if (digest.Length != 64 || !digest.All(Uri.IsHexDigit))
            throw new InvalidDataException("The Dodge client image digest is not SHA-256.");
        return new(window.Handle.ToInt64(), window.ProcessId, window.StartedUtcTicks,
            window.ProcessName, window.Title, digest);
    }

    public bool IsCurrent(GameTargetIdentity identity)
        => identity is not null && identity.ProcessName is not "WizardGraphicalClient" &&
           runtime.IsCurrent(new((nint)identity.Handle, identity.ProcessId, identity.StartedUtcTicks,
               identity.ProcessName, "Dodge the Creeps"));
}

internal sealed class DodgePerceptionProvider(DodgeAdapterRuntime runtime, GameTargetIdentity identity)
    : IGamePerceptionProvider
{
    public GameTargetIdentity Identity { get; } = identity;

    public async Task<GamePerceptionResult> ReadAsync(OperationContext context, CancellationToken cancellation)
    {
        cancellation.ThrowIfCancellationRequested();
        if (!IsCurrent()) throw new InvalidOperationException("The Dodge perception target is no longer current.");
        var facts = await runtime.ReadFacts(context, cancellation).ConfigureAwait(false);
        return new("godot-dodge.saved-observation", facts, null);
    }

    private bool IsCurrent()
        => ((IGameIdentityProvider)new DodgeIdentityProvider(runtime)).IsCurrent(Identity);
}

internal sealed class DodgeActionProvider(DodgeAdapterRuntime runtime, GameTargetIdentity identity)
    : IGameActionProvider
{
    public bool CanDispatch => GameInputLease.Current is { CanDispatch: true } &&
        new DodgeIdentityProvider(runtime).IsCurrent(identity);

    public Task<ActionReceipt> DispatchKeyAsync(OperationContext context, string key, int holdMs, CancellationToken cancellation)
    {
        cancellation.ThrowIfCancellationRequested();
        if (!CanDispatch)
            return Task.FromResult(new ActionReceipt(key, 0, "dodge.simulation-no-lease", Sent: false));
        if (string.IsNullOrWhiteSpace(key) || key.Length > 32 || !key.All(character => char.IsAsciiLetterOrDigit(character) || character == '_'))
            throw new InvalidDataException("Dodge keys must be upper-case names.");
        var pulse = Math.Clamp(holdMs, 1, 200); // bounded Dodge test: <= 200 ms
        runtime.RecordPulse(key, pulse);
        return Task.FromResult(new ActionReceipt(key, (int)(DateTime.UtcNow.Ticks / 10000),
            "dodge.injected-pulse", Sent: true));
    }

    public Task<ActionReceipt> DispatchClickAsync(OperationContext context, int x, int y, CancellationToken cancellation)
        => throw new NotSupportedException("Dodge proof uses bounded key pulses only.");
}

internal sealed class DodgeAdapter : IGameAdapter
{
    private readonly DodgeAdapterRuntime _runtime;

    internal DodgeAdapter(DodgeAdapterRuntime runtime)
    {
        _runtime = runtime;
        Identity = new DodgeIdentityProvider(runtime);
        var target = runtime.Target ?? throw new InvalidOperationException("Supply a verified Dodge target.");
        Knowledge = new DodgeKnowledgeProvider();
        Perception = new DodgePerceptionProvider(runtime, target);
        Actions = new DodgeActionProvider(runtime, target);
    }

    public IGameIdentityProvider Identity { get; }
    public IGameKnowledgeProvider Knowledge { get; }
    public IGamePerceptionProvider Perception { get; }
    public IGameActionProvider Actions { get; }
}

internal sealed class DodgeKnowledgeProvider : IGameKnowledgeProvider
{
    public IReadOnlyList<JobFactDefinition> Facts => [];
}
