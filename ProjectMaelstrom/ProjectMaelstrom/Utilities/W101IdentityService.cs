namespace ProjectMaelstrom.Utilities;

/// <summary>W101 rules plugged into the game-neutral GameIdentityService. Same behavior as
/// before the G4 extraction: WizwalkerTarget.FromWindow is the W101-specific gate.</summary>
internal static class W101IdentityService
{
    private static WizwalkerTarget? FromWindow(GameWindow window)
    {
        try { return WizwalkerTarget.FromWindow(window); }
        catch (InvalidOperationException) { return null; }
    }

    private static readonly GameIdentityRules Rules = new(
        window => FromWindow(window) is not null,
        window => FromWindow(window)?.ImagePath ?? throw new InvalidOperationException("The client image is unavailable."),
        path => GameExperiments.Digest(path),
        identity => new((nint)identity.Handle, identity.ProcessId, identity.StartedUtcTicks,
            identity.ProcessName, "Wizard101"),
        GameWindows.IsCurrent);

    internal static string SignedChecksum(string imagePath) => GameIdentityService.SignedChecksum(imagePath);

    internal static GameTargetIdentity Resolve(GameWindow window)
    {
        // Preserve the original W101-facing rejection text; the neutral service still performs
        // the qualified resolve/digest/identity construction below.
        if (FromWindow(window) is null)
            throw new InvalidOperationException("Select a current Wizard101 window.");
        return GameIdentityService.Resolve(Rules, window);
    }

    internal static bool IsCurrent(GameTargetIdentity identity) => GameIdentityService.IsCurrent(Rules, identity);
}
