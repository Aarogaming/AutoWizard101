using System.Text.Json;
using ProjectMaelstrom.Data;
using ProjectMaelstrom.Routing;

namespace ProjectMaelstrom.Utilities;

/// <summary>
/// Single recorded observation frame in an offline progression &amp; navigation replay trace.
/// </summary>
internal sealed record W101ProgressionReplayFrame(
    string FrameId,
    string Zone,
    double X,
    double Y,
    double Z,
    double YawRad,
    long TransitionEpoch,
    bool Loading,
    IReadOnlyList<string> MetaTags,
    IReadOnlyDictionary<string, JsonElement> Facts,
    W101ObservedCombatAnomaly? DistillCombatAnomaly = null,
    bool DistillArrivedQuestTarget = false,
    string StepKind = "progression",
    string? StepPayloadJson = null);

/// <summary>
/// Self-contained JSON trace replayed deterministically by <see cref="W101ProgressionReplayRunner"/>
/// with zero desktop input.
/// </summary>
internal sealed record W101ProgressionReplayTrace(
    int SchemaVersion,
    string TraceId,
    string WizardSchool,
    string InitialDeckTag,
    IReadOnlyList<W101ProgressionReplayFrame> Frames,
    string? WorldTopologyPackJson = null,
    string? CombatKnowledgePackJson = null);

/// <summary>
/// Audited per-frame decision record produced by <see cref="W101ProgressionReplayRunner"/>.
/// </summary>
internal sealed record W101ProgressionReplayStepReceipt(
    int Index,
    string FrameId,
    string Zone,
    long TransitionEpoch,
    string ProgressionStage,
    string ProgressionAction,
    string? PlannedNavigationLegKind,
    string? DungeonActionKind,
    string ActiveDeckTag,
    W101DetourBookmarkState? ActiveBookmark,
    string Rationale);

/// <summary>
/// Final report emitted by <see cref="W101ProgressionReplayRunner"/>.
/// </summary>
internal sealed record W101ProgressionReplayReport(
    string Authority,
    int SchemaVersion,
    string TraceId,
    bool Succeeded,
    int FrameCount,
    string FinalDeckTag,
    IReadOnlyList<string> DistilledTopologyAnchors,
    IReadOnlyList<string> DistilledCombatEncounters,
    IReadOnlyList<W101ProgressionReplayStepReceipt> Steps);

/// <summary>
/// Deterministic Offline Progression, Navigation, Dungeon, and Knowledge-Distillation Replay Runner.
/// Replays recorded <see cref="W101ProgressionReplayTrace"/> timelines through
/// <see cref="MaelstromDataHub"/> and <see cref="MaelstromCapabilityRouter"/> (<c>progression.evaluate</c>,
/// <c>nav.plan-leg</c>, <c>dungeon.evaluate</c>, <c>nav.distill-anchor</c>, <c>combat.distill-encounter</c>)
/// with zero desktop input or window handles.
/// </summary>
internal static class W101ProgressionReplayRunner
{
    internal const string Authority = "w101-progression-replay-v1";

    private static readonly JsonSerializerOptions JsonOpts = new(JsonSerializerDefaults.Web)
    {
        WriteIndented = true,
    };

    /// <summary>
    /// Replays a trace JSON file from disk and writes the audited report atomically to <paramref name="outputReportPath"/>.
    /// </summary>
    internal static async Task<W101ProgressionReplayReport> ReplayFilesAsync(
        string traceJsonPath,
        string outputReportPath,
        CancellationToken token = default)
    {
        ArgumentException.ThrowIfNullOrWhiteSpace(traceJsonPath);
        ArgumentException.ThrowIfNullOrWhiteSpace(outputReportPath);

        string rawTrace = await File.ReadAllTextAsync(Path.GetFullPath(traceJsonPath), token).ConfigureAwait(false);
        var report = await ReplayFromJsonAsync(rawTrace, token).ConfigureAwait(false);
        GameExperiments.WriteAtomic(Path.GetFullPath(outputReportPath), report);
        return report;
    }

    /// <summary>
    /// Replays a serialized <see cref="W101ProgressionReplayTrace"/> JSON string purely in memory.
    /// </summary>
    internal static async Task<W101ProgressionReplayReport> ReplayFromJsonAsync(
        string traceJson,
        CancellationToken token = default)
    {
        ArgumentException.ThrowIfNullOrWhiteSpace(traceJson);
        var trace = JsonSerializer.Deserialize<W101ProgressionReplayTrace>(traceJson, JsonOpts)
            ?? throw new InvalidDataException("Invalid W101ProgressionReplayTrace JSON.");
        return await ReplayAsync(trace, token).ConfigureAwait(false);
    }

