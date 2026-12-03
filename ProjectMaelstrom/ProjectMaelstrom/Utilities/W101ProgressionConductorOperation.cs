using System.Globalization;
using System.Text.Json;
using System.Text.RegularExpressions;
using ProjectMaelstrom.Data;
using ProjectMaelstrom.Routing;

namespace ProjectMaelstrom.Utilities;

/// <summary>
/// Bookmarked quest-zone return coordinate saved before diverting to a safe-hub
/// maintenance or training milestone detour.
/// </summary>
internal sealed record W101DetourBookmarkState(
    string OriginZone,
    double OriginX,
    double OriginY,
    double OriginZ,
    bool MarkPlaced,
    string Reason);

/// <summary>
/// Mutable cross-step session state carried across top-level E2E progression cycles
/// for a single verified wizard session. Updated only after child operations report
/// <see cref="OperationState.Completed"/>.
/// </summary>
internal sealed class W101ProgressionSessionState
{
    public string WizardSchool { get; set; } = "Fire";
    public string ActiveDeckTag { get; set; } = "MobAoE";
    public IReadOnlyList<CombatCardState> ActiveDeckCards { get; set; } = Array.Empty<CombatCardState>();
    public double GearDamageBonus { get; set; }
    public double ResistPercent { get; set; }
    public double PiercePercent { get; set; }
    public double CriticalRating { get; set; }
    public bool HasFeintTrained { get; set; }
    public bool HasSkyIronHasta { get; set; }
    public int HighestSunEnchantBonus { get; set; }
    public int MaxGold { get; set; } = 50_000;
    public string? TargetEnemySchool { get; set; }
    public HashSet<string> CompletedMilestones { get; } = new(StringComparer.OrdinalIgnoreCase);

    // Navigation & Fast-Travel Detour Continuity
    public W101DetourBookmarkState? ActiveDetourBookmark { get; set; }
    public bool InMaintenanceDetour { get; set; }
    public List<(string From, string To)> BlockedNavigationEdges { get; } = [];
    public int ConsecutiveNavStalls { get; set; }
    public List<string> DistilledAnchors { get; } = [];

    // Dungeon Instance & Distilled Encounter Continuity
    public bool InDungeonInstance { get; set; }
    public string? ActiveDungeonName { get; set; }
    public int CurrentDungeonFloor { get; set; }
    public int TotalDungeonFloors { get; set; } = 1;
    public bool CurrentDungeonFloorCleared { get; set; }
    internal W101QuestIntent? LastTrackedObjective { get; set; }
    internal long LastTrackedObjectiveUtcTicks { get; set; }
    internal W101QuestIntent? ObjectiveAtBattleEnd { get; set; }
    internal long BattleEndedUtcTicks { get; set; }
    internal long LastAdvancedDialogueObservationTicks { get; set; }
    public List<string> DistilledCombatEncounters { get; } = [];
}

/// <summary>
/// Parsed Rust <c>ProgressionDecision</c> returned by <c>progression.evaluate</c>.
/// </summary>
internal sealed record W101ProgressionDecisionView(
    string Stage,
    string ActionKind,
    JsonElement ActionPayload,
    string Rationale);

/// <summary>
/// Trusted child-operation bindings invoked by <see cref="W101ProgressionConductorOperation"/>.
/// Each callback executes a bounded operation under the shared <see cref="OperationContext"/>
/// and <see cref="GameInputLease"/>, verifying its own post-conditions before returning.
/// </summary>
internal sealed record W101ProgressionRuntime(
    Func<WizwalkerTarget, bool> IsCurrent,
    Func<uint> Activity,
    Func<WizwalkerTarget, uint, bool> Ready,
    Func<DataBorrow> BorrowTruth,
    Func<OperationContext, W101ProgressionDecisionView, W101ProgressionSessionState, CancellationToken, Task<OperationOutcome>> ExecuteStep,
    Func<double> Clock,
    Func<int, CancellationToken, Task> Delay,
    MaelstromCapabilityRouter? Router = null,
    MaelstromDataHub? Hub = null,
    Func<long>? UtcTicks = null);

/// <summary>
/// Session supervisory mode per <c>AGENTS.md</c>:
/// <see cref="Normal"/> (default fluid mode) pauses on loading, focus loss, or mouse movement and
/// auto-resumes after &gt;= 3s sustained quiet + &gt;= 3s visible countdown + fresh target/focus/cleanup verification.
/// <see cref="Safe"/> never auto-resumes after an implicit pause.
/// </summary>
internal enum W101OperatingMode
{
    Normal,
    Safe,
}

/// <summary>
/// Optional supervisory policy and callbacks wired into Rust <c>DispatchSupervisor</c>.
/// </summary>
internal sealed record W101SupervisoryOptions(
    W101OperatingMode Mode = W101OperatingMode.Normal,
    Func<bool>? IsFocused = null,
    Func<bool>? IsExplicitlyPaused = null,
    Func<bool>? IsHardStopped = null,
    Action<double>? OnPreResumeCountdown = null);

internal sealed record W101ProgressionLimits(
    int MaximumCycles = 16,
    int TimeoutSeconds = 300,
    int PollMilliseconds = 250,
    W101SupervisoryOptions? Supervisory = null);

/// <summary>
/// Top-level Tutorial-to-Endgame progression conductor (<c>w101.progression-conductor</c>).
/// Continuously projects <see cref="DataBorrow"/> truth from <see cref="MaelstromDataHub"/> into
/// Rust <c>ProgressionSupervisor</c> (<c>progression.evaluate</c>), dispatches bounded child
/// operations (tutorial, dialogue, deck swap, navigation, sigil, combat, vitals recovery,
/// inventory/gold cleanup, milestone detours), and feeds verified state updates back into
/// <see cref="W101ProgressionSessionState"/>.
/// </summary>
internal static partial class W101ProgressionConductorOperation
{
    internal const string Id = "w101.progression-conductor";
    internal const string Version = "w101-progression-conductor-v1";

    [GeneratedRegex(@"\((\d+)\s*(?:of|/)\s*(\d+)\)", RegexOptions.IgnoreCase | RegexOptions.CultureInvariant)]
    private static partial Regex ProgressCounterRegex();

    internal static bool FreshTargetFacts(DataBorrow borrow, string targetId, long afterUtcTicks, long nowUtcTicks) =>
        !borrow.Loading && borrow.LatestFactsEpoch == borrow.TransitionEpoch &&
        borrow.LatestFacts is { GameId: "wizard101" } facts && facts.TargetId == targetId &&
        facts.ObservedUtc.Ticks > afterUtcTicks && facts.ObservedUtc.Ticks <= nowUtcTicks &&
        nowUtcTicks - facts.ObservedUtc.Ticks <= TimeSpan.FromMilliseconds(borrow.MaxStalenessMs).Ticks;

    // Older recordings use (2/3); the shared journal parser accepts (2 of 3).
    private static W101QuestIntent ParseJournalObjective(string? text) =>
        W101QuestIntent.Parse(text is null ? null : ProgressCounterRegex().Replace(text, "($1 of $2)"));

    internal static bool SameObjective(W101QuestIntent? before, W101QuestIntent after) =>
        before is not null && after.Action == before.Action &&
        string.Equals(after.Target, before.Target, StringComparison.OrdinalIgnoreCase) &&
        string.Equals(after.Area, before.Area, StringComparison.OrdinalIgnoreCase);

    internal static bool CanAdvanceDialogue(W101ProgressionSessionState session, DataBorrow borrow,
        string targetId, long nowUtcTicks)
    {
        long after = Math.Max(session.BattleEndedUtcTicks, session.LastAdvancedDialogueObservationTicks);
        if (!FreshTargetFacts(borrow, targetId, after, nowUtcTicks) ||
            borrow.LatestFacts!.ObservedUtc.Ticks < session.LastTrackedObjectiveUtcTicks || borrow.InCombat)
            return false;
        var values = borrow.LatestFacts.Values;
        return (ReadBoolFact(values, "dialogue") ?? ReadBoolFact(values, "dialogue_open")) == true &&
            ReadBoolFact(values, "in_combat") != true && ReadBoolFact(values, "combat.in_combat") != true &&
            ReadBoolFact(values, "combat.hand_visible") != true && ReadBoolFact(values, "combat.planning_visible") != true;
    }

