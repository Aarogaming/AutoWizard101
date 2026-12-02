using System.Text.Json;
using ProjectMaelstrom.Utilities;

namespace ProjectMaelstrom.Vision;

internal sealed record VisionObservationEvent(
    int SchemaVersion,
    long Sequence,
    long ObservedUtcTicks,
    string Route,
    string? Context,
    string? Label,
    string? Location,
    PointF? NormalizedCenter,
    Rectangle? PixelBounds,
    double Confidence,
    IReadOnlyList<string> MetaTags,
    string? OcrText = null);

internal sealed record MaelstromVisionOptions(
    double MinTemplateConfidence = 0.80,
    bool EnableOcrFallback = true,
    bool EnableVlmFallback = false,
    RectangleF? ZoneBannerNormalizedRoi = null)
{
    internal RectangleF EffectiveZoneBannerRoi => ZoneBannerNormalizedRoi ?? new RectangleF(0.15f, 0.0f, 0.70f, 0.25f);

    internal static MaelstromVisionOptions FromEnvironment()
    {
        double conf = double.TryParse(Environment.GetEnvironmentVariable("MAELSTROM_VISION_MIN_CONFIDENCE"), out var c) && c is > 0.1 and <= 1.0 ? c : 0.80;
        bool ocr = !string.Equals(Environment.GetEnvironmentVariable("MAELSTROM_VISION_OCR"), "false", StringComparison.OrdinalIgnoreCase);
        bool vlm = string.Equals(Environment.GetEnvironmentVariable("MAELSTROM_VISION_VLM"), "true", StringComparison.OrdinalIgnoreCase);
        return new MaelstromVisionOptions(conf, ocr, vlm);
    }
}

internal sealed record ResolvedControlTarget(
    string Label,
    string TierRoute,
    PointF NormalizedCenter,
    Rectangle? PixelBounds,
    double Confidence);

/// <summary>
/// Unified <c>MaelstromVision</c> facade grouping capture/anchor matching, ROI OCR,
/// Win32 UI automation, optional local VLM grounding, post-transition grounding,
/// and screen-bounded execution behind clean domain routes.
/// </summary>
internal sealed class MaelstromVisionEngine
{
    private readonly List<Action<VisionObservationEvent>> _subscribers = [];
    private readonly object _subLock = new();
    private MaelstromRustBridge? _dataService;
    private MaelstromUnifiedHost.MaelstromDataSubscriber? _dataSubscriber;
    private long _sequence;

    internal ContextAnchorRegistry Anchors { get; }
    internal EntityTrackletRegistry Tracks { get; }
    internal IOcrBackend Ocr { get; }
    internal MaelstromVisionVlm Vlm { get; }
    internal MaelstromVisionOptions Options { get; }

    internal MaelstromVisionEngine(
        ContextAnchorRegistry? anchors = null,
        IOcrBackend? ocr = null,
        MaelstromVisionVlm? vlm = null,
        MaelstromVisionOptions? options = null,
        MaelstromRustBridge? dataService = null,
        MaelstromUnifiedHost.MaelstromDataSubscriber? dataSubscriber = null,
        EntityTrackletRegistry? tracks = null)
    {
        Anchors = anchors ?? new ContextAnchorRegistry();
        Tracks = tracks ?? new EntityTrackletRegistry();
        Ocr = ocr ?? new WindowsOcrBackend();
        Vlm = vlm ?? new MaelstromVisionVlm();
        Options = options ?? MaelstromVisionOptions.FromEnvironment();
        _dataService = dataService;
        _dataSubscriber = dataSubscriber;
    }

    internal void AttachDataService(MaelstromRustBridge? dataService, MaelstromUnifiedHost.MaelstromDataSubscriber? dataSubscriber = null)
    {
        _dataService = dataService;
        _dataSubscriber = dataSubscriber;
    }

    internal void Subscribe(Action<VisionObservationEvent> subscriber)
    {
        ArgumentNullException.ThrowIfNull(subscriber);
        lock (_subLock) _subscribers.Add(subscriber);
    }

