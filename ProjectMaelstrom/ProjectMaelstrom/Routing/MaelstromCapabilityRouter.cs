using System.Collections.Concurrent;
using System.Text.Json.Nodes;
using ProjectMaelstrom.Data;
using ProjectMaelstrom.Onboarding;
using ProjectMaelstrom.Utilities;
using ProjectMaelstrom.Vision;

namespace ProjectMaelstrom.Routing;

internal sealed record CapabilityDescriptor(
    string Name,
    string Group,
    bool RequiresFreshBorrow,
    string Description);

internal sealed record CapabilityRequest(
    string Capability,
    string Context = "desktop",
    string? Label = null,
    nint WindowHwnd = 0,
    Bitmap? Frame = null,
    Bitmap? Template = null,
    IReadOnlyList<string>? CandidateNodes = null,
    string? Goal = null,
    PointF? DistillPoint = null,
    RectangleF? TrackBounds = null,
    double Confidence = 0.90,
    Func<ContextAnchor, int, bool>? DispatchAtAnchor = null,
    Func<int, bool>? UntilSatisfied = null,
    bool AllowVlm = false,
    string? RouteInput = null,
    string RouteFormat = "auto",
    string? AssetDirectory = null,
    Size? ReferenceResolution = null,
    Point? ReferencePoint = null,
    IReadOnlyList<RectangleF>? CombatHandSlots = null,
    string? CombatTurnRequestJson = null,
    long? ExpectedTransitionEpoch = null,
    string? CombatKnowledgeJson = null,
    string? WorldTopologyJson = null);

internal sealed record CapabilityOutcome(
    bool Executed,
    string Capability,
    string Reason,
    DataBorrow BorrowUsed,
    object? Payload = null);

/// <summary>
/// Central capability registry mapping named capabilities to their descriptors and handlers.
/// Enables dynamic registration, discovery, and uniform Owner/Borrower gating.
/// </summary>
internal sealed class MaelstromCapabilityRegistry
{
    private sealed record Entry(
        CapabilityDescriptor Descriptor,
        Func<CapabilityRequest, DataBorrow, long, CancellationToken, Task<CapabilityOutcome>> Handler);

    private readonly ConcurrentDictionary<string, Entry> _entries = new(StringComparer.OrdinalIgnoreCase);

    internal void Register(
        CapabilityDescriptor descriptor,
        Func<CapabilityRequest, DataBorrow, long, CancellationToken, Task<CapabilityOutcome>> handler)
    {
        ArgumentNullException.ThrowIfNull(descriptor);
        ArgumentNullException.ThrowIfNull(handler);
        _entries[descriptor.Name] = new Entry(descriptor, handler);
    }

    internal IReadOnlyList<CapabilityDescriptor> List() =>
        _entries.Values.Select(e => e.Descriptor).OrderBy(d => d.Name, StringComparer.Ordinal).ToList();

    internal bool TryGet(
        string capability,
        out CapabilityDescriptor? descriptor,
        out Func<CapabilityRequest, DataBorrow, long, CancellationToken, Task<CapabilityOutcome>>? handler)
    {
        if (_entries.TryGetValue(capability, out var entry))
        {
            descriptor = entry.Descriptor;
            handler = entry.Handler;
            return true;
        }
        descriptor = null;
        handler = null;
        return false;
    }
}

/// <summary>
/// Registry-backed Output/Query capability router (Vision, Data, Navigation, Actions, Learning).
/// Enforces the Owner/Borrower invariant: any capability marked <c>RequiresFreshBorrow</c>
/// must borrow fresh, non-loading, epoch-consistent truth from <see cref="MaelstromDataHub"/>.
/// </summary>
internal sealed class MaelstromCapabilityRouter
{
    private readonly MaelstromDataHub _hub;
    internal MaelstromCapabilityRegistry Registry { get; } = new();
    internal OnboardingRegistry Onboarding { get; } = new();

    internal MaelstromCapabilityRouter(MaelstromDataHub hub)
    {
        _hub = hub ?? throw new ArgumentNullException(nameof(hub));
        RegisterBuiltins();
    }