    // The combat worker can verify victory while quest credit is still pending. Only the
    // observed tracked objective can decide whether the same quest needs another encounter.
    internal static string? CheckBattleCredit(W101ProgressionSessionState session, DataBorrow borrow,
        string targetId, string action, long nowUtcTicks)
    {
        bool fresh = FreshTargetFacts(borrow, targetId, session.BattleEndedUtcTicks, nowUtcTicks);
        var facts = fresh ? borrow.LatestFacts!.Values : null;
        string? text = ReadStringFact(facts, "quest.objective");
        var quest = ParseJournalObjective(text);
        long observed = fresh ? borrow.LatestFacts!.ObservedUtc.Ticks : 0;
        var previous = session.LastTrackedObjective;
        bool countConsistent = !SameObjective(previous, quest) || previous!.CurrentCount is not int before ||
            quest.RequiredCount == previous.RequiredCount && quest.CurrentCount >= before;
        void Remember()
        {
            session.LastTrackedObjective = quest;
            session.LastTrackedObjectiveUtcTicks = observed;
        }
        if (action == "AdvanceDialogue" && !CanAdvanceDialogue(session, borrow, targetId, nowUtcTicks))
            return session.BattleEndedUtcTicks > 0 ? "awaiting-fresh-post-battle-dialogue" : "awaiting-fresh-dialogue";
        if (session.BattleEndedUtcTicks > 0 && action == "ExecuteCombatTurn")
        {
            bool planning = ReadBoolFact(facts, "combat.hand_visible") == true || ReadBoolFact(facts, "combat.planning_visible") == true;
            if (!planning || observed < session.LastTrackedObjectiveUtcTicks)
                return "awaiting-fresh-combat-or-journal";
        }
        if (session.BattleEndedUtcTicks == 0 || action == "ExecuteCombatTurn")
        {
            // A new objective may first appear with the opening hand of the next encounter.
            // Its credit check must use that journal when Battle returns.
            if (quest.IsRecognized && observed > session.LastTrackedObjectiveUtcTicks && countConsistent) Remember();
            return null;
        }
        if (action is not ("EngageQuestMobs" or "EnterSigilInstance" or "NavigateAndInteract" or "IdleAwaitQuest"))
            return null;
        if (!quest.IsRecognized)
        {
            // An uncounted boss visit can end with an empty journal snapshot. Once a later
            // objective is tracked, a missing field cannot close that objective.
            bool laterObjective = previous is not null && !SameObjective(session.ObjectiveAtBattleEnd, previous);
            if (!laterObjective && session.ObjectiveAtBattleEnd?.Action == W101QuestIntentAction.DefeatAndCollect)
                return "awaiting-post-battle-journal";
            return action == "IdleAwaitQuest" && fresh && observed > session.LastTrackedObjectiveUtcTicks &&
                string.IsNullOrWhiteSpace(text) && (text is not null || !laterObjective) &&
                previous?.CurrentCount is null ? null : "awaiting-post-battle-journal";
        }
        if (observed < session.LastTrackedObjectiveUtcTicks ||
            observed == session.LastTrackedObjectiveUtcTicks && (!SameObjective(previous, quest) ||
                previous!.CurrentCount != quest.CurrentCount || previous.RequiredCount != quest.RequiredCount))
            return "awaiting-ordered-post-battle-journal";
        bool nextObjective = session.ObjectiveAtBattleEnd is not null && !SameObjective(session.ObjectiveAtBattleEnd, quest);
        if (quest.Action is W101QuestIntentAction.Defeat or W101QuestIntentAction.DefeatAndCollect)
        {
            if (quest.CurrentCount is not int current || quest.RequiredCount is not int required)
            {
                if (!nextObjective) return "awaiting-observed-defeat-count";
                Remember();
                return null;
            }
            if (!countConsistent)
                return "tracked-count-changed-inconsistently";
            Remember();
            return current < required ? null : "awaiting-next-journal-objective";
        }
        if (quest.Action == W101QuestIntentAction.Assault && !nextObjective) return "awaiting-next-journal-objective";
        Remember();
        return null;
    }

    internal static PreparedDeckJob Prepare(
        WizwalkerTarget target,
        bool enableActions,
        W101ProgressionRuntime runtime,
        W101ProgressionSessionState? session = null,
        W101ProgressionLimits? limits = null,
        IReadOnlyDictionary<string, string>? sourcePins = null)
    {
        if (!enableActions)
            throw new InvalidOperationException("Progression actions are disabled; enable the progression conductor explicitly.");
        ArgumentNullException.ThrowIfNull(runtime);
        limits ??= new();
        if (limits.MaximumCycles is < 1 or > 64 || limits.TimeoutSeconds is < 5 or > 600 || limits.PollMilliseconds is < 50 or > 5000)
            throw new InvalidDataException("Invalid progression cycle, timeout, or poll limit.");
        if (target.Handle <= 0 || target.ProcessId <= 0 || target.StartedUtcTicks <= 0 ||
            target.ProcessName != "WizardGraphicalClient" || !Path.IsPathFullyQualified(target.ImagePath) ||
            target.ImageSha256 is not { Length: 64 } || !target.ImageSha256.All(Uri.IsHexDigit) || !runtime.IsCurrent(target))
            throw new InvalidOperationException("Select the exact current Wizard101 process instance.");

        var pins = sourcePins?.ToDictionary(p => p.Key, p => p.Value, StringComparer.OrdinalIgnoreCase)
            ?? new(StringComparer.OrdinalIgnoreCase);
        pins[Path.GetFullPath(target.ImagePath)] = target.ImageSha256;
        var request = OperationRequestSnapshot.Freeze(new(
            Guid.NewGuid().ToString("N"),
            Id,
            Version,
            limits.TimeoutSeconds + 5,
            true,
            W101QuestStep.TargetBinding(target),
            pins));
        var activeSession = session ?? new W101ProgressionSessionState();
        var frozenLimits = limits;
        return new(request, (context, token) => RunAsync(context, target, runtime, activeSession, frozenLimits, token));
    }

    /// <summary>
    /// Projects an immutable <see cref="DataBorrow"/> snapshot + session continuity state into
    /// the JSON request schema expected by Rust <c>ProgressionSupervisor::evaluate</c>.
    /// </summary>
    internal static string BuildProgressionRequestFromBorrow(
        DataBorrow borrow,
        W101ProgressionSessionState? session = null,
        long? nowUtcTicks = null)
    {
        session ??= HydrateSessionFromBorrow(borrow);
        var facts = borrow.LatestFacts?.Values;

        int level = Math.Max(1, ReadIntFact(facts, "wizard.level") ?? borrow.ResourcesDomain?.WizardLevel ?? 1);
        int currentGold = Math.Max(0, ReadIntFact(facts, "gold.current") ?? borrow.ResourcesDomain?.GoldCurrent ?? 0);
        int maxGold = Math.Max(50_000, session.MaxGold);

        // Owner 2026-12-03 rule: never default unread or stale health/mana to full (1.0).
        // After an owner change only the hub's owner-bound projection can supply vitals or potions.
        var vitalFacts = borrow.MissingOwnerVitals.HasValue ? null : facts;
        var missing = borrow.MissingOwnerVitals.GetValueOrDefault();
        var (healthRatio, manaRatio) = MaelstromDataHub.ReadRecentObservedVitals(borrow, nowUtcTicks ?? DateTime.UtcNow.Ticks);
        int potions = Math.Max(0, MaelstromDataHub.ReadUsablePotions(vitalFacts) ?? borrow.ResourcesDomain?.Potions ?? 0);

        int backpackMax = Math.Max(1, ReadIntFact(facts, "inventory.capacity") ?? borrow.ResourcesDomain?.BackpackMax ?? 80);
        bool backpackFull = ReadBoolFact(facts, "inventory.full") ?? false;
        int backpackUsed = ReadIntFact(facts, "inventory")
            ?? (backpackFull ? backpackMax : (facts is null ? (borrow.ResourcesDomain?.BackpackUsed ?? 0) : 0));

        bool dialogueOpen = ReadBoolFact(facts, "dialogue") ?? ReadBoolFact(facts, "dialogue_open") ?? borrow.ContextDomain?.DialogueOpen ?? false;
        bool nativeIdle = ReadBoolFact(facts, "nativeIdle") ?? false;
        bool inCombat = borrow.InCombat;
        bool inDungeon = borrow.ContextDomain?.InDungeonInstance == true ||
                         borrow.MetaTags.Any(t => t.Equals("dungeon", StringComparison.OrdinalIgnoreCase) ||
                                                  t.Equals("instance", StringComparison.OrdinalIgnoreCase));
        string? tagTutorialPrompt = borrow.MetaTags
            .FirstOrDefault(t => t.StartsWith("tutorial:", StringComparison.OrdinalIgnoreCase))
            ?.Substring("tutorial:".Length);
        bool tutorialActive = !string.IsNullOrWhiteSpace(tagTutorialPrompt) ||
                              borrow.MetaTags.Any(t => t.Equals("tutorial", StringComparison.OrdinalIgnoreCase)) ||
                              borrow.ContextDomain?.TutorialActive == true;
        string? tutorialPrompt = tagTutorialPrompt
            ?? (tutorialActive ? borrow.ContextDomain?.TutorialPromptId : null);

        bool isSafeZone = nativeIdle ||
                          (borrow.Location is { } loc &&
                           (loc.Contains("Commons", StringComparison.OrdinalIgnoreCase) ||
                            loc.Contains("Ravenwood", StringComparison.OrdinalIgnoreCase) ||
                            loc.Contains("Bazaar", StringComparison.OrdinalIgnoreCase) ||
                            loc.Contains("Home", StringComparison.OrdinalIgnoreCase)));

        object? activeQuest = facts is not null
            ? BuildQuestFactFromFacts(facts, borrow.Location)
            : BuildQuestFactFromIntent(borrow.IntentDomain, borrow.Location);

        var contextObj = new
        {
            level,
            school = NormalizeSchool(session.WizardSchool),
            tutorial_active = tutorialActive,
            tutorial_prompt_id = tutorialPrompt,
            dialogue_open = dialogueOpen,
            in_combat = inCombat,
            in_dungeon_instance = inDungeon,
            is_safe_from_mobs = isSafeZone && !inCombat,
            health_ratio = healthRatio,
            mana_ratio = manaRatio,
            potions_available = potions,
            awaiting_owner_vitals = (missing & (MissingWizardVitals.Health | MissingWizardVitals.Mana)) != 0,
            awaiting_owner_potions = (missing & MissingWizardVitals.Potions) != 0,
            backpack_used = Math.Max(0, backpackUsed),
            backpack_max = backpackMax,
            current_gold = currentGold,
            max_gold = maxGold,
            active_deck_tag = NormalizeDeckTag(session.ActiveDeckTag),
            gear_damage_bonus = Math.Max(0.0, session.GearDamageBonus),
            has_feint_trained = session.HasFeintTrained || session.CompletedMilestones.Contains("TrainFeintLv26"),
            has_sky_iron_hasta = session.HasSkyIronHasta || session.CompletedMilestones.Contains("FarmSkyIronHastaLv30"),
            highest_sun_enchant_bonus = Math.Max(0, session.HighestSunEnchantBonus),
            target_enemy_school = string.IsNullOrWhiteSpace(session.TargetEnemySchool) ? null : NormalizeSchool(session.TargetEnemySchool),
            active_quest = activeQuest,
        };

        return JsonSerializer.Serialize(new { context = contextObj });
    }