    internal static async Task<W101ProgressionReplayReport> ReplayAsync(
        W101ProgressionReplayTrace trace,
        CancellationToken token = default)
    {
        ArgumentNullException.ThrowIfNull(trace);

        using var hub = new MaelstromDataHub();
        if (!string.IsNullOrWhiteSpace(trace.WorldTopologyPackJson))
            hub.PublishWorldTopologyPack(trace.WorldTopologyPackJson);
        if (!string.IsNullOrWhiteSpace(trace.CombatKnowledgePackJson))
            hub.PublishCombatKnowledgePack(trace.CombatKnowledgePackJson);

        var router = new MaelstromCapabilityRouter(hub);
        var session = new W101ProgressionSessionState
        {
            WizardSchool = string.IsNullOrWhiteSpace(trace.WizardSchool) ? "Fire" : trace.WizardSchool,
            ActiveDeckTag = string.IsNullOrWhiteSpace(trace.InitialDeckTag) ? "MobAoE" : trace.InitialDeckTag,
        };

        var receipts = new List<W101ProgressionReplayStepReceipt>(trace.Frames.Count);
        bool allOk = true;

        for (int i = 0; i < trace.Frames.Count; i++)
        {
            token.ThrowIfCancellationRequested();
            var frame = trace.Frames[i];
            long nowTicks = DateTime.UtcNow.Ticks + i * TimeSpan.TicksPerSecond;

            hub.PublishLoadingTransition(frame.Loading, nowTicks);
            if (!frame.Loading)
            {
                hub.PublishGrounding(new GroundingSnapshot(
                    SchemaVersion: 1,
                    TransitionEpoch: frame.TransitionEpoch,
                    Grounded: true,
                    PendingPostTransition: false,
                    Location: frame.Zone,
                    Source: "offline-replay",
                    MetaTags: frame.MetaTags ?? [],
                    SourceObservedUtcTicks: nowTicks,
                    GroundedUtcTicks: nowTicks,
                    IsStale: false,
                    EnergyRegenMonitorActive: false,
                    EnergyPercent: null,
                    ReflexRuns: 0,
                    ShortTermRuns: 0,
                    LongTermRuns: 0));
            }
            hub.PublishFacts(new JobFacts(
                "wizard101",
                "offline-replay-target",
                new DateTime(nowTicks, DateTimeKind.Utc),
                frame.Facts?.ToDictionary(k => k.Key, v => v.Value) ?? new Dictionary<string, JsonElement>(),
                "offline-replay"));

            var borrow = hub.Borrow();
            if (frame.Loading)
            {
                receipts.Add(new W101ProgressionReplayStepReceipt(
                    i,
                    frame.FrameId,
                    frame.Zone,
                    frame.TransitionEpoch,
                    "Loading",
                    "WaitLoading",
                    null,
                    null,
                    session.ActiveDeckTag,
                    session.ActiveDetourBookmark,
                    "Frame marked loading; holding action dispatch."));
                continue;
            }

            if (!string.IsNullOrWhiteSpace(frame.StepKind) &&
                !frame.StepKind.Equals("progression", StringComparison.OrdinalIgnoreCase))
            {
                string capability = frame.StepKind.ToLowerInvariant() switch
                {
                    "side" => "side.evaluate",
                    "fishing" => "fishing.evaluate",
                    "chest" => "chest.solve",
                    "pet" => "pet.evaluate",
                    "minigame" => "minigame.evaluate",
                    _ => frame.StepKind,
                };
                string reqJson = !string.IsNullOrWhiteSpace(frame.StepPayloadJson)
                    ? frame.StepPayloadJson
                    : (capability == "side.evaluate"
                        ? W101SideActivityOperation.BuildSideActivityRequestFromBorrow(borrow, session, new W101SideActivityOptions())
                        : "{}");
                var capOutcome = await router.DispatchAsync(
                    new CapabilityRequest(capability, CombatTurnRequestJson: reqJson),
                    token).ConfigureAwait(false);
                if (!capOutcome.Executed)
                {
                    allOk = false;
                    break;
                }
                string decJson = capOutcome.Payload as string ?? string.Empty;
                string variantKind = ExtractReplayVariantKind(decJson, capability);
                receipts.Add(new W101ProgressionReplayStepReceipt(
                    i,
                    frame.FrameId,
                    frame.Zone,
                    frame.TransitionEpoch,
                    $"Domain:{capability}",
                    variantKind,
                    capability,
                    null,
                    session.ActiveDeckTag,
                    session.ActiveDetourBookmark,
                    capOutcome.Reason));
                continue;
            }

            string progReq = W101ProgressionConductorOperation.BuildProgressionRequestFromBorrow(borrow, session, nowTicks);
            var progOutcome = await router.DispatchAsync(
                new CapabilityRequest("progression.evaluate", CombatTurnRequestJson: progReq),
                token).ConfigureAwait(false);
            var decision = W101ProgressionConductorOperation.ParseDecisionJson(progOutcome.Payload as string ?? string.Empty);
            if (decision is null)
            {
                allOk = false;
                break;
            }

            string? navLegKind = null;
            string? dungeonActionKind = null;
            bool inDungeon = (frame.MetaTags ?? []).Any(t =>
                t.Equals("dungeon", StringComparison.OrdinalIgnoreCase) ||
                t.Equals("instance", StringComparison.OrdinalIgnoreCase));

            if (decision.ActionKind == "SwapDeckProfile" &&
                decision.ActionPayload.ValueKind == JsonValueKind.Object &&
                decision.ActionPayload.TryGetProperty("to", out var toEl) &&
                toEl.GetString() is { Length: > 0 } nextTag)
            {
                session.ActiveDeckTag = nextTag;
            }

            if (inDungeon && decision.ActionKind is "NavigateAndInteract" or "EngageQuestMobs" or "EnterSigilInstance")
            {
                var (dungeonHp, dungeonMana) = MaelstromDataHub.ReadRecentObservedVitals(borrow, nowTicks);
                int dungeonPotions = Math.Max(0, MaelstromDataHub.ReadUsablePotions(frame.Facts) ?? borrow.ResourcesDomain?.Potions ?? 0);
                var dungeonReq = JsonSerializer.Serialize(new
                {
                    context = new
                    {
                        dungeon_name = frame.Zone,
                        current_floor_index = session.CurrentDungeonFloor,
                        total_expected_floors = 2,
                        is_boss_room = frame.Facts?.TryGetValue("dungeon.is_boss_room", out var br) == true && br.ValueKind == JsonValueKind.True,
                        boss_name = frame.Facts?.TryGetValue("dungeon.boss_name", out var bn) == true ? bn.GetString() : null,
                        boss_school = frame.Facts?.TryGetValue("dungeon.boss_school", out var bs) == true ? bs.GetString() : null,
                        wizard_school = session.WizardSchool,
                        active_deck_tag = session.ActiveDeckTag,
                        in_combat = (frame.MetaTags ?? []).Any(t => t.Equals("combat", StringComparison.OrdinalIgnoreCase)),
                        dialogue_open = frame.Facts?.TryGetValue("dialogue", out var dg) == true && dg.ValueKind == JsonValueKind.True,
                        health_ratio = dungeonHp,
                        mana_ratio = dungeonMana,
                        potions_available = dungeonPotions,
                    },
                });
                var dOutcome = await router.DispatchAsync(
                    new CapabilityRequest("dungeon.evaluate", CombatTurnRequestJson: dungeonReq),
                    token).ConfigureAwait(false);
                if (dOutcome.Executed && dOutcome.Payload is string dJson && !string.IsNullOrWhiteSpace(dJson))
                {
                    using var dDoc = JsonDocument.Parse(dJson);
                    if (dDoc.RootElement.TryGetProperty("action", out var dAct))
                    {
                        dungeonActionKind = dAct.ValueKind == JsonValueKind.String
                            ? dAct.GetString()
                            : dAct.EnumerateObject().First().Name;
                        if (dungeonActionKind == "SwapDungeonDeck" &&
                            dAct.EnumerateObject().First().Value.TryGetProperty("to", out var dTo) &&
                            dTo.GetString() is { Length: > 0 } swapped)
                        {
                            session.ActiveDeckTag = swapped;
                        }
                    }
                }
            }
            else if (decision.ActionKind is "NavigateAndInteract" or "EngageQuestMobs" or "EnterSigilInstance" or
                     "DivertToCommonsRefill" or "DivertToInventoryCleanup" or "DivertToGoldSink" or "TakeMilestoneDetour")
            {
                var pose = new W101NavigationPose(frame.Zone, frame.X, frame.Y, frame.Z, frame.YawRad, frame.TransitionEpoch, false);
                string navReq = W101ProgressionConductorOperation.BuildNavigationLegRequestFromBorrow(borrow, decision, session, pose, nowTicks);
                var navOutcome = await router.DispatchAsync(
                    new CapabilityRequest("nav.plan-leg", CombatTurnRequestJson: navReq),
                    token).ConfigureAwait(false);
                var plannedLeg = W101NavigationLegOperation.ParsePlannedLegJson(navOutcome.Payload as string ?? string.Empty);
                navLegKind = plannedLeg?.LegKind;

                if (plannedLeg?.LegKind == "ExecuteFastTravel")
                {
                    string? ftAction = plannedLeg.Payload.TryGetProperty("action", out var actEl) ? actEl.GetString() : null;
                    if (plannedLeg.Payload.TryGetProperty("place_mark_first", out var pmEl) && pmEl.ValueKind == JsonValueKind.True &&
                        plannedLeg.Payload.TryGetProperty("bookmark_to_push", out var bmEl) && bmEl.ValueKind == JsonValueKind.Object)
                    {
                        session.ActiveDetourBookmark = new W101DetourBookmarkState(
                            bmEl.TryGetProperty("origin_zone", out var oz) ? (oz.GetString() ?? frame.Zone) : frame.Zone,
                            frame.X,
                            frame.Y,
                            frame.Z,
                            true,
                            "Replay pre-detour bookmark");
                    }
                    if (ftAction == "RecallToMark")
                        session.ActiveDetourBookmark = null;
                }

                if (frame.DistillArrivedQuestTarget &&
                    decision.ActionPayload.ValueKind == JsonValueKind.Object &&
                    decision.ActionPayload.TryGetProperty("target", out var tEl) &&
                    tEl.GetString() is { Length: > 0 } targetName)
                {
                    string distillReq = JsonSerializer.Serialize(new
                    {
                        zone = frame.Zone,
                        target_name = targetName,
                        x = frame.X,
                        y = frame.Y,
                        z = frame.Z,
                        observed_prompt = $"Talk to {targetName}",
                        is_sigil = decision.ActionKind == "EnterSigilInstance",
                    });
                    var distOut = await router.DispatchAsync(
                        new CapabilityRequest("nav.distill-anchor", CombatTurnRequestJson: distillReq),
                        token).ConfigureAwait(false);
                    if (distOut.Executed)
                        session.DistilledAnchors.Add($"{frame.Zone}/{targetName}");
                }
            }

            if (frame.DistillCombatAnomaly is { } anomaly)
            {
                string encReq = JsonSerializer.Serialize(new
                {
                    observation = new
                    {
                        boss_name = anomaly.BossName,
                        active_round = anomaly.ActiveRound,
                        trigger_spell_type = anomaly.TriggerSpellType,
                        anomaly = anomaly.AnomalyPayload,
                    },
                });
                var encOut = await router.DispatchAsync(
                    new CapabilityRequest("combat.distill-encounter", CombatTurnRequestJson: encReq),
                    token).ConfigureAwait(false);
                if (encOut.Executed)
                    session.DistilledCombatEncounters.Add($"{anomaly.BossName}:{anomaly.SummaryTag}");
            }

            receipts.Add(new W101ProgressionReplayStepReceipt(
                i,
                frame.FrameId,
                frame.Zone,
                frame.TransitionEpoch,
                decision.Stage,
                decision.ActionKind,
                navLegKind,
                dungeonActionKind,
                session.ActiveDeckTag,
                session.ActiveDetourBookmark,
                decision.Rationale));
        }

        return new W101ProgressionReplayReport(
            Authority: Authority,
            SchemaVersion: 1,
            TraceId: trace.TraceId,
            Succeeded: allOk,
            FrameCount: trace.Frames.Count,
            FinalDeckTag: session.ActiveDeckTag,
            DistilledTopologyAnchors: session.DistilledAnchors.ToArray(),
            DistilledCombatEncounters: session.DistilledCombatEncounters.ToArray(),
            Steps: receipts);
    }

    private static string ExtractReplayVariantKind(string decisionJson, string fallback)
    {
        if (string.IsNullOrWhiteSpace(decisionJson))
            return fallback;

        try
        {
            using var doc = JsonDocument.Parse(decisionJson);
            var root = doc.RootElement;
            if (root.ValueKind == JsonValueKind.Object && root.TryGetProperty("action", out var actionEl))
                root = actionEl;
            if (root.ValueKind == JsonValueKind.String)
                return root.GetString() ?? fallback;
            if (root.ValueKind == JsonValueKind.Object)
                return root.EnumerateObject().First().Name;
        }
        catch
        {
            // Keep caller fallback label when decision JSON isn't an object/string variant.
        }

        return fallback;
    }
}
