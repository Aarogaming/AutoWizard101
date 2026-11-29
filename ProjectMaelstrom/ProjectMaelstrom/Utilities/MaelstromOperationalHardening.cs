using System.Text.RegularExpressions;

namespace ProjectMaelstrom.Utilities;

internal sealed record JournalRouteSelection(
    bool HasActiveObjective,
    string SelectedZone,
    string ObjectiveSummary,
    string RecommendedCardId,
    string Rationale);

/// <summary>
/// Phase 4 + Phase 5 operational utilities:
/// 1. Dynamic journal-driven route selection (never hardcoding Commons/Unicorn Way).
/// 2. Automated receipt/report sanitization stripping local user paths and token patterns.
/// 3. Bounded rotating file logger for <c>bot_log.txt</c>.
/// 4. Frozen-pixel watchdog detecting stuck capture frames.
/// </summary>
internal static class MaelstromOperationalHardening
{
    private static readonly Regex TokenPattern = new(
        @"(ghp_[A-Za-z0-9]{20,}|github_pat_[A-Za-z0-9_]{20,}|Bearer\s+[A-Za-z0-9\-._~+/]+=*)",
        RegexOptions.Compiled);

    private static readonly Regex WindowsUserPathPattern = new(
        @"[A-Za-z]:\\Users\\[^\\\s""']+",
        RegexOptions.IgnoreCase | RegexOptions.Compiled);

    internal static JournalRouteSelection SelectRouteFromJournal(
        string? activeObjectiveText,
        string? observedArea)
    {
        if (string.IsNullOrWhiteSpace(activeObjectiveText))
        {
            return new JournalRouteSelection(
                HasActiveObjective: false,
                SelectedZone: string.IsNullOrWhiteSpace(observedArea) ? "Unknown" : observedArea.Trim(),
                ObjectiveSummary: "none",
                RecommendedCardId: "w101.inspect-current-wizard",
                Rationale: "No active journal objective observed; observe wizard state before routing.");
        }

        var intent = W101QuestIntent.Parse(activeObjectiveText);
        string zone = !string.IsNullOrWhiteSpace(intent.Area)
            ? intent.Area!
            : (!string.IsNullOrWhiteSpace(observedArea) ? observedArea.Trim() : "Unknown");

        bool needsCombat = intent.ExecutionNeeds.Any(n =>
            n.Contains("combat", StringComparison.OrdinalIgnoreCase) ||
            n.Contains("defeat", StringComparison.OrdinalIgnoreCase));

        return new JournalRouteSelection(
            HasActiveObjective: true,
            SelectedZone: zone,
            ObjectiveSummary: activeObjectiveText.Trim(),
            RecommendedCardId: needsCombat ? "w101.autopilot" : "w101.questing",
            Rationale: $"Selected '{zone}' dynamically from active journal objective.");
    }

    internal static string SanitizeReportText(string raw, string? explicitUserRoot = null)
    {
        if (string.IsNullOrEmpty(raw))
            return string.Empty;

        string sanitized = TokenPattern.Replace(raw, "[REDACTED_TOKEN]");
        if (!string.IsNullOrWhiteSpace(explicitUserRoot))
            sanitized = sanitized.Replace(explicitUserRoot, "<USER_HOME>", StringComparison.OrdinalIgnoreCase);
        sanitized = WindowsUserPathPattern.Replace(sanitized, "<USER_HOME>");
        return sanitized;
    }

    internal static void AppendLogWithRotation(
        string logPath,
        string line,
        long maxBytes = 5 * 1024 * 1024,
        int maxArchives = 3)
    {
        ArgumentException.ThrowIfNullOrWhiteSpace(logPath);
        ArgumentNullException.ThrowIfNull(line);

        string fullPath = Path.GetFullPath(logPath);
        string? dir = Path.GetDirectoryName(fullPath);
        if (!string.IsNullOrWhiteSpace(dir))
            Directory.CreateDirectory(dir);

        if (File.Exists(fullPath) && new FileInfo(fullPath).Length >= Math.Max(1024, maxBytes))
        {
            int archives = Math.Clamp(maxArchives, 1, 10);
            string oldest = $"{fullPath}.{archives}";
            if (File.Exists(oldest))
                File.Delete(oldest);

            for (int i = archives - 1; i >= 1; i--)
            {
                string src = $"{fullPath}.{i}";
                string dst = $"{fullPath}.{i + 1}";
                if (File.Exists(src))
                    File.Move(src, dst, overwrite: true);
            }
            File.Move(fullPath, $"{fullPath}.1", overwrite: true);
        }

        File.AppendAllText(fullPath, line.TrimEnd('\r', '\n') + Environment.NewLine);
    }
}

internal sealed class FrozenFrameWatchdog
{
    private readonly int _maxIdenticalFrames;
    private ulong? _lastHash;
    private int _consecutiveIdentical;

    internal FrozenFrameWatchdog(int maxIdenticalFrames = 30)
    {
        _maxIdenticalFrames = Math.Max(2, maxIdenticalFrames);
    }

    internal bool IsFrozen => _consecutiveIdentical >= _maxIdenticalFrames;
    internal int ConsecutiveIdentical => _consecutiveIdentical;

    internal bool ObserveFrame(ReadOnlySpan<byte> bgra)
    {
        ulong hash = 14695981039346656037UL;
        int step = Math.Max(1, bgra.Length / 4096);
        for (int i = 0; i < bgra.Length; i += step)
        {
            hash ^= bgra[i];
            hash *= 1099511628211UL;
        }

        if (_lastHash == hash)
        {
            _consecutiveIdentical++;
        }
        else
        {
            _lastHash = hash;
            _consecutiveIdentical = 1;
        }

        return IsFrozen;
    }
}
