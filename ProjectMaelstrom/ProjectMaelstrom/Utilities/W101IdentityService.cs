namespace ProjectMaelstrom.Utilities;

/// <summary>G4 — generic identity/geometry service (shared by all adapters; extracts the
/// per-game W101 identity logic from W101IdentityProvider). Resolve + IsCurrent + signed
/// image checksum. No behavior change vs W101IdentityProvider (ported onto it).</summary>
internal static class W101IdentityService
{
    internal static string SignedChecksum(string imagePath) => GameExperiments.Digest(imagePath);

    internal static GameTargetIdentity Resolve(GameWindow window)
    {
        var t = WizwalkerTarget.FromWindow(window);
        return new(t.Handle, t.ProcessId, t.StartedUtcTicks, t.ProcessName, t.ImagePath, t.ImageSha256);
    }

    internal static bool IsCurrent(GameTargetIdentity identity) =>
        GameWindows.IsCurrent(new((nint)identity.Handle, identity.ProcessId, identity.StartedUtcTicks, identity.ProcessName, identity.ImagePath));
}
