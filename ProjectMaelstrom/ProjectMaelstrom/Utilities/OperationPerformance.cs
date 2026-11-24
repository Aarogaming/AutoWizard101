namespace ProjectMaelstrom.Utilities;

internal enum OperationTimingStage
{
    CaptureToPixels,
    RecognitionWork,
    InputRequestToPress,
    InputPressToRelease,
    InputReceiptToVerifiedOutcome
}

internal sealed record OperationTimingMeasurement(string Stage, long Observations, double MaximumMs,
    TimingDistribution Recent);

/// <summary>Optional timings for one scheduled operation. Only game-specific
/// verifiers record an outcome. Missing stages remain unavailable.</summary>
internal sealed class OperationPerformance
{
    internal const string ReportName = "operation-timing.json";
    internal const int MaximumSamplesPerStage = 2048;
    private static readonly AsyncLocal<OperationPerformance?> Current = new();
    private readonly Dictionary<OperationTimingStage, Samples> _stages = [];
    private bool _finished;

    internal IDisposable Enter()
    {
        var prior = Current.Value;
        Current.Value = this;
        return new Scope(prior);
    }

    internal static void Observe(OperationTimingStage stage, double startMs, double endMs)
    {
        if (Current.Value is not { } active || !double.IsFinite(startMs) || !double.IsFinite(endMs) ||
            startMs < 0 || endMs < startMs) return;
        lock (active._stages)
        {
            if (active._finished) return;
            if (!active._stages.TryGetValue(stage, out var samples)) active._stages.Add(stage, samples = new());
            samples.Add(endMs - startMs);
        }
    }

    internal string? Save(string directory, OperationState state)
    {
        OperationTimingMeasurement[] measurements;
        lock (_stages)
        {
            _finished = true;
            measurements = _stages.OrderBy(stage => stage.Key)
                .Select(stage => stage.Value.Summarize(stage.Key)).ToArray();
        }
        if (measurements.Length == 0) return null;
        var path = Path.Combine(directory, ReportName);
        try
        {
            GameExperiments.WriteAtomic(path, new { schemaVersion = 1, state = state.ToString(), measurements });
            return path;
        }
        catch (IOException) { return null; }
        catch (UnauthorizedAccessException) { return null; }
    }

    private sealed class Scope(OperationPerformance? previous) : IDisposable
    {
        public void Dispose() => Current.Value = previous;
    }

    private sealed class Samples
    {
        private readonly List<double> _recent = [];
        private long _count;
        private double _maximum;

        internal void Add(double elapsed)
        {
            if (_recent.Count < MaximumSamplesPerStage) _recent.Add(elapsed);
            else _recent[(int)(_count % MaximumSamplesPerStage)] = elapsed;
            _count++;
            _maximum = Math.Max(_maximum, elapsed);
        }

        internal OperationTimingMeasurement Summarize(OperationTimingStage stage) =>
            new(stage.ToString(), _count, _maximum, TimingDistribution.Create(_recent)!);
    }
}