    private void RegisterBuiltins()
    {
        Registry.Register(
            new("data.borrow", "Data", false, "Borrow an immutable, epoch-stamped truth snapshot from MaelstromDataHub."),
            (_, borrow, _, _) => Task.FromResult(new CapabilityOutcome(true, "data.borrow", "borrowed", borrow, borrow)));

        Registry.Register(
            new("vision.resolve", "Vision", false, "Resolve control via Tier 1 UIA -> Tier 2a Anchor -> Tier 2b OCR -> optional Tier 3 VLM."),
            RouteVisionResolveAsync);

        Registry.Register(
            new("vision.ground", "Vision", false, "Ground current location ('where am I') via UI-tree + optional zone-banner OCR."),
            RouteVisionGroundAsync);

        Registry.Register(
            new("vision.track", "Vision", false, "Update moving entity tracklet and predict short-horizon center."),
            (req, borrow, _, _) => Task.FromResult(RouteVisionTrack(req, borrow)));

        Registry.Register(
            new("nav.propose", "Navigation", true, "Propose epoch-fenced waypoint via VLM + RoutePlan + Tier 2 distillation."),
            RouteNavigationProposeAsync);

        Registry.Register(
            new("action.bounded-click", "Actions", true, "Execute context-relative action bounded by live screen predicates."),
            (req, borrow, _, _) => Task.FromResult(RouteBoundedAction(req, borrow)));

        Registry.Register(
            new("learn.distill", "Learning", false, "Crop and register a Tier 2 template patch from a normalized point."),
            (req, borrow, _, _) => Task.FromResult(RouteLearnDistill(req, borrow)));

        Registry.Register(
            new("onboard.route", "Onboarding", false, "Import JSON/CSV/custom waypoints into native RouteBundle nodes."),
            (req, borrow, _, _) => Task.FromResult(RouteOnboardWaypoints(req, borrow)));

        Registry.Register(
            new("onboard.templates", "Onboarding", false, "Scan a PNG template directory and register matched controls into ContextAnchorRegistry."),
            (req, borrow, _, _) => Task.FromResult(RouteOnboardTemplates(req, borrow)));

        Registry.Register(
            new("onboard.anchor", "Onboarding", false, "Normalize a fixed-resolution pixel coordinate and optionally distill a Tier 2 patch."),
            (req, borrow, _, _) => Task.FromResult(RouteOnboardAnchor(req, borrow)));

        Registry.Register(
            new("onboard.save-pack", "Onboarding", false, "Persist onboarded routes, anchors, templates, and capability names to a pack directory."),
            (req, borrow, _, _) => Task.FromResult(RouteSavePack(req, borrow)));

        Registry.Register(
            new("onboard.load-pack", "Onboarding", false, "Load a saved game pack manifest and templates into ContextAnchorRegistry."),
            (req, borrow, _, _) => Task.FromResult(RouteLoadPack(req, borrow)));

        Registry.Register(
            new("combat.inspect-hand", "Combat", true, "Inspect normalized combat hand slots via Rust combat_hand_vision FFI."),
            (req, borrow, _, _) => Task.FromResult(RouteCombatInspectHand(req, borrow)));

        Registry.Register(
            new("combat.evaluate-turn", "Combat", false, "Evaluate a combat turn snapshot via Rust CombatTurnEvaluator FFI."),
            (req, borrow, _, _) => Task.FromResult(RouteCombatEvaluateTurn(req, borrow)));

        Registry.Register(
            new("combat.evaluate-options", "Combat", false, "Evaluate and rank all legal combat options via Rust CombatTurnEvaluator FFI."),
            (req, borrow, _, _) => Task.FromResult(RouteCombatEvaluateOptions(req, borrow)));

        Registry.Register(
            new("combat.knowledge-default", "Combat", false, "Export the default softcoded Wizard101 CombatKnowledgePack JSON template."),
            (_, borrow, _, _) => Task.FromResult(RouteCombatDefaultKnowledge(borrow)));

        Registry.Register(
            new("combat.evaluate-aux", "Combat", false, "Evaluate Sideboard Treasure Card demand, deck-exhaustion Reshuffle, and Pet Will-Cast via Rust FFI."),
            (req, borrow, _, _) => Task.FromResult(RouteCombatEvaluateAux(req, borrow)));

        Registry.Register(
            new("deck.build-profile", "Combat", false, "Synthesize a lean combat DeckProfile and diff ops via Rust CombatDeckBuilder FFI."),
            (req, borrow, _, _) => Task.FromResult(RouteDeckBuildProfile(req, borrow)));

        Registry.Register(
            new("progression.evaluate", "Progression", false, "Evaluate Tutorial-to-Endgame progression action via Rust ProgressionSupervisor FFI."),
            (req, borrow, _, _) => Task.FromResult(RouteProgressionEvaluate(req, borrow)));

        Registry.Register(
            new("inventory.plan-cleanup", "Inventory", false, "Plan gear upgrades, banking, Bazaar/quick-sell, and gold-cap sinks via Rust InventoryManager FFI."),
            (req, borrow, _, _) => Task.FromResult(RouteInventoryPlanCleanup(req, borrow)));

        Registry.Register(
            new("inventory.inspect-locks", "Inventory", true, "Inspect backpack padlock badges via Rust inventory_lock_vision FFI."),
            (req, borrow, _, _) => Task.FromResult(RouteInventoryInspectLocks(req, borrow)));

        Registry.Register(
            new("nav.topology-default", "Navigation", false, "Export the default softcoded Wizard101 WorldTopologyPack JSON template."),
            (_, borrow, _, _) => Task.FromResult(RouteNavigationDefaultTopology(borrow)));

        Registry.Register(
            new("nav.plan-leg", "Navigation", false, "Plan a single epoch-fenced navigation or fast-travel leg via Rust NavigationConductor + WorldTopologyPack FFI."),
            (req, borrow, _, _) => Task.FromResult(RouteNavigationPlanLeg(req, borrow)));

        Registry.Register(
            new("nav.distill-anchor", "Navigation", false, "Distill an arrived Tier-2 Quest Arrow target into WorldTopologyPack and publish/persist world_topology.json."),
            (req, borrow, _, _) => Task.FromResult(RouteNavigationDistillAnchor(req, borrow)));

        Registry.Register(
            new("dungeon.evaluate", "Progression", false, "Evaluate interior sigil/dungeon room, wisp, puzzle, and boss-deck actions via Rust DungeonInstanceConductor FFI."),
            (req, borrow, _, _) => Task.FromResult(RouteDungeonEvaluate(req, borrow)));

        Registry.Register(
            new("combat.distill-encounter", "Combat", false, "Distill a live-observed boss cheat or school immunity into CombatKnowledgePack and publish/persist combat_knowledge.json."),
            (req, borrow, _, _) => Task.FromResult(RouteCombatDistillEncounter(req, borrow)));

        Registry.Register(
            new("progression.replay", "Progression", false, "Replay a recorded progression, navigation, and dungeon trace deterministically offline with zero desktop input."),
            (req, borrow, _, ct) => RouteProgressionReplayAsync(req, borrow, ct));

        Registry.Register(
            new("side.evaluate", "Progression", false, "Evaluate safe-hub energy, gardening, crafting/transmutation/Bazaar, and policy-gated Pet Pavilion actions via Rust SideActivityConductor FFI."),
            (req, borrow, _, _) => Task.FromResult(RouteSideActivityEvaluate(req, borrow)));

        Registry.Register(
            new("supervisor.step", "Safety", false, "Step Rust DispatchSupervisor (NORMAL fluid auto-resume vs. SAFE caution mode, 3s quiet + 3s countdown, explicit latches, recovery hold)."),
            (req, borrow, _, _) => Task.FromResult(RouteSupervisorStep(req, borrow)));

        Registry.Register(
            new("chest.solve", "Minigame", false, "Solve Silver Chest puzzles (ShockALock 2D BFS circuit, CatchAKey bomb evasion, LavaLock) via Rust FFI."),
            (req, borrow, _, _) => Task.FromResult(RouteSilverChestSolve(req, borrow)));

        Registry.Register(
            new("fishing.evaluate", "Minigame", false, "Evaluate kinematic lead-cast and sub-150ms Goertzel splash strike fishing steps via Rust FFI."),
            (req, borrow, _, _) => Task.FromResult(RouteFishingEvaluate(req, borrow)));

        Registry.Register(
            new("learn.distill-demonstration", "Learning", false, "Distill a recorded human walkthrough demonstration into Repeatable Tier-1 world_topology.json corridors/anchors and SpellbookCards."),
            (req, borrow, _, _) => Task.FromResult(RouteDistillDemonstration(req, borrow)));

        Registry.Register(
            new("learn.record-walkthrough", "Learning", false, "Record bounded passive/active walkthrough samples from DataBorrow and flush directly into learn.distill-demonstration."),
            (req, borrow, _, ct) => RouteRecordWalkthroughAsync(req, borrow, ct));
    }

