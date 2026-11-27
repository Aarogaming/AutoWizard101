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
internal sealed class ContextAnchorRegistry : IDisposable
{
    private readonly ConcurrentDictionary<(string Context, string Label), ContextAnchor> _anchors = new();
    private readonly ConcurrentDictionary<(string Context, string Label), Bitmap> _distilledTemplates = new();

    internal int Count => _anchors.Count;

    internal IReadOnlyList<ContextAnchor> Snapshot() => _anchors.Values.ToList();

    internal void RestoreAnchor(ContextAnchor anchor, Bitmap? template = null)
    {
        ArgumentNullException.ThrowIfNull(anchor);
        var key = (anchor.Context, anchor.Label);
        _anchors[key] = anchor;
        if (template is not null)
        {
            if (_distilledTemplates.TryGetValue(key, out var old)) old.Dispose();
            _distilledTemplates[key] = new Bitmap(template);
        }
    }

    internal bool TryGet(string context, string label, out ContextAnchor? anchor) =>
        _anchors.TryGetValue((context, label), out anchor);

    internal bool TryGetDistilledTemplate(string context, string label, out Bitmap? template) =>
        _distilledTemplates.TryGetValue((context, label), out template);

    /// <summary>
    /// Crops a small template patch around a Tier 3 VLM-located normalized point and registers
    /// it in the cache so subsequent frames resolve via fast Tier 2 template matching.
    /// </summary>
    internal ContextAnchor? DistillPatchFromPoint(
        string context,
        string label,
        Bitmap frame,
        PointF normalizedCenter,
        long transitionEpoch,
        double confidence = 0.70,
        Size? patchSize = null)
    {
        ArgumentException.ThrowIfNullOrWhiteSpace(context);
        ArgumentException.ThrowIfNullOrWhiteSpace(label);
        ArgumentNullException.ThrowIfNull(frame);

        var size = patchSize ?? new Size(Math.Clamp(frame.Width / 16, 16, 64), Math.Clamp(frame.Height / 16, 12, 48));
        int cx = (int)Math.Round(Math.Clamp(normalizedCenter.X, 0f, 1f) * frame.Width);
        int cy = (int)Math.Round(Math.Clamp(normalizedCenter.Y, 0f, 1f) * frame.Height);
        var rect = Rectangle.Intersect(
            new Rectangle(cx - size.Width / 2, cy - size.Height / 2, size.Width, size.Height),
            new Rectangle(0, 0, frame.Width, frame.Height));
        if (rect.Width < 8 || rect.Height < 8) return null;

        var patch = frame.Clone(rect, System.Drawing.Imaging.PixelFormat.Format32bppArgb);
        var key = (context, label);
        if (_distilledTemplates.TryGetValue(key, out var old)) old.Dispose();
        _distilledTemplates[key] = patch;

        var norm = new RectangleF(
            rect.X / (float)frame.Width,
            rect.Y / (float)frame.Height,
            rect.Width / (float)frame.Width,
            rect.Height / (float)frame.Height);
        var anchor = new ContextAnchor(
            Context: context,
            Label: label,
            PixelBounds: rect,
            NormalizedBounds: norm,
            NormalizedCenter: normalizedCenter,
            Scale: 1.0,
            Confidence: confidence,
            FrameSize: frame.Size,
            TransitionEpoch: transitionEpoch,
            UpdatedUtcTicks: DateTime.UtcNow.Ticks);
        _anchors[key] = anchor;
        return anchor;
    }

    public void Dispose()
    {
        foreach (var bmp in _distilledTemplates.Values) bmp.Dispose();
        _distilledTemplates.Clear();
        _anchors.Clear();
    }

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
