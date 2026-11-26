using System.Text.Json;

namespace ProjectMaelstrom.Utilities;

internal sealed record W101FindProgress(int Current, int Total);
internal sealed record W101FindTrackingState(W101FindMatch? Target, W101FindProgress? Progress, int ConfirmedPickups);

/// <summary>Advisory state derived from fresh, successive captured tracker frames.</summary>
internal sealed class W101FindTracking(object? captureSource = null)
{
    private const string CompletionPrefix = "Goal Complete:";
    private static readonly long EvidenceLifetime = TimeSpan.FromSeconds(4).Ticks;
    private readonly HashSet<W101FindArea> _complete = new();
    private W101FindMatch? _pending;
    private W101FindProgress? _pendingProgress;
    private long _pendingAt;
    private long _lastFrame;
    private long _confirmedAt;
    private long _progressConfirmedAt;
    private W101FindTrackingState _state = new(null, null, 0);

    internal W101FindTracking ForCaptureSource(object? source) =>
        ReferenceEquals(source, captureSource) ? this : new(source);

    internal bool HasEvidence => _state.Target is not null || _pending is not null || _complete.Count != 0;

    internal W101FindTracking ObserveCharacterSelection(long frameAt, long now) =>
        IsFresh(frameAt, now) ? new W101FindTracking(captureSource) { _lastFrame = frameAt } : this;

    private bool IsFresh(long frameAt, long now) =>
        frameAt > _lastFrame && frameAt <= now && now - frameAt <= TimeSpan.FromSeconds(3).Ticks;

    internal W101FindTrackingState Current(long now)
    {
        if (now < _confirmedAt || now - _confirmedAt > EvidenceLifetime)
            return _state with { Target = null, Progress = null };
        return now >= _progressConfirmedAt && now - _progressConfirmedAt <= EvidenceLifetime
            ? _state : _state with { Progress = null };
    }

    internal W101FindTrackingState Observe(W101FindPointer catalog, IEnumerable<string> lines, long frameAt, long now)
    {
        if (!IsFresh(frameAt, now)) return Current(now);
        _lastFrame = frameAt;
        var rows = lines.Where(line => !string.IsNullOrWhiteSpace(line) && line.Length <= W101QuestIntent.MaximumObjectiveLength).ToArray();
        var active = Current(now).Target;
        foreach (var row in rows.Select(line => string.Join(' ', line.Split((char[]?)null, StringSplitOptions.RemoveEmptyEntries)))
            .Where(line => line.StartsWith(CompletionPrefix, StringComparison.OrdinalIgnoreCase)))
        {
            var complete = catalog.FromShownText([row[CompletionPrefix.Length..]]);
            if (active?.Area is { } activeArea && complete == active && _complete.Add(activeArea))
            {
                _state = new(null, null, _state.ConfirmedPickups + 1);
                _pending = null;
                _pendingProgress = null;
            }
        }
        var objectives = catalog.ReadHudObjectives(rows).ToArray();
        var matches = objectives.Select(row => row.Match).Distinct().Take(2).ToArray();
        var progressTarget = matches.Length == 1 ? matches[0] : active;
        // Include room for an unnumbered row alongside two different counters.
        var progress = objectives.Where(row => row.Match == progressTarget)
            .Select(row => row.Progress).Distinct().Take(3).ToArray();
        bool conflictingCounts = progress.Count(reading => reading is not null) > 1;
        if (matches is not [{ Area: { } area } match] || _complete.Contains(area))
        {
            // A mixed-area frame cannot change the pin. Conflicting counts for
            // that pin still invalidate its pickup baseline.
            if (conflictingCounts && progressTarget == _state.Target)
                _state = _state with { Progress = null };
            _pending = null;
            _pendingProgress = null;
            return Current(now);
        }
        // Wizard101 rotates objectives from the same hunt in place. Keep the
        // admitted area until its explicit completion, even as other rows cycle.
        if (Current(now).Target is { } pinned && pinned.Quest == match.Quest && pinned.Area != match.Area)
        {
            _confirmedAt = frameAt;
            _pending = null;
            _pendingProgress = null;
            return Current(now);
        }
        var nextCount = progress.Length == 1 ? progress[0] : null;
        var countReading = _pending == match && _pendingProgress == nextCount &&
            frameAt - _pendingAt <= TimeSpan.FromSeconds(3).Ticks ? nextCount : null;
        var fresh = Current(now);
        if (fresh.Target == match || _pending == match && frameAt - _pendingAt <= TimeSpan.FromSeconds(3).Ticks)
        {
            _confirmedAt = frameAt;
            // Readable or rotating objective text can sustain a pin. Only a
            // repeated actual counter reading refreshes progress evidence.
            if (countReading is not null) _progressConfirmedAt = frameAt;
            if (countReading is { } count && count.Current == count.Total)
            {
                _complete.Add(area);
                // A counter can already be complete when Observe starts. Retire
                // that target, but count a pickup only after a fresh increase.
                bool observedIncrease = fresh.Target == match && fresh.Progress is { } prior &&
                    prior.Total == count.Total && prior.Current < count.Current;
                _state = new(null, count, _state.ConfirmedPickups + (observedIncrease ? 1 : 0));
            }
            else
            {
                var retainedProgress = fresh.Target == match && !conflictingCounts ? fresh.Progress : null;
                _state = new(match, countReading ?? retainedProgress, _state.ConfirmedPickups);
            }
        }
        _pending = match;
        _pendingProgress = nextCount;
        _pendingAt = frameAt;
        return Current(now);
    }
}