    internal W101WalkthroughRecorder WalkthroughRecorder { get; } = new();

    private async Task<CapabilityOutcome> RouteRecordWalkthroughAsync(CapabilityRequest req, DataBorrow borrow, CancellationToken token)
    {
        string action = "observe";
        string? sessionName = req.Label;
        double timestampMs = TimeSpan.FromTicks(DateTime.UtcNow.Ticks).TotalMilliseconds;
        string? key = null;
        bool release = false;
        string? traceDir = null;

        string? rawJson = !string.IsNullOrWhiteSpace(req.CombatTurnRequestJson)
            ? req.CombatTurnRequestJson
            : req.RouteInput;
        if (!string.IsNullOrWhiteSpace(rawJson))
        {
            try
            {
                using var doc = System.Text.Json.JsonDocument.Parse(rawJson);
                var root = doc.RootElement;
                if (root.TryGetProperty("action", out var aEl) && aEl.ValueKind == System.Text.Json.JsonValueKind.String)
                    action = aEl.GetString() ?? action;
                if (root.TryGetProperty("session_name", out var sEl) && sEl.ValueKind == System.Text.Json.JsonValueKind.String)
                    sessionName = sEl.GetString();
                if (root.TryGetProperty("timestamp_ms", out var tEl) && tEl.TryGetDouble(out double tv))
                    timestampMs = tv;
                if (root.TryGetProperty("key", out var kEl) && kEl.ValueKind == System.Text.Json.JsonValueKind.String)
                    key = kEl.GetString();
                if (root.TryGetProperty("release", out var rEl) && (rEl.ValueKind is System.Text.Json.JsonValueKind.True or System.Text.Json.JsonValueKind.False))
                    release = rEl.GetBoolean();
                if (root.TryGetProperty("trace_directory", out var tdEl) && tdEl.ValueKind == System.Text.Json.JsonValueKind.String)
                    traceDir = tdEl.GetString();
            }
            catch
            {
                return new(false, req.Capability, "malformed-walkthrough-command-json", borrow);
            }
        }

        switch (action.Trim().ToLowerInvariant())
        {
            case "start":
                WalkthroughRecorder.StartSession(sessionName);
                return new(true, req.Capability, $"started:{WalkthroughRecorder.SessionName}", borrow, WalkthroughRecorder.SessionName);

            case "observe":
                bool observed = WalkthroughRecorder.ObserveBorrow(borrow, timestampMs);
                return new(true, req.Capability, observed ? $"recorded-sample:{WalkthroughRecorder.SampleCount}" : "sample-coalesced-or-loading", borrow, WalkthroughRecorder.SampleCount);

            case "key":
                if (string.IsNullOrWhiteSpace(key))
                    return new(false, req.Capability, "missing-walkthrough-key", borrow);
                bool keyRecorded = WalkthroughRecorder.RecordKeyEvent(borrow, timestampMs, key, release);
                return new(keyRecorded, req.Capability, keyRecorded ? $"recorded-key:{key}" : "key-ignored-not-recording-or-loading", borrow, WalkthroughRecorder.SampleCount);

            case "export":
                string exportedJson = WalkthroughRecorder.ExportDistillRequestJson();
                return new(true, req.Capability, $"exported:{WalkthroughRecorder.SampleCount}-samples", borrow, exportedJson);

            case "flush-distill":
                var receipt = await WalkthroughRecorder.FlushAndDistillAsync(
                    this,
                    packAssetDirectory: req.AssetDirectory,
                    traceArtifactDirectory: traceDir,
                    token: token).ConfigureAwait(false);
                return new(receipt.Succeeded, req.Capability, receipt.Reason, _hub.Borrow(), receipt);

            default:
                return new(false, req.Capability, $"unknown-walkthrough-action:{action}", borrow);
        }
    }