    private void Publish(VisionObservationEvent ev)
    {
        Action<VisionObservationEvent>[] snapshot;
        lock (_subLock) snapshot = _subscribers.ToArray();
        foreach (var sub in snapshot) sub(ev);

        if (_dataService is { IsCreated: true } bridge)
        {
            double nowMs = ev.ObservedUtcTicks / (double)TimeSpan.TicksPerMillisecond;
            var payload = new
            {
                timestamp_ms = nowMs,
                loading = false,
                interaction_prompt = !string.IsNullOrWhiteSpace(ev.Label),
                interaction_title = ev.Location ?? ev.Label ?? string.Empty,
                vision_route = ev.Route,
                vision_context = ev.Context ?? string.Empty,
                vision_label = ev.Label ?? string.Empty,
                vision_confidence = ev.Confidence,
                vision_center_x = ev.NormalizedCenter?.X,
                vision_center_y = ev.NormalizedCenter?.Y,
                vision_ocr_text = ev.OcrText ?? string.Empty,
                vision_tags = ev.MetaTags
            };
            bridge.IngestUiTree(JsonSerializer.Serialize(payload));
            bridge.TickAndIsClean(nowMs);
            _dataSubscriber?.PollAndNotify();
        }
    }

    // ---- Route: Anchors (multi-scale ZNCC + context cache) ----

    internal ContextAnchor? ResolveAnchor(
        string context,
        string label,
        Bitmap frame,
        Bitmap template,
        long transitionEpoch,
        double? minConfidence = null) =>
        Anchors.ResolveOrFind(context, label, frame, template, transitionEpoch, minConfidence ?? Options.MinTemplateConfidence);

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

    /// Resolves a recorded text label by OCR with an artwork fallback. Graphical symbols
    /// such as a close icon require a matching template because their names can occur in prose.
    internal async Task<ResolvedControlTarget?> ResolveRecordedControlAsync(
        Bitmap frame, string label, Bitmap reference, string context, long transitionEpoch,
        bool graphicalSymbol, CancellationToken token = default)
    {
        if (!graphicalSymbol && Options.EnableOcrFallback && Ocr.IsAvailable &&
            await FindControlByLabelAsync(frame, label, token: token).ConfigureAwait(false) is { } word &&
            string.Equals(word.Text.Trim(), label.Trim(), StringComparison.OrdinalIgnoreCase))
        {
            var box = word.PixelBounds;
            return new(label, "tier2-windows-ocr",
                new PointF((box.X + box.Width / 2f) / frame.Width, (box.Y + box.Height / 2f) / frame.Height),
                box, 0.90);
        }
        token.ThrowIfCancellationRequested();
        return ResolveAnchor(context, label, frame, reference, transitionEpoch) is { } match
            ? new(label, "tier2-template-anchor", match.NormalizedCenter, match.PixelBounds, match.Confidence)
            : null;
    }

    // ---- Route: Unified Tiered Control Resolution (UIA -> Anchors -> OCR -> VLM) ----

