using System.Collections.Concurrent;

namespace ProjectMaelstrom.Utilities;

/// <summary>
/// Live, context-relative UI anchor discovered by <see cref="TemplateButtonFinder"/>.
/// Automatically tracks the frame size and <c>TransitionEpoch</c> under which it was verified.
/// </summary>
internal sealed record ContextAnchor(
    string Context,
    string Label,
    Rectangle PixelBounds,
    RectangleF NormalizedBounds,
    PointF NormalizedCenter,
    double Scale,
    double Confidence,
    Size FrameSize,
    long TransitionEpoch,
    long UpdatedUtcTicks);

/// <summary>
/// Shared registry mapping <c>(Context, Label)</c> pairs to live screen-relative anchors.
/// Fast-paths cache hits when <see cref="Size"/> and <c>TransitionEpoch</c> still match, and
/// automatically re-acquires via <see cref="TemplateButtonFinder"/> when resolution, scale, or
/// screen context changes.
/// </summary>
internal sealed class ContextAnchorRegistry
{
    private readonly ConcurrentDictionary<(string Context, string Label), ContextAnchor> _anchors = new();

    internal int Count => _anchors.Count;

    internal bool TryGet(string context, string label, out ContextAnchor? anchor) =>
        _anchors.TryGetValue((context, label), out anchor);

    /// <summary>
    /// Invalidates all cached anchors when the window resolution changes.
    /// </summary>
    internal int InvalidateFrameSize(Size newSize)
    {
        int removed = 0;
        foreach (var kvp in _anchors)
        {
            if (kvp.Value.FrameSize != newSize && _anchors.TryRemove(kvp.Key, out _))
                removed++;
        }
        return removed;
    }

    /// <summary>
    /// Invalidates all cached anchors belonging to an older <c>TransitionEpoch</c>.
    /// </summary>
    internal int InvalidateEpoch(long currentEpoch)
    {
        int removed = 0;
        foreach (var kvp in _anchors)
        {
            if (kvp.Value.TransitionEpoch != currentEpoch && _anchors.TryRemove(kvp.Key, out _))
                removed++;
        }
        return removed;
    }

    /// <summary>
    /// Resolves a valid anchor for <paramref name="context"/> + <paramref name="label"/> from cache
    /// when <paramref name="frame"/> size and <paramref name="transitionEpoch"/> match, or re-acquires
    /// it via <see cref="TemplateButtonFinder"/> (using the prior normalized bounds as an expanded hint).
    /// </summary>
    internal ContextAnchor? ResolveOrFind(
        string context,
        string label,
        Bitmap frame,
        Bitmap template,
        long transitionEpoch,
        double minConfidence = 0.80)
    {
        ArgumentException.ThrowIfNullOrWhiteSpace(context);
        ArgumentException.ThrowIfNullOrWhiteSpace(label);
        ArgumentNullException.ThrowIfNull(frame);
        ArgumentNullException.ThrowIfNull(template);

        var key = (context, label);
        if (_anchors.TryGetValue(key, out var cached) &&
            cached.FrameSize == frame.Size &&
            cached.TransitionEpoch == transitionEpoch)
        {
            return cached;
        }

        Rectangle? hint = null;
        if (cached is not null)
        {
            // Project previous normalized bounds into the current frame size with a generous +/- 50% margin.
            int hx = (int)Math.Floor((cached.NormalizedBounds.X - cached.NormalizedBounds.Width * 0.5f) * frame.Width);
            int hy = (int)Math.Floor((cached.NormalizedBounds.Y - cached.NormalizedBounds.Height * 0.5f) * frame.Height);
            int hw = (int)Math.Ceiling(cached.NormalizedBounds.Width * 2.0f * frame.Width);
            int hh = (int)Math.Ceiling(cached.NormalizedBounds.Height * 2.0f * frame.Height);
            hint = new Rectangle(hx, hy, hw, hh);
        }

        var match = TemplateButtonFinder.Find(frame, template, label, hintRegion: hint, minConfidence: minConfidence);
        if (match is null)
        {
            _anchors.TryRemove(key, out _);
            return null;
        }

        var fresh = new ContextAnchor(
            Context: context,
            Label: label,
            PixelBounds: match.PixelBounds,
            NormalizedBounds: match.NormalizedBounds,
            NormalizedCenter: match.NormalizedCenter,
            Scale: match.Scale,
            Confidence: match.Confidence,
            FrameSize: frame.Size,
            TransitionEpoch: transitionEpoch,
            UpdatedUtcTicks: DateTime.UtcNow.Ticks);
        _anchors[key] = fresh;
        return fresh;
    }
}