    internal async Task<CapabilityOutcome> DispatchAsync(CapabilityRequest request, CancellationToken token = default)
    {
        ArgumentNullException.ThrowIfNull(request);
        ArgumentException.ThrowIfNullOrWhiteSpace(request.Capability);

        var borrow = _hub.Borrow();
        if (!Registry.TryGet(request.Capability, out var descriptor, out var handler) || descriptor is null || handler is null)
            return new CapabilityOutcome(false, request.Capability, $"unknown-capability:{request.Capability}", borrow);

        long nowTicks = DateTime.UtcNow.Ticks;
        if (descriptor.RequiresFreshBorrow && !borrow.CanAct(nowTicks, borrow.TransitionEpoch))
            return new CapabilityOutcome(false, request.Capability, "stale-or-loading-borrow", borrow);
        if (request.ExpectedTransitionEpoch is { } expected && !borrow.CanAct(nowTicks, expected))
            return new CapabilityOutcome(false, request.Capability, "transition-epoch-changed", borrow);

        return await handler(request, borrow, nowTicks, token).ConfigureAwait(false);
    }

    private async Task<CapabilityOutcome> RouteVisionResolveAsync(CapabilityRequest req, DataBorrow borrow, long _, CancellationToken token)
    {
        if (string.IsNullOrWhiteSpace(req.Label))
            return new(false, req.Capability, "missing-label", borrow);
        var hit = await _hub.Vision.ResolveControlAsync(
            req.WindowHwnd, req.Frame, req.Label, req.Template, req.Context, borrow.TransitionEpoch, req.AllowVlm, token).ConfigureAwait(false);
        return hit is null
            ? new(false, req.Capability, "control-not-found", _hub.Borrow())
            : new(true, req.Capability, hit.TierRoute, _hub.Borrow(), hit);
    }

    private async Task<CapabilityOutcome> RouteVisionGroundAsync(CapabilityRequest req, DataBorrow borrow, long _, CancellationToken token)
    {
        var probe = await _hub.Vision.ProbeWhereAmIAsync(tree: null, frame: req.Frame, token: token).ConfigureAwait(false);
        return probe is null
            ? new(false, req.Capability, "grounding-unavailable", _hub.Borrow())
            : new(true, req.Capability, probe.Source, _hub.Borrow(), probe);
    }

    private CapabilityOutcome RouteVisionTrack(CapabilityRequest req, DataBorrow borrow)
    {
        if (string.IsNullOrWhiteSpace(req.Label) || req.TrackBounds is not { } bounds)
            return new(false, req.Capability, "missing-label-or-track-bounds", borrow);
        var track = _hub.Vision.TrackEntity(req.Label, bounds, req.Confidence, DateTime.UtcNow.Ticks, req.Context);
        return new(true, req.Capability, $"tracked:{track.TrackId}", _hub.Borrow(), track);
    }

    private async Task<CapabilityOutcome> RouteNavigationProposeAsync(CapabilityRequest req, DataBorrow borrow, long _, CancellationToken token)
    {
        if (req.Frame is null || string.IsNullOrWhiteSpace(req.Goal) || req.CandidateNodes is null)
            return new(false, req.Capability, "missing-frame-goal-or-nodes", borrow);

        var proposal = await _hub.Vision.ProposeNavigationWaypointAsync(
            req.Frame, req.Goal, req.CandidateNodes, () => _hub.Borrow().TransitionEpoch, () => _hub.Borrow().Loading, req.AllowVlm, token).ConfigureAwait(false);
        return proposal is null
            ? new(false, req.Capability, "vlm-disabled-or-epoch-invalidated", _hub.Borrow())
            : new(true, req.Capability, $"nav-proposed:{proposal.DestinationNode}", _hub.Borrow(), proposal);
    }

    private CapabilityOutcome RouteBoundedAction(CapabilityRequest req, DataBorrow borrow)
    {
        if (req.Frame is null || req.Template is null || string.IsNullOrWhiteSpace(req.Label) ||
            req.DispatchAtAnchor is null || req.UntilSatisfied is null)
            return new(false, req.Capability, "missing-action-dependencies", borrow);

        var loopResult = _hub.Vision.RunBoundedAction(
            req.Context,
            req.Label,
            () => new Bitmap(req.Frame),
            req.Template,
            () => _hub.Borrow().TransitionEpoch,
            () => _hub.Borrow().Loading,
            req.DispatchAtAnchor,
            req.UntilSatisfied);

        return new(loopResult.Satisfied, req.Capability, loopResult.Reason, _hub.Borrow(), loopResult);
    }

    private CapabilityOutcome RouteOnboardWaypoints(CapabilityRequest req, DataBorrow borrow)
    {
        if (string.IsNullOrWhiteSpace(req.RouteInput))
            return new(false, req.Capability, "missing-route-input", borrow);
        var bundle = Onboarding.ImportRoute(req.RouteInput, req.RouteFormat, req.Context);
        return new(true, req.Capability, $"onboarded:{bundle.Nodes.Count}-nodes", borrow, bundle);
    }

    private CapabilityOutcome RouteOnboardTemplates(CapabilityRequest req, DataBorrow borrow)
    {
        if (string.IsNullOrWhiteSpace(req.AssetDirectory) || req.Frame is null)
            return new(false, req.Capability, "missing-asset-directory-or-frame", borrow);
        var hits = OnboardingRegistry.AddTemplatesFromDirectory(
            req.AssetDirectory, req.Context, _hub.Vision.Anchors, req.Frame, borrow.TransitionEpoch);
        return new(hits.Count > 0, req.Capability, $"onboarded:{hits.Count}-templates", _hub.Borrow(), hits);
    }

