using System.Diagnostics;

namespace ProjectMaelstrom.Utilities;

/// <summary>
/// Central dev-mode toggle and helper logging hooks.
/// Reads MAELSTROM_DEV_MODE or DEV_MODE=true from dev.config (never reads plaintext tokens).
/// </summary>
internal static class DevMode
{
    private static readonly object _lock = new();
    private static bool _initialized;
    private static bool _enabled;

    public static bool IsEnabled
    {
        get
        {
            EnsureInitialized();
            return _enabled;
        }
    }

    public static string CurrentOwner => string.Empty;

    /// <summary>
    /// Initialize dev mode. Safe to call multiple times.
    /// </summary>
    public static void EnsureInitialized()
    {
        if (_initialized) return;
        lock (_lock)
        {
            if (_initialized) return;
            try
            {
                if (string.Equals(Environment.GetEnvironmentVariable("MAELSTROM_DEV_MODE"), "1", StringComparison.OrdinalIgnoreCase) ||
                    string.Equals(Environment.GetEnvironmentVariable("MAELSTROM_DEV_MODE"), "true", StringComparison.OrdinalIgnoreCase))
                {
                    _enabled = true;
                }

                var cfgPaths = new[]
                {
                    Path.Combine(StorageUtils.GetAppRoot(), "dev.config"),
                    Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData), "ProjectMaelstrom", "dev.config")
                };

                foreach (var path in cfgPaths)
                {
                    if (!File.Exists(path)) continue;
                    foreach (var line in File.ReadAllLines(path))
                    {
                        if (line.IndexOf("DEV_MODE=true", StringComparison.OrdinalIgnoreCase) >= 0)
                        {
                            _enabled = true;
                        }
                    }
                }

                if (_enabled)
                {
                    Logger.Log("[DevMode] Enabled.");
                }
            }
            catch (Exception ex)
            {
                Debug.WriteLine($"DevMode init failed: {ex}");
            }
            finally
            {
                _initialized = true;
            }
        }
    }
}
