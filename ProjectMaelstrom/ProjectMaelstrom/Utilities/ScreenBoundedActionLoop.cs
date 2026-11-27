using System.Diagnostics;

namespace ProjectMaelstrom.Utilities;

/// <summary>
/// Outcome of a context-relative, screen-bounded execution loop.
/// </summary>
internal sealed record ScreenBoundedLoopResult(
    bool Satisfied,
    string Reason,
    int StepsExecuted,
    double ElapsedMs,
    long StartEpoch,
    long EndEpoch,
    ContextAnchor? AnchorUsed);

/// <summary>
/// Executes intent-driven actions whose target coordinates come from <see cref="ContextAnchorRegistry"/>
/// and whose termination is bounded by live screen predicates rather than fixed sleep/step counts.
/// </summary>
internal static class ScreenBoundedActionLoop
{
    /// <summary>
    /// Runs an action loop for (<paramref name="context"/>, <paramref name="label"/>) until
    /// <paramref name="untilSatisfied"/> returns <see langword="true"/>, the <c>TransitionEpoch</c>
    /// changes unexpectedly, loading begins, the anchor disappears, or <paramref name="maxBudgetMs"/> expires.
    /// </summary>
    internal static ScreenBoundedLoopResult Run(
        string context,
        string label,
        ContextAnchorRegistry registry,
        Func<Bitmap?> captureFrame,
        Bitmap template,
        Func<long> currentEpoch,
        Func<bool> isLoading,
        Func<ContextAnchor, int, bool> dispatchAtAnchor,
        Func<int, bool> untilSatisfied,
        int maxSteps = 5,
        int maxBudgetMs = 2000,
        double minConfidence = 0.80)
    {
        ArgumentException.ThrowIfNullOrWhiteSpace(context);
        ArgumentException.ThrowIfNullOrWhiteSpace(label);
        ArgumentNullException.ThrowIfNull(registry);
        ArgumentNullException.ThrowIfNull(captureFrame);
        ArgumentNullException.ThrowIfNull(template);
        ArgumentNullException.ThrowIfNull(currentEpoch);
        ArgumentNullException.ThrowIfNull(isLoading);
        ArgumentNullException.ThrowIfNull(dispatchAtAnchor);
        ArgumentNullException.ThrowIfNull(untilSatisfied);

        var sw = Stopwatch.StartNew();
        long startEpoch = currentEpoch();
        ContextAnchor? lastAnchor = null;
        int steps = 0;

        while (steps < maxSteps && sw.Elapsed.TotalMilliseconds < maxBudgetMs)
        {
            if (untilSatisfied(steps))
                return new(true, "screen-predicate-satisfied", steps, Math.Round(sw.Elapsed.TotalMilliseconds, 3), startEpoch, currentEpoch(), lastAnchor);

            if (isLoading())
                return new(false, "aborted-loading-entered", steps, Math.Round(sw.Elapsed.TotalMilliseconds, 3), startEpoch, currentEpoch(), lastAnchor);

            long epochNow = currentEpoch();
            if (epochNow != startEpoch)
                return new(false, "aborted-transition-epoch-changed", steps, Math.Round(sw.Elapsed.TotalMilliseconds, 3), startEpoch, epochNow, lastAnchor);

            using var frame = captureFrame();
            if (frame is null)
                return new(false, "aborted-no-frame", steps, Math.Round(sw.Elapsed.TotalMilliseconds, 3), startEpoch, currentEpoch(), lastAnchor);

            var anchor = registry.ResolveOrFind(context, label, frame, template, epochNow, minConfidence);
            if (anchor is null)
                return new(false, "aborted-anchor-not-on-screen", steps, Math.Round(sw.Elapsed.TotalMilliseconds, 3), startEpoch, currentEpoch(), lastAnchor);

            lastAnchor = anchor;
            steps++;
            if (!dispatchAtAnchor(anchor, steps))
                return new(false, "aborted-dispatch-rejected", steps, Math.Round(sw.Elapsed.TotalMilliseconds, 3), startEpoch, currentEpoch(), lastAnchor);

            if (untilSatisfied(steps))
                return new(true, "screen-predicate-satisfied", steps, Math.Round(sw.Elapsed.TotalMilliseconds, 3), startEpoch, currentEpoch(), lastAnchor);
        }

        return new(
            Satisfied: untilSatisfied(steps),
            Reason: untilSatisfied(steps) ? "screen-predicate-satisfied" : (steps >= maxSteps ? "max-steps-reached" : "budget-exhausted"),
            StepsExecuted: steps,
            ElapsedMs: Math.Round(sw.Elapsed.TotalMilliseconds, 3),
            StartEpoch: startEpoch,
            EndEpoch: currentEpoch(),
            AnchorUsed: lastAnchor);
    }
}
