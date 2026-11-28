using System.Text;
using System.Threading.Tasks;
using ProjectMaelstrom.Data;
using ProjectMaelstrom.Routing;

namespace ProjectMaelstrom.Utilities;

/// <summary>
/// Lightweight diagnostics runner for dev mode and live DataHub inspection.
/// </summary>
internal static class DiagnosticsService
{
    public static string FormatDataHubDiagnostics(
        MaelstromDataHub hub,
        MaelstromDataHubInspector? inspector = null,
        MaelstromCapabilityRouter? router = null)
    {
        ArgumentNullException.ThrowIfNull(hub);
        var borrow = hub.Borrow();
        var sb = new StringBuilder();
        sb.AppendLine("Maelstrom DataHub Snapshot");
        sb.AppendLine("--------------------------");
        if (inspector is not null)
        {
            sb.AppendLine(inspector.BuildSummaryText(borrow));
        }
        else
        {
            sb.AppendLine($"Sequence: {borrow.Sequence} | Epoch: {borrow.TransitionEpoch} | Stale: {borrow.IsStale(DateTime.UtcNow.Ticks)}");
            sb.AppendLine($"Zone: {borrow.ContextDomain?.Zone ?? borrow.Location ?? "Unknown"} | Loading: {borrow.Loading} | Grounded: {borrow.Grounded}");
        }

        if (router is not null)
        {
            sb.AppendLine($"Registered Capabilities: {router.Registry.List().Count}");
        }

        return sb.ToString().TrimEnd();
    }

    public static Task<string> RunBasicAsync()
    {
        return Task.Run(() =>
        {
            var sb = new StringBuilder();
            sb.AppendLine("Diagnostics Report");
            sb.AppendLine("------------------");

            try
            {
                var libPath = StorageUtils.GetScriptLibraryPath();
                var scripts = ScriptLibraryService.Instance.Scripts.ToList();
                sb.AppendLine($"Scripts: {scripts.Count} found at {libPath}");
            }
            catch (Exception ex)
            {
                sb.AppendLine($"Scripts check failed: {ex.Message}");
                Logger.LogError("[Diagnostics] Scripts check failed", ex);
            }

            try
            {
                var feed = Properties.Settings.Default.UPDATE_FEED_URL;
                sb.AppendLine($"Update feed configured: {(string.IsNullOrWhiteSpace(feed) ? "none" : feed)}");
            }
            catch (Exception ex)
            {
                sb.AppendLine($"Update feed check failed: {ex.Message}");
            }

            try
            {
                var appRoot = StorageUtils.GetAppRoot();
                sb.AppendLine($"App root: {appRoot}");
            }
            catch (Exception ex)
            {
                sb.AppendLine($"App root check failed: {ex.Message}");
            }

            return sb.ToString();
        });
    }
}