    internal static W101ProgressionDecisionView? ParseDecisionJson(string decisionJson)
    {
        if (string.IsNullOrWhiteSpace(decisionJson))
            return null;
        try
        {
            using var doc = JsonDocument.Parse(decisionJson);
            var root = doc.RootElement;
            if (root.TryGetProperty("error", out _))
                return null;
            string stage = root.TryGetProperty("stage", out var sEl) ? (sEl.GetString() ?? "Unknown") : "Unknown";
            string rationale = root.TryGetProperty("rationale", out var rEl) ? (rEl.GetString() ?? string.Empty) : string.Empty;
            if (!root.TryGetProperty("action", out var actionEl))
                return null;

            if (actionEl.ValueKind == JsonValueKind.String)
            {
                string unitAction = actionEl.GetString() ?? "IdleAwaitQuest";
                return new W101ProgressionDecisionView(stage, unitAction, actionEl.Clone(), rationale);
            }
            if (actionEl.ValueKind == JsonValueKind.Object)
            {
                foreach (var prop in actionEl.EnumerateObject())
                {
                    return new W101ProgressionDecisionView(stage, prop.Name, prop.Value.Clone(), rationale);
                }
            }
            return null;
        }
        catch (JsonException)
        {
            return null;
        }
    }

    private sealed record SupervisorStepView(
        JsonElement SupervisorState,
        string State,
        string Trigger,
        bool MayDispatch,
        bool ExplicitLatch,
        double QuietElapsedMs,
        double CountdownRemainingMs,
        string Reason);

    private static async Task<SupervisorStepView?> StepSupervisorAsync(
        W101ProgressionRuntime runtime,
        W101OperatingMode mode,
        JsonElement? currentSupervisor,
        string eventKind,
        double nowMs,
        bool isVerified,
        bool recoveryRequired,
        CancellationToken token)
    {
        var reqObj = new
        {
            mode = mode == W101OperatingMode.Safe ? "Safe" : "Normal",
            supervisor = currentSupervisor,
            @event = eventKind,
            now_ms = nowMs,
            is_verified = isVerified,
            recovery_required = recoveryRequired,
        };
        string reqJson = JsonSerializer.Serialize(reqObj);
        string outJson;
        if (runtime.Router is not null)
        {
            var routed = await runtime.Router.DispatchAsync(
                new CapabilityRequest("supervisor.step", CombatTurnRequestJson: reqJson),
                token).ConfigureAwait(false);
            outJson = routed.Payload as string ?? string.Empty;
        }
        else
        {
            outJson = MaelstromRustBridge.StepDispatchSupervisorJson(reqJson);
        }

        if (string.IsNullOrWhiteSpace(outJson))
            return null;

        try
        {
            using var doc = JsonDocument.Parse(outJson);
            var root = doc.RootElement;
            if (root.TryGetProperty("error", out _) ||
                !root.TryGetProperty("supervisor", out var supEl) ||
                !root.TryGetProperty("snapshot", out var snapEl))
            {
                return null;
            }

            string stateStr = snapEl.TryGetProperty("state", out var stEl) ? (stEl.GetString() ?? "Unknown") : "Unknown";
            string triggerStr = snapEl.TryGetProperty("trigger", out var trEl) ? (trEl.GetString() ?? "None") : "None";
            bool mayDispatch = snapEl.TryGetProperty("may_dispatch", out var mdEl) && mdEl.ValueKind == JsonValueKind.True;
            bool explicitLatch = snapEl.TryGetProperty("explicit_latch", out var elEl) && elEl.ValueKind == JsonValueKind.True;
            double quietElapsedMs = snapEl.TryGetProperty("quiet_elapsed_ms", out var qeEl) && qeEl.TryGetDouble(out double qe) ? qe : 0.0;
            double countdownMs = snapEl.TryGetProperty("countdown_remaining_ms", out var cdEl) && cdEl.TryGetDouble(out double cd) ? cd : 0.0;
            string reasonStr = snapEl.TryGetProperty("reason", out var rsEl) ? (rsEl.GetString() ?? string.Empty) : string.Empty;
            return new SupervisorStepView(
                supEl.Clone(),
                stateStr,
                triggerStr,
                mayDispatch,
                explicitLatch,
                quietElapsedMs,
                countdownMs,
                reasonStr);
        }
        catch (JsonException)
        {
            return null;
        }
    }

