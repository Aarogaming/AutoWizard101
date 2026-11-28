using System.Text.Json;
using ProjectMaelstrom.Data;
using ProjectMaelstrom.Routing;

namespace ProjectMaelstrom.Utilities;

/// <summary>
/// Single bounded passive or active walkthrough sample compatible with Rust <c>WalkthroughSample</c>.
/// </summary>
internal sealed record W101RecordedWalkthroughSample(
    double TimestampMs,
    string Zone,
    double X,
    double Y,
    double Z,
    double YawRad,
    string? Key = null,
    bool Release = false,
    string? PromptText = null,
    bool IsSigil = false,
    bool InteractionConfirmed = false);

/// <summary>
/// Summary receipt returned when a recorded walkthrough session is flushed and distilled
/// into <c>world_topology.json</c> and <c>synthesized_cards.json</c>.
/// </summary>
internal sealed record W101WalkthroughDistillReceipt(
    bool Succeeded,
    string SessionName,
    int SampleCount,
    int AnchorsDistilled,
    int PortalLinksDistilled,
    int SynthesizedCardCount,
    string? SavedTracePath,
    string Reason);

/// <summary>
/// Bounded, loading-fenced live walkthrough recorder (<c>learn.record-walkthrough</c>).
/// Passively samples <see cref="DataBorrow"/> pose/zone/prompt/dialogue observations (and optional
/// explicit key events), coalesces stationary jitter, detects NPC dialogue and sigil transitions
/// automatically, and flushes directly into <c>learn.distill-demonstration</c> for one-step game-pack teaching.
/// </summary>
internal sealed class W101WalkthroughRecorder
{
    private readonly object _gate = new();
    private readonly List<W101RecordedWalkthroughSample> _samples = [];
    private readonly int _maxSamples;
    private readonly double _minMoveDistance;

    private string _sessionName = "TaughtWalkthrough";
    private bool _recording;
    private string? _lastZone;
    private (double X, double Y, double Z)? _lastPose;
    private string? _lastPromptText;
    private bool _lastPromptIsSigil;
    private bool _lastDialogueOpen;
    private long _lastEpoch;

    internal W101WalkthroughRecorder(int maxSamples = 512, double minMoveDistance = 12.0)
    {
        if (maxSamples is < 16 or > 4096)
            throw new ArgumentOutOfRangeException(nameof(maxSamples), "Walkthrough sample cap must be 16–4096.");
        if (!double.IsFinite(minMoveDistance) || minMoveDistance < 1.0)
            throw new ArgumentOutOfRangeException(nameof(minMoveDistance));

        _maxSamples = maxSamples;
        _minMoveDistance = minMoveDistance;
    }

    internal bool IsRecording
    {
        get { lock (_gate) return _recording; }
    }

    internal string SessionName
    {
        get { lock (_gate) return _sessionName; }
    }

    internal int SampleCount
    {
        get { lock (_gate) return _samples.Count; }
    }

    internal void StartSession(string? sessionName = null)
    {
        lock (_gate)
        {
            _samples.Clear();
            _sessionName = string.IsNullOrWhiteSpace(sessionName) ? "TaughtWalkthrough" : sessionName.Trim();
            _recording = true;
            _lastZone = null;
            _lastPose = null;
            _lastPromptText = null;
            _lastPromptIsSigil = false;
            _lastDialogueOpen = false;
            _lastEpoch = 0;
        }
    }

    internal void StopSession()
    {
        lock (_gate)
        {
            _recording = false;
        }
    }