    private CapabilityOutcome RouteOnboardAnchor(CapabilityRequest req, DataBorrow borrow)
    {
        if (string.IsNullOrWhiteSpace(req.Label) || req.ReferenceResolution is not { } res || req.ReferencePoint is not { } pt)
            return new(false, req.Capability, "missing-label-resolution-or-point", borrow);
        var norm = OnboardingRegistry.AddAnchor(
            req.Context, req.Label, res, pt, _hub.Vision.Anchors, req.Frame, borrow.TransitionEpoch);
        return new(true, req.Capability, "onboarded-anchor", _hub.Borrow(), norm);
    }

    private CapabilityOutcome RouteSavePack(CapabilityRequest req, DataBorrow borrow)
    {
        if (string.IsNullOrWhiteSpace(req.AssetDirectory))
            return new(false, req.Capability, "missing-pack-directory", borrow);
        string? knowledgeToPersist = req.CombatKnowledgeJson ?? borrow.CombatKnowledgePackJson;
        string? topologyToPersist = req.WorldTopologyJson ?? borrow.WorldTopologyPackJson;
        var manifest = OnboardingRegistry.SavePack(
            req.AssetDirectory,
            req.Context,
            _hub.Vision.Anchors,
            Registry,
            combatKnowledgeJson: knowledgeToPersist,
            worldTopologyJson: topologyToPersist);
        if (!string.IsNullOrWhiteSpace(req.CombatKnowledgeJson))
            _hub.PublishCombatKnowledgePack(req.CombatKnowledgeJson);
        if (!string.IsNullOrWhiteSpace(req.WorldTopologyJson))
            _hub.PublishWorldTopologyPack(req.WorldTopologyJson);
        return new(true, req.Capability, $"saved-pack:{manifest.Anchors.Count}-anchors", _hub.Borrow(), manifest);
    }

    private static CapabilityOutcome RouteNavigationDefaultTopology(DataBorrow borrow)
    {
        string json = MaelstromRustBridge.DefaultWorldTopologyPackJson();
        bool ok = !string.IsNullOrWhiteSpace(json);
        return new(ok, "nav.topology-default", ok ? "exported-default-world-topology" : "world-topology-export-failed", borrow, json);
    }

    private static CapabilityOutcome RouteNavigationPlanLeg(CapabilityRequest req, DataBorrow borrow)
    {
        string? rawReq = !string.IsNullOrWhiteSpace(req.CombatTurnRequestJson)
            ? req.CombatTurnRequestJson
            : req.RouteInput;
        if (string.IsNullOrWhiteSpace(rawReq))
            return new(false, req.Capability, "missing-navigation-leg-request-json", borrow);

        string payload = EnrichNavigationRequestWithTopology(rawReq, borrow, req.WorldTopologyJson);
        string legJson = MaelstromRustBridge.PlanNavigationLegJson(payload);
        bool ok = !string.IsNullOrWhiteSpace(legJson) && !legJson.Contains("\"error\"", StringComparison.Ordinal);
        return new(ok, req.Capability, ok ? "planned-navigation-leg" : "navigation-leg-plan-failed", borrow, legJson);
    }

    private CapabilityOutcome RouteNavigationDistillAnchor(CapabilityRequest req, DataBorrow borrow)
    {
        string? rawReq = !string.IsNullOrWhiteSpace(req.CombatTurnRequestJson)
            ? req.CombatTurnRequestJson
            : req.RouteInput;
        if (string.IsNullOrWhiteSpace(rawReq))
            return new(false, req.Capability, "missing-distill-anchor-request-json", borrow);

        string payload = EnrichNavigationRequestWithTopology(rawReq, borrow, req.WorldTopologyJson);
        string updatedTopologyJson = MaelstromRustBridge.DistillTopologyAnchorJson(payload);
        bool ok = !string.IsNullOrWhiteSpace(updatedTopologyJson) && !updatedTopologyJson.Contains("\"error\"", StringComparison.Ordinal);
        if (ok)
        {
            _hub.PublishWorldTopologyPack(updatedTopologyJson);
            if (!string.IsNullOrWhiteSpace(req.AssetDirectory))
            {
                string fullDir = Path.GetFullPath(req.AssetDirectory);
                Directory.CreateDirectory(fullDir);
                File.WriteAllText(Path.Combine(fullDir, "world_topology.json"), updatedTopologyJson);
            }
        }
        return new(ok, req.Capability, ok ? "distilled-topology-anchor" : "topology-anchor-distill-failed", _hub.Borrow(), updatedTopologyJson);
    }

    private static string EnrichNavigationRequestWithTopology(string rawJson, DataBorrow borrow, string? overrideTopologyJson)
    {
        string? packJson = !string.IsNullOrWhiteSpace(overrideTopologyJson)
            ? overrideTopologyJson
            : borrow.WorldTopologyPackJson;
        if (string.IsNullOrWhiteSpace(packJson))
            return rawJson;

        try
        {
            if (JsonNode.Parse(rawJson) is JsonObject obj && !obj.ContainsKey("topology_pack"))
            {
                obj["topology_pack"] = JsonNode.Parse(packJson) ?? JsonValue.Create(packJson);
                return obj.ToJsonString();
            }
        }
        catch
        {
            // Leave raw payload intact so Rust returns a structured parse error if malformed.
        }
        return rawJson;
    }

    private static CapabilityOutcome RouteDungeonEvaluate(CapabilityRequest req, DataBorrow borrow)
    {
        if (string.IsNullOrWhiteSpace(req.CombatTurnRequestJson))
            return new(false, req.Capability, "missing-dungeon-evaluate-request-json", borrow);

        string decisionJson = MaelstromRustBridge.EvaluateDungeonInstanceJson(req.CombatTurnRequestJson);
        bool ok = !string.IsNullOrWhiteSpace(decisionJson) && !decisionJson.Contains("\"error\"", StringComparison.Ordinal);
        return new(ok, req.Capability, ok ? "evaluated-dungeon-instance" : "dungeon-instance-eval-failed", borrow, decisionJson);
    }