    private static async Task<OperationOutcome> RunAsync(
        OperationContext context,
        WizwalkerTarget target,
        W101ProgressionRuntime runtime,
        W101ProgressionSessionState session,
        W101ProgressionLimits limits,
        CancellationToken cancellation)
    {
        using var deadline = new CancellationTokenSource(TimeSpan.FromSeconds(limits.TimeoutSeconds));
        using var bounded = CancellationTokenSource.CreateLinkedTokenSource(cancellation, deadline.Token);
        var token = bounded.Token;

        var supervisory = limits.Supervisory ?? new W101SupervisoryOptions();
        MaelstromDataHub? hub = runtime.Hub ?? runtime.Router?.Hub;
        double started = runtime.Clock();
        uint baseline = runtime.Activity();
        string reportPath = Path.Combine(context.Directory, "progression-conductor.json");
        var cycleRecords = new List<object>();
        long? unresolvedQuestTicks = null;
        var state = OperationState.Completed;
        string reason = "progression-cycle-budget-completed";
        SupervisorStepView? lastSupervisorStep = null;

        void SyncGovernance(SupervisorStepView? step, bool recoveryRequired)
        {
            hub?.PublishGovernance(g => g with
            {
                OperatingMode = supervisory.Mode == W101OperatingMode.Safe ? "Safe" : "Normal",
                DispatchState = step?.State ?? g.DispatchState,
                PauseTrigger = step?.Trigger ?? g.PauseTrigger,
                MayDispatch = step?.MayDispatch ?? g.MayDispatch,
                ExplicitLatch = step?.ExplicitLatch ?? g.ExplicitLatch,
                QuietElapsedMs = step?.QuietElapsedMs ?? 0.0,
                CountdownRemainingMs = step?.CountdownRemainingMs ?? 0.0,
                RecoveryRequired = recoveryRequired,
                RecoveryPhase = recoveryRequired ? "RecoveryRequired" : "IdleVerified",
            });
        }

        void SyncInitialResourcesAndIntent()
        {
            if (hub is null)
                return;

            hub.PublishResources(r => r with
            {
                WizardSchool = NormalizeSchool(session.WizardSchool),
                ActiveDeckTag = NormalizeDeckTag(session.ActiveDeckTag),
                ActiveDeckCardCount = session.ActiveDeckCards.Count,
                GearDamageBonus = Math.Max(0.0, session.GearDamageBonus),
                ResistPercent = Math.Max(0.0, session.ResistPercent),
                PiercePercent = Math.Max(0.0, session.PiercePercent),
                CriticalRating = Math.Max(0.0, session.CriticalRating),
                HasFeintTrained = session.HasFeintTrained || session.CompletedMilestones.Contains("TrainFeintLv26"),
                HasSkyIronHasta = session.HasSkyIronHasta || session.CompletedMilestones.Contains("FarmSkyIronHastaLv30"),
                HighestSunEnchantBonus = Math.Max(0, session.HighestSunEnchantBonus),
                GoldMax = Math.Max(50_000, session.MaxGold),
                CompletedMilestones = session.CompletedMilestones.OrderBy(m => m, StringComparer.Ordinal).ToArray(),
            });

            hub.PublishIntent(i => i with
            {
                TargetDeckTag = NormalizeDeckTag(session.ActiveDeckTag),
                TargetEnemySchool = string.IsNullOrWhiteSpace(session.TargetEnemySchool)
                    ? i.TargetEnemySchool
                    : NormalizeSchool(session.TargetEnemySchool),
                InMaintenanceDetour = session.InMaintenanceDetour,
                DetourOriginZone = session.ActiveDetourBookmark?.OriginZone,
                DetourOriginXyz = session.ActiveDetourBookmark is { } bm ? [bm.OriginX, bm.OriginY, bm.OriginZ] : null,
                DetourMarkPlaced = session.ActiveDetourBookmark?.MarkPlaced == true,
                DetourReason = session.ActiveDetourBookmark?.Reason,
                ActiveDungeonName = session.ActiveDungeonName,
                CurrentDungeonFloor = session.CurrentDungeonFloor,
                TotalDungeonFloors = Math.Max(1, session.TotalDungeonFloors),
                CurrentDungeonFloorCleared = session.CurrentDungeonFloorCleared,
                BlockedNavigationEdges = session.BlockedNavigationEdges.Select(e => new[] { e.From, e.To }).ToArray(),
                ConsecutiveNavStalls = Math.Max(0, session.ConsecutiveNavStalls),
            });
        }

        void SyncDecisionIntent(W101ProgressionDecisionView dec, DataBorrow borrow)
        {
            if (hub is null)
                return;

            var facts = borrow.LatestFacts?.Values;
            var p = dec.ActionPayload;

            string? questObjective = ReadStringFact(facts, "quest.objective");
            string? questZone = ReadStringFact(facts, "quest.area");
            string? questTarget = ReadStringFact(facts, "quest.target");
            string? questAction = ReadStringFact(facts, "quest.action");

            if (p.ValueKind == JsonValueKind.Object)
            {
                if (string.IsNullOrWhiteSpace(questZone) && p.TryGetProperty("zone", out var zEl) && zEl.ValueKind == JsonValueKind.String)
                    questZone = zEl.GetString();
                if (string.IsNullOrWhiteSpace(questZone) && p.TryGetProperty("target_zone", out var tzEl) && tzEl.ValueKind == JsonValueKind.String)
                    questZone = tzEl.GetString();
                if (string.IsNullOrWhiteSpace(questTarget) && p.TryGetProperty("target", out var tEl) && tEl.ValueKind == JsonValueKind.String)
                    questTarget = tEl.GetString();
                if (dec.ActionKind == "EngageQuestMobs" && p.TryGetProperty("target_mob", out var tmEl) && tmEl.ValueKind == JsonValueKind.String)
                    questTarget = tmEl.GetString();
            }

            if (string.IsNullOrWhiteSpace(questAction))
                questAction = dec.ActionKind;

            string? activeMilestone = dec.ActionKind == "TakeMilestoneDetour" &&
                                      p.ValueKind == JsonValueKind.Object &&
                                      p.TryGetProperty("milestone", out var msEl) &&
                                      msEl.ValueKind == JsonValueKind.String
                ? msEl.GetString()
                : null;

            string targetDeckTag = dec.ActionKind == "SwapDeckProfile" &&
                                   p.ValueKind == JsonValueKind.Object &&
                                   p.TryGetProperty("to", out var toEl) &&
                                   toEl.ValueKind == JsonValueKind.String
                ? NormalizeDeckTag(toEl.GetString())
                : NormalizeDeckTag(session.ActiveDeckTag);

            hub.PublishIntent(i => i with
            {
                ProgressionStage = dec.Stage,
                ActiveQuestObjective = questObjective,
                ActiveQuestZone = questZone,
                ActiveQuestTarget = questTarget,
                ActiveQuestAction = questAction,
                ActiveMilestone = activeMilestone,
                TargetDeckTag = targetDeckTag,
                TargetEnemySchool = string.IsNullOrWhiteSpace(session.TargetEnemySchool)
                    ? i.TargetEnemySchool
                    : NormalizeSchool(session.TargetEnemySchool),
                InMaintenanceDetour = session.InMaintenanceDetour,
                DetourOriginZone = session.ActiveDetourBookmark?.OriginZone,
                DetourOriginXyz = session.ActiveDetourBookmark is { } bm ? [bm.OriginX, bm.OriginY, bm.OriginZ] : null,
                DetourMarkPlaced = session.ActiveDetourBookmark?.MarkPlaced == true,
                DetourReason = session.ActiveDetourBookmark?.Reason,
                ActiveDungeonName = session.ActiveDungeonName,
                CurrentDungeonFloor = session.CurrentDungeonFloor,
                TotalDungeonFloors = Math.Max(1, session.TotalDungeonFloors),
                CurrentDungeonFloorCleared = session.CurrentDungeonFloorCleared,
                BlockedNavigationEdges = session.BlockedNavigationEdges.Select(e => new[] { e.From, e.To }).ToArray(),
                ConsecutiveNavStalls = Math.Max(0, session.ConsecutiveNavStalls),
            });
        }

        bool LeaseAndTargetValid() =>
            !token.IsCancellationRequested &&
            context.Request.WritesGame &&
            !context.Request.DelegatedInput &&
            context.Input is { CanDispatch: true } &&
            ReferenceEquals(context.Input, GameInputLease.Current) &&
            runtime.IsCurrent(target) &&
            double.IsFinite(started) &&
            double.IsFinite(runtime.Clock()) &&
            runtime.Clock() >= started &&
            runtime.Clock() - started < limits.TimeoutSeconds * 1000.0;

        try
        {
            var supStep = await StepSupervisorAsync(
                runtime,
                supervisory.Mode,
                currentSupervisor: null,
                eventKind: "start",
                nowMs: started,
                isVerified: true,
                recoveryRequired: context.Input?.RecoveryRequired == true,
                token).ConfigureAwait(false);
            lastSupervisorStep = supStep;
            JsonElement? supervisorState = supStep?.SupervisorState;
            SyncGovernance(supStep, context.Input?.RecoveryRequired == true);
            SyncInitialResourcesAndIntent();

            for (int cycle = 1; cycle <= limits.MaximumCycles; cycle++)
            {
                token.ThrowIfCancellationRequested();

                if (supervisory.IsHardStopped?.Invoke() == true)
                {
                    supStep = await StepSupervisorAsync(
                        runtime, supervisory.Mode, supervisorState, "stop", runtime.Clock(), false, true, token).ConfigureAwait(false);
                    lastSupervisorStep = supStep ?? lastSupervisorStep;
                    SyncGovernance(lastSupervisorStep, recoveryRequired: true);
                    state = OperationState.Cancelled;
                    reason = "progression-hard-stop-latched";
                    break;
                }

                if (supervisory.IsExplicitlyPaused?.Invoke() == true)
                {
                    supStep = await StepSupervisorAsync(
                        runtime, supervisory.Mode, supervisorState, "explicit_pause", runtime.Clock(), false, context.Input?.RecoveryRequired == true, token).ConfigureAwait(false);
                    lastSupervisorStep = supStep ?? lastSupervisorStep;
                    SyncGovernance(lastSupervisorStep, context.Input?.RecoveryRequired == true);
                    state = OperationState.Cancelled;
                    reason = "progression-explicit-pause-latched";
                    break;
                }

                if (!LeaseAndTargetValid())
                {
                    state = OperationState.Failed;
                    reason = "progression-target-owner-or-deadline-changed";
                    break;
                }

                if (context.Input?.RecoveryRequired == true)
                {
                    SyncGovernance(lastSupervisorStep, recoveryRequired: true);
                    state = OperationState.CleanupFailed;
                    reason = "progression-input-recovery-required";
                    break;
                }

                var borrow = runtime.BorrowTruth();
                bool focused = supervisory.IsFocused?.Invoke() ?? true;
                uint currentAct = runtime.Activity();
                bool activityChanged = currentAct != baseline;
                bool readyNow = !activityChanged && focused && !borrow.Loading && runtime.Ready(target, baseline);

                if (!readyNow)
                {
                    string pauseEvent = borrow.Loading
                        ? "loading"
                        : !focused
                            ? "focus_lost"
                            : activityChanged
                                ? "mouse_activity"
                                : "verification_lost";

                    supStep = await StepSupervisorAsync(
                        runtime,
                        supervisory.Mode,
                        supervisorState,
                        pauseEvent,
                        runtime.Clock(),
                        isVerified: false,
                        recoveryRequired: context.Input?.RecoveryRequired == true,
                        token).ConfigureAwait(false);
                    lastSupervisorStep = supStep ?? lastSupervisorStep;
                    supervisorState = supStep?.SupervisorState ?? supervisorState;
                    SyncGovernance(lastSupervisorStep, context.Input?.RecoveryRequired == true);

                    if (supervisory.Mode == W101OperatingMode.Safe)
                    {
                        cycleRecords.Add(new
                        {
                            cycle,
                            status = "safe-mode-paused",
                            trigger = pauseEvent,
                            epoch = borrow.TransitionEpoch,
                        });
                        state = OperationState.Failed;
                        reason = "safe-mode-implicit-pause-requires-manual-resume";
                        break;
                    }

                    cycleRecords.Add(new
                    {
                        cycle,
                        status = "implicitly-paused",
                        trigger = pauseEvent,
                        epoch = borrow.TransitionEpoch,
                        pausedAtMs = runtime.Clock(),
                    });

                    uint quietBaseline = currentAct;
                    bool resumed = false;
                    while (!resumed)
                    {
                        await runtime.Delay(limits.PollMilliseconds, token).ConfigureAwait(false);
                        token.ThrowIfCancellationRequested();

                        if (supervisory.IsHardStopped?.Invoke() == true)
                        {
                            supStep = await StepSupervisorAsync(
                                runtime, supervisory.Mode, supervisorState, "stop", runtime.Clock(), false, true, token).ConfigureAwait(false);
                            lastSupervisorStep = supStep ?? lastSupervisorStep;
                            SyncGovernance(lastSupervisorStep, recoveryRequired: true);
                            state = OperationState.Cancelled;
                            reason = "progression-hard-stop-latched";
                            break;
                        }

                        if (supervisory.IsExplicitlyPaused?.Invoke() == true)
                        {
                            supStep = await StepSupervisorAsync(
                                runtime, supervisory.Mode, supervisorState, "explicit_pause", runtime.Clock(), false, context.Input?.RecoveryRequired == true, token).ConfigureAwait(false);
                            lastSupervisorStep = supStep ?? lastSupervisorStep;
                            SyncGovernance(lastSupervisorStep, context.Input?.RecoveryRequired == true);
                            state = OperationState.Cancelled;
                            reason = "progression-explicit-pause-latched";
                            break;
                        }

                        if (!LeaseAndTargetValid())
                        {
                            state = OperationState.Failed;
                            reason = "progression-target-owner-or-deadline-changed";
                            break;
                        }

                        if (context.Input?.RecoveryRequired == true)
                        {
                            SyncGovernance(lastSupervisorStep, recoveryRequired: true);
                            state = OperationState.CleanupFailed;
                            reason = "progression-input-recovery-required";
                            break;
                        }

                        uint polledAct = runtime.Activity();
                        bool polledFocused = supervisory.IsFocused?.Invoke() ?? true;
                        var polledBorrow = runtime.BorrowTruth();

                        if (polledAct != quietBaseline)
                        {
                            quietBaseline = polledAct;
                            supStep = await StepSupervisorAsync(
                                runtime, supervisory.Mode, supervisorState, "mouse_activity", runtime.Clock(), false, false, token).ConfigureAwait(false);
                            lastSupervisorStep = supStep ?? lastSupervisorStep;
                            supervisorState = supStep?.SupervisorState ?? supervisorState;
                            SyncGovernance(lastSupervisorStep, context.Input?.RecoveryRequired == true);
                        }
                        else if (polledBorrow.Loading)
                        {
                            supStep = await StepSupervisorAsync(
                                runtime, supervisory.Mode, supervisorState, "loading", runtime.Clock(), false, false, token).ConfigureAwait(false);
                            lastSupervisorStep = supStep ?? lastSupervisorStep;
                            supervisorState = supStep?.SupervisorState ?? supervisorState;
                            SyncGovernance(lastSupervisorStep, context.Input?.RecoveryRequired == true);
                        }
                        else if (!polledFocused)
                        {
                            supStep = await StepSupervisorAsync(
                                runtime, supervisory.Mode, supervisorState, "focus_lost", runtime.Clock(), false, false, token).ConfigureAwait(false);
                            lastSupervisorStep = supStep ?? lastSupervisorStep;
                            supervisorState = supStep?.SupervisorState ?? supervisorState;
                            SyncGovernance(lastSupervisorStep, context.Input?.RecoveryRequired == true);
                        }
                        else
                        {
                            bool verifiedNow = runtime.Ready(target, quietBaseline) && context.Input?.RecoveryRequired != true;
                            supStep = await StepSupervisorAsync(
                                runtime,
                                supervisory.Mode,
                                supervisorState,
                                "observe",
                                runtime.Clock(),
                                isVerified: verifiedNow,
                                recoveryRequired: context.Input?.RecoveryRequired == true,
                                token).ConfigureAwait(false);
                            lastSupervisorStep = supStep ?? lastSupervisorStep;
                            supervisorState = supStep?.SupervisorState ?? supervisorState;

                            if (supStep is null)
                            {
                                state = OperationState.Failed;
                                reason = "progression-supervisor-unavailable";
                                break;
                            }

                            SyncGovernance(supStep, context.Input?.RecoveryRequired == true);

                            if (supStep.State == "ResumePending")
                            {
                                supervisory.OnPreResumeCountdown?.Invoke(supStep.CountdownRemainingMs);
                            }

                            if (supStep.MayDispatch && verifiedNow)
                            {
                                baseline = quietBaseline;
                                borrow = polledBorrow;
                                cycleRecords.Add(new
                                {
                                    cycle,
                                    status = "auto-resumed",
                                    resumedAtMs = runtime.Clock(),
                                    epoch = borrow.TransitionEpoch,
                                });
                                resumed = true;
                            }
                        }
                    }

                    if (!resumed)
                    {
                        break;
                    }
                }

                long evalNowTicks = runtime.UtcTicks?.Invoke() ?? DateTime.UtcNow.Ticks;
                string reqJson = BuildProgressionRequestFromBorrow(borrow, session, evalNowTicks);
                string decisionJson;
                if (runtime.Router is not null)
                {
                    var routed = await runtime.Router.DispatchAsync(
                        new CapabilityRequest("progression.evaluate", CombatTurnRequestJson: reqJson),
                        token).ConfigureAwait(false);
                    decisionJson = routed.Payload as string ?? string.Empty;
                }
                else
                {
                    decisionJson = MaelstromRustBridge.EvaluateProgressionJson(reqJson);
                }

                var decision = ParseDecisionJson(decisionJson);
                if (decision is null)
                {
                    state = OperationState.Failed;
                    reason = "progression-evaluation-unavailable";
                    break;
                }

                string targetId = W101QuestStep.TargetBinding(target);
                long nowTicks = DateTime.UtcNow.Ticks;
                string? waitingFor = decision.ActionKind == "AwaitResourceEvidence" ? "awaiting-wizard-resource-evidence" : null;
                if (decision.ActionKind == "AwaitQuestEvidence")
                {
                    unresolvedQuestTicks ??= 0;
                    if (FreshTargetFacts(borrow, targetId, unresolvedQuestTicks.Value, nowTicks))
                    {
                        unresolvedQuestTicks = borrow.LatestFacts!.ObservedUtc.Ticks;
                        SyncDecisionIntent(decision, borrow);
                    }
                    waitingFor = "awaiting-quest-interaction-evidence";
                }
                else if (unresolvedQuestTicks.HasValue && decision.ActionKind is
                    "IdleAwaitQuest" or "EngageQuestMobs" or "NavigateAndInteract" or "EnterSigilInstance")
                {
                    if (decision.ActionKind != "IdleAwaitQuest" &&
                        FreshTargetFacts(borrow, targetId, unresolvedQuestTicks.Value, nowTicks) &&
                        !string.IsNullOrWhiteSpace(ReadStringFact(borrow.LatestFacts!.Values, "quest.objective")))
                        unresolvedQuestTicks = null;
                    else
                        waitingFor = "awaiting-quest-interaction-evidence";
                }
                waitingFor ??= CheckBattleCredit(session, borrow, targetId, decision.ActionKind, nowTicks);
                if (waitingFor is not null)
                {
                    cycleRecords.Add(new { cycle, action = decision.ActionKind, outcome = waitingFor, rationale = decision.Rationale });
                    if (cycle == limits.MaximumCycles)
                    {
                        state = OperationState.Interrupted;
                        reason = waitingFor;
                        break;
                    }
                    await runtime.Delay(limits.PollMilliseconds, token).ConfigureAwait(false);
                    continue;
                }

                SyncDecisionIntent(decision, borrow);

                if (decision.ActionKind == "IdleAwaitQuest")
                {
                    cycleRecords.Add(new
                    {
                        cycle,
                        stage = decision.Stage,
                        action = decision.ActionKind,
                        rationale = decision.Rationale,
                        outcome = "idle-await-quest",
                    });
                    state = OperationState.Completed;
                    reason = "progression-idle-await-quest";
                    break;
                }

                var stepFolder = Path.Combine(context.Directory, $"step-{cycle:D3}-{decision.ActionKind}");
                Directory.CreateDirectory(stepFolder);
                var childContext = context with { Directory = stepFolder };

                hub?.PublishActions(a => a with
                {
                    ActiveOperationId = context.Request.Id,
                    ActiveActionKind = decision.ActionKind,
                    ActiveTargetId = target.ProcessId.ToString(CultureInfo.InvariantCulture),
                    InputLeaseHeld = true,
                    LatchesClean = context.Input?.RecoveryRequired != true,
                });

                var stepOutcome = await runtime.ExecuteStep(childContext, decision, session, token).ConfigureAwait(false);
                bool cleanupOk = context.Input?.RecoveryRequired != true;

                if (stepOutcome.State == OperationState.Completed && cleanupOk)
                {
                    ApplyPostStepContinuity(decision, session, stepOutcome.Message);
                }

                hub?.PublishResources(r => r with
                {
                    ActiveDeckTag = NormalizeDeckTag(session.ActiveDeckTag),
                    ActiveDeckCardCount = session.ActiveDeckCards.Count,
                    GearDamageBonus = Math.Max(0.0, session.GearDamageBonus),
                    HasFeintTrained = session.HasFeintTrained || session.CompletedMilestones.Contains("TrainFeintLv26"),
                    HasSkyIronHasta = session.HasSkyIronHasta || session.CompletedMilestones.Contains("FarmSkyIronHastaLv30"),
                    HighestSunEnchantBonus = Math.Max(0, session.HighestSunEnchantBonus),
                    CompletedMilestones = session.CompletedMilestones.OrderBy(m => m, StringComparer.Ordinal).ToArray(),
                });

                if (session.DistilledAnchors.Count > 0 || session.DistilledCombatEncounters.Count > 0)
                {
                    hub?.PublishKnowledge(k => k with
                    {
                        DistilledAnchors = session.DistilledAnchors.Count > 0
                            ? session.DistilledAnchors.ToArray()
                            : k.DistilledAnchors,
                        DistilledEncounters = session.DistilledCombatEncounters.Count > 0
                            ? session.DistilledCombatEncounters.ToArray()
                            : k.DistilledEncounters,
                    });
                }

                hub?.PublishActions(a => a with
                {
                    ActiveOperationId = null,
                    ActiveActionKind = null,
                    InputLeaseHeld = false,
                    LatchesClean = cleanupOk,
                    LastReceiptId = context.Request.Id,
                    LastReceiptAction = decision.ActionKind,
                    LastReceiptAccepted = stepOutcome.State == OperationState.Completed,
                    LastReceiptReleased = cleanupOk,
                    LastReceiptSummary = stepOutcome.Message,
                });

                if (!cleanupOk)
                {
                    SyncGovernance(lastSupervisorStep, recoveryRequired: true);
                }

                cycleRecords.Add(new
                {
                    cycle,
                    stage = decision.Stage,
                    action = decision.ActionKind,
                    rationale = decision.Rationale,
                    stepState = stepOutcome.State,
                    stepMessage = stepOutcome.Message,
                    cleanupConfirmed = cleanupOk,
                });

                if (!cleanupOk || stepOutcome.State == OperationState.CleanupFailed)
                {
                    state = OperationState.CleanupFailed;
                    reason = "progression-step-cleanup-failed";
                    break;
                }
                if (stepOutcome.State != OperationState.Completed)
                {
                    // A dungeon gauge lost for a moment is waited out, not treated as the end of the run.
                    if (stepOutcome is { State: OperationState.Interrupted, Message: W101ProgressionStepDispatcher.AwaitPotionBaseline
                            or W101ProgressionStepDispatcher.AwaitDungeonVitals } &&
                        cycle < limits.MaximumCycles)
                    {
                        await runtime.Delay(limits.PollMilliseconds, token).ConfigureAwait(false);
                        continue;
                    }
                    state = stepOutcome.State;
                    reason = $"progression-step-{decision.ActionKind}:{stepOutcome.Message}";
                    break;
                }
            }
            if (unresolvedQuestTicks.HasValue && state == OperationState.Completed && reason == "progression-cycle-budget-completed")
            {
                state = OperationState.Interrupted;
                reason = "awaiting-quest-interaction-evidence";
            }
        }
        catch (OperationCanceledException)
        {
            state = deadline.IsCancellationRequested ? OperationState.TimedOut : OperationState.Cancelled;
            reason = deadline.IsCancellationRequested ? "progression-deadline-exceeded" : "progression-cancelled";
        }
        catch (Exception ex)
        {
            state = cycleRecords.Count > 0 ? OperationState.Unknown : OperationState.Failed;
            reason = ex.Message.Length <= 300 ? ex.Message : ex.Message[..300];
        }

        if (context.Input?.RecoveryRequired == true)
        {
            SyncGovernance(lastSupervisorStep, recoveryRequired: true);
            state = OperationState.CleanupFailed;
            reason = "progression-input-recovery-required";
        }

        GameExperiments.WriteAtomic(reportPath, new
        {
            schemaVersion = 1,
            operationId = context.Request.Id,
            target,
            state,
            reason,
            activeDeckTag = session.ActiveDeckTag,
            completedMilestones = session.CompletedMilestones.OrderBy(m => m, StringComparer.Ordinal).ToArray(),
            activeDetourBookmark = session.ActiveDetourBookmark,
            blockedNavigationEdges = session.BlockedNavigationEdges.Select(e => new { from = e.From, to = e.To }).ToArray(),
            distilledAnchors = session.DistilledAnchors.ToArray(),
            distilledCombatEncounters = session.DistilledCombatEncounters.ToArray(),
            cycles = cycleRecords,
            cleanupConfirmed = context.Input?.RecoveryRequired != true,
            elapsedMs = runtime.Clock() - started,
        });

        return new OperationOutcome(state, reason, [reportPath]);
    }

