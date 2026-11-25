namespace ProjectMaelstrom.Utilities;

/// <summary>
/// Game-neutral target identity: the game adapter supplies the window predicate, image path,
/// digest function and identity→window mapping. No game name, process name, offset or path is
/// hard-coded here. Identity is a fact about a window, never action authority.
/// </summary>
internal sealed record GameIdentityRules(
    Func<GameWindow, bool> IsGameWindow,
    Func<GameWindow, string> ImagePath,
    Func<string, string> Digest,
    Func<GameTargetIdentity, GameWindow> ToWindow,
    Func<GameWindow, bool> IsWindowCurrent);

internal static class GameIdentityService
{
    internal static string SignedChecksum(string imagePath) => GameExperiments.Digest(imagePath);

    internal static GameTargetIdentity Resolve(GameIdentityRules rules, GameWindow window)
    {
        ArgumentNullException.ThrowIfNull(rules);
        ArgumentNullException.ThrowIfNull(window);
        if (!rules.IsGameWindow(window))
            throw new InvalidOperationException("The selected window is not this game.");
        var path = rules.ImagePath(window);
        if (string.IsNullOrWhiteSpace(path))
            throw new InvalidDataException("The game image path is unavailable.");
        var digest = rules.Digest(path);
        if (digest.Length != 64 || !digest.All(Uri.IsHexDigit))
            throw new InvalidDataException("The game image digest is not SHA-256.");
        return new(window.Handle.ToInt64(), window.ProcessId, window.StartedUtcTicks,
            window.ProcessName, path, digest);
    }

    internal static bool IsCurrent(GameIdentityRules rules, GameTargetIdentity identity)
    {
        ArgumentNullException.ThrowIfNull(rules);
        ArgumentNullException.ThrowIfNull(identity);
        var window = rules.ToWindow(identity);
        return rules.IsGameWindow(window) && rules.IsWindowCurrent(window);
    }
}