    private CapabilityOutcome RouteCombatDistillEncounter(CapabilityRequest req, DataBorrow borrow)
    {
        if (string.IsNullOrWhiteSpace(req.CombatTurnRequestJson))
            return new(false, req.Capability, "missing-distill-encounter-request-json", borrow);

        string payload = EnrichCombatRequestWithPack(req.CombatTurnRequestJson, borrow, req.CombatKnowledgeJson);
        string updatedKnowledgeJson = MaelstromRustBridge.DistillCombatEncounterJson(payload);
        bool ok = !string.IsNullOrWhiteSpace(updatedKnowledgeJson) && !updatedKnowledgeJson.Contains("\"error\"", StringComparison.Ordinal);
        if (ok)
        {
            _hub.PublishCombatKnowledgePack(updatedKnowledgeJson);
            if (!string.IsNullOrWhiteSpace(req.AssetDirectory))
            {
                string fullDir = Path.GetFullPath(req.AssetDirectory);
                Directory.CreateDirectory(fullDir);
                File.WriteAllText(Path.Combine(fullDir, "combat_knowledge.json"), updatedKnowledgeJson);
            }
        }
        return new(ok, req.Capability, ok ? "distilled-combat-encounter" : "combat-encounter-distill-failed", _hub.Borrow(), updatedKnowledgeJson);
    }

    private static async Task<CapabilityOutcome> RouteProgressionReplayAsync(CapabilityRequest req, DataBorrow borrow, CancellationToken token)
    {
        string? rawTrace = !string.IsNullOrWhiteSpace(req.CombatTurnRequestJson)
            ? req.CombatTurnRequestJson
            : req.RouteInput;
        if (string.IsNullOrWhiteSpace(rawTrace))
            return new(false, req.Capability, "missing-progression-replay-trace-json", borrow);

        try
        {
            var report = await W101ProgressionReplayRunner.ReplayFromJsonAsync(rawTrace, token).ConfigureAwait(false);
            return new(report.Succeeded, req.Capability, report.Succeeded ? $"replayed:{report.FrameCount}-frames" : "progression-replay-failed", borrow, report);
        }
        catch (Exception ex)
        {
            return new(false, req.Capability, $"progression-replay-error:{ex.Message}", borrow);
        }
    }

    private static CapabilityOutcome RouteSideActivityEvaluate(CapabilityRequest req, DataBorrow borrow)
    {
        if (string.IsNullOrWhiteSpace(req.CombatTurnRequestJson))
            return new(false, req.Capability, "missing-side-activity-request-json", borrow);

        string decisionJson = MaelstromRustBridge.EvaluateSideActivityJson(req.CombatTurnRequestJson);
        bool ok = !string.IsNullOrWhiteSpace(decisionJson) && !decisionJson.Contains("\"error\"", StringComparison.Ordinal);
        return new(ok, req.Capability, ok ? "evaluated-side-activity" : "side-activity-eval-failed", borrow, decisionJson);
    }

    private static CapabilityOutcome RouteSupervisorStep(CapabilityRequest req, DataBorrow borrow)
    {
        if (string.IsNullOrWhiteSpace(req.CombatTurnRequestJson))
            return new(false, req.Capability, "missing-supervisor-step-request-json", borrow);

        string outJson = MaelstromRustBridge.StepDispatchSupervisorJson(req.CombatTurnRequestJson);
        bool ok = !string.IsNullOrWhiteSpace(outJson) && !outJson.Contains("\"error\"", StringComparison.Ordinal);
        return new(ok, req.Capability, ok ? "stepped-dispatch-supervisor" : "supervisor-step-failed", borrow, outJson);
    }

    private static CapabilityOutcome RouteSilverChestSolve(CapabilityRequest req, DataBorrow borrow)
    {
        if (string.IsNullOrWhiteSpace(req.CombatTurnRequestJson))
            return new(false, req.Capability, "missing-silver-chest-request-json", borrow);

        string planJson = MaelstromRustBridge.SolveSilverChestJson(req.CombatTurnRequestJson);
        bool ok = !string.IsNullOrWhiteSpace(planJson) && !planJson.Contains("\"error\"", StringComparison.Ordinal);
        return new(ok, req.Capability, ok ? "solved-silver-chest" : "silver-chest-solve-failed", borrow, planJson);
    }

    private static CapabilityOutcome RouteFishingEvaluate(CapabilityRequest req, DataBorrow borrow)
    {
        if (string.IsNullOrWhiteSpace(req.CombatTurnRequestJson))
            return new(false, req.Capability, "missing-fishing-request-json", borrow);

        string decJson = MaelstromRustBridge.EvaluateFishingStepJson(req.CombatTurnRequestJson);
        bool ok = !string.IsNullOrWhiteSpace(decJson) && !decJson.Contains("\"error\"", StringComparison.Ordinal);
        return new(ok, req.Capability, ok ? "evaluated-fishing-step" : "fishing-eval-failed", borrow, decJson);
    }

