namespace ProjectMaelstrom.Utilities;

/// <summary>Per-frame latency of a live play loop, from one timeline (FrameTimeline milliseconds):
/// the frame's capture time, when reading it finished, when the decision finished, and when the input was
/// handed back as sent. Reports the median, 95th percentile and worst case of each stage, so every later
/// optimisation can be judged by measurement instead of guesswork. Bounded: the first 20,000 frames keep
/// their samples; later frames are only counted.</summary>
internal sealed class LoopTiming
{
    private const int MaximumSamples = 20000;
    private readonly List<double> _read = [];
    private readonly List<double> _decide = [];
    private readonly List<double> _dispatch = [];
    private readonly List<double> _total = [];

    internal int Frames { get; private set; }
    internal int Inputs { get; private set; }

    /// <summary>One frame. <paramref name="dispatchedMs"/> is null when the loop sent no input for it.</summary>
    internal void Record(double capturedMs, double readMs, double decidedMs, double? dispatchedMs = null)
    {
        if (!double.IsFinite(capturedMs) || readMs < capturedMs || decidedMs < readMs) return;
        Frames++;
        if (dispatchedMs is { } sent && double.IsFinite(sent) && sent >= decidedMs) Inputs++;
        if (_read.Count >= MaximumSamples) return;
        _read.Add(readMs - capturedMs);
        _decide.Add(decidedMs - readMs);
        if (dispatchedMs is { } done && double.IsFinite(done) && done >= decidedMs)
        {
            _dispatch.Add(done - decidedMs);
            _total.Add(done - capturedMs);
        }
    }

    /// <summary>Report shape: frames, inputs and per-stage { n, p50, p95, max } in milliseconds.</summary>
    internal object Summary() => new
    {
        frames = Frames,
        inputs = Inputs,
        captureToReadMs = Stats(_read),
        decideMs = Stats(_decide),
        dispatchMs = Stats(_dispatch),
        captureToInputMs = Stats(_total),
    };

    internal static LoopStageStats? Stats(IReadOnlyCollection<double> values)
    {
        if (values.Count == 0) return null;
        var sorted = values.Order().ToArray();
        double At(double q) => sorted[(int)Math.Round(q * (sorted.Length - 1))];
        return new(sorted.Length, Math.Round(At(0.5), 1), Math.Round(At(0.95), 1), Math.Round(sorted[^1], 1));
    }
}

internal sealed record LoopStageStats(int N, double P50, double P95, double Max);
