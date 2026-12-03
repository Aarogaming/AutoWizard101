using System.Collections.Concurrent;
using System.Text.Json;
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
    private readonly ConcurrentDictionary<(string Game, string Producer), Func<string, string[], CancellationToken, Task>> _factReaders = new();

    /// <summary>Bind an adapter's declared producer to a read of the requested facts for one target.</summary>
    internal void RegisterFactReader(string game, string producer, Func<string, string[], CancellationToken, Task> read)
    {
        ArgumentException.ThrowIfNullOrWhiteSpace(game);
        ArgumentException.ThrowIfNullOrWhiteSpace(producer);
        ArgumentNullException.ThrowIfNull(read);
        _factReaders[(game, producer)] = read;
    }

    internal CardFactRefresh CreateCardRefresh(MaelstromDataHub hub, Func<DateTime> now) =>
        new(hub, _factReaders, now);

    internal string[] FactReaderNames(string game) => _factReaders.Keys
        .Where(key => key.Game == game).Select(key => key.Producer).Order(StringComparer.Ordinal).ToArray();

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
    private readonly Func<long>? _utcTicks;
    private readonly object _streamSync = new();
    private readonly Dictionary<string, W101ObservationSubscriber> _streamSubscribers = new(StringComparer.OrdinalIgnoreCase);
    internal MaelstromDataHub Hub => _hub;
    internal MaelstromDataHubInspector Inspector { get; }
    internal MaelstromDataHubObservationPump ObservationPump { get; }
    internal MaelstromCapabilityRegistry Registry { get; } = new();
    internal OnboardingRegistry Onboarding { get; } = new();

    internal MaelstromCapabilityRouter(
        MaelstromDataHub hub,
        MaelstromDataHubObservationPump? observationPump = null,
        Func<long>? utcTicks = null)
    {
        _hub = hub ?? throw new ArgumentNullException(nameof(hub));
        _utcTicks = utcTicks;
        Inspector = new MaelstromDataHubInspector(hub);
        ObservationPump = observationPump ?? new MaelstromDataHubObservationPump(hub);
        RegisterBuiltins();
    }

    private void RegisterBuiltins()
    {
        Registry.Register(
            new("data.borrow", "Data", false, "Borrow an immutable, epoch-stamped truth snapshot from MaelstromDataHub."),
            (_, borrow, _, _) => Task.FromResult(new CapabilityOutcome(true, "data.borrow", "borrowed", borrow, borrow)));

        Registry.Register(
            new("data.domains", "Data", false, "Borrow a topic-filtered projection of the 6 categorized Maelstrom Data Service domains (Context, Knowledge, Intent, Resources, Actions, Governance)."),
            (req, borrow, _, _) => Task.FromResult(RouteDataDomains(req, borrow)));

        Registry.Register(
            new("data.inspect", "Data", false, "Inspect live MaelstromDataHub 6-domain state, event counters, and recent DataTopic.All transitions."),
            (req, borrow, _, _) => Task.FromResult(RouteDataInspect(req, borrow)));

        Registry.Register(
            new("data.poll-telemetry", "Data", false, "Poll read-only W101TelemetryService (if authorized) and ingest fresh context/resources into MaelstromDataHub."),
            (req, borrow, _, _) => Task.FromResult(RouteDataPollTelemetry(req, borrow)));

        Registry.Register(
            new("data.publish-intent", "Data", false, "Publish or update DataTopic.Intent directly in MaelstromDataHub."),
            (req, borrow, _, _) => Task.FromResult(RouteDataPublishIntent(req, borrow)));

        Registry.Register(
            new("data.publish-governance", "Data", false, "Publish or update DataTopic.Governance policy or safety flags in MaelstromDataHub."),
            (req, borrow, _, _) => Task.FromResult(RouteDataPublishGovernance(req, borrow)));

        Registry.Register(
            new("data.amber-spellement-plan", "Data", false, "Plan Fire/Life Amber gathering routes and PathA spellement upgrade priorities for Questing or Farming via Rust FFI."),
            (req, borrow, _, _) => Task.FromResult(RouteDataAmberSpellementPlan(req, borrow)));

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
            (req, borrow, nowTicks, _) => Task.FromResult(RouteProgressionEvaluate(req, borrow, nowTicks)));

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
            new("pet.evaluate", "Minigame", false, "Evaluate all Pet Pavilion mini-games (DanceGame, MazeGame, GobblerDrop, CannonGame, GrumpyGobblers, ChooChooZoo) via Rust FFI."),
            (req, borrow, _, _) => Task.FromResult(RoutePetGameEvaluate(req, borrow)));

        Registry.Register(
            new("minigame.evaluate", "Minigame", false, "Evaluate all Fairgrounds mini-games (PotionMotion, Conjuration, SorceryStones, ChooChooZoo, DuelingDiego, DoodleDug, SkullRiders, HotShots) via Rust FFI."),
            (req, borrow, _, _) => Task.FromResult(RouteMinigameEvaluate(req, borrow)));

        Registry.Register(
            new("housing.plan-garden-circle", "Housing", false, "Plan Single-Layer Advanced-Movement 69/68/66/60/56 Circle Garden setups (center target anchor, tucked Likes, Enchanted Soil) via Rust FFI."),
            (req, borrow, _, _) => Task.FromResult(RoutePlanGardenCircle(req, borrow)));

        Registry.Register(
            new("daily.plan-circuit", "Progression", false, "Plan multi-wizard daily account sweep (UKP Wilt-Revive scheduling, Blacksmith's Fjord forge harvest, Shared Bank Amber consolidation, pre-logout Energy gear equip) via Rust FFI."),
            (req, borrow, _, _) => Task.FromResult(RoutePlanDailyCircuit(req, borrow)));

        Registry.Register(
            new("autopilot.evaluate-tick", "Progression", false, "Evaluate closed-loop Quest, Auto-Battle, Dungeon, Reagent, Cantrip, and Side-Activity tick via Rust AutopilotOrchestrator FFI."),
            (req, borrow, _, _) => Task.FromResult(RouteEvaluateAutopilotTick(req, borrow)));

        Registry.Register(
            new("estate.plan-tapestry", "Housing", false, "Plan housing Tapestry fast-travel and Castle Magic trigger dispatch via Rust CastleMagicAndEstateOrchestrator FFI."),
            (req, borrow, _, _) => Task.FromResult(RoutePlanEstateTapestry(req, borrow)));

        Registry.Register(
            new("world.classify-prompt", "Vision", false, "Classify Overworld interact prompt text (ReagentHarvest, SilverChestPuzzle, WoodenChestLoot, NpcTalk, CrownShopPurchase) via Rust FFI."),
            (req, borrow, _, _) => Task.FromResult(RouteClassifyWorldPrompt(req, borrow)));

        Registry.Register(
            new("fishing.detect-splash", "Minigame", false, "Run Goertzel spectral + RMS fishing bobber splash detection over PCM float32 audio samples via Rust FFI."),
            (req, borrow, _, _) => Task.FromResult(RouteDetectFishingSplash(req, borrow)));

        Registry.Register(
            new("learn.distill-demonstration", "Learning", false, "Distill a recorded human walkthrough demonstration into Repeatable Tier-1 world_topology.json corridors/anchors and SpellbookCards."),
            (req, borrow, _, _) => Task.FromResult(RouteDistillDemonstration(req, borrow)));

        Registry.Register(
            new("learn.record-walkthrough", "Learning", false, "Record bounded passive/active walkthrough samples from DataBorrow and flush directly into learn.distill-demonstration."),
            (req, borrow, _, ct) => RouteRecordWalkthroughAsync(req, borrow, ct));

        _hub.PublishActions(a => a with
        {
            RegisteredCapabilities = Registry.List().Select(d => d.Name).ToArray(),
        });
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

        long nowTicks = _utcTicks?.Invoke() ?? DateTime.UtcNow.Ticks;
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
            worldTopologyJson: topologyToPersist,
            synthesizedCardsJson: borrow.SynthesizedCardsJson);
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
            string? anchorName = ExtractDistilledAnchorName(rawReq);
            if (!string.IsNullOrWhiteSpace(anchorName))
            {
                _hub.PublishKnowledge(k => k with
                {
                    DistilledAnchors = AppendDistinct(k.DistilledAnchors, anchorName),
                });
            }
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
            string? bossName = ExtractDistilledBossName(req.CombatTurnRequestJson);
            if (!string.IsNullOrWhiteSpace(bossName))
            {
                _hub.PublishKnowledge(k => k with
                {
                    DistilledEncounters = AppendDistinct(k.DistilledEncounters, bossName),
                });
            }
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

    private CapabilityOutcome RouteSilverChestSolve(CapabilityRequest req, DataBorrow borrow)
    {
        if (string.IsNullOrWhiteSpace(req.CombatTurnRequestJson))
            return new(false, req.Capability, "missing-silver-chest-request-json", borrow);

        string planJson = MaelstromRustBridge.SolveSilverChestJson(req.CombatTurnRequestJson);
        bool ok = !string.IsNullOrWhiteSpace(planJson) && !planJson.Contains("\"error\"", StringComparison.Ordinal);
        if (ok)
        {
            string? planKind = TryGetJsonVariantKind(planJson);
            bool chestOpen = planKind is not ("DismissChestReward" or "AbortChestCooldown" or "UnsolvableGrid");
            _hub.PublishContext(c => c with { SilverChestOpen = chestOpen });
            _hub.PublishActions(a => a with
            {
                LastReceiptAction = req.Capability,
                LastReceiptAccepted = true,
                LastReceiptReleased = true,
                LastReceiptSummary = "solved-silver-chest",
            });
        }
        return new(ok, req.Capability, ok ? "solved-silver-chest" : "silver-chest-solve-failed", _hub.Borrow(), planJson);
    }

    private CapabilityOutcome RouteFishingEvaluate(CapabilityRequest req, DataBorrow borrow)
    {
        if (string.IsNullOrWhiteSpace(req.CombatTurnRequestJson))
            return new(false, req.Capability, "missing-fishing-request-json", borrow);

        string decJson = MaelstromRustBridge.EvaluateFishingStepJson(req.CombatTurnRequestJson);
        bool ok = !string.IsNullOrWhiteSpace(decJson) && !decJson.Contains("\"error\"", StringComparison.Ordinal);
        if (ok)
        {
            string? decKind = TryGetJsonVariantKind(decJson);
            bool pondActive = decKind is not ("DismissCatchReward" or "HaltEnergyDepleted");
            _hub.PublishContext(c => c with { FishingPondActive = pondActive });
            _hub.PublishActions(a => a with
            {
                LastReceiptAction = req.Capability,
                LastReceiptAccepted = true,
                LastReceiptReleased = true,
                LastReceiptSummary = "evaluated-fishing-step",
            });
        }
        return new(ok, req.Capability, ok ? "evaluated-fishing-step" : "fishing-eval-failed", _hub.Borrow(), decJson);
    }

    private CapabilityOutcome RoutePetGameEvaluate(CapabilityRequest req, DataBorrow borrow)
    {
        if (string.IsNullOrWhiteSpace(req.CombatTurnRequestJson))
            return new(false, req.Capability, "missing-pet-game-request-json", borrow);

        string decJson = MaelstromRustBridge.EvaluatePetGameJson(req.CombatTurnRequestJson);
        bool ok = !string.IsNullOrWhiteSpace(decJson) && !decJson.Contains("\"error\"", StringComparison.Ordinal);
        if (ok)
        {
            _hub.PublishActions(a => a with
            {
                LastReceiptAction = req.Capability,
                LastReceiptAccepted = true,
                LastReceiptReleased = true,
                LastReceiptSummary = "evaluated-pet-game-step",
            });
        }
        return new(ok, req.Capability, ok ? "evaluated-pet-game-step" : "pet-game-eval-failed", _hub.Borrow(), decJson);
    }

    private CapabilityOutcome RouteMinigameEvaluate(CapabilityRequest req, DataBorrow borrow)
    {
        if (string.IsNullOrWhiteSpace(req.CombatTurnRequestJson))
            return new(false, req.Capability, "missing-minigame-request-json", borrow);

        string decJson = MaelstromRustBridge.EvaluateMinigameJson(req.CombatTurnRequestJson);
        bool ok = !string.IsNullOrWhiteSpace(decJson) && !decJson.Contains("\"error\"", StringComparison.Ordinal);
        if (ok)
        {
            _hub.PublishActions(a => a with
            {
                LastReceiptAction = req.Capability,
                LastReceiptAccepted = true,
                LastReceiptReleased = true,
                LastReceiptSummary = "evaluated-minigame-step",
            });
        }
        return new(ok, req.Capability, ok ? "evaluated-minigame-step" : "minigame-eval-failed", _hub.Borrow(), decJson);
    }

    private CapabilityOutcome RoutePlanGardenCircle(CapabilityRequest req, DataBorrow borrow)
    {
        string reqJson = string.IsNullOrWhiteSpace(req.CombatTurnRequestJson) ? "{}" : req.CombatTurnRequestJson;
        string planJson = MaelstromRustBridge.PlanGardenCircleJson(reqJson);
        bool ok = !string.IsNullOrWhiteSpace(planJson) && !planJson.Contains("\"error\"", StringComparison.Ordinal);
        if (ok)
        {
            _hub.PublishActions(a => a with
            {
                LastReceiptAction = req.Capability,
                LastReceiptAccepted = true,
                LastReceiptReleased = true,
                LastReceiptSummary = "planned-garden-circle",
            });
        }
        return new(ok, req.Capability, ok ? "planned-garden-circle" : "garden-circle-plan-failed", _hub.Borrow(), planJson);
    }

    private CapabilityOutcome RoutePlanDailyCircuit(CapabilityRequest req, DataBorrow borrow)
    {
        if (string.IsNullOrWhiteSpace(req.CombatTurnRequestJson))
            return new(false, req.Capability, "missing-daily-circuit-request-json", borrow);

        string planJson = MaelstromRustBridge.PlanDailyCircuitJson(req.CombatTurnRequestJson);
        bool ok = !string.IsNullOrWhiteSpace(planJson) && !planJson.Contains("\"error\"", StringComparison.Ordinal);
        if (ok)
        {
            _hub.PublishActions(a => a with
            {
                LastReceiptAction = req.Capability,
                LastReceiptAccepted = true,
                LastReceiptReleased = true,
                LastReceiptSummary = "planned-daily-circuit",
            });
        }
        return new(ok, req.Capability, ok ? "planned-daily-circuit" : "daily-circuit-plan-failed", _hub.Borrow(), planJson);
    }

    private CapabilityOutcome RouteEvaluateAutopilotTick(CapabilityRequest req, DataBorrow borrow)
    {
        if (string.IsNullOrWhiteSpace(req.CombatTurnRequestJson))
            return new(false, req.Capability, "missing-autopilot-tick-request-json", borrow);

        string payload = EnrichNavigationRequestWithTopology(req.CombatTurnRequestJson, borrow, req.WorldTopologyJson);
        string decJson = MaelstromRustBridge.EvaluateAutopilotTickJson(payload);
        bool ok = !string.IsNullOrWhiteSpace(decJson) && !decJson.Contains("\"error\"", StringComparison.Ordinal);
        if (ok)
        {
            _hub.PublishActions(a => a with
            {
                LastReceiptAction = req.Capability,
                LastReceiptAccepted = true,
                LastReceiptReleased = true,
                LastReceiptSummary = "evaluated-autopilot-tick",
            });
        }
        return new(ok, req.Capability, ok ? "evaluated-autopilot-tick" : "autopilot-tick-eval-failed", _hub.Borrow(), decJson);
    }

    private CapabilityOutcome RoutePlanEstateTapestry(CapabilityRequest req, DataBorrow borrow)
    {
        string rawReq = string.IsNullOrWhiteSpace(req.CombatTurnRequestJson)
            ? "{}"
            : req.CombatTurnRequestJson!;
        string planJson = MaelstromRustBridge.PlanEstateTapestryJson(rawReq);
        bool ok = !string.IsNullOrWhiteSpace(planJson) && !planJson.Contains("\"error\"", StringComparison.Ordinal);
        if (ok)
        {
            _hub.PublishActions(a => a with
            {
                LastReceiptAction = req.Capability,
                LastReceiptAccepted = true,
                LastReceiptReleased = true,
                LastReceiptSummary = "planned-estate-tapestry",
            });
        }
        return new(ok, req.Capability, ok ? "planned-estate-tapestry" : "estate-tapestry-plan-failed", _hub.Borrow(), planJson);
    }

    private CapabilityOutcome RouteClassifyWorldPrompt(CapabilityRequest req, DataBorrow borrow)
    {
        string rawReq = !string.IsNullOrWhiteSpace(req.CombatTurnRequestJson)
            ? req.CombatTurnRequestJson!
            : JsonSerializer.Serialize(new { prompt_text = req.Label ?? string.Empty });
        string outJson = MaelstromRustBridge.ClassifyWorldPromptJson(rawReq);
        bool ok = !string.IsNullOrWhiteSpace(outJson) && !outJson.Contains("\"error\"", StringComparison.Ordinal);
        return new(ok, req.Capability, ok ? "classified-world-prompt" : "world-prompt-classify-failed", borrow, outJson);
    }

    private CapabilityOutcome RouteDetectFishingSplash(CapabilityRequest req, DataBorrow borrow)
    {
        if (string.IsNullOrWhiteSpace(req.CombatTurnRequestJson))
            return new(false, req.Capability, "missing-splash-detect-request-json", borrow);

        string decJson = MaelstromRustBridge.DetectFishingSplashJson(req.CombatTurnRequestJson);
        bool ok = !string.IsNullOrWhiteSpace(decJson) && !decJson.Contains("\"error\"", StringComparison.Ordinal);
        if (ok)
        {
            _hub.PublishActions(a => a with
            {
                LastReceiptAction = req.Capability,
                LastReceiptAccepted = true,
                LastReceiptReleased = true,
                LastReceiptSummary = "evaluated-fishing-splash",
            });
        }
        return new(ok, req.Capability, ok ? "evaluated-fishing-splash" : "splash-detect-failed", _hub.Borrow(), decJson);
    }

    private static string? TryGetJsonVariantKind(string json)
    {
        try
        {
            using var doc = JsonDocument.Parse(json);
            var root = doc.RootElement;
            if (root.ValueKind == JsonValueKind.String)
                return root.GetString();
            if (root.ValueKind == JsonValueKind.Object)
            {
                foreach (var prop in root.EnumerateObject())
                    return prop.Name;
            }
        }
        catch (JsonException)
        {
        }
        return null;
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
                using var doc = JsonDocument.Parse(outJson);
                if (doc.RootElement.TryGetProperty("updated_topology_pack", out var packEl))
                {
                    string topologyJson = packEl.GetRawText();
                    _hub.PublishWorldTopologyPack(topologyJson);
                    if (!string.IsNullOrWhiteSpace(req.AssetDirectory))
                    {
                        string fullDir = Path.GetFullPath(req.AssetDirectory);
                        Directory.CreateDirectory(fullDir);
                        File.WriteAllText(Path.Combine(fullDir, "world_topology.json"), topologyJson);
                    }
                }

                if (doc.RootElement.TryGetProperty("synthesized_cards", out var cardsEl))
                {
                    string cardsJson = cardsEl.GetRawText();
                    _hub.PublishSynthesizedCards(cardsJson);
                    if (!string.IsNullOrWhiteSpace(req.AssetDirectory))
                    {
                        string fullDir = Path.GetFullPath(req.AssetDirectory);
                        Directory.CreateDirectory(fullDir);
                        File.WriteAllText(Path.Combine(fullDir, "synthesized_cards.json"), cardsJson);
                    }
                }

                if (doc.RootElement.TryGetProperty("anchors_distilled", out var anchorsEl) &&
                    anchorsEl.TryGetInt32(out int anchorsDistilled) &&
                    anchorsDistilled > 0)
                {
                    string? sessionName = ExtractDemonstrationSessionName(rawReq, req.Label);
                    if (!string.IsNullOrWhiteSpace(sessionName))
                    {
                        _hub.PublishKnowledge(k => k with
                        {
                            DistilledAnchors = AppendDistinct(k.DistilledAnchors, sessionName),
                        });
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
        var manifest = OnboardingRegistry.LoadPack(req.AssetDirectory, _hub.Vision.Anchors, _hub, Registry);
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

    private CapabilityOutcome RouteProgressionEvaluate(CapabilityRequest req, DataBorrow borrow, long nowTicks)
    {
        string payload = !string.IsNullOrWhiteSpace(req.CombatTurnRequestJson)
            ? req.CombatTurnRequestJson
            : W101ProgressionConductorOperation.BuildProgressionRequestFromBorrow(borrow, nowUtcTicks: nowTicks);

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

    private static CapabilityOutcome RouteDataDomains(CapabilityRequest req, DataBorrow borrow)
    {
        if (!TryParseTopicMask(req.Label, req.CombatTurnRequestJson, out var mask, out var errorReason))
        {
            return new(false, req.Capability, errorReason!, borrow);
        }

        var projection = new Dictionary<string, object?>
        {
            ["sequence"] = borrow.Sequence,
            ["topic_mask"] = (uint)mask,
        };

        if ((mask & DataTopic.Context) != 0)
            projection["context"] = borrow.ContextDomain;
        if ((mask & DataTopic.Knowledge) != 0)
            projection["knowledge"] = borrow.KnowledgeDomain;
        if ((mask & DataTopic.Intent) != 0)
            projection["intent"] = borrow.IntentDomain;
        if ((mask & DataTopic.Resources) != 0)
            projection["resources"] = borrow.ResourcesDomain;
        if ((mask & DataTopic.Actions) != 0)
            projection["actions"] = borrow.ActionsDomain;
        if ((mask & DataTopic.Governance) != 0)
            projection["governance"] = borrow.GovernanceDomain;

        string json = JsonSerializer.Serialize(projection, MaelstromDataHub.DataDomainJsonOptions);
        return new(true, req.Capability, "borrowed-data-domains", borrow, json);
    }

    private CapabilityOutcome RouteDataInspect(CapabilityRequest req, DataBorrow borrow)
    {
        int maxEvents = 16;
        bool textFormat = string.Equals(req.RouteFormat, "text", StringComparison.OrdinalIgnoreCase) ||
                          string.Equals(req.Label, "text", StringComparison.OrdinalIgnoreCase);

        if (!string.IsNullOrWhiteSpace(req.CombatTurnRequestJson))
        {
            try
            {
                using var doc = JsonDocument.Parse(req.CombatTurnRequestJson);
                if (doc.RootElement.ValueKind != JsonValueKind.Object)
                    return new(false, req.Capability, "malformed-data-inspect-request-json", borrow);

                if (doc.RootElement.TryGetProperty("max_events", out var maxEl) && maxEl.TryGetInt32(out int parsedMax))
                {
                    maxEvents = parsedMax;
                }
                if (doc.RootElement.TryGetProperty("format", out var fmtEl) &&
                    fmtEl.ValueKind == JsonValueKind.String &&
                    string.Equals(fmtEl.GetString(), "text", StringComparison.OrdinalIgnoreCase))
                {
                    textFormat = true;
                }
            }
            catch (JsonException)
            {
                return new(false, req.Capability, "malformed-data-inspect-request-json", borrow);
            }
        }

        string payload = textFormat
            ? Inspector.BuildSummaryText(borrow)
            : Inspector.BuildReportJson(borrow, maxEvents);
        return new(true, req.Capability, "inspected-data-hub", borrow, payload);
    }

    private CapabilityOutcome RouteDataPollTelemetry(CapabilityRequest req, DataBorrow borrow)
    {
        string targetId = string.IsNullOrWhiteSpace(req.Label) ? "wizard101" : req.Label!;
        if (!string.IsNullOrWhiteSpace(req.RouteInput))
        {
            string dir = Path.GetFullPath(req.RouteInput);
            if (!Directory.Exists(dir))
            {
                return new(false, req.Capability, "stream-directory-not-found", _hub.Borrow());
            }

            W101ObservationSubscriber subscriber;
            lock (_streamSync)
            {
                if (!_streamSubscribers.TryGetValue(dir, out subscriber!))
                {
                    subscriber = new W101ObservationSubscriber(dir);
                    _streamSubscribers[dir] = subscriber;
                }
            }

            int ingestedStream = subscriber.PollInto(ObservationPump, targetId);
            return new(
                ingestedStream > 0,
                req.Capability,
                ingestedStream > 0 ? $"ingested-stream-observations:{ingestedStream}" : "no-new-stream-observations",
                _hub.Borrow());
        }

        bool ingested = ObservationPump.PollW101TelemetryService(targetId);
        return new(
            ingested,
            req.Capability,
            ingested ? "ingested-w101-telemetry" : "telemetry-unavailable-or-unauthorized",
            _hub.Borrow());
    }

    private CapabilityOutcome RouteDataAmberSpellementPlan(CapabilityRequest req, DataBorrow borrow)
    {
        string rawReq = string.IsNullOrWhiteSpace(req.CombatTurnRequestJson)
            ? "{}"
            : req.CombatTurnRequestJson!;
        string planJson = MaelstromRustBridge.PlanAmberSpellementsJson(rawReq);
        bool ok = !string.IsNullOrWhiteSpace(planJson) && !planJson.Contains("\"error\"", StringComparison.Ordinal);
        if (ok)
        {
            try
            {
                using var doc = JsonDocument.Parse(planJson);
                if (doc.RootElement.TryGetProperty("recommended_deck_tag", out var tagEl) &&
                    tagEl.ValueKind == JsonValueKind.String &&
                    !string.IsNullOrWhiteSpace(tagEl.GetString()))
                {
                    string deckTag = tagEl.GetString()!;
                    _hub.PublishIntent(cur => cur with { TargetDeckTag = deckTag });
                }
            }
            catch (JsonException)
            {
            }
        }
        return new(
            ok,
            req.Capability,
            ok ? "planned-amber-spellements" : "amber-spellement-plan-failed",
            _hub.Borrow(),
            planJson);
    }

    private CapabilityOutcome RouteDataPublishIntent(CapabilityRequest req, DataBorrow borrow)
    {
        if (string.IsNullOrWhiteSpace(req.CombatTurnRequestJson))
            return new(false, req.Capability, "missing-intent-update-json", borrow);

        try
        {
            using var doc = JsonDocument.Parse(req.CombatTurnRequestJson);
            if (doc.RootElement.ValueKind != JsonValueKind.Object)
                return new(false, req.Capability, "malformed-intent-update-json", borrow);

            var root = doc.RootElement;
            double[]? detourXyz = TryReadDoubleArray(root, "detour_origin_xyz", "DetourOriginXyz", out bool hasDetourXyz);
            IReadOnlyList<string[]>? blockedEdges = TryReadEdgeList(root, "blocked_navigation_edges", "BlockedNavigationEdges", out bool hasBlockedEdges);

            var updatedBorrow = _hub.PublishIntent(cur => MergeIntentSnapshot(
                cur,
                root,
                hasDetourXyz,
                detourXyz,
                hasBlockedEdges,
                blockedEdges));
            string json = JsonSerializer.Serialize(updatedBorrow.IntentDomain, MaelstromDataHub.DataDomainJsonOptions);
            return new(true, req.Capability, "published-intent", updatedBorrow, json);
        }
        catch (JsonException)
        {
            return new(false, req.Capability, "malformed-intent-update-json", borrow);
        }
    }

    private CapabilityOutcome RouteDataPublishGovernance(CapabilityRequest req, DataBorrow borrow)
    {
        if (string.IsNullOrWhiteSpace(req.CombatTurnRequestJson))
            return new(false, req.Capability, "missing-governance-update-json", borrow);

        try
        {
            using var doc = JsonDocument.Parse(req.CombatTurnRequestJson);
            if (doc.RootElement.ValueKind != JsonValueKind.Object)
                return new(false, req.Capability, "malformed-governance-update-json", borrow);

            var root = doc.RootElement;
            var updatedBorrow = _hub.PublishGovernance(cur => MergeGovernanceSnapshot(cur, root));
            string json = JsonSerializer.Serialize(updatedBorrow.GovernanceDomain, MaelstromDataHub.DataDomainJsonOptions);
            return new(true, req.Capability, "published-governance", updatedBorrow, json);
        }
        catch (JsonException)
        {
            return new(false, req.Capability, "malformed-governance-update-json", borrow);
        }
    }

    private static bool TryParseTopicMask(
        string? label,
        string? requestJson,
        out DataTopic mask,
        out string? errorReason)
    {
        mask = DataTopic.None;
        errorReason = null;
        bool hasAnyFilter = false;

        if (!string.IsNullOrWhiteSpace(requestJson))
        {
            try
            {
                using var doc = JsonDocument.Parse(requestJson);
                if (doc.RootElement.ValueKind != JsonValueKind.Object)
                {
                    errorReason = "malformed-data-domains-request-json";
                    return false;
                }

                if (doc.RootElement.TryGetProperty("topics", out var topicsEl))
                {
                    if (topicsEl.ValueKind == JsonValueKind.Array)
                    {
                        foreach (var item in topicsEl.EnumerateArray())
                        {
                            if (item.ValueKind != JsonValueKind.String || item.GetString() is not { } token)
                            {
                                errorReason = "malformed-data-domains-topics";
                                return false;
                            }
                            if (!TryParseDataTopicToken(token, out var parsed))
                            {
                                errorReason = $"unknown-data-topic:{token}";
                                return false;
                            }
                            mask |= parsed;
                            hasAnyFilter = true;
                        }
                    }
                    else if (topicsEl.ValueKind == JsonValueKind.String)
                    {
                        if (!TryAccumulateTopicCsv(topicsEl.GetString(), ref mask, ref hasAnyFilter, out errorReason))
                            return false;
                    }
                    else if (topicsEl.ValueKind != JsonValueKind.Null)
                    {
                        errorReason = "malformed-data-domains-topics";
                        return false;
                    }
                }
            }
            catch (JsonException)
            {
                errorReason = "malformed-data-domains-request-json";
                return false;
            }
        }

        if (!hasAnyFilter && !string.IsNullOrWhiteSpace(label))
        {
            if (!TryAccumulateTopicCsv(label, ref mask, ref hasAnyFilter, out errorReason))
                return false;
        }

        if (!hasAnyFilter)
            mask = DataTopic.All;

        return true;
    }

    private static bool TryAccumulateTopicCsv(
        string? csv,
        ref DataTopic mask,
        ref bool hasAnyFilter,
        out string? errorReason)
    {
        errorReason = null;
        if (string.IsNullOrWhiteSpace(csv))
            return true;

        foreach (string token in csv.Split(',', StringSplitOptions.RemoveEmptyEntries | StringSplitOptions.TrimEntries))
        {
            if (!TryParseDataTopicToken(token, out var parsed))
            {
                errorReason = $"unknown-data-topic:{token}";
                return false;
            }
            mask |= parsed;
            hasAnyFilter = true;
        }
        return true;
    }

    private static bool TryParseDataTopicToken(string token, out DataTopic topic)
    {
        switch (token.Trim().ToLowerInvariant())
        {
            case "context":
                topic = DataTopic.Context;
                return true;
            case "knowledge":
                topic = DataTopic.Knowledge;
                return true;
            case "intent":
                topic = DataTopic.Intent;
                return true;
            case "resources":
                topic = DataTopic.Resources;
                return true;
            case "actions":
                topic = DataTopic.Actions;
                return true;
            case "governance":
                topic = DataTopic.Governance;
                return true;
            case "all":
                topic = DataTopic.All;
                return true;
            case "none":
                topic = DataTopic.None;
                return true;
            default:
                topic = DataTopic.None;
                return false;
        }
    }

    private static DataIntentSnapshot MergeIntentSnapshot(
        DataIntentSnapshot cur,
        JsonElement root,
        bool hasDetourXyz,
        double[]? detourXyz,
        bool hasBlockedEdges,
        IReadOnlyList<string[]>? blockedEdges) =>
        cur with
        {
            Revision = ReadLongOrKeep(root, "revision", "Revision", cur.Revision),
            ProgressionStage = ReadStringOrKeep(root, "progression_stage", "ProgressionStage", cur.ProgressionStage),
            ActiveQuestObjective = ReadNullableStringOrKeep(root, "active_quest_objective", "ActiveQuestObjective", cur.ActiveQuestObjective),
            ActiveQuestZone = ReadNullableStringOrKeep(root, "active_quest_zone", "ActiveQuestZone", cur.ActiveQuestZone),
            ActiveQuestTarget = ReadNullableStringOrKeep(root, "active_quest_target", "ActiveQuestTarget", cur.ActiveQuestTarget),
            ActiveQuestAction = ReadNullableStringOrKeep(root, "active_quest_action", "ActiveQuestAction", cur.ActiveQuestAction),
            ActiveMilestone = ReadNullableStringOrKeep(root, "active_milestone", "ActiveMilestone", cur.ActiveMilestone),
            TargetDeckTag = ReadStringOrKeep(root, "target_deck_tag", "TargetDeckTag", cur.TargetDeckTag),
            TargetEnemySchool = ReadNullableStringOrKeep(root, "target_enemy_school", "TargetEnemySchool", cur.TargetEnemySchool),
            InMaintenanceDetour = ReadBoolOrKeep(root, "in_maintenance_detour", "InMaintenanceDetour", cur.InMaintenanceDetour),
            DetourOriginZone = ReadNullableStringOrKeep(root, "detour_origin_zone", "DetourOriginZone", cur.DetourOriginZone),
            DetourOriginXyz = hasDetourXyz ? detourXyz : cur.DetourOriginXyz,
            DetourMarkPlaced = ReadBoolOrKeep(root, "detour_mark_placed", "DetourMarkPlaced", cur.DetourMarkPlaced),
            DetourReason = ReadNullableStringOrKeep(root, "detour_reason", "DetourReason", cur.DetourReason),
            ActiveDungeonName = ReadNullableStringOrKeep(root, "active_dungeon_name", "ActiveDungeonName", cur.ActiveDungeonName),
            CurrentDungeonFloor = ReadIntOrKeep(root, "current_dungeon_floor", "CurrentDungeonFloor", cur.CurrentDungeonFloor),
            TotalDungeonFloors = ReadIntOrKeep(root, "total_dungeon_floors", "TotalDungeonFloors", cur.TotalDungeonFloors),
            CurrentDungeonFloorCleared = ReadBoolOrKeep(root, "current_dungeon_floor_cleared", "CurrentDungeonFloorCleared", cur.CurrentDungeonFloorCleared),
            BlockedNavigationEdges = hasBlockedEdges ? blockedEdges : cur.BlockedNavigationEdges,
            ConsecutiveNavStalls = ReadIntOrKeep(root, "consecutive_nav_stalls", "ConsecutiveNavStalls", cur.ConsecutiveNavStalls),
        };

    private static DataGovernanceSnapshot MergeGovernanceSnapshot(DataGovernanceSnapshot cur, JsonElement root) =>
        cur with
        {
            Revision = ReadLongOrKeep(root, "revision", "Revision", cur.Revision),
            OperatingMode = ReadStringOrKeep(root, "operating_mode", "OperatingMode", cur.OperatingMode),
            DispatchState = ReadStringOrKeep(root, "dispatch_state", "DispatchState", cur.DispatchState),
            PauseTrigger = ReadStringOrKeep(root, "pause_trigger", "PauseTrigger", cur.PauseTrigger),
            MayDispatch = ReadBoolOrKeep(root, "may_dispatch", "MayDispatch", cur.MayDispatch),
            ExplicitLatch = ReadBoolOrKeep(root, "explicit_latch", "ExplicitLatch", cur.ExplicitLatch),
            QuietElapsedMs = ReadDoubleOrKeep(root, "quiet_elapsed_ms", "QuietElapsedMs", cur.QuietElapsedMs),
            CountdownRemainingMs = ReadDoubleOrKeep(root, "countdown_remaining_ms", "CountdownRemainingMs", cur.CountdownRemainingMs),
            RecoveryRequired = ReadBoolOrKeep(root, "recovery_required", "RecoveryRequired", cur.RecoveryRequired),
            RecoveryPhase = ReadStringOrKeep(root, "recovery_phase", "RecoveryPhase", cur.RecoveryPhase),
            CrownPromptsBlocked = ReadIntOrKeep(root, "crown_prompts_blocked", "CrownPromptsBlocked", cur.CrownPromptsBlocked),
            SnackFeedingAuthorized = ReadBoolOrKeep(root, "snack_feeding_authorized", "SnackFeedingAuthorized", cur.SnackFeedingAuthorized),
            AllowBackendMemoryReads = ReadBoolOrKeep(root, "allow_backend_memory_reads", "AllowBackendMemoryReads", cur.AllowBackendMemoryReads),
            AllowBackendHooks = ReadBoolOrKeep(root, "allow_backend_hooks", "AllowBackendHooks", cur.AllowBackendHooks),
        };

    private static bool TryGetJsonProperty(JsonElement obj, string snakeName, string pascalName, out JsonElement value)
    {
        foreach (var prop in obj.EnumerateObject())
        {
            if (prop.Name.Equals(snakeName, StringComparison.OrdinalIgnoreCase) ||
                prop.Name.Equals(pascalName, StringComparison.OrdinalIgnoreCase))
            {
                value = prop.Value;
                return true;
            }
        }
        value = default;
        return false;
    }

    private static string ReadStringOrKeep(JsonElement obj, string snakeName, string pascalName, string fallback) =>
        TryGetJsonProperty(obj, snakeName, pascalName, out var el) &&
        el.ValueKind == JsonValueKind.String &&
        el.GetString() is { } s
            ? s
            : fallback;

    private static string? ReadNullableStringOrKeep(JsonElement obj, string snakeName, string pascalName, string? fallback) =>
        TryGetJsonProperty(obj, snakeName, pascalName, out var el) &&
        el.ValueKind == JsonValueKind.String
            ? el.GetString()
            : fallback;

    private static bool ReadBoolOrKeep(JsonElement obj, string snakeName, string pascalName, bool fallback) =>
        TryGetJsonProperty(obj, snakeName, pascalName, out var el)
            ? el.ValueKind switch
            {
                JsonValueKind.True => true,
                JsonValueKind.False => false,
                _ => fallback,
            }
            : fallback;

    private static int ReadIntOrKeep(JsonElement obj, string snakeName, string pascalName, int fallback) =>
        TryGetJsonProperty(obj, snakeName, pascalName, out var el) &&
        el.ValueKind == JsonValueKind.Number &&
        el.TryGetInt32(out int val)
            ? val
            : fallback;

    private static long ReadLongOrKeep(JsonElement obj, string snakeName, string pascalName, long fallback) =>
        TryGetJsonProperty(obj, snakeName, pascalName, out var el) &&
        el.ValueKind == JsonValueKind.Number &&
        el.TryGetInt64(out long val)
            ? val
            : fallback;

    private static double ReadDoubleOrKeep(JsonElement obj, string snakeName, string pascalName, double fallback) =>
        TryGetJsonProperty(obj, snakeName, pascalName, out var el) &&
        el.ValueKind == JsonValueKind.Number &&
        el.TryGetDouble(out double val) &&
        double.IsFinite(val)
            ? val
            : fallback;

    private static double[]? TryReadDoubleArray(JsonElement obj, string snakeName, string pascalName, out bool hasNonNullArray)
    {
        hasNonNullArray = false;
        if (!TryGetJsonProperty(obj, snakeName, pascalName, out var el) || el.ValueKind != JsonValueKind.Array)
            return null;
        var parsed = JsonSerializer.Deserialize<double[]>(el.GetRawText(), MaelstromDataHub.DataDomainJsonOptions);
        if (parsed is not null)
            hasNonNullArray = true;
        return parsed;
    }

    private static IReadOnlyList<string[]>? TryReadEdgeList(JsonElement obj, string snakeName, string pascalName, out bool hasNonNullArray)
    {
        hasNonNullArray = false;
        if (!TryGetJsonProperty(obj, snakeName, pascalName, out var el) || el.ValueKind != JsonValueKind.Array)
            return null;
        var parsed = JsonSerializer.Deserialize<List<string[]>>(el.GetRawText(), MaelstromDataHub.DataDomainJsonOptions);
        if (parsed is not null)
            hasNonNullArray = true;
        return parsed;
    }

    private static IReadOnlyList<string> AppendDistinct(IReadOnlyList<string>? existing, string value)
    {
        if (string.IsNullOrWhiteSpace(value))
            return existing ?? Array.Empty<string>();
        var list = existing is null ? new List<string>() : new List<string>(existing);
        if (!list.Any(item => string.Equals(item, value, StringComparison.OrdinalIgnoreCase)))
            list.Add(value);
        return list;
    }

    private static string? ExtractDistilledAnchorName(string rawReq)
    {
        try
        {
            using var doc = JsonDocument.Parse(rawReq);
            if (doc.RootElement.ValueKind != JsonValueKind.Object)
                return null;
            if (doc.RootElement.TryGetProperty("target_name", out var tEl) && tEl.ValueKind == JsonValueKind.String)
            {
                string? targetName = tEl.GetString();
                if (!string.IsNullOrWhiteSpace(targetName))
                    return targetName;
            }
            if (doc.RootElement.TryGetProperty("zone", out var zEl) && zEl.ValueKind == JsonValueKind.String)
            {
                string? zone = zEl.GetString();
                if (!string.IsNullOrWhiteSpace(zone))
                    return zone;
            }
        }
        catch (JsonException)
        {
        }
        return null;
    }

    private static string? ExtractDistilledBossName(string? rawReq)
    {
        if (string.IsNullOrWhiteSpace(rawReq))
            return null;
        try
        {
            using var doc = JsonDocument.Parse(rawReq);
            if (doc.RootElement.ValueKind == JsonValueKind.Object &&
                doc.RootElement.TryGetProperty("observation", out var obsEl) &&
                obsEl.ValueKind == JsonValueKind.Object &&
                obsEl.TryGetProperty("boss_name", out var bossEl) &&
                bossEl.ValueKind == JsonValueKind.String)
            {
                string? bossName = bossEl.GetString();
                if (!string.IsNullOrWhiteSpace(bossName))
                    return bossName;
            }
        }
        catch (JsonException)
        {
        }
        return null;
    }

    private static string? ExtractDemonstrationSessionName(string rawReq, string? labelFallback)
    {
        try
        {
            using var doc = JsonDocument.Parse(rawReq);
            if (doc.RootElement.ValueKind == JsonValueKind.Object)
            {
                if (doc.RootElement.TryGetProperty("demonstration", out var demoEl) &&
                    demoEl.ValueKind == JsonValueKind.Object &&
                    demoEl.TryGetProperty("session_name", out var dsEl) &&
                    dsEl.ValueKind == JsonValueKind.String &&
                    !string.IsNullOrWhiteSpace(dsEl.GetString()))
                {
                    return dsEl.GetString();
                }

                if (doc.RootElement.TryGetProperty("session_name", out var sEl) &&
                    sEl.ValueKind == JsonValueKind.String &&
                    !string.IsNullOrWhiteSpace(sEl.GetString()))
                {
                    return sEl.GetString();
                }
            }
        }
        catch (JsonException)
        {
        }
        return string.IsNullOrWhiteSpace(labelFallback) ? null : labelFallback;
    }
}
