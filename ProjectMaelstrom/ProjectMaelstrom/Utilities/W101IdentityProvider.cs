namespace ProjectMaelstrom.Utilities;

/// <summary>The W101 identity provider: a thin IGameIdentityProvider wrapper around the
/// existing WizwalkerTarget/GameWindows logic. It changes no behavior -- it only exposes
/// what WizwalkerTarget.FromWindow/IsCurrent already do behind the game-neutral seam,
/// as the first step of the adapter-seam gap (G1 in GAME-AGNOSTIC-GAP-AUDIT-01.md).</summary>
internal sealed class W101IdentityProvider : IGameIdentityProvider
{
    public GameTargetIdentity Resolve(GameWindow window) => W101IdentityService.Resolve(window);
    public bool IsCurrent(GameTargetIdentity identity) => W101IdentityService.IsCurrent(identity);
}
