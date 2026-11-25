namespace ProjectMaelstrom.Utilities;

/// <summary>
/// The outbound half of "--check-hash": find the live Wizard101 window, resolve its real
/// identity through the existing <see cref="IGameIdentityProvider"/> seam, and run the
/// internal check (<see cref="W101BuildHashCheck"/>) against the real hash that comes back.
/// The internal check alone only ever validates a hash someone hands it; this is what
/// actually asks the running game what build it is.
/// </summary>
internal static class W101CheckHashCommand
{
    internal static BuildReviewResult RunOutbound(
        IGameIdentityProvider identity, Func<IReadOnlyList<GameWindow>>? listWindows = null)
    {
        var windows = (listWindows ?? GameWindows.List)()
            .Where(w => w.ProcessName == "WizardGraphicalClient").ToArray();
        if (windows.Length == 0)
            throw new InvalidOperationException("No Wizard101 window is currently running.");
        if (windows.Length > 1)
            throw new InvalidOperationException(
                $"{windows.Length} Wizard101 windows are running; attach to one explicitly.");
        var target = identity.Resolve(windows[0]);
        return W101BuildHashCheck.Check(target.ImageSha256);
    }
}
