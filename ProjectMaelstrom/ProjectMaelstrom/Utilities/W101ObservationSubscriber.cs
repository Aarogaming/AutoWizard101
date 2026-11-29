using System.Text;
using System.Text.Json;

namespace ProjectMaelstrom.Utilities;

/// <summary>
/// Timestamped, structured observation event emitted by <see cref="W101ObservationSubscriber"/>
/// for consistent logging, pattern analysis, and offline learning.
/// </summary>
internal sealed record StructuredObservationEvent(
    int SchemaVersion,
    long SequenceIndex,
    long SubscriberUtcTicks,
    string SubscriberTimestampUtc,
    long SourceObservedUtcTicks,
    long? StatesObservedUtcTicks,
    double IngestionLatencyMs,
    string Kind,
    string RunId,
    string StreamDirectory,
    long ByteOffset,
    bool? Loading,
    Dictionary<string, bool?>? States,
    Dictionary<string, bool?>? StableStates,
    string? InteractionTitle = null,
    string? StableInteractionTitle = null,
    W101QuestContext? QuestContext = null,
    W101QuestContext? StableQuestContext = null,
    W101CombatUiContext? CombatContext = null,
    W101ResourceReading? Resources = null,
    JsonElement? ResourceCandidate = null,
    W101PoseCandidate? PoseCandidate = null,
    W101WizardSubject? WizardSubject = null,
    W101WizardReference? WizardReference = null,
    W101DanceEntryContext? DanceEntryContext = null,
    JsonElement? PoseFailure = null,
    IReadOnlyDictionary<string, JsonElement>? Facts = null);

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
    private long _sequenceIndex;
    private int _loadingSamples;
    private int _treeSamples;
    private bool? _latestLoading;

    internal string OperationDirectory { get; }
    internal string ObservationsPath { get; }
    internal string ResultPath { get; }
    internal long ByteOffset => _offset;
    internal long SequenceIndex => _sequenceIndex;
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
        var events = PollStructured(host: null, jsonlSinkPath: null);
        int treeCount = 0;
        foreach (var ev in events)
        {
            if (!string.Equals(ev.Kind, "tree", StringComparison.OrdinalIgnoreCase)) continue;
            onTreeObservation(ToUiTreeResult(ev));
            treeCount++;
        }
        return treeCount;
    }

    /// <summary>
    /// Polls newly appended tree observations and streams each one into <paramref name="host"/>
    /// (updating DataService triggers, timer facts, and Auto-Play fact snapshots).
    /// </summary>
    internal int PollInto(JobDeckHost host, string targetId = "w101-subscribed-stream", string? jsonlSinkPath = null)
    {
        ArgumentNullException.ThrowIfNull(host);
        var events = PollStructured(host, jsonlSinkPath, targetId);
        return events.Count(e => string.Equals(e.Kind, "tree", StringComparison.OrdinalIgnoreCase));
    }

    /// <summary>
    /// Polls newly appended <c>loading</c> and <c>tree</c> observations from the stream and feeds
    /// them directly into <see cref="MaelstromDataHubObservationPump"/> without requiring a second game hook.
    /// </summary>
    internal int PollInto(
        Data.MaelstromDataHubObservationPump pump,
        string targetId = "w101-subscribed-stream",
        string? jsonlSinkPath = null)
    {
        ArgumentNullException.ThrowIfNull(pump);
        var events = PollStructured(host: null, jsonlSinkPath, targetId);
        int ingested = 0;
        foreach (var ev in events)
        {
            if (pump.IngestStreamEvent(ev, targetId))
                ingested++;
        }
        return ingested;
    }

    /// <summary>
    /// Polls all newly appended <c>loading</c> and <c>tree</c> samples with full timestamping,
    /// optional <paramref name="host"/> DataService ingestion, and optional structured JSONL persistence.
    /// </summary>
    internal IReadOnlyList<StructuredObservationEvent> PollStructured(
        JobDeckHost? host = null,
        string? jsonlSinkPath = null,
        string targetId = "w101-subscribed-stream")
    {
        if (!File.Exists(ObservationsPath)) return Array.Empty<StructuredObservationEvent>();

        using var stream = new FileStream(ObservationsPath, FileMode.Open, FileAccess.Read, FileShare.ReadWrite | FileShare.Delete);
        if (stream.Length < _offset) _offset = 0; // Handle truncated/restarted stream cleanly.
        if (stream.Length == _offset) return Array.Empty<StructuredObservationEvent>();

        stream.Seek(_offset, SeekOrigin.Begin);
        int remaining = (int)Math.Min(stream.Length - _offset, 4 * 1024 * 1024);
        var buffer = new byte[remaining];
        int read = stream.Read(buffer, 0, remaining);
        if (read <= 0) return Array.Empty<StructuredObservationEvent>();

        int lastNewline = Array.LastIndexOf(buffer, (byte)'\n', read - 1);
        if (lastNewline < 0) return Array.Empty<StructuredObservationEvent>(); // Wait for complete line.

        int consumedBytes = lastNewline + 1;
        _offset += consumedBytes;
        string chunk = Encoding.UTF8.GetString(buffer, 0, consumedBytes);

        var emitted = new List<StructuredObservationEvent>();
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
            if (sample is null || string.IsNullOrWhiteSpace(sample.Kind)) continue;

            var now = DateTime.UtcNow;
            long nowTicks = now.Ticks;
            double latencyMs = sample.ObservedUtcTicks > 0
                ? Math.Max(0.0, (nowTicks - sample.ObservedUtcTicks) / (double)TimeSpan.TicksPerMillisecond)
                : 0.0;

            if (string.Equals(sample.Kind, "loading", StringComparison.OrdinalIgnoreCase))
            {
                _loadingSamples++;
                _latestLoading = sample.Loading;
                _sequenceIndex++;
                emitted.Add(new StructuredObservationEvent(
                    SchemaVersion: 1,
                    SequenceIndex: _sequenceIndex,
                    SubscriberUtcTicks: nowTicks,
                    SubscriberTimestampUtc: now.ToString("O"),
                    SourceObservedUtcTicks: sample.ObservedUtcTicks,
                    StatesObservedUtcTicks: sample.StatesObservedUtcTicks,
                    IngestionLatencyMs: Math.Round(latencyMs, 3),
                    Kind: "loading",
                    RunId: runId,
                    StreamDirectory: OperationDirectory,
                    ByteOffset: _offset,
                    Loading: sample.Loading,
                    States: null,
                    StableStates: null));
                continue;
            }

            if (!string.Equals(sample.Kind, "tree", StringComparison.OrdinalIgnoreCase)) continue;

            _treeSamples++;
            _sequenceIndex++;
            var structured = new StructuredObservationEvent(
                SchemaVersion: 1,
                SequenceIndex: _sequenceIndex,
                SubscriberUtcTicks: nowTicks,
                SubscriberTimestampUtc: now.ToString("O"),
                SourceObservedUtcTicks: sample.ObservedUtcTicks,
                StatesObservedUtcTicks: sample.StatesObservedUtcTicks ?? sample.ObservedUtcTicks,
                IngestionLatencyMs: Math.Round(latencyMs, 3),
                Kind: "tree",
                RunId: runId,
                StreamDirectory: OperationDirectory,
                ByteOffset: _offset,
                Loading: _latestLoading,
                States: sample.States ?? new Dictionary<string, bool?>(),
                StableStates: sample.StableStates ?? new Dictionary<string, bool?>(),
                InteractionTitle: sample.InteractionTitle,
                StableInteractionTitle: sample.StableInteractionTitle,
                QuestContext: sample.QuestContext,
                StableQuestContext: sample.StableQuestContext,
                CombatContext: sample.CombatContext,
                Resources: sample.Resources,
                ResourceCandidate: sample.ResourceCandidate,
                PoseCandidate: sample.PoseCandidate,
                WizardSubject: sample.WizardSubject,
                WizardReference: sample.WizardReference,
                DanceEntryContext: sample.DanceEntryContext,
                PoseFailure: sample.PoseFailure);

            if (host is not null)
            {
                var facts = host.IngestUiTreeObservation(ToUiTreeResult(structured), targetId);
                if (facts is not null)
                    structured = structured with { Facts = facts.Values };
            }

            emitted.Add(structured);
        }

        if (!string.IsNullOrWhiteSpace(jsonlSinkPath) && emitted.Count > 0)
            AppendStructuredEvents(jsonlSinkPath, emitted);

        return emitted;
    }

    private W101UiTreeResult ToUiTreeResult(StructuredObservationEvent ev) =>
        new(
            SchemaVersion: 1,
            RunId: ev.RunId,
            Operation: W101UiTreeOperation.Version,
            SourceSha256: string.Empty,
            Target: UnboundTarget,
            Status: "observed",
            Code: "subscribed-stream",
            Loading: ev.Loading,
            States: ev.States ?? new Dictionary<string, bool?>(),
            ObservedUtcTicks: ev.SourceObservedUtcTicks,
            StatesObservedUtcTicks: ev.StatesObservedUtcTicks ?? ev.SourceObservedUtcTicks,
            DurationMs: 0,
            CleanupConfirmed: false,
            HookRestored: false,
            LoadingSamples: _loadingSamples,
            TreeSamples: _treeSamples,
            TreeFailures: 0,
            StableStates: ev.StableStates ?? new Dictionary<string, bool?>(),
            QuestContext: ev.QuestContext,
            StableQuestContext: ev.StableQuestContext,
            CombatContext: ev.CombatContext,
            InteractionTitle: ev.InteractionTitle,
            StableInteractionTitle: ev.StableInteractionTitle,
            PoseCandidate: ev.PoseCandidate,
            Resources: ev.Resources,
            ResourceCandidate: ev.ResourceCandidate,
            WizardSubject: ev.WizardSubject,
            WizardReference: ev.WizardReference,
            DanceEntryContext: ev.DanceEntryContext,
            PoseFailure: ev.PoseFailure);

    private static void AppendStructuredEvents(string path, IReadOnlyList<StructuredObservationEvent> events)
    {
        var full = Path.GetFullPath(path);
        var dir = Path.GetDirectoryName(full);
        if (!string.IsNullOrWhiteSpace(dir)) Directory.CreateDirectory(dir);
        using var stream = new FileStream(full, FileMode.Append, FileAccess.Write, FileShare.ReadWrite | FileShare.Delete);
        using var writer = new StreamWriter(stream, new UTF8Encoding(encoderShouldEmitUTF8Identifier: false));
        foreach (var ev in events)
        {
            string line = JsonSerializer.Serialize(ev, WizwalkerOperation.Json);
            writer.WriteLine(MaelstromOperationalHardening.SanitizeReportText(line));
        }
    }

    /// <summary>
    /// Watches <see cref="ObservationsPath"/> using <see cref="FileSystemWatcher"/> for
    /// sub-millisecond change wakeups (falling back to a short timeout), invoking
    /// <paramref name="onBatch"/> whenever new structured events arrive.
    /// </summary>
    internal async Task WatchAsync(
        Action<IReadOnlyList<StructuredObservationEvent>> onBatch,
        JobDeckHost? host = null,
        string? jsonlSinkPath = null,
        CancellationToken token = default)
    {
        ArgumentNullException.ThrowIfNull(onBatch);
        var initial = PollStructured(host, jsonlSinkPath);
        if (initial.Count > 0) onBatch(initial);

        Directory.CreateDirectory(OperationDirectory);
        using var wake = new SemaphoreSlim(0, 1);
        using var watcher = new FileSystemWatcher(OperationDirectory, "ui-observations.jsonl")
        {
            NotifyFilter = NotifyFilters.LastWrite | NotifyFilters.Size | NotifyFilters.CreationTime,
            EnableRaisingEvents = true
        };
        void Signal(object _, FileSystemEventArgs __)
        {
            if (wake.CurrentCount == 0) wake.Release();
        }
        watcher.Changed += Signal;
        watcher.Created += Signal;

        while (!token.IsCancellationRequested)
        {
            await wake.WaitAsync(250, token).ConfigureAwait(false);
            var batch = PollStructured(host, jsonlSinkPath);
            if (batch.Count > 0) onBatch(batch);
        }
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