    /// <summary>
    /// Projects an immutable <see cref="DataBorrow"/> snapshot, a <see cref="W101ProgressionDecisionView"/>
    /// goal, and <see cref="W101ProgressionSessionState"/> detour/stall continuity into the JSON request
    /// schema expected by Rust <c>NavigationConductor::plan_next_leg</c> (<c>nav.plan-leg</c>).
    /// </summary>
    internal static string BuildNavigationLegRequestFromBorrow(
        DataBorrow borrow,
        W101ProgressionDecisionView decision,
        W101ProgressionSessionState? session = null,
        W101NavigationPose? poseOverride = null,
        long? nowUtcTicks = null)
    {
        session ??= HydrateSessionFromBorrow(borrow);
        var facts = borrow.LatestFacts?.Values;

        var (goalZone, goalTarget, isMaintenanceDetour, seekCombatMobs) = ResolveGoalFromDecision(decision);
        bool returningFromDetour = !isMaintenanceDetour && session.ActiveDetourBookmark is { MarkPlaced: true };

        string currentZone = poseOverride?.Zone
            ?? borrow.Location
            ?? ReadStringFact(facts, "zone")
            ?? "COMMONS";
        double currentX = poseOverride?.X ?? ReadDoubleFact(facts, "player.x") ?? ReadDoubleFact(facts, "pos.x") ?? 0.0;
        double currentY = poseOverride?.Y ?? ReadDoubleFact(facts, "player.y") ?? ReadDoubleFact(facts, "pos.y") ?? 0.0;
        double currentZ = poseOverride?.Z ?? ReadDoubleFact(facts, "player.z") ?? ReadDoubleFact(facts, "pos.z") ?? 0.0;
        double currentYaw = poseOverride?.YawRad ?? ReadDoubleFact(facts, "player.yaw") ?? 0.0;
        ulong epoch = (ulong)Math.Max(1L, poseOverride?.TransitionEpoch ?? borrow.TransitionEpoch);

        long now = nowUtcTicks ?? DateTime.UtcNow.Ticks;
        var (healthRatio, manaRatio) = MaelstromDataHub.ReadRecentObservedVitals(borrow, now);
        bool vitalsKnown = (borrow.MissingOwnerVitals.GetValueOrDefault() & (MissingWizardVitals.Health | MissingWizardVitals.Mana)) == 0
            && healthRatio.HasValue && manaRatio.HasValue;
        bool vitalsSafe = vitalsKnown && healthRatio!.Value >= 0.35 && manaRatio!.Value >= 0.15;

        bool commonsReady = ReadBoolFact(facts, "teleport.commons_ready") ?? true;
        bool homeReady = ReadBoolFact(facts, "teleport.home_ready") ?? true;
        bool freshGuide = W101QuestGuidanceFacts.Fresh(borrow, now);
        double? arrowHeading = freshGuide && ReadBoolFact(facts, "quest.guide_arrow_active") == true
            ? ReadDoubleFact(facts, "quest.guide_arrow_heading")
            : null;
        bool arrowActive = arrowHeading.HasValue && double.IsFinite(arrowHeading.Value);

        object? bookmarkObj = session.ActiveDetourBookmark is { } bm
            ? new
            {
                origin_zone = bm.OriginZone,
                origin_x = bm.OriginX,
                origin_y = bm.OriginY,
                origin_z = bm.OriginZ,
                mark_placed = bm.MarkPlaced,
                reason = bm.Reason,
            }
            : null;

        var collectibles = BuildObservedCollectibles(facts);
        var nearbyMobs = BuildObservedMobs(facts);
        var blockedEdges = session.BlockedNavigationEdges
            .Select(e => new[] { e.From, e.To })
            .ToArray();

        var reqObj = new
        {
            current_zone = currentZone,
            current_x = currentX,
            current_y = currentY,
            current_z = currentZ,
            current_yaw_rad = currentYaw,
            transition_epoch = epoch,
            goal_zone = goalZone,
            goal_target = goalTarget,
            is_maintenance_detour = isMaintenanceDetour,
            returning_from_detour = returningFromDetour,
            active_bookmark = bookmarkObj,
            seek_combat_mobs = seekCombatMobs,
            vitals_safe = vitalsSafe,
            mana_ratio = Math.Clamp(manaRatio ?? 0.0, 0.0, 1.0),
            commons_teleport_ready = commonsReady,
            home_teleport_ready = homeReady,
            quest_arrow_active = arrowActive,
            quest_arrow_heading_rad = arrowActive ? arrowHeading : null,
            quest_arrow_distance = freshGuide ? ReadDoubleFact(facts, W101QuestGuidanceFacts.Distance) : null,
            quest_arrow_screen_rad = freshGuide ? ReadDoubleFact(facts, W101QuestGuidanceFacts.ScreenAngle) : null,
            allow_opportunistic_collectibles = !isMaintenanceDetour,
            nearby_collectibles = collectibles,
            nearby_mobs = nearbyMobs,
            blocked_edges = blockedEdges,
            consecutive_stalls = Math.Max(0, session.ConsecutiveNavStalls),
        };

        return JsonSerializer.Serialize(new { request = reqObj });
    }

