using System.Text.Json;

namespace ProjectMaelstrom.Utilities;

internal sealed record DemonstratedGesture(string Kind, string Control, double PressMs, double ReleaseMs,
    int PressIndex, int ReleaseIndex, Point? Start, Point? End, double FocusStartMs)
{
    public double HeldMs => ReleaseMs - PressMs;
}

internal sealed record DemonstrationDraft(DemonstratedGesture Gesture, TeachingStateSample? Before,
    TeachingStateSample? After, string Status, string? Prototype = null);
internal sealed record DemonstrationLayout(string VideoSha256, int ClientWidth, int ClientHeight, string? UiScale,
    string? ClientBuildSha256 = null);

/// <summary>Converts human input observations to review material. It never creates dispatch receipts.</summary>
internal static class TeachingDemonstrationDrafts
{
    internal const string Shortcut = "--teaching-draft-inputs";
    private sealed record InputLog(int Version, string Kind, double VideoCaptureOriginMs, double CaptureEndMs,
        string VideoFile, bool VideoVerified, string VideoSha256, int TargetProcessId, long TargetProcessStartUtcTicks,
        string TargetProcessName, bool Truncated, GameplayInputEvent[] Events);

    internal static void Run(string[] args)
    {
        if (args.Length is not (4 or 5)) throw new ArgumentException($"Use {Shortcut} <teaching-session.json> <chunk> <new-folder> [recorded-layout.json].");
        Export(Path.GetFullPath(args[1]), args[2], Path.GetFullPath(args[3]), args.Length == 5 ? args[4] : null);
    }

