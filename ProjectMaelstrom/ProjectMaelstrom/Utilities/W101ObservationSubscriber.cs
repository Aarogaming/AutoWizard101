using System.Text;
using System.Text.Json;

namespace ProjectMaelstrom.Utilities;

/// <summary>
/// Read-only, lock-free tail subscriber for an active W101 UI-tree observation directory.
/// Any number of subscribers may attach to the same <c>ui-observations.jsonl</c> stream concurrently
/// without acquiring <c>scheduler.lock</c> or installing a second game hook.
/// </summary>
internal sealed class W101ObservationSubscriber
{
    private sealed record StreamSample(
        string? Kind,
        long ObservedUtcTicks,
        long? StatesObservedUtcTicks,
        bool? Loading,
        Dictionary<string, bool?>? States,
        Dictionary<string, bool?>? StableStates,
        W101QuestContext? QuestContext = null,
        W101QuestContext? StableQuestContext = null,
        W101CombatUiContext? CombatContext = null,
        string? InteractionTitle = null,
        string? StableInteractionTitle = null,
        W101PoseCandidate? PoseCandidate = null,
        W101ResourceReading? Resources = null,
        JsonElement? ResourceCandidate = null,
        W101WizardSubject? WizardSubject = null,
        W101WizardReference? WizardReference = null,
        W101DanceEntryContext? DanceEntryContext = null,
        JsonElement? PoseFailure = null);

    private static readonly WizwalkerTarget UnboundTarget = new(0, 0, 0, "WizardGraphicalClient", string.Empty, string.Empty);

    private long _offset;
    private int _loadingSamples;
    private int _treeSamples;
    private bool? _latestLoading;

    internal string OperationDirectory { get; }
    internal string ObservationsPath { get; }
    internal string ResultPath { get; }
    internal long ByteOffset => _offset;
    internal int LoadingSamples => _loadingSamples;
    internal int TreeSamples => _treeSamples;
    internal bool? LatestLoading => _latestLoading;

    internal W101ObservationSubscriber(string operationDirectory)
    {
        ArgumentException.ThrowIfNullOrWhiteSpace(operationDirectory);
        OperationDirectory = Path.GetFullPath(operationDirectory);
        ObservationsPath = Path.Combine(OperationDirectory, "ui-observations.jsonl");
        ResultPath = Path.Combine(OperationDirectory, "ui-result.json");
    }

    /// <summary>
    /// Discovers active or recent <c>ui-observations.jsonl</c> operation directories under <paramref name="searchRoots"/>,
    /// ordered most-recently-written first.
    /// </summary>
    internal static IReadOnlyList<string> DiscoverActiveStreams(params string[] searchRoots)
    {
        var found = new List<(string Directory, DateTime LastWriteUtc)>();
        foreach (var root in searchRoots.Where(r => !string.IsNullOrWhiteSpace(r) && Directory.Exists(r)))
        {
            foreach (var file in Directory.EnumerateFiles(root, "ui-observations.jsonl", SearchOption.AllDirectories))
            {
                var info = new FileInfo(file);
                if (info.DirectoryName is not null)
                    found.Add((info.DirectoryName, info.LastWriteTimeUtc));
            }
        }
        return found.OrderByDescending(item => item.LastWriteUtc).Select(item => item.Directory).Distinct(StringComparer.OrdinalIgnoreCase).ToList();
    }