    /// <summary>
    /// Passively observes an immutable <see cref="DataBorrow"/> snapshot. Loading-screen borrows
    /// are strictly ignored so ungrounded transition coordinates never pollute taught corridors.
    /// </summary>
    internal bool ObserveBorrow(DataBorrow borrow, double timestampMs, W101NavigationPose? poseOverride = null)
    {
        if (!double.IsFinite(timestampMs) || ReadGroundedPose(borrow, poseOverride) is not { } pose)
            return false;

        var facts = borrow.LatestFacts?.Values;
        var (zone, x, y, z, yaw) = pose;
        long epoch = borrow.TransitionEpoch;

        string? prompt = poseOverride?.ActivePrompt
            ?? ReadString(facts, "ui.prompt_text")
            ?? ReadString(facts, "quest.prompt_text");
        bool isSigil = ReadBool(facts, "ui.prompt_is_sigil") ??
                       (prompt is not null && (prompt.StartsWith("Enter ", StringComparison.OrdinalIgnoreCase) ||
                                               prompt.Contains("Sigil", StringComparison.OrdinalIgnoreCase)));
        bool dialogueOpen = ReadBool(facts, "dialogue") ?? false;

        lock (_gate)
        {
            if (!_recording)
                return false;

            bool zoneChanged = _lastZone is not null && !string.Equals(_lastZone, zone, StringComparison.OrdinalIgnoreCase);

            // Detect sigil entry transition: epoch advanced right after a sigil prompt was active in the prior zone
            if (_lastEpoch > 0 && epoch > _lastEpoch && _lastPromptIsSigil && !string.IsNullOrWhiteSpace(_lastPromptText) && _lastPose is { } sigilPose && _lastZone is not null)
            {
                AppendBounded(new W101RecordedWalkthroughSample(
                    Math.Max(0.0, timestampMs - 25.0),
                    _lastZone,
                    sigilPose.X,
                    sigilPose.Y,
                    sigilPose.Z,
                    yaw,
                    Key: null,
                    Release: false,
                    PromptText: _lastPromptText,
                    IsSigil: true,
                    InteractionConfirmed: true));
            }

            // Detect NPC interaction: dialogue just opened while an interaction prompt was visible
            bool dialogueJustOpened = dialogueOpen && !_lastDialogueOpen;
            string? effectivePrompt = !string.IsNullOrWhiteSpace(prompt) ? prompt : _lastPromptText;
            if (dialogueJustOpened && !string.IsNullOrWhiteSpace(effectivePrompt))
            {
                AppendBounded(new W101RecordedWalkthroughSample(
                    timestampMs,
                    zone,
                    x,
                    y,
                    z,
                    yaw,
                    Key: null,
                    Release: false,
                    PromptText: effectivePrompt,
                    IsSigil: false,
                    InteractionConfirmed: true));

                _lastZone = zone;
                _lastPose = (x, y, z);
                _lastDialogueOpen = dialogueOpen;
                _lastEpoch = epoch;
                return true;
            }

            bool movedEnough = _lastPose is null || zoneChanged || Distance2D(_lastPose.Value, (x, y, z)) >= _minMoveDistance;
            bool promptChanged = !string.IsNullOrWhiteSpace(prompt) && !string.Equals(prompt, _lastPromptText, StringComparison.Ordinal);

            _lastDialogueOpen = dialogueOpen;
            _lastEpoch = epoch;
            if (!string.IsNullOrWhiteSpace(prompt))
            {
                _lastPromptText = prompt;
                _lastPromptIsSigil = isSigil;
            }
            else if (zoneChanged)
            {
                _lastPromptText = null;
                _lastPromptIsSigil = false;
            }

            if (!movedEnough && !promptChanged)
                return false;

            AppendBounded(new W101RecordedWalkthroughSample(
                timestampMs,
                zone,
                x,
                y,
                z,
                yaw,
                Key: null,
                Release: false,
                PromptText: prompt,
                IsSigil: isSigil,
                InteractionConfirmed: false));

            _lastZone = zone;
            _lastPose = (x, y, z);
            return true;
        }
    }

    /// <summary>
    /// Records an explicit key down/up sample (e.g. <c>W</c>, <c>X</c>, <c>SPACE</c>) with grounded pose context.
    /// </summary>
    internal bool RecordKeyEvent(
        DataBorrow borrow,
        double timestampMs,
        string key,
        bool release,
        W101NavigationPose? poseOverride = null)
    {
        if (string.IsNullOrWhiteSpace(key) || !double.IsFinite(timestampMs) || ReadGroundedPose(borrow, poseOverride) is not { } pose)
            return false;

        var facts = borrow.LatestFacts?.Values;
        var (zone, x, y, z, yaw) = pose;
        string? prompt = poseOverride?.ActivePrompt
            ?? ReadString(facts, "ui.prompt_text")
            ?? ReadString(facts, "quest.prompt_text")
            ?? _lastPromptText;
        bool isSigil = ReadBool(facts, "ui.prompt_is_sigil") ?? _lastPromptIsSigil;

        lock (_gate)
        {
            if (!_recording)
                return false;

            AppendBounded(new W101RecordedWalkthroughSample(
                timestampMs,
                zone,
                x,
                y,
                z,
                yaw,
                Key: key.Trim().ToUpperInvariant(),
                Release: release,
                PromptText: prompt,
                IsSigil: isSigil,
                InteractionConfirmed: !release && string.Equals(key.Trim(), "X", StringComparison.OrdinalIgnoreCase)));

            _lastZone = zone;
            _lastPose = (x, y, z);
            return true;
        }
    }

