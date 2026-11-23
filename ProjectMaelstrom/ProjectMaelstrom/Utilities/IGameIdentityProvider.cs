namespace ProjectMaelstrom.Utilities;

/// <summary>A resolved game-window identity, game-neutral: no W101 (or any other game's)
/// knowledge lives here, only what any adapter can report about a window it was given.</summary>
internal sealed record GameTargetIdentity(long Handle, int ProcessId, long StartedUtcTicks, string ProcessName, string ImagePath, string ImageSha256);

/// <summary>The seam between the scheduler/host and a specific game's own identity rules.
/// A provider resolves a window into an identity and can re-check that identity is still
/// current; it owns no game knowledge beyond matching a window to a running process.</summary>
internal interface IGameIdentityProvider
{
    GameTargetIdentity Resolve(GameWindow window);
    bool IsCurrent(GameTargetIdentity identity);
}
