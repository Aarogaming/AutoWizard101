using ProjectMaelstrom.Utilities;

namespace ProjectMaelstrom.Vision;

/// <summary>
/// Unified <c>MaelstromVision</c> facade grouping capture/anchor matching, ROI OCR,
/// post-transition grounding, and screen-bounded execution behind clean domain routes.
/// </summary>
internal sealed class MaelstromVisionEngine
{
    internal ContextAnchorRegistry Anchors { get; }
    internal IOcrBackend Ocr { get; }
    internal MaelstromVisionVlm Vlm { get; }

    internal MaelstromVisionEngine(ContextAnchorRegistry? anchors = null, IOcrBackend? ocr = null, MaelstromVisionVlm? vlm = null)
    {
        Anchors = anchors ?? new ContextAnchorRegistry();
        Ocr = ocr ?? new WindowsOcrBackend();
        Vlm = vlm ?? new MaelstromVisionVlm();
    }

    // ---- Route: Anchors (multi-scale ZNCC + context cache) ----

    internal ContextAnchor? ResolveAnchor(
        string context,
        string label,
        Bitmap frame,
        Bitmap template,
        long transitionEpoch,
        double minConfidence = 0.80) =>
        Anchors.ResolveOrFind(context, label, frame, template, transitionEpoch, minConfidence);

    internal int InvalidateOnResize(Size newSize) => Anchors.InvalidateFrameSize(newSize);
    internal int InvalidateOnEpoch(long currentEpoch) => Anchors.InvalidateEpoch(currentEpoch);

    // ---- Route: OCR (ROI-cropped text & labeled control lookup) ----

    internal Task<OcrReadResult> ReadNormalizedRegionAsync(
        Bitmap frame,
        RectangleF normalizedRoi,
        CancellationToken token = default)
    {
        ArgumentNullException.ThrowIfNull(frame);
        var px = new Rectangle(
            (int)Math.Floor(normalizedRoi.X * frame.Width),
            (int)Math.Floor(normalizedRoi.Y * frame.Height),
            Math.Max(1, (int)Math.Ceiling(normalizedRoi.Width * frame.Width)),
            Math.Max(1, (int)Math.Ceiling(normalizedRoi.Height * frame.Height)));
        return Ocr.RecognizeAsync(frame, px, token);
    }

    internal async Task<OcrWordBox?> FindControlByLabelAsync(
        Bitmap frame,
        string labelText,
        RectangleF? normalizedSearchRoi = null,
        CancellationToken token = default)
    {
        ArgumentNullException.ThrowIfNull(frame);
        ArgumentException.ThrowIfNullOrWhiteSpace(labelText);

        var result = normalizedSearchRoi is { } roi
            ? await ReadNormalizedRegionAsync(frame, roi, token).ConfigureAwait(false)
            : await Ocr.RecognizeAsync(frame, roi: null, token).ConfigureAwait(false);

        return result.Words.FirstOrDefault(w =>
            string.Equals(w.Text.Trim(), labelText.Trim(), StringComparison.OrdinalIgnoreCase) ||
            w.Text.Contains(labelText, StringComparison.OrdinalIgnoreCase));
    }

    // ---- Route: Grounding ("where am I" combining UI-tree + optional zone-banner OCR) ----

    internal async Task<GroundingProbeResult?> ProbeWhereAmIAsync(
        W101UiTreeResult? tree,
        Bitmap? frame = null,
        CancellationToken token = default)
    {
        var tags = new List<string>();
        string? location = null;
        string source = "maelstrom-vision";

        if (tree is not null)
        {
            if (tree.Loading == true) return null;
            foreach (var (state, val) in tree.States)
                if (val == true) tags.Add($"state:{state}");

            var intent = W101QuestIntent.Parse(tree.StableQuestContext?.ObjectiveText ?? tree.QuestContext?.ObjectiveText);
            location = !string.IsNullOrWhiteSpace(intent.Area)
                ? intent.Area
                : tree.StableInteractionTitle ?? tree.InteractionTitle;
        }

        if (string.IsNullOrWhiteSpace(location) && frame is not null && Ocr.IsAvailable)
        {
            // Top-center zone banner / header ROI
            var banner = await ReadNormalizedRegionAsync(frame, new RectangleF(0.15f, 0.0f, 0.70f, 0.25f), token).ConfigureAwait(false);
            if (!string.IsNullOrWhiteSpace(banner.Text))
            {
                location = banner.Text;
                tags.Add($"ocr:{banner.Text}");
                source = $"maelstrom-vision+{Ocr.Name}";
            }
        }

        if (string.IsNullOrWhiteSpace(location))
        {
            if (tree is null) return null;
            location = tree.States.GetValueOrDefault("nativeIdle") == true ? "idle-world" : "unknown";
        }
        else
        {
            tags.Add($"location:{location}");
        }

        long observedTicks = tree is not null
            ? (tree.StatesObservedUtcTicks > 0 ? tree.StatesObservedUtcTicks : tree.ObservedUtcTicks)
            : DateTime.UtcNow.Ticks;

        return new GroundingProbeResult(location, source, tags, observedTicks);
    }

    // ---- Route: Execution (context-relative, screen-bounded action loop) ----

    internal ScreenBoundedLoopResult RunBoundedAction(
        string context,
        string label,
        Func<Bitmap?> captureFrame,
        Bitmap template,
        Func<long> currentEpoch,
        Func<bool> isLoading,
        Func<ContextAnchor, int, bool> dispatchAtAnchor,
        Func<int, bool> untilSatisfied,
        int maxSteps = 5,
        int maxBudgetMs = 2000,
        double minConfidence = 0.80) =>
        ScreenBoundedActionLoop.Run(
            context, label, Anchors, captureFrame, template,
            currentEpoch, isLoading, dispatchAtAnchor, untilSatisfied,
            maxSteps, maxBudgetMs, minConfidence);
}