    private static (string GoalZone, string GoalTarget, bool IsMaintenanceDetour, bool SeekCombatMobs) ResolveGoalFromDecision(
        W101ProgressionDecisionView decision)
    {
        var p = decision.ActionPayload;
        switch (decision.ActionKind)
        {
            case "NavigateAndInteract":
                {
                    string zone = p.ValueKind == JsonValueKind.Object && p.TryGetProperty("zone", out var z)
                        ? (z.GetString() ?? "COMMONS")
                        : "COMMONS";
                    string target = p.ValueKind == JsonValueKind.Object && p.TryGetProperty("target", out var t)
                        ? (t.GetString() ?? string.Empty)
                        : string.Empty;
                    return (zone, target, false, false);
                }
            case "EngageQuestMobs":
                {
                    string zone = p.ValueKind == JsonValueKind.Object && p.TryGetProperty("zone", out var z)
                        ? (z.GetString() ?? "COMMONS")
                        : "COMMONS";
                    string mob = p.ValueKind == JsonValueKind.Object && p.TryGetProperty("target_mob", out var m)
                        ? (m.GetString() ?? string.Empty)
                        : string.Empty;
                    return (zone, mob, false, true);
                }
            case "EnterSigilInstance":
                {
                    string zone = p.ValueKind == JsonValueKind.Object && p.TryGetProperty("zone", out var z)
                        ? (z.GetString() ?? "COMMONS")
                        : "COMMONS";
                    string target = p.ValueKind == JsonValueKind.Object && p.TryGetProperty("target", out var t)
                        ? (t.GetString() ?? string.Empty)
                        : string.Empty;
                    return (zone, target, false, false);
                }
            case "DivertToCommonsRefill":
                return ("COMMONS", "Mini-Game Fairegrounds", true, false);

            case "DivertToInventoryCleanup":
            case "DivertToGoldSink":
                return ("BAZAAR", "Elik Silverfist", true, false);

            case "TakeMilestoneDetour":
                {
                    string milestone = p.ValueKind == JsonValueKind.Object && p.TryGetProperty("milestone", out var m)
                        ? (m.GetString() ?? string.Empty)
                        : string.Empty;
                    string fallbackZone = p.ValueKind == JsonValueKind.Object && p.TryGetProperty("target_zone", out var z)
                        ? (z.GetString() ?? "RAVENWOOD")
                        : "RAVENWOOD";
                    return milestone switch
                    {
                        "TrainFeintLv26" => ("SCHOOL_OF_DEATH", "Dworgyn", true, false),
                        "FarmSkyIronHastaLv30" => ("AQUILA", "Mount Olympus", true, false),
                        "TrainGargantuanLv50" => ("CELESTIA_BASE_CAMP", "TrainGargantuanLv50", true, false),
                        "FarmWaterworksGearLv60" => ("CRAB_ALLEY", "FarmWaterworksGearLv60", true, false),
                        "TrainColossalLv64" => ("ZAFARIA_BAOBAB", "TrainColossalLv64", true, false),
                        "FarmDarkmoorGearLv100" => ("DARKMOOR", "FarmDarkmoorGearLv100", true, false),
                        "TrainEpicLv110" => ("ARCANUM", "Qyburn Stellargaze", true, false),
                        _ => (fallbackZone, milestone, true, false),
                    };
                }
            default:
                return ("COMMONS", string.Empty, false, false);
        }
    }