    internal string ExportDistillRequestJson()
    {
        W101RecordedWalkthroughSample[] snapshot;
        string sessionName;
        lock (_gate)
        {
            sessionName = _sessionName;
            snapshot = _samples.ToArray();
        }

        var payload = new
        {
            demonstration = new
            {
                session_name = sessionName,
                samples = snapshot.Select(s => new
                {
                    timestamp_ms = s.TimestampMs,
                    zone = s.Zone,
                    x = s.X,
                    y = s.Y,
                    z = s.Z,
                    yaw_rad = s.YawRad,
                    key = s.Key,
                    release = s.Release,
                    prompt_text = s.PromptText,
                    is_sigil = s.IsSigil,
                    interaction_confirmed = s.InteractionConfirmed,
                }).ToArray(),
            },
        };

        return JsonSerializer.Serialize(payload);
    }

    internal string SaveTraceArtifact(string directory)
    {
        ArgumentException.ThrowIfNullOrWhiteSpace(directory);
        string fullDir = Path.GetFullPath(directory);
        Directory.CreateDirectory(fullDir);
        string safeName = string.Concat(SessionName.Select(c => Path.GetInvalidFileNameChars().Contains(c) ? '_' : c));
        string path = Path.Combine(fullDir, $"{safeName}.walkthrough.json");

        string reqJson = ExportDistillRequestJson();
        using var doc = JsonDocument.Parse(reqJson);
        GameExperiments.WriteAtomic(path, doc.RootElement);
        return path;
    }

    /// <summary>
    /// Stops recording, optionally persists the raw walkthrough artifact, and pipes the recorded
    /// demonstration directly into <c>learn.distill-demonstration</c>.
    /// </summary>
    internal async Task<W101WalkthroughDistillReceipt> FlushAndDistillAsync(
        MaelstromCapabilityRouter router,
        string? packAssetDirectory = null,
        string? traceArtifactDirectory = null,
        CancellationToken token = default)
    {
        ArgumentNullException.ThrowIfNull(router);
        StopSession();

        int count = SampleCount;
        string name = SessionName;
        if (count == 0)
            return new W101WalkthroughDistillReceipt(false, name, 0, 0, 0, 0, null, "walkthrough-empty");

        string? tracePath = !string.IsNullOrWhiteSpace(traceArtifactDirectory)
            ? SaveTraceArtifact(traceArtifactDirectory)
            : null;

        string reqJson = ExportDistillRequestJson();
        var outcome = await router.DispatchAsync(
            new CapabilityRequest(
                "learn.distill-demonstration",
                AssetDirectory: packAssetDirectory,
                CombatTurnRequestJson: reqJson),
            token).ConfigureAwait(false);

        if (!outcome.Executed || outcome.Payload is not string outJson)
            return new W101WalkthroughDistillReceipt(false, name, count, 0, 0, 0, tracePath, outcome.Reason);

        using var doc = JsonDocument.Parse(outJson);
        var root = doc.RootElement;
        int anchors = root.TryGetProperty("anchors_distilled", out var aEl) && aEl.TryGetInt32(out int av) ? av : 0;
        int links = root.TryGetProperty("portal_links_distilled", out var lEl) && lEl.TryGetInt32(out int lv) ? lv : 0;
        int cards = root.TryGetProperty("synthesized_cards", out var cEl) && cEl.ValueKind == JsonValueKind.Array
            ? cEl.GetArrayLength()
            : 0;

        return new W101WalkthroughDistillReceipt(
            true,
            name,
            count,
            anchors,
            links,
            cards,
            tracePath,
            $"distilled:{anchors}-anchors,{links}-links,{cards}-cards");
    }