    internal static void Export(string sessionPath, string chunkName, string output, string? layoutPath = null)
    {
        if (Directory.Exists(output) || File.Exists(output)) throw new IOException("Choose a new demonstration review folder.");
        var sessionHash = GameExperiments.Digest(sessionPath);
        var session = LongTeachingSession.Read(sessionPath);
        var chunk = session.Chunks.SingleOrDefault(candidate => candidate.Directory == chunkName);
        if (!sessionHash.Equals(GameExperiments.Digest(sessionPath), StringComparison.OrdinalIgnoreCase) ||
            !SceneId(session.Game) || session.Status is not ("complete" or "stopped") || chunk is not { Status: "complete", VideoOriginMs: { } origin } ||
            session.Target is not { } target)
            throw new InvalidDataException("Select a completed chunk from a finished teaching session with a recorded target.");
        var folder = Path.Combine(Path.GetDirectoryName(sessionPath)!, chunk.Directory);
        var inputBytes = GameExperiments.BoundedBytes(Path.Combine(folder, "input-events.json"), 32 * 1024 * 1024);
        var log = JsonSerializer.Deserialize<InputLog>(inputBytes) ?? throw new InvalidDataException("Missing teaching input log.");
        var duration = log.CaptureEndMs - origin;
        var offset = origin - session.ClockOriginMs;
        if (log.Version != 1 || log.Kind != "observed-game-input" || !log.VideoVerified || log.Truncated || log.VideoFile != "capture.mp4" ||
            log.TargetProcessId != target.ProcessId || log.TargetProcessStartUtcTicks != target.StartedUtcTicks ||
            log.TargetProcessName != target.ProcessName || log.VideoCaptureOriginMs != origin || offset < chunk.StartMs ||
            !double.IsFinite(duration) || duration <= 0 || offset + duration > chunk.EndMs ||
            log.Events is null || log.Events.Length > GameplayInputTimeline.MaximumEvents)
            throw new InvalidDataException("The recorded video, input clock and exact session target must agree.");
        var videoPath = Path.Combine(folder, log.VideoFile);
        var videoHash = GameExperiments.Digest(videoPath);
        if (!videoHash.Equals(log.VideoSha256, StringComparison.OrdinalIgnoreCase))
            throw new InvalidDataException("The video hash no longer matches the input log.");
        DemonstrationLayout? layout = null;
        string? layoutHash = null;
        if (layoutPath is not null)
        {
            var layoutBytes = GameExperiments.BoundedBytes(layoutPath, 8192);
            layout = JsonSerializer.Deserialize<DemonstrationLayout>(layoutBytes, JobDeckRules.Json);
            if (layout is null || !videoHash.Equals(layout.VideoSha256, StringComparison.OrdinalIgnoreCase) ||
                !ModuleRecognition.ValidGeometry(new(layout.ClientWidth, layout.ClientHeight)) || layout.UiScale is { Length: > 64 } ||
                layout.ClientBuildSha256 is { } buildHash && (buildHash.Length != 64 || !buildHash.All(char.IsAsciiHexDigit)))
                throw new InvalidDataException("The layout declaration must name this recorded video hash and valid client dimensions.");
            layoutHash = RoutineReplay.Digest(layoutBytes);
        }
        var timingPath = Path.Combine(folder, "source-timestamps.json");
        object? captureGeometry = null;
        if (File.Exists(timingPath))
        {
            var timingBytes = GameExperiments.BoundedBytes(timingPath, 32 * 1024 * 1024);
            using var timing = JsonDocument.Parse(timingBytes);
            var evidence = timing.RootElement;
            if (evidence.GetProperty("captured")[0].GetDouble() != origin)
                throw new InvalidDataException("The capture timestamps do not match the input clock.");
            captureGeometry = new { width = evidence.GetProperty("width").GetInt32(), height = evidence.GetProperty("height").GetInt32(),
                encodedWidth = evidence.GetProperty("encoded_width").GetInt32(), encodedHeight = evidence.GetProperty("encoded_height").GetInt32(),
                sha256 = RoutineReplay.Digest(timingBytes) };
        }

        TeachingStateSample[] samples = [];
        if (TeachingReviewCli.TrackPath(sessionPath, session) is { } track)
        {
            var hash = GameExperiments.Digest(track);
            if (!Path.GetFileName(track).Equals($"state-{hash}.jsonl", StringComparison.OrdinalIgnoreCase))
                throw new InvalidDataException("The saved teaching state track changed.");
            samples = TeachingStateTrack.Read(track, session);
            if (!hash.Equals(GameExperiments.Digest(track), StringComparison.OrdinalIgnoreCase))
                throw new InvalidDataException("The teaching state track changed while reading.");
        }
        var gestures = Extract(log.Events, duration);
        var drafts = new List<DemonstrationDraft>(gestures.Length);
        Directory.CreateDirectory(output);
        var routines = JobDeckRoutines.Create().ToDictionary(routine => routine.Info.Id, StringComparer.Ordinal);
        var prototypeCount = 0;
        foreach (var gesture in gestures)
        {
            var draft = Associate(gesture, log.Events, samples, offset, duration);
            if (draft.Status == "observed-transition" && prototypeCount < 64)
            {
                draft = draft with { Prototype = WritePrototype(draft, session.Game, offset, output, routines) };
                prototypeCount++;
            }
            drafts.Add(draft);
        }
        PointF? Normalize(Point? point) => layout is not null && point is { } pixel &&
            pixel.X < layout.ClientWidth && pixel.Y < layout.ClientHeight
            ? new((float)pixel.X / layout.ClientWidth, (float)pixel.Y / layout.ClientHeight) : null;
        object? Reference(TeachingStateSample? sample) => sample is null ? null :
            new { sample.TimeMs, sample.Source, sample.Context, sample.Scene };
        var offsetTicks = (long)Math.Round(offset * TimeSpan.TicksPerMillisecond);
        var startedUtc = session.UtcOriginTicks > 0 && session.UtcOriginTicks <= DateTime.MaxValue.Ticks - offsetTicks
            ? new DateTime(session.UtcOriginTicks + offsetTicks, DateTimeKind.Utc) : (DateTime?)null;
        GameExperiments.WriteNew(Path.Combine(output, "demonstration-drafts.json"), new
        {
            schemaVersion = 1, session.Id, session.Game, chunk = chunkName, videoPath, videoHash,
            sessionHash, inputHash = RoutineReplay.Digest(inputBytes), stateTrack = session.StateTrack,
            clock = "video-capture-qpc", sessionUtcOriginTicks = session.UtcOriginTicks > 0 ? (long?)session.UtcOriginTicks : null,
            chunkOriginMs = offset, startedUtc, captureGeometry, clientLayout = layout, uiScale = layout?.UiScale,
            clientBuildSha256 = layout?.ClientBuildSha256,
            clientLayoutSource = layout is null ? null : "video-bound-recording-declaration", clientLayoutSha256 = layoutHash,
            qualification = "human-demonstration-review", inputsSent = 0, prototypeCount,
            drafts = drafts.Select(draft => new { draft.Gesture, before = Reference(draft.Before), after = Reference(draft.After), draft.Status, draft.Prototype,
                normalizedStart = Normalize(draft.Gesture.Start), normalizedEnd = Normalize(draft.Gesture.End) }).ToArray()
        });
    }