    internal async Task<ResolvedControlTarget?> ResolveControlAsync(
        nint windowHwnd,
        Bitmap? frame,
        string label,
        Bitmap? template = null,
        string context = "desktop",
        long transitionEpoch = 1,
        bool? allowVlm = null,
        CancellationToken token = default)
    {
        ArgumentException.ThrowIfNullOrWhiteSpace(label);

        // Tier 1: Zero-OCR Win32 child control bounds when available
        if (windowHwnd != 0 && DesktopUiAutomation.FindControlByText(windowHwnd, label) is { } uia &&
            uia.ClientBounds.Width > 0 && uia.ClientBounds.Height > 0 && frame is not null)
        {
            var center = new PointF(
                (uia.ClientBounds.X + uia.ClientBounds.Width / 2f) / frame.Width,
                (uia.ClientBounds.Y + uia.ClientBounds.Height / 2f) / frame.Height);
            var hit = new ResolvedControlTarget(label, "tier1-desktop-uia", center, uia.ClientBounds, 1.0);
            Publish(new VisionObservationEvent(1, Interlocked.Increment(ref _sequence), DateTime.UtcNow.Ticks,
                hit.TierRoute, context, label, null, hit.NormalizedCenter, hit.PixelBounds, hit.Confidence,
                [$"route:{hit.TierRoute}", $"label:{label}"]));
            return hit;
        }

        // Tier 2a: Cached / multi-scale template anchor (uses explicit template or VLM-distilled patch)
        var effectiveTemplate = template ?? (Anchors.TryGetDistilledTemplate(context, label, out var distilled) ? distilled : null);
        if (frame is not null && effectiveTemplate is not null &&
            ResolveAnchor(context, label, frame, effectiveTemplate, transitionEpoch) is { } anchor)
        {
            var hit = new ResolvedControlTarget(label, "tier2-template-anchor", anchor.NormalizedCenter, anchor.PixelBounds, anchor.Confidence);
            Publish(new VisionObservationEvent(1, Interlocked.Increment(ref _sequence), DateTime.UtcNow.Ticks,
                hit.TierRoute, context, label, null, hit.NormalizedCenter, hit.PixelBounds, hit.Confidence,
                [$"route:{hit.TierRoute}", $"label:{label}", $"scale:{anchor.Scale}"]));
            return hit;
        }

        // Tier 2b: ROI / frame OCR label match
        if (frame is not null && Options.EnableOcrFallback && Ocr.IsAvailable &&
            await FindControlByLabelAsync(frame, label, token: token).ConfigureAwait(false) is { } word)
        {
            var center = new PointF(
                (word.PixelBounds.X + word.PixelBounds.Width / 2f) / frame.Width,
                (word.PixelBounds.Y + word.PixelBounds.Height / 2f) / frame.Height);
            var hit = new ResolvedControlTarget(label, "tier2-windows-ocr", center, word.PixelBounds, 0.90);
            Publish(new VisionObservationEvent(1, Interlocked.Increment(ref _sequence), DateTime.UtcNow.Ticks,
                hit.TierRoute, context, label, null, hit.NormalizedCenter, hit.PixelBounds, hit.Confidence,
                [$"route:{hit.TierRoute}", $"label:{label}"], word.Text));
            return hit;
        }

        // Tier 3: Optional local VLM zero-shot grounding (auto-distills into Tier 2 template cache)
        if (frame is not null && (allowVlm ?? Options.EnableVlmFallback))
        {
            var vlmResult = await Vlm.LocateLabeledControlAsync(frame, label, token: token).ConfigureAwait(false);
            if (vlmResult.NormalizedPoint is { } pt)
            {
                Anchors.DistillPatchFromPoint(context, label, frame, pt, transitionEpoch);
                var hit = new ResolvedControlTarget(label, $"tier3-vlm:{vlmResult.Model}", pt, PixelBounds: null, Confidence: 0.70);
                Publish(new VisionObservationEvent(1, Interlocked.Increment(ref _sequence), DateTime.UtcNow.Ticks,
                    hit.TierRoute, context, label, null, hit.NormalizedCenter, null, hit.Confidence,
                    [$"route:{hit.TierRoute}", $"label:{label}", "distilled:true"], vlmResult.ResponseText));
                return hit;
            }
        }

        return null;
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

        if (string.IsNullOrWhiteSpace(location) && frame is not null && Options.EnableOcrFallback && Ocr.IsAvailable)
        {
            var banner = await ReadNormalizedRegionAsync(frame, Options.EffectiveZoneBannerRoi, token).ConfigureAwait(false);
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

        var grounded = new GroundingProbeResult(location, source, tags, observedTicks);
        Publish(new VisionObservationEvent(1, Interlocked.Increment(ref _sequence), observedTicks,
            source, "where-am-i", null, location, null, null, 1.0, tags));
        return grounded;
    }

    // ---- Route: Navigation Waypoint Proposal (VLM -> RoutePlan + Anchor Distillation) ----

    internal async Task<NavigationWaypointProposal?> ProposeNavigationWaypointAsync(
        Bitmap frame,
        string goal,
        IReadOnlyList<string> candidateNodes,
        Func<long> currentEpoch,
        Func<bool> isLoading,
        bool? allowVlm = null,
        CancellationToken token = default)
    {
        ArgumentNullException.ThrowIfNull(frame);
        ArgumentException.ThrowIfNullOrWhiteSpace(goal);
        ArgumentNullException.ThrowIfNull(candidateNodes);

        if (!(allowVlm ?? Options.EnableVlmFallback) || isLoading()) return null;
        long startEpoch = currentEpoch();

        var proposal = await Vlm.ProposeWaypointAsync(frame, goal, candidateNodes, token: token).ConfigureAwait(false);
        if (isLoading() || currentEpoch() != startEpoch)
            return null; // Epoch fence: discard stale VLM proposal after transition.

        if (proposal.NormalizedPoint is { } pt && !string.IsNullOrWhiteSpace(proposal.DestinationNode))
            Anchors.DistillPatchFromPoint("navigation", proposal.DestinationNode, frame, pt, startEpoch);

        string? routePlanJson = null;
        if (_dataService is { IsCreated: true } bridge && !string.IsNullOrWhiteSpace(proposal.DestinationNode))
        {
            double nowMs = DateTime.UtcNow.Ticks / (double)TimeSpan.TicksPerMillisecond;
            routePlanJson = bridge.RouteTo(proposal.DestinationNode, nowMs);
        }

        Publish(new VisionObservationEvent(
            SchemaVersion: 1,
            Sequence: Interlocked.Increment(ref _sequence),
            ObservedUtcTicks: DateTime.UtcNow.Ticks,
            Route: $"tier3-vlm-waypoint:{proposal.Model}",
            Context: "navigation",
            Label: proposal.DestinationNode,
            Location: proposal.DestinationNode,
            NormalizedCenter: proposal.NormalizedPoint,
            PixelBounds: null,
            Confidence: 0.70,
            MetaTags:
            [
                $"intent:{proposal.ActionIntent}",
                $"dest:{proposal.DestinationNode}",
                routePlanJson is not null ? "routed:true" : "routed:false"
            ],
            OcrText: proposal.Rationale));

        return proposal;
    }

    // ---- Route: Tracking (moving enemies, NPCs, orbs, sigils across frames) ----

    internal EntityTracklet TrackEntity(
        string label,
        RectangleF normalizedBounds,
        double confidence,
        long observedUtcTicks,
        string context = "world")
    {
        var track = Tracks.Update(label, normalizedBounds, confidence, observedUtcTicks);
        var predicted = track.PredictCenter(horizonMs: 100);
        Publish(new VisionObservationEvent(
            SchemaVersion: 1,
            Sequence: Interlocked.Increment(ref _sequence),
            ObservedUtcTicks: observedUtcTicks,
            Route: "tier2-entity-track",
            Context: context,
            Label: track.Label,
            Location: null,
            NormalizedCenter: predicted,
            PixelBounds: null,
            Confidence: track.Confidence,
            MetaTags:
            [
                $"track:{track.TrackId}",
                $"hits:{track.HitCount}",
                $"vx:{track.VelocityPerSecond.X:0.000}",
                $"vy:{track.VelocityPerSecond.Y:0.000}"
            ]));
        return track;
    }

    // ---- Route: Generic HUD Gauge Fill (pixel-based HP/MP/Resource estimation) ----

    internal double EstimateGaugeFillRatio(
        Bitmap frame,
        RectangleF normalizedRoi,
        Func<Color, bool> matchesFillColor,
        string label = "hud-gauge",
        string context = "generic-rpg")
    {
        ArgumentNullException.ThrowIfNull(frame);
        ArgumentNullException.ThrowIfNull(matchesFillColor);

        var region = Rectangle.Intersect(
            new Rectangle(
                (int)Math.Floor(normalizedRoi.X * frame.Width),
                (int)Math.Floor(normalizedRoi.Y * frame.Height),
                Math.Max(1, (int)Math.Ceiling(normalizedRoi.Width * frame.Width)),
                Math.Max(1, (int)Math.Ceiling(normalizedRoi.Height * frame.Height))),
            new Rectangle(0, 0, frame.Width, frame.Height));
        if (region.Width < 2 || region.Height < 2) return 0.0;

        int matched = 0, total = region.Width * region.Height;
        var data = frame.LockBits(region, System.Drawing.Imaging.ImageLockMode.ReadOnly, System.Drawing.Imaging.PixelFormat.Format32bppArgb);
        try
        {
            byte[] row = new byte[region.Width * 4];
            for (int y = 0; y < region.Height; y++)
            {
                System.Runtime.InteropServices.Marshal.Copy(IntPtr.Add(data.Scan0, y * data.Stride), row, 0, row.Length);
                for (int x = 0; x < region.Width; x++)
                {
                    int px = x * 4;
                    if (matchesFillColor(Color.FromArgb(row[px + 3], row[px + 2], row[px + 1], row[px])))
                        matched++;
                }
            }
        }
        finally { frame.UnlockBits(data); }

        double ratio = Math.Round(matched / (double)total, 4);
        Publish(new VisionObservationEvent(
            SchemaVersion: 1,
            Sequence: Interlocked.Increment(ref _sequence),
            ObservedUtcTicks: DateTime.UtcNow.Ticks,
            Route: "tier2-gauge-fill",
            Context: context,
            Label: label,
            Location: null,
            NormalizedCenter: new PointF(normalizedRoi.X + normalizedRoi.Width / 2f, normalizedRoi.Y + normalizedRoi.Height / 2f),
            PixelBounds: region,
            Confidence: ratio,
            MetaTags: [$"gauge:{label}", $"fill:{ratio:0.000}"]));
        return ratio;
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
        double? minConfidence = null) =>
        ScreenBoundedActionLoop.Run(
            context, label, Anchors, captureFrame, template,
            currentEpoch, isLoading, dispatchAtAnchor, untilSatisfied,
            maxSteps, maxBudgetMs, minConfidence ?? Options.MinTemplateConfidence);
}