    private static object[] BuildObservedCollectibles(IReadOnlyDictionary<string, JsonElement>? facts)
    {
        if (facts is null)
            return [];
        var list = new List<object>();
        foreach (string key in new[] { "world.reagent_observed", "world.wooden_chest_observed", "world.silver_chest_observed", "world.find_item_observed" })
        {
            if (!facts.TryGetValue(key, out var el))
                continue;
            if (el.ValueKind == JsonValueKind.Object)
            {
                string label = el.TryGetProperty("label", out var l) ? (l.GetString() ?? key) : key;
                double x = el.TryGetProperty("x", out var xEl) && xEl.TryGetDouble(out double xv) ? xv : 0.0;
                double y = el.TryGetProperty("y", out var yEl) && yEl.TryGetDouble(out double yv) ? yv : 0.0;
                double z = el.TryGetProperty("z", out var zEl) && zEl.TryGetDouble(out double zv) ? zv : 0.0;
                bool isQuestFind = key == "world.find_item_observed" ||
                                   (el.TryGetProperty("is_quest_find_target", out var qEl) && qEl.ValueKind == JsonValueKind.True);
                list.Add(new { label, x, y, z, is_quest_find_target = isQuestFind });
            }
        }
        return list.ToArray();
    }

    private static object[] BuildObservedMobs(IReadOnlyDictionary<string, JsonElement>? facts)
    {
        if (facts is null || !facts.TryGetValue("world.nearby_mobs", out var el) || el.ValueKind != JsonValueKind.Array)
            return [];
        var list = new List<object>();
        foreach (var item in el.EnumerateArray())
        {
            if (item.ValueKind != JsonValueKind.Object)
                continue;
            string name = item.TryGetProperty("name", out var nEl) ? (nEl.GetString() ?? "Mob") : "Mob";
            double x = item.TryGetProperty("x", out var xEl) && xEl.TryGetDouble(out double xv) ? xv : 0.0;
            double y = item.TryGetProperty("y", out var yEl) && yEl.TryGetDouble(out double yv) ? yv : 0.0;
            double radius = item.TryGetProperty("threat_radius", out var rEl) && rEl.TryGetDouble(out double rv) ? rv : 110.0;
            list.Add(new { name, x, y, threat_radius = radius });
        }
        return list.ToArray();
    }

    private static void ApplyPostStepContinuity(
        W101ProgressionDecisionView decision,
        W101ProgressionSessionState session,
        string? stepMessage = null)
    {
        bool stillInTransit = stepMessage?.StartsWith("detour-transit-in-progress:", StringComparison.Ordinal) == true;

        if (decision.ActionKind == "SwapDeckProfile" &&
            decision.ActionPayload.ValueKind == JsonValueKind.Object &&
            decision.ActionPayload.TryGetProperty("to", out var toEl) &&
            toEl.GetString() is { Length: > 0 } newTag)
        {
            session.ActiveDeckTag = newTag;
        }
        else if (decision.ActionKind == "TakeMilestoneDetour" &&
                 !stillInTransit &&
                 decision.ActionPayload.ValueKind == JsonValueKind.Object &&
                 decision.ActionPayload.TryGetProperty("milestone", out var msEl) &&
                 msEl.GetString() is { Length: > 0 } milestone)
        {
            session.CompletedMilestones.Add(milestone);
            if (milestone == "TrainFeintLv26") session.HasFeintTrained = true;
            else if (milestone == "FarmSkyIronHastaLv30") session.HasSkyIronHasta = true;
            else if (milestone == "TrainGargantuanLv50") session.HighestSunEnchantBonus = Math.Max(session.HighestSunEnchantBonus, 225);
            else if (milestone == "TrainColossalLv64") session.HighestSunEnchantBonus = Math.Max(session.HighestSunEnchantBonus, 275);
            else if (milestone == "TrainEpicLv110") session.HighestSunEnchantBonus = Math.Max(session.HighestSunEnchantBonus, 300);
        }
        else if (decision.ActionKind is "NavigateAndInteract" or "EngageQuestMobs" or "EnterSigilInstance")
        {
            session.InMaintenanceDetour = false;
        }
    }

    private static W101ProgressionSessionState HydrateSessionFromBorrow(DataBorrow borrow)
    {
        var resources = borrow.ResourcesDomain;
        var intent = borrow.IntentDomain;
        var hydrated = new W101ProgressionSessionState
        {
            WizardSchool = resources?.WizardSchool ?? "Fire",
            ActiveDeckTag = resources?.ActiveDeckTag ?? intent?.TargetDeckTag ?? "MobAoE",
            GearDamageBonus = resources?.GearDamageBonus ?? 0.0,
            ResistPercent = resources?.ResistPercent ?? 0.0,
            PiercePercent = resources?.PiercePercent ?? 0.0,
            CriticalRating = resources?.CriticalRating ?? 0.0,
            HasFeintTrained = resources?.HasFeintTrained == true ||
                              (resources?.CompletedMilestones?.Contains("TrainFeintLv26", StringComparer.OrdinalIgnoreCase) == true),
            HasSkyIronHasta = resources?.HasSkyIronHasta == true ||
                              (resources?.CompletedMilestones?.Contains("FarmSkyIronHastaLv30", StringComparer.OrdinalIgnoreCase) == true),
            HighestSunEnchantBonus = resources?.HighestSunEnchantBonus ?? 0,
            MaxGold = Math.Max(50_000, resources?.GoldMax ?? 50_000),
            TargetEnemySchool = intent?.TargetEnemySchool,
            InMaintenanceDetour = intent?.InMaintenanceDetour ?? false,
            ConsecutiveNavStalls = Math.Max(0, intent?.ConsecutiveNavStalls ?? 0),
            InDungeonInstance = borrow.ContextDomain?.InDungeonInstance ?? false,
            ActiveDungeonName = intent?.ActiveDungeonName,
            CurrentDungeonFloor = intent?.CurrentDungeonFloor ?? 0,
            TotalDungeonFloors = Math.Max(1, intent?.TotalDungeonFloors ?? 1),
            CurrentDungeonFloorCleared = intent?.CurrentDungeonFloorCleared ?? false,
        };

        if (resources?.CompletedMilestones is { Count: > 0 } milestones)
        {
            foreach (string ms in milestones)
            {
                if (!string.IsNullOrWhiteSpace(ms))
                    hydrated.CompletedMilestones.Add(ms);
            }
        }

        if (intent is { DetourMarkPlaced: true, DetourOriginZone: { Length: > 0 } oz })
        {
            var xyz = intent.DetourOriginXyz;
            double ox = xyz is { Length: >= 1 } ? xyz[0] : 0.0;
            double oy = xyz is { Length: >= 2 } ? xyz[1] : 0.0;
            double ozCoord = xyz is { Length: >= 3 } ? xyz[2] : 0.0;
            hydrated.ActiveDetourBookmark = new W101DetourBookmarkState(
                oz,
                ox,
                oy,
                ozCoord,
                true,
                intent.DetourReason ?? "detour");
        }

        if (intent?.BlockedNavigationEdges is { Count: > 0 } edges)
        {
            foreach (var edge in edges)
            {
                if (edge is { Length: >= 2 } &&
                    !string.IsNullOrWhiteSpace(edge[0]) &&
                    !string.IsNullOrWhiteSpace(edge[1]))
                {
                    hydrated.BlockedNavigationEdges.Add((edge[0], edge[1]));
                }
            }
        }

        return hydrated;
    }