    internal static DemonstratedGesture[] Extract(IReadOnlyList<GameplayInputEvent> events, double duration)
    {
        var result = new List<DemonstratedGesture>();
        var held = new HashSet<(string Kind, string Control)>();
        var focused = false;
        var focusStart = 0d;
        var pressIndex = -1;
        var moved = false;
        var lastTime = 0d;
        for (var index = 0; index < events.Count; index++)
        {
            var item = events[index];
            if (!double.IsFinite(item.TimeMs) || item.TimeMs < lastTime || item.TimeMs > duration + 2)
                throw new InvalidDataException("Input events must be ordered and within the video interval.");
            lastTime = item.TimeMs;
            if (item.Type is "focus_gained" or "focus_lost")
            {
                focused = item.Type == "focus_gained";
                focusStart = item.TimeMs;
                held.Clear();
                pressIndex = -1;
                continue;
            }
            if (!focused || item.Injected) { pressIndex = -1; continue; }
            if (item.Type == "mouse_move" && pressIndex >= 0 && events[pressIndex].Type == "mouse_down")
                moved |= Moved(events[pressIndex], item);
            if (item.Type is not ("key_down" or "key_up" or "mouse_down" or "mouse_up") ||
                item.Control is not { Length: > 0 and <= 32 } control || !control.All(char.IsAsciiLetterOrDigit)) continue;
            var kind = item.Type.StartsWith("key", StringComparison.Ordinal) ? "key" : "mouse";
            var identity = (kind, control);
            if (item.Type.EndsWith("down", StringComparison.Ordinal))
            {
                if (!held.Add(identity)) continue;
                pressIndex = held.Count == 1 ? index : -1;
                moved = false;
            }
            else if (held.Remove(identity) && pressIndex >= 0)
            {
                var press = events[pressIndex];
                var start = Position(press);
                var end = Position(item);
                if (item.TimeMs <= duration && (kind == "key" || start.HasValue && end.HasValue))
                {
                    if (result.Count == 4096) throw new InvalidDataException("Review at most 4096 isolated gestures per chunk.");
                    var gesture = kind == "key" ? "key" : moved || Moved(press, item) ? "mouse-drag" : "mouse-click";
                    result.Add(new(gesture, control, press.TimeMs, item.TimeMs, pressIndex, index, start, end, focusStart));
                }
                pressIndex = -1;
            }
        }
        return result.ToArray();
    }

    internal static DemonstrationDraft Associate(DemonstratedGesture gesture, IReadOnlyList<GameplayInputEvent> events,
        IReadOnlyList<TeachingStateSample> samples, double offset, double duration)
    {
        var earliest = gesture.PressMs + offset;
        var before = earliest > 0 ? TeachingStateTrack.At(samples, Math.BitDecrement(earliest)) : null;
        if (before is not { Status: "observed", Sample: { Scene: { } scene } observed } || !SceneId(scene) ||
            observed.TimeMs < offset + gesture.FocusStartMs)
            return new(gesture, null, null, "needs-before-state");
        var limit = offset + Math.Min(duration, gesture.ReleaseMs + TeachingStateTrack.FreshnessMs);
        for (var index = gesture.ReleaseIndex + 1; index < events.Count && offset + events[index].TimeMs <= limit; index++)
            if (events[index].Type is "focus_lost" or "key_down" or "mouse_down" or "mouse_wheel")
            { limit = Math.BitDecrement(offset + events[index].TimeMs); break; }
        var low = 0;
        var high = samples.Count;
        while (low < high)
        {
            var middle = low + (high - low) / 2;
            if (samples[middle].TimeMs <= observed.TimeMs) low = middle + 1;
            else high = middle;
        }
        for (var index = low; index < samples.Count; index++)
        {
            var sample = samples[index];
            if (sample.TimeMs > limit || sample.Context != observed.Context || sample.Status != "observed") break;
            if (sample.TimeMs > offset + gesture.ReleaseMs && sample.Scene is { } outcome && outcome != scene && SceneId(outcome))
                return new(gesture, observed, sample, "observed-transition");
        }
        return new(gesture, observed, null, "needs-outcome-state");
    }

    private static string WritePrototype(DemonstrationDraft draft, string game, double offset, string output,
        IReadOnlyDictionary<string, JobRoutine> routines)
    {
        var gesture = draft.Gesture;
        var id = "demonstration-" + gesture.PressIndex;
        var title = $"Observed {gesture.Control} {gesture.Kind}";
        var activity = new TeachingActivity(id, title, Math.Max(offset, draft.Before!.TimeMs), draft.After!.TimeMs,
            draft.Before.Scene!, "demonstration.unbound-input", draft.After.Scene!,
            $"Human demonstration from {offset + gesture.PressMs:0.###} to {offset + gesture.ReleaseMs:0.###} ms. Review the intended action and provide replay evidence.");
        var graphFile = Path.Combine(output, id + ".routine.json");
        using (var graph = new FileStream(graphFile, FileMode.CreateNew, FileAccess.Write, FileShare.None))
            JsonSerializer.Serialize(graph, LongTeachingSession.Compile(activity, game), RoutineGraphs.Json);
        var prototype = CardPrototype.Create("review.routine", game, title, routines);
        prototype.Card.Settings!["graphFile"] = graphFile;
        var file = id + ".prototype.json";
        CardPrototype.Save(Path.Combine(output, file), prototype, routines);
        return file;
    }

    private static Point? Position(GameplayInputEvent input) => input is { X: >= 0, Y: >= 0 } ? new Point(input.X.Value, input.Y.Value) : null;
    private static bool Moved(GameplayInputEvent from, GameplayInputEvent to) => Position(from) is { } start && Position(to) is { } end &&
        (Math.Abs((long)start.X - end.X) > 4 || Math.Abs((long)start.Y - end.Y) > 4);
    private static bool SceneId(string value) => value is { Length: > 0 and <= 128 } && !value.Equals("unknown", StringComparison.OrdinalIgnoreCase) &&
        !value.Equals("loading", StringComparison.OrdinalIgnoreCase) &&
        value.All(c => char.IsAsciiLetterOrDigit(c) || c is '-' or '_' or '.');
}