internal sealed record W101FindFrame(Bitmap Image, long CapturedUtcTicks, object Source) : IDisposable
{
    internal static W101FindFrame? CopyPreview(Bitmap? image, object source, object currentSource, long receivedUtcTicks,
        long afterUtcTicks, long nowUtcTicks) => image is not null && ReferenceEquals(source, currentSource) &&
        receivedUtcTicks > 0 && receivedUtcTicks > afterUtcTicks && receivedUtcTicks <= nowUtcTicks &&
        nowUtcTicks - receivedUtcTicks <= TimeSpan.FromSeconds(3).Ticks
            ? new(new Bitmap(image), receivedUtcTicks, source) : null;

    public void Dispose() => Image.Dispose();
}

/// <summary>Optional local source written by a position observer. The pointer never
/// starts a reader or grants access to the game. Headings use PathObservation's XY frame.</summary>
internal sealed record W101FindPose(int SchemaVersion, long WindowHandle, int ProcessId, long ProcessStartedUtcTicks,
    long ObservedUtcTicks, string Zone, bool? Loading, double X, double Y, double Z, double HeadingRadians)
{
    private static readonly JsonSerializerOptions Json = new()
    {
        PropertyNamingPolicy = JsonNamingPolicy.CamelCase,
        RespectRequiredConstructorParameters = true,
        RespectNullableAnnotations = true
    };

    internal static W101FindPose? Read(string path)
    {
        try { return JsonSerializer.Deserialize<W101FindPose>(GameExperiments.BoundedBytes(path, 4096), Json); }
        catch (Exception ex) when (ex is IOException or UnauthorizedAccessException or JsonException or InvalidDataException) { return null; }
    }

    internal W101FindBearing? BearingTo(GameWindow owner, W101FindArea area, long now)
    {
        if (SchemaVersion != 1 || WindowHandle == 0 || WindowHandle != owner.Handle.ToInt64() ||
            ProcessId != owner.ProcessId || ProcessStartedUtcTicks != owner.StartedUtcTicks ||
            ObservedUtcTicks <= 0 || ObservedUtcTicks > now || now - ObservedUtcTicks > TimeSpan.FromMilliseconds(750).Ticks ||
            Loading != false || Zone != area.Zone || !double.IsFinite(HeadingRadians) ||
            Math.Abs(HeadingRadians) > Math.PI || !Coordinate(X) || !Coordinate(Y) || !Coordinate(Z) ||
            Math.Abs(area.Position[2] - Z) > 80) return null;
        double dx = area.Position[0] - X, dy = area.Position[1] - Y;
        double distance = Math.Sqrt(dx * dx + dy * dy);
        if (distance <= 12) return new(distance, null);
        var difference = Math.Atan2(dy, dx) - HeadingRadians;
        // Screen-space rotation is clockwise, opposite canonical world heading.
        return new(distance, -Math.Atan2(Math.Sin(difference), Math.Cos(difference)));
    }

    private static bool Coordinate(double value) => double.IsFinite(value) && Math.Abs(value) < 1_000_000;
}

internal sealed record W101FindBearing(double Distance, double? ClockwiseRadians);
