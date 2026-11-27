namespace ProjectMaelstrom.Vision;

internal sealed record EntityTracklet(
    string TrackId,
    string Label,
    RectangleF NormalizedBounds,
    PointF NormalizedCenter,
    PointF VelocityPerSecond,
    double Confidence,
    long LastSeenUtcTicks,
    int HitCount)
{
    /// <summary>
    /// Predicts normalized center position <paramref name="horizonMs"/> milliseconds ahead
    /// using the tracklet's smoothed velocity vector, clamped to <c>[0, 1]</c>.
    /// </summary>
    internal PointF PredictCenter(double horizonMs)
    {
        double dtSec = Math.Clamp(horizonMs, 0.0, 2000.0) / 1000.0;
        float x = Math.Clamp((float)(NormalizedCenter.X + VelocityPerSecond.X * dtSec), 0f, 1f);
        float y = Math.Clamp((float)(NormalizedCenter.Y + VelocityPerSecond.Y * dtSec), 0f, 1f);
        return new PointF(x, y);
    }
}

/// <summary>
/// Lightweight IOU + velocity tracklet registry for tracking moving enemies, NPCs,
/// sigils, and orbs across frames and predicting short-horizon positions.
/// </summary>
internal sealed class EntityTrackletRegistry
{
    private readonly Dictionary<string, EntityTracklet> _tracks = new(StringComparer.Ordinal);
    private readonly object _gate = new();
    private long _nextId;

    internal IReadOnlyList<EntityTracklet> ActiveTracks
    {
        get { lock (_gate) return _tracks.Values.ToList(); }
    }

    internal EntityTracklet Update(string label, RectangleF normalizedBounds, double confidence, long observedUtcTicks)
    {
        ArgumentException.ThrowIfNullOrWhiteSpace(label);
        var center = new PointF(normalizedBounds.X + normalizedBounds.Width / 2f, normalizedBounds.Y + normalizedBounds.Height / 2f);

        lock (_gate)
        {
            EntityTracklet? best = null;
            double bestScore = 0;
            foreach (var existing in _tracks.Values)
            {
                if (!string.Equals(existing.Label, label, StringComparison.OrdinalIgnoreCase)) continue;
                double iou = ComputeIoU(existing.NormalizedBounds, normalizedBounds);
                double dx = existing.NormalizedCenter.X - center.X;
                double dy = existing.NormalizedCenter.Y - center.Y;
                double dist = Math.Sqrt(dx * dx + dy * dy);
                double score = iou > 0 ? iou + 1.0 : (dist < 0.15 ? 0.15 - dist : 0);
                if (score > bestScore)
                {
                    bestScore = score;
                    best = existing;
                }
            }

            if (best is null)
            {
                string id = $"{label.ToLowerInvariant()}-{++_nextId}";
                var created = new EntityTracklet(id, label, normalizedBounds, center, PointF.Empty, confidence, observedUtcTicks, 1);
                _tracks[id] = created;
                return created;
            }

            double dtSec = Math.Max(1e-3, (observedUtcTicks - best.LastSeenUtcTicks) / (double)TimeSpan.TicksPerSecond);
            float vx = (float)((center.X - best.NormalizedCenter.X) / dtSec);
            float vy = (float)((center.Y - best.NormalizedCenter.Y) / dtSec);
            // Exponential smoothing (alpha = 0.5) to damp frame-to-frame jitter.
            var smoothV = best.HitCount == 1
                ? new PointF(vx, vy)
                : new PointF(0.5f * best.VelocityPerSecond.X + 0.5f * vx, 0.5f * best.VelocityPerSecond.Y + 0.5f * vy);

            var updated = best with
            {
                NormalizedBounds = normalizedBounds,
                NormalizedCenter = center,
                VelocityPerSecond = smoothV,
                Confidence = confidence,
                LastSeenUtcTicks = observedUtcTicks,
                HitCount = best.HitCount + 1
            };
            _tracks[best.TrackId] = updated;
            return updated;
        }
    }

    internal int PruneStale(long nowUtcTicks, int maxAgeMs = 1500)
    {
        long maxTicks = TimeSpan.FromMilliseconds(maxAgeMs).Ticks;
        lock (_gate)
        {
            var stale = _tracks.Values.Where(t => nowUtcTicks - t.LastSeenUtcTicks > maxTicks).Select(t => t.TrackId).ToList();
            foreach (var id in stale) _tracks.Remove(id);
            return stale.Count;
        }
    }

    private static double ComputeIoU(RectangleF a, RectangleF b)
    {
        var inter = RectangleF.Intersect(a, b);
        if (inter.Width <= 0 || inter.Height <= 0) return 0;
        double interArea = inter.Width * inter.Height;
        double unionArea = a.Width * a.Height + b.Width * b.Height - interArea;
        return unionArea > 0 ? interArea / unionArea : 0;
    }
}