    private void AppendBounded(W101RecordedWalkthroughSample sample)
    {
        if (_samples.Count >= _maxSamples)
            _samples.RemoveAt(0);
        _samples.Add(sample);
    }

    private static double Distance2D((double X, double Y, double Z) a, (double X, double Y, double Z) b)
    {
        double dx = b.X - a.X;
        double dy = b.Y - a.Y;
        return Math.Sqrt(dx * dx + dy * dy);
    }

    // The archived UI projection can publish candidate XYZ and zone under ordinary fact names.
    // A qualified projection can explicitly attest each with player.poseQualified and zone.qualified.
    private static (string Zone, double X, double Y, double Z, double Yaw)? ReadGroundedPose(DataBorrow borrow, W101NavigationPose? poseOverride)
    {
        long now = DateTime.UtcNow.Ticks;
        if (borrow.Loading || !borrow.Grounded || borrow.IsStale(now))
            return null;

        var latest = borrow.LatestFacts;
        var facts = latest?.Values;
        bool uiProjection = latest?.Source == W101FactsMapper.UiProducer;
        bool candidateZone = uiProjection || facts?.ContainsKey(W101FactsMapper.ZoneFact) == true;
        bool Allows(string qualifier, bool requiresAttestation) => facts is not null && facts.TryGetValue(qualifier, out var value)
            ? value.ValueKind == JsonValueKind.True
            : !requiresAttestation;
        if (!Allows("player.poseQualified", uiProjection) || !Allows("zone.qualified", candidateZone))
            return null;

        string? currentZone = borrow.Location?.Trim();
        string? sampleZone = (poseOverride?.Zone ?? ReadString(facts, "zone"))?.Trim();
        string? zone = sampleZone ?? currentZone;
        if (string.IsNullOrWhiteSpace(zone) || zone.Equals("unknown", StringComparison.OrdinalIgnoreCase) ||
            zone.Equals("idle-world", StringComparison.OrdinalIgnoreCase) ||
            (currentZone is not null && !string.Equals(zone, currentZone, StringComparison.OrdinalIgnoreCase)))
            return null;

        if (poseOverride is { } supplied)
        {
            if (supplied.Loading || supplied.TransitionEpoch != borrow.TransitionEpoch ||
                !double.IsFinite(supplied.X) || !double.IsFinite(supplied.Y) || !double.IsFinite(supplied.Z) || !double.IsFinite(supplied.YawRad))
                return null;
            return (zone, supplied.X, supplied.Y, supplied.Z, supplied.YawRad);
        }

        if (latest is null || latest.ObservedUtc.Ticks > now ||
            now - latest.ObservedUtc.Ticks > TimeSpan.FromMilliseconds(borrow.MaxStalenessMs).Ticks ||
            (sampleZone is null && latest.ObservedUtc.Ticks != borrow.ObservedUtcTicks))
            return null;
        foreach (string prefix in new[] { "player.", "pos." })
        {
            if (ReadDouble(facts, prefix + "x") is double x && ReadDouble(facts, prefix + "y") is double y &&
                ReadDouble(facts, prefix + "z") is double z && double.IsFinite(x) && double.IsFinite(y) && double.IsFinite(z))
            {
                double yaw = ReadDouble(facts, "player.yaw") ?? 0.0;
                return double.IsFinite(yaw) ? (zone, x, y, z, yaw) : null;
            }
        }
        return null;
    }

    private static double? ReadDouble(IReadOnlyDictionary<string, JsonElement>? facts, string key) =>
        facts is not null && facts.TryGetValue(key, out var el) && el.ValueKind == JsonValueKind.Number && el.TryGetDouble(out double d)
            ? d
            : null;

    private static bool? ReadBool(IReadOnlyDictionary<string, JsonElement>? facts, string key) =>
        facts is not null && facts.TryGetValue(key, out var el)
            ? el.ValueKind switch
            {
                JsonValueKind.True => true,
                JsonValueKind.False => false,
                _ => null,
            }
            : null;

    private static string? ReadString(IReadOnlyDictionary<string, JsonElement>? facts, string key) =>
        facts is not null && facts.TryGetValue(key, out var el) && el.ValueKind == JsonValueKind.String
            ? el.GetString()
            : null;
}