    private static object? BuildQuestFactFromFacts(IReadOnlyDictionary<string, JsonElement>? facts, string? fallbackZone)
    {
        string? rawObjective = ReadStringFact(facts, "quest.objective");
        string? rawAction = ReadStringFact(facts, "quest.action");
        string? rawArea = ReadStringFact(facts, "quest.area");
        string? rawTarget = ReadStringFact(facts, "quest.target");

        return BuildQuestFactObject(rawObjective, rawAction, rawArea, rawTarget, fallbackZone);
    }

    private static object? BuildQuestFactFromIntent(DataIntentSnapshot? intent, string? fallbackZone)
    {
        if (intent is null)
            return null;
        return BuildQuestFactObject(intent.ActiveQuestObjective, intent.ActiveQuestAction,
            intent.ActiveQuestZone, intent.ActiveQuestTarget, fallbackZone);
    }

    private static object? BuildQuestFactObject(string? objective, string? rawAction,
        string? rawArea, string? rawTarget, string? fallbackZone)
    {
        if (string.IsNullOrWhiteSpace(objective) &&
            (string.IsNullOrWhiteSpace(rawAction) || string.IsNullOrWhiteSpace(rawTarget))) return null;
        string verb = rawAction == nameof(W101QuestIntentAction.UseObject) ? "Use" : rawAction ?? "";
        string objectiveText = !string.IsNullOrWhiteSpace(objective) ? objective : $"{verb} {rawTarget} in {rawArea}".Trim();
        string zone = !string.IsNullOrWhiteSpace(rawArea) ? rawArea : fallbackZone ?? "WizardCity";
        string target = !string.IsNullOrWhiteSpace(rawTarget) ? rawTarget : objectiveText;
        int currentCount = 0;
        int requiredCount = 1;
        if (ProgressCounterRegex().Match(objectiveText) is { Success: true } m &&
            int.TryParse(m.Groups[1].Value, NumberStyles.Integer, CultureInfo.InvariantCulture, out int cur) &&
            int.TryParse(m.Groups[2].Value, NumberStyles.Integer, CultureInfo.InvariantCulture, out int req) &&
            req > 0)
        {
            currentCount = Math.Clamp(cur, 0, req);
            requiredCount = req;
        }

        var tracked = ParseJournalObjective(objectiveText);
        bool suppliedObjectArea = false;
        if (!tracked.IsRecognized && W101QuestIntent.StartsObjectObjective(objectiveText))
        {
            if (string.IsNullOrWhiteSpace(rawArea)) return null;
            string suffix = $" in {rawArea}";
            string? objectText = tracked.UnsupportedReason == "missing-target-or-area" ? objectiveText :
                objectiveText.EndsWith(suffix, StringComparison.OrdinalIgnoreCase) ? objectiveText[..^suffix.Length] : null;
            if (objectText is null) return null;
            tracked = ParseJournalObjective($"{objectText} in {rawArea.Replace('_', ' ')}");
            if (!tracked.IsRecognized) return null;
            suppliedObjectArea = true;
        }
        string archetype = ClassifyArchetype(rawAction, objectiveText, tracked.Action);
        if (archetype == "UnresolvedInteraction")
        {
            target = tracked.Target ?? rawTarget ?? string.Empty;
            zone = !string.IsNullOrWhiteSpace(rawArea) ? rawArea : tracked.Area ?? string.Empty;
        }
        else if (tracked.Action == W101QuestIntentAction.UseObject)
        {
            archetype = "InteractGather";
            target = tracked.Target!;
            if (!suppliedObjectArea) zone = tracked.Area!;
        }
        else if (tracked.Action == W101QuestIntentAction.DefeatAndCollect ||
            (tracked.Action == W101QuestIntentAction.Defeat && tracked.CurrentCount.HasValue))
        {
            archetype = tracked.Action == W101QuestIntentAction.Defeat ? "DefeatCount" : "DefeatAndCollect";
            target = tracked.Enemy!;
            if (string.IsNullOrWhiteSpace(rawArea)) zone = tracked.Area!;
        }
        return new
        {
            quest_title = objectiveText,
            is_mainline = true,
            archetype,
            target_entity_or_landmark = target,
            target_zone = zone,
            current_count = currentCount,
            required_count = requiredCount,
            fallback_bearing_deg = (double?)null,
        };
    }

    private static string ClassifyArchetype(string? action, string objectiveText, W101QuestIntentAction trackedAction)
    {
        string? verb = trackedAction == W101QuestIntentAction.Unknown ? action : trackedAction.ToString();
        if (string.IsNullOrWhiteSpace(verb))
            verb = objectiveText.Split((char[]?)null, 2, StringSplitOptions.RemoveEmptyEntries).FirstOrDefault() ?? "";
        bool instance = objectiveText.Contains("Sigil", StringComparison.OrdinalIgnoreCase) ||
            objectiveText.Contains("Dungeon", StringComparison.OrdinalIgnoreCase) ||
            objectiveText.Contains("Olympus", StringComparison.OrdinalIgnoreCase) ||
            objectiveText.Contains("Tower", StringComparison.OrdinalIgnoreCase);
        return verb.ToUpperInvariant() switch
        {
            "TALK" or "SPEAK" or "TALKTONPC" => "TalkToNpc",
            "ASSAULT" or "ENTER" or "BOSSSIGILINSTANCE" => "BossSigilInstance",
            "DEFEATANDCOLLECT" => "DefeatAndCollect",
            "DEFEAT" or "DEFEATCOUNT" or "BATTLE" when instance => "BossSigilInstance",
            "DEFEAT" or "DEFEATCOUNT" or "BATTLE" => objectiveText.Contains(" and collect ", StringComparison.OrdinalIgnoreCase)
                ? "DefeatAndCollect" : "DefeatCount",
            "USEOBJECT" or "USE" or "DUMP" or "COLLECT" or "FIND" or "INTERACTGATHER" => "InteractGather",
            "DESTINATION" or "GO" or "EXPLORE" or "LOCATE" or "EXPLORELANDMARK" => instance ? "BossSigilInstance" : "ExploreLandmark",
            _ => "UnresolvedInteraction",
        };
    }

    private static int? ReadIntFact(IReadOnlyDictionary<string, JsonElement>? facts, string key) =>
        ReadDoubleFact(facts, key) is { } v ? (int)Math.Round(v) : null;

    private static double? ReadDoubleFact(IReadOnlyDictionary<string, JsonElement>? facts, string key) =>
        MaelstromDataHub.ReadDoubleFact(facts, key, allowNumericText: true);

    private static bool? ReadBoolFact(IReadOnlyDictionary<string, JsonElement>? facts, string key)
    {
        if (facts is null || !facts.TryGetValue(key, out var el))
            return null;
        return el.ValueKind switch
        {
            JsonValueKind.True => true,
            JsonValueKind.False => false,
            JsonValueKind.String when bool.TryParse(el.GetString(), out bool b) => b,
            _ => null,
        };
    }

    private static string? ReadStringFact(IReadOnlyDictionary<string, JsonElement>? facts, string key) =>
        facts is not null && facts.TryGetValue(key, out var el) && el.ValueKind == JsonValueKind.String
            ? el.GetString()
            : null;

    private static string NormalizeSchool(string? school) => school?.Trim() switch
    {
        "Fire" or "Ice" or "Storm" or "Myth" or "Life" or "Death" or "Balance" => school.Trim(),
        _ => "Fire",
    };

    private static string NormalizeDeckTag(string? tag) => tag?.Trim() switch
    {
        "MobAoE" or "BossFeint" or "SchoolPrism" => tag.Trim(),
        _ => "MobAoE",
    };
}