    private CapabilityOutcome RouteDistillDemonstration(CapabilityRequest req, DataBorrow borrow)
    {
        string? rawReq = !string.IsNullOrWhiteSpace(req.CombatTurnRequestJson)
            ? req.CombatTurnRequestJson
            : req.RouteInput;
        if (string.IsNullOrWhiteSpace(rawReq))
            return new(false, req.Capability, "missing-demonstration-request-json", borrow);

        string payload = EnrichNavigationRequestWithTopology(rawReq, borrow, req.WorldTopologyJson);
        string outJson = MaelstromRustBridge.DistillDemonstrationJson(payload);
        bool ok = !string.IsNullOrWhiteSpace(outJson) && !outJson.Contains("\"error\"", StringComparison.Ordinal);
        if (ok)
        {
            try
            {
                using var doc = System.Text.Json.JsonDocument.Parse(outJson);
                if (doc.RootElement.TryGetProperty("updated_topology_pack", out var packEl))
                {
                    string topologyJson = packEl.GetRawText();
                    _hub.PublishWorldTopologyPack(topologyJson);
                    if (!string.IsNullOrWhiteSpace(req.AssetDirectory))
                    {
                        string fullDir = Path.GetFullPath(req.AssetDirectory);
                        Directory.CreateDirectory(fullDir);
                        File.WriteAllText(Path.Combine(fullDir, "world_topology.json"), topologyJson);
                        if (doc.RootElement.TryGetProperty("synthesized_cards", out var cardsEl))
                        {
                            File.WriteAllText(Path.Combine(fullDir, "synthesized_cards.json"), cardsEl.GetRawText());
                        }
                    }
                }
            }
            catch
            {
                ok = false;
            }
        }
        return new(ok, req.Capability, ok ? "distilled-demonstration-to-pack" : "demonstration-distill-failed", _hub.Borrow(), outJson);
    }

    private CapabilityOutcome RouteLoadPack(CapabilityRequest req, DataBorrow borrow)
    {
        if (string.IsNullOrWhiteSpace(req.AssetDirectory))
            return new(false, req.Capability, "missing-pack-directory", borrow);
        var manifest = OnboardingRegistry.LoadPack(req.AssetDirectory, _hub.Vision.Anchors, _hub);
        return manifest is null
            ? new(false, req.Capability, "pack-not-found", borrow)
            : new(true, req.Capability, $"loaded-pack:{manifest.Anchors.Count}-anchors", _hub.Borrow(), manifest);
    }

    private CapabilityOutcome RouteCombatInspectHand(CapabilityRequest req, DataBorrow borrow)
    {
        if (req.Frame is null || req.CombatHandSlots is null || req.CombatHandSlots.Count == 0)
            return new(false, req.Capability, "missing-frame-or-hand-slots", borrow);

        var rectFloats = new float[req.CombatHandSlots.Count * 4];
        for (int i = 0; i < req.CombatHandSlots.Count; i++)
        {
            var r = req.CombatHandSlots[i];
            rectFloats[i * 4 + 0] = r.X;
            rectFloats[i * 4 + 1] = r.Y;
            rectFloats[i * 4 + 2] = r.Width;
            rectFloats[i * 4 + 3] = r.Height;
        }

        var data = req.Frame.LockBits(new Rectangle(Point.Empty, req.Frame.Size), System.Drawing.Imaging.ImageLockMode.ReadOnly, System.Drawing.Imaging.PixelFormat.Format32bppArgb);
        byte[] bgra;
        try
        {
            int rowBytes = req.Frame.Width * 4;
            bgra = new byte[rowBytes * req.Frame.Height];
            for (int y = 0; y < req.Frame.Height; y++)
                System.Runtime.InteropServices.Marshal.Copy(IntPtr.Add(data.Scan0, y * data.Stride), bgra, y * rowBytes, rowBytes);
        }
        finally { req.Frame.UnlockBits(data); }

        var slots = MaelstromRustBridge.InspectCombatHandSlots(bgra, req.Frame.Width, req.Frame.Height, rectFloats);
        return new(slots.Length > 0, req.Capability, $"inspected:{slots.Length}-slots", _hub.Borrow(), slots);
    }

    private CapabilityOutcome RouteCombatEvaluateTurn(CapabilityRequest req, DataBorrow borrow)
    {
        if (string.IsNullOrWhiteSpace(req.CombatTurnRequestJson))
            return new(false, req.Capability, "missing-combat-turn-request-json", borrow);

        string payload = EnrichCombatRequestWithPack(req.CombatTurnRequestJson, borrow, req.CombatKnowledgeJson);
        string decisionJson = MaelstromRustBridge.EvaluateCombatTurnJson(payload);
        bool ok = !string.IsNullOrWhiteSpace(decisionJson) && !decisionJson.Contains("\"error\"", StringComparison.Ordinal);
        return new(ok, req.Capability, ok ? "evaluated-combat-turn" : "combat-turn-eval-failed", borrow, decisionJson);
    }

    private CapabilityOutcome RouteCombatEvaluateOptions(CapabilityRequest req, DataBorrow borrow)
    {
        if (string.IsNullOrWhiteSpace(req.CombatTurnRequestJson))
            return new(false, req.Capability, "missing-combat-turn-request-json", borrow);

        string payload = EnrichCombatRequestWithPack(req.CombatTurnRequestJson, borrow, req.CombatKnowledgeJson);
        string optionsJson = MaelstromRustBridge.EvaluateCombatOptionsJson(payload);
        bool ok = !string.IsNullOrWhiteSpace(optionsJson) && !optionsJson.Contains("\"error\"", StringComparison.Ordinal);
        return new(ok, req.Capability, ok ? "evaluated-combat-options" : "combat-options-eval-failed", borrow, optionsJson);
    }

    private static CapabilityOutcome RouteCombatDefaultKnowledge(DataBorrow borrow)
    {
        string json = MaelstromRustBridge.DefaultCombatKnowledgePackJson();
        bool ok = !string.IsNullOrWhiteSpace(json);
        return new(ok, "combat.knowledge-default", ok ? "exported-default-combat-knowledge" : "combat-knowledge-export-failed", borrow, json);
    }

