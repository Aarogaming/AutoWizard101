namespace ProjectMaelstrom.Utilities;

/// <summary>The W101 identity provider: a thin IGameIdentityProvider wrapper around the
/// existing WizwalkerTarget/GameWindows logic. It changes no behavior -- it only exposes
/// what WizwalkerTarget.FromWindow/IsCurrent already do behind the game-neutral seam,
/// as the first step of the adapter-seam gap (G1 in GAME-AGNOSTIC-GAP-AUDIT-01.md).</summary>
internal sealed class W101IdentityProvider : IGameIdentityProvider
{
    public GameTargetIdentity Resolve(GameWindow window)
    {
        var target = WizwalkerTarget.FromWindow(window);
        return new(target.Handle, target.ProcessId, target.StartedUtcTicks, target.ProcessName, target.ImagePath, target.ImageSha256);
    }

    public bool IsCurrent(GameTargetIdentity identity) =>
        GameWindows.IsCurrent(new((nint)identity.Handle, identity.ProcessId, identity.StartedUtcTicks, identity.ProcessName, "Wizard101"));
}