    /// <summary>
    /// Reads newly appended complete JSONL lines from <see cref="ObservationsPath"/> and invokes
    /// <paramref name="onTreeObservation"/> for each parsed <c>tree</c> sample.
    /// </summary>
    internal int PollOnce(Action<W101UiTreeResult> onTreeObservation)
    {
        ArgumentNullException.ThrowIfNull(onTreeObservation);
        if (!File.Exists(ObservationsPath)) return 0;

        using var stream = new FileStream(ObservationsPath, FileMode.Open, FileAccess.Read, FileShare.ReadWrite | FileShare.Delete);
        if (stream.Length < _offset) _offset = 0; // Handle truncated/restarted stream cleanly.
        if (stream.Length == _offset) return 0;

        stream.Seek(_offset, SeekOrigin.Begin);
        int remaining = (int)Math.Min(stream.Length - _offset, 4 * 1024 * 1024);
        var buffer = new byte[remaining];
        int read = stream.Read(buffer, 0, remaining);
        if (read <= 0) return 0;

        int lastNewline = Array.LastIndexOf(buffer, (byte)'\n', read - 1);
        if (lastNewline < 0) return 0; // Wait for complete line.

        int consumedBytes = lastNewline + 1;
        _offset += consumedBytes;
        string chunk = Encoding.UTF8.GetString(buffer, 0, consumedBytes);

        int emitted = 0;
        var runId = Path.GetFileName(OperationDirectory);
        foreach (var rawLine in chunk.Split('\n'))
        {
            var line = rawLine.Trim();
            if (line.Length == 0) continue;
            StreamSample? sample;
            try
            {
                sample = JsonSerializer.Deserialize<StreamSample>(line, WizwalkerOperation.Json);
            }
            catch (JsonException)
            {
                continue;
            }
            if (sample is null) continue;
            if (string.Equals(sample.Kind, "loading", StringComparison.OrdinalIgnoreCase))
            {
                _loadingSamples++;
                _latestLoading = sample.Loading;
                continue;
            }
            if (!string.Equals(sample.Kind, "tree", StringComparison.OrdinalIgnoreCase)) continue;

            _treeSamples++;
            var observation = new W101UiTreeResult(
                SchemaVersion: 1,
                RunId: runId,
                Operation: W101UiTreeOperation.Version,
                SourceSha256: string.Empty,
                Target: UnboundTarget,
                Status: "observed",
                Code: "subscribed-stream",
                Loading: _latestLoading,
                States: sample.States ?? new Dictionary<string, bool?>(),
                ObservedUtcTicks: sample.ObservedUtcTicks,
                StatesObservedUtcTicks: sample.StatesObservedUtcTicks ?? sample.ObservedUtcTicks,
                DurationMs: 0,
                CleanupConfirmed: false,
                HookRestored: false,
                LoadingSamples: _loadingSamples,
                TreeSamples: _treeSamples,
                TreeFailures: 0,
                StableStates: sample.StableStates ?? new Dictionary<string, bool?>(),
                QuestContext: sample.QuestContext,
                StableQuestContext: sample.StableQuestContext,
                CombatContext: sample.CombatContext,
                InteractionTitle: sample.InteractionTitle,
                StableInteractionTitle: sample.StableInteractionTitle,
                PoseCandidate: sample.PoseCandidate,
                Resources: sample.Resources,
                ResourceCandidate: sample.ResourceCandidate,
                WizardSubject: sample.WizardSubject,
                WizardReference: sample.WizardReference,
                DanceEntryContext: sample.DanceEntryContext,
                PoseFailure: sample.PoseFailure);
            onTreeObservation(observation);
            emitted++;
        }
        return emitted;
    }

    /// <summary>
    /// Polls newly appended tree observations and streams each one into <paramref name="host"/>
    /// (updating DataService triggers, timer facts, and Auto-Play fact snapshots).
    /// </summary>
    internal int PollInto(JobDeckHost host, string targetId = "w101-subscribed-stream")
    {
        ArgumentNullException.ThrowIfNull(host);
        return PollOnce(obs => host.IngestUiTreeObservation(obs, targetId));
    }

    /// <summary>
    /// Reads the final <c>ui-result.json</c> summary if present, using shared read-only file access.
    /// </summary>
    internal W101UiTreeResult? TryReadFinalResult()
    {
        if (!File.Exists(ResultPath)) return null;
        using var stream = new FileStream(ResultPath, FileMode.Open, FileAccess.Read, FileShare.ReadWrite | FileShare.Delete);
        return JsonSerializer.Deserialize<W101UiTreeResult>(stream, WizwalkerOperation.Json);
    }
}