    private static CapabilityOutcome RouteCombatEvaluateAux(CapabilityRequest req, DataBorrow borrow)
    {
        if (string.IsNullOrWhiteSpace(req.CombatTurnRequestJson))
            return new(false, req.Capability, "missing-combat-aux-request-json", borrow);

        string auxJson = MaelstromRustBridge.EvaluateCombatAuxJson(req.CombatTurnRequestJson);
        bool ok = !string.IsNullOrWhiteSpace(auxJson) && !auxJson.Contains("\"error\"", StringComparison.Ordinal);
        return new(ok, req.Capability, ok ? "evaluated-combat-aux" : "combat-aux-eval-failed", borrow, auxJson);
    }

    private static string EnrichCombatRequestWithPack(string rawJson, DataBorrow borrow, string? overrideKnowledgeJson)
    {
        string? packJson = !string.IsNullOrWhiteSpace(overrideKnowledgeJson)
            ? overrideKnowledgeJson
            : borrow.CombatKnowledgePackJson;
        if (string.IsNullOrWhiteSpace(packJson))
            return rawJson;

        try
        {
            if (JsonNode.Parse(rawJson) is JsonObject obj && !obj.ContainsKey("knowledge_pack"))
            {
                obj["knowledge_pack"] = JsonNode.Parse(packJson) ?? JsonValue.Create(packJson);
                return obj.ToJsonString();
            }
        }
        catch
        {
            // Leave raw payload intact so Rust returns a structured parse error if malformed.
        }
        return rawJson;
    }

    private CapabilityOutcome RouteDeckBuildProfile(CapabilityRequest req, DataBorrow borrow)
    {
        if (string.IsNullOrWhiteSpace(req.CombatTurnRequestJson))
            return new(false, req.Capability, "missing-deck-plan-request-json", borrow);

        string planJson = MaelstromRustBridge.PlanDeckJson(req.CombatTurnRequestJson);
        bool ok = !string.IsNullOrWhiteSpace(planJson) && !planJson.Contains("\"error\"", StringComparison.Ordinal);
        return new(ok, req.Capability, ok ? "built-deck-profile" : "deck-build-failed", borrow, planJson);
    }

    private CapabilityOutcome RouteProgressionEvaluate(CapabilityRequest req, DataBorrow borrow)
    {
        string payload = !string.IsNullOrWhiteSpace(req.CombatTurnRequestJson)
            ? req.CombatTurnRequestJson
            : W101ProgressionConductorOperation.BuildProgressionRequestFromBorrow(borrow);

        string decisionJson = MaelstromRustBridge.EvaluateProgressionJson(payload);
        bool ok = !string.IsNullOrWhiteSpace(decisionJson) && !decisionJson.Contains("\"error\"", StringComparison.Ordinal);
        return new(ok, req.Capability, ok ? "evaluated-progression" : "progression-eval-failed", borrow, decisionJson);
    }

    private CapabilityOutcome RouteInventoryPlanCleanup(CapabilityRequest req, DataBorrow borrow)
    {
        if (string.IsNullOrWhiteSpace(req.CombatTurnRequestJson))
            return new(false, req.Capability, "missing-inventory-request-json", borrow);

        string planJson = MaelstromRustBridge.PlanInventoryJson(req.CombatTurnRequestJson);
        bool ok = !string.IsNullOrWhiteSpace(planJson) && !planJson.Contains("\"error\"", StringComparison.Ordinal);
        return new(ok, req.Capability, ok ? "planned-inventory-cleanup" : "inventory-plan-failed", borrow, planJson);
    }

    private CapabilityOutcome RouteInventoryInspectLocks(CapabilityRequest req, DataBorrow borrow)
    {
        if (req.Frame is null || req.CombatHandSlots is null || req.CombatHandSlots.Count == 0)
            return new(false, req.Capability, "missing-frame-or-lock-rects", borrow);

        var rectFloats = new float[req.CombatHandSlots.Count * 4];
        for (int i = 0; i < req.CombatHandSlots.Count; i++)
        {
            var r = req.CombatHandSlots[i];
            rectFloats[i * 4 + 0] = r.X;
            rectFloats[i * 4 + 1] = r.Y;
            rectFloats[i * 4 + 2] = r.Width;
            rectFloats[i * 4 + 3] = r.Height;
        }

        var data = req.Frame.LockBits(new Rectangle(Point.Empty, req.Frame.Size), System.Drawing.Imaging.ImageLockMode.ReadOnly, System.Drawing.Imaging.PixelFormat.Format32bppArgb);
        byte[] bgra;
        try
        {
            int rowBytes = req.Frame.Width * 4;
            bgra = new byte[rowBytes * req.Frame.Height];
            for (int y = 0; y < req.Frame.Height; y++)
                System.Runtime.InteropServices.Marshal.Copy(IntPtr.Add(data.Scan0, y * data.Stride), bgra, y * rowBytes, rowBytes);
        }
        finally { req.Frame.UnlockBits(data); }

        var locks = MaelstromRustBridge.InspectInventorySlotLocks(bgra, req.Frame.Width, req.Frame.Height, rectFloats);
        return new(locks.Length > 0, req.Capability, $"inspected:{locks.Length}-locks", _hub.Borrow(), locks);
    }

    private CapabilityOutcome RouteLearnDistill(CapabilityRequest req, DataBorrow borrow)
    {
        if (req.Frame is null || string.IsNullOrWhiteSpace(req.Label) || req.DistillPoint is not { } pt)
            return new(false, req.Capability, "missing-frame-label-or-point", borrow);

        var anchor = _hub.Vision.Anchors.DistillPatchFromPoint(req.Context, req.Label, req.Frame, pt, borrow.TransitionEpoch);
        return anchor is null
            ? new(false, req.Capability, "distill-patch-too-small", borrow)
            : new(true, req.Capability, "distilled-tier2-anchor", _hub.Borrow(), anchor);
    }
}
