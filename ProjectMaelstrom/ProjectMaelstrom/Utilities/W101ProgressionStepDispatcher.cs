using System.Text.Json;
using ProjectMaelstrom.Data;
using ProjectMaelstrom.Routing;

namespace ProjectMaelstrom.Utilities;

/// <summary>
/// Live-observed boss cheat or school immunity anomaly captured during combat so
/// <see cref="W101ProgressionStepDispatcher"/> can distill it into <c>combat_knowledge.json</c>
/// (<c>combat.distill-encounter</c>).
/// </summary>
internal sealed record W101ObservedCombatAnomaly(
    string BossName,
    int? ActiveRound,
    string? TriggerSpellType,
    object AnomalyPayload,
    string SummaryTag);

/// <summary>
/// Unified dependency bundle wiring all 12 <c>ProgressionAction</c>s and interior
/// <c>DungeonInstanceAction</c>s to their bounded C# executors under a single shared
/// <see cref="OperationContext"/> and <see cref="GameInputLease"/>.
/// </summary>
internal sealed record W101ProgressionStepBindings(
    WizwalkerTarget Target,
    Func<WizwalkerTarget, bool> IsCurrent,
    Func<uint> Activity,
    Func<WizwalkerTarget, uint, bool> Ready,
    Func<DataBorrow> BorrowTruth,
    Func<W101NavigationPose> ReadPose,
    Func<OperationContext, string, Func<bool>, CancellationToken, Task<RoutineReceipt>> SendKeyPulse,
    Func<OperationContext, RectangleF, Func<bool>, CancellationToken, Task<RoutineReceipt>> ClickControl,
    Func<OperationContext, (double X, double Y, double Z), string, Func<bool>, CancellationToken, Task<W101WaypointStepResult>> MoveTowardWaypoint,
    Func<double> Clock,
    Func<int, CancellationToken, Task> Delay,
    W101CombatTurnRuntime? CombatRuntime = null,
    W101DeckApplyRuntime? DeckRuntime = null,
    W101InventoryCleanupRuntime? InventoryRuntime = null,
    Func<W101ProgressionSessionState, CancellationToken, Task<IReadOnlyList<W101ObservedCombatAnomaly>>>? ObservePostCombatAnomalies = null,
    MaelstromCapabilityRouter? Router = null,
    string? PackAssetDirectory = null,
    RectangleF? PotionFlaskBounds = null,
    RectangleF? TutorialConfirmBounds = null,
    RectangleF? TrainerLearnBounds = null,
    int MaxDialoguePulses = 16,
    int SigilEntryPolls = 200, // 30 seconds by default, including countdown and loading.
    int PollMilliseconds = 150,
    Func<string, string, (string ExteriorZone, string Prompt, string InteriorZone)?>? ResolveSigilEntry = null,
    Func<long>? UtcTicks = null);

/// <summary>
/// Canonical step dispatcher connecting <see cref="W101ProgressionConductorOperation"/>
/// to <see cref="W101NavigationLegOperation"/>, <see cref="W101CombatBattleOperation"/>,
/// <see cref="W101DeckApplyOperation"/>, <see cref="W101InventoryCleanupOperation"/>,
/// interior <c>DungeonInstanceConductor</c>, dialogue/tutorial/potion handlers, and
/// post-combat boss encounter distillation (<c>combat.distill-encounter</c>).
/// </summary>
internal static class W101ProgressionStepDispatcher
{
    internal const string AwaitPotionBaseline = "awaiting-potion-baseline";
    private static readonly RectangleF DefaultPotionFlaskBounds = new(0.225f, 0.925f, 0.04f, 0.05f);

    /// <summary>
    /// Builds a complete <see cref="W101ProgressionRuntime"/> backed by <paramref name="bindings"/>.
    /// </summary>
    internal static W101ProgressionRuntime CreateRuntime(W101ProgressionStepBindings bindings)
    {
        ArgumentNullException.ThrowIfNull(bindings);
        return new W101ProgressionRuntime(
            bindings.IsCurrent,
            bindings.Activity,
            bindings.Ready,
            bindings.BorrowTruth,
            (ctx, decision, session, token) => ExecuteStepAsync(ctx, decision, session, bindings, token),
            bindings.Clock,
            bindings.Delay,
            bindings.Router);
    }

    internal static async Task<OperationOutcome> ExecuteStepAsync(
        OperationContext context,
        W101ProgressionDecisionView decision,
        W101ProgressionSessionState session,
        W101ProgressionStepBindings bindings,
        CancellationToken token)
    {
        ArgumentNullException.ThrowIfNull(context);
        ArgumentNullException.ThrowIfNull(decision);
        ArgumentNullException.ThrowIfNull(session);
        ArgumentNullException.ThrowIfNull(bindings);

        uint baseline = bindings.Activity();
        double started = bindings.Clock();

        bool Ready() =>
            !token.IsCancellationRequested &&
            context.Request.WritesGame &&
            !context.Request.DelegatedInput &&
            context.Input is { CanDispatch: true } &&
            ReferenceEquals(context.Input, GameInputLease.Current) &&
            bindings.IsCurrent(bindings.Target) &&
            bindings.Activity() == baseline &&
            bindings.Ready(bindings.Target, baseline) &&
            double.IsFinite(started) &&
            double.IsFinite(bindings.Clock());

        var borrow = bindings.BorrowTruth();
        bool inDungeon = session.InDungeonInstance ||
                         borrow.MetaTags.Any(t => t.Equals("dungeon", StringComparison.OrdinalIgnoreCase) ||
                                                  t.Equals("instance", StringComparison.OrdinalIgnoreCase));
        session.InDungeonInstance = inDungeon;

        // These legs can commit the wizard to a fight before another scheduler decision.
        if (bindings.CombatRuntime is null && decision.ActionKind is "EnterSigilInstance" or "EngageQuestMobs")
            return new OperationOutcome(OperationState.Failed, "combat-runtime-not-configured", []);

        switch (decision.ActionKind)
        {
            case "CompleteTutorialPrompt":
                return await ExecuteTutorialPromptAsync(context, decision, bindings, Ready, token).ConfigureAwait(false);

            case "AdvanceDialogue":
                return await ExecuteDialogueAdvanceAsync(context, session, bindings, Ready, token).ConfigureAwait(false);

            case "ConsumePotion":
                return await ExecuteConsumePotionAsync(context, bindings, Ready, token).ConfigureAwait(false);

            case "ExecuteCombatTurn":
                return await ExecuteCombatEncounterAsync(context, session, bindings, token).ConfigureAwait(false);

            case "SwapDeckProfile":
                return await ExecuteDeckSwapAsync(context, decision, borrow, session, bindings, token).ConfigureAwait(false);

            case "DivertToCommonsRefill":
                if (inDungeon)
                    return await ExecuteDungeonInteriorStepAsync(context, borrow, session, bindings, Ready, token).ConfigureAwait(false);
                return await ExecuteCommonsRefillAsync(context, decision, session, bindings, Ready, token).ConfigureAwait(false);

            case "DivertToInventoryCleanup":
            case "DivertToGoldSink":
                if (inDungeon)
                    return await ExecuteDungeonInteriorStepAsync(context, borrow, session, bindings, Ready, token).ConfigureAwait(false);
                return await ExecuteInventoryOrGoldDetourAsync(context, decision, borrow, session, bindings, token).ConfigureAwait(false);

            case "TakeMilestoneDetour":
                if (inDungeon)
                    return await ExecuteDungeonInteriorStepAsync(context, borrow, session, bindings, Ready, token).ConfigureAwait(false);
                return await ExecuteMilestoneDetourAsync(context, decision, session, bindings, Ready, token).ConfigureAwait(false);

            case "EnterSigilInstance":
                if (inDungeon)
                    return await ExecuteDungeonInteriorStepAsync(context, borrow, session, bindings, Ready, token).ConfigureAwait(false);
                return await ExecuteSigilEntryAsync(context, decision, session, bindings, Ready, token).ConfigureAwait(false);

            case "NavigateAndInteract":
            case "EngageQuestMobs":
                if (inDungeon)
                    return await ExecuteDungeonInteriorStepAsync(context, borrow, session, bindings, Ready, token).ConfigureAwait(false);
                return await RunNavigationLegChildAsync(context, decision, session, bindings, token).ConfigureAwait(false);

            default:
                return new OperationOutcome(OperationState.Failed, $"unsupported-progression-action:{decision.ActionKind}", []);
        }
    }

    private static async Task<OperationOutcome> ExecuteTutorialPromptAsync(
        OperationContext context,
        W101ProgressionDecisionView decision,
        W101ProgressionStepBindings bindings,
        Func<bool> ready,
        CancellationToken token)
    {
        string promptId = ReadString(decision.ActionPayload, "prompt_id") ?? "tutorial";
        RoutineReceipt receipt = bindings.TutorialConfirmBounds is { } bounds
            ? await bindings.ClickControl(context, bounds, ready, token).ConfigureAwait(false)
            : await bindings.SendKeyPulse(context, "SPACE", ready, token).ConfigureAwait(false);

        if (!receipt.InputReleased)
        {
            context.Input!.RequireRecovery("Tutorial prompt input release was not confirmed.");
            return new OperationOutcome(OperationState.CleanupFailed, "tutorial-input-release-unconfirmed", []);
        }
        if (!receipt.Accepted)
            return new OperationOutcome(OperationState.Failed, $"tutorial-dispatch-rejected:{promptId}", []);

        await bindings.Delay(bindings.PollMilliseconds, token).ConfigureAwait(false);
        return OperationOutcome.Completed($"tutorial-prompt-acknowledged:{promptId}");
    }

    private static async Task<OperationOutcome> ExecuteDialogueAdvanceAsync(
        OperationContext context,
        W101ProgressionSessionState session,
        W101ProgressionStepBindings bindings,
        Func<bool> ready,
        CancellationToken token)
    {
        int pulses = 0;
        string targetId = W101QuestStep.TargetBinding(bindings.Target);
        for (int i = 0; i < Math.Max(1, bindings.MaxDialoguePulses); i++)
        {
            var borrow = bindings.BorrowTruth();
            // A fight can start, or the panel can close, between the decision and the next key.
            if (!W101ProgressionConductorOperation.CanAdvanceDialogue(session, borrow, targetId, DateTime.UtcNow.Ticks))
                return OperationOutcome.Completed($"dialogue-yielded-after-{pulses}-pulses");

            var receipt = await bindings.SendKeyPulse(context, "SPACE", ready, token).ConfigureAwait(false);
            pulses++;
            if (!receipt.InputReleased)
            {
                context.Input!.RequireRecovery("Dialogue SPACE release was not confirmed.");
                return new OperationOutcome(OperationState.CleanupFailed, "dialogue-space-release-unconfirmed", []);
            }
            if (!receipt.Accepted)
                return new OperationOutcome(OperationState.Failed, "dialogue-space-rejected", []);

            session.LastAdvancedDialogueObservationTicks = borrow.LatestFacts!.ObservedUtc.Ticks;
            await bindings.Delay(bindings.PollMilliseconds, token).ConfigureAwait(false);
        }

        return OperationOutcome.Completed($"dialogue-advanced-{pulses}-pulses");
    }

    private static async Task<OperationOutcome> ExecuteConsumePotionAsync(
        OperationContext context,
        W101ProgressionStepBindings bindings,
        Func<bool> ready,
        CancellationToken token)
    {
        var initial = bindings.BorrowTruth();
        long Now() => bindings.UtcTicks?.Invoke() ?? DateTime.UtcNow.Ticks;
        var started = Now();
        var before = W101PotionsEvidence.ReadBorrow(initial, bindings.Target, started);
        if (context.Request.Target != W101QuestStep.TargetBinding(bindings.Target) || before is null ||
            before.Flask.Usable < 1 || before.Health.Current <= 0 ||
            (before.Health.Current == before.Health.Maximum && before.Mana.Current == before.Mana.Maximum))
            return new(OperationState.Interrupted, AwaitPotionBaseline, []);

        bool SameBaseline()
        {
            if (!ready()) return false;
            var current = bindings.BorrowTruth();
            return current.TransitionEpoch == initial.TransitionEpoch &&
                W101WizardFacts.SameSubject(initial.LatestFacts!.WizardSubject, current.LatestFacts?.WizardSubject) &&
                W101PotionsEvidence.ReadBorrow(current, bindings.Target, Now()) is { } sample &&
                sample.Flask.WizardId == before.Flask.WizardId && sample.Flask.Capacity == before.Flask.Capacity &&
                sample.Flask.Charge == before.Flask.Charge && sample.Health == before.Health && sample.Mana == before.Mana;
        }
        if (!SameBaseline()) return new(OperationState.Interrupted, AwaitPotionBaseline, []);
        var rect = bindings.PotionFlaskBounds ?? DefaultPotionFlaskBounds;
        var receipt = await bindings.ClickControl(context, rect, SameBaseline, token).ConfigureAwait(false);
        var released = Now();
        if (!receipt.InputReleased)
        {
            context.Input!.RequireRecovery("Potion flask click release was not confirmed.");
            return new OperationOutcome(OperationState.CleanupFailed, "potion-click-release-unconfirmed", []);
        }
        if (!receipt.Accepted)
            return new OperationOutcome(OperationState.Failed, "potion-click-rejected", []);

        // Allow the game to update its resource HUD. Only new observations can finish the step.
        const int recoveryWindowMs = 15_000;
        int pollMs = Math.Clamp(bindings.PollMilliseconds, 1, recoveryWindowMs);
        W101PotionsObservation? after = null;
        bool verified = false;
        int remainingMs = recoveryWindowMs;
        while (true)
        {
            token.ThrowIfCancellationRequested();
            var current = bindings.BorrowTruth();
            if (!ready() || current.TransitionEpoch != initial.TransitionEpoch || current.InCombat ||
                (current.LatestFacts is { } latest && latest.TargetId != context.Request.Target) ||
                (current.LatestFacts?.WizardSubject is { VerifiedCharacterId: not null } wizard &&
                 !W101WizardFacts.SameSubject(initial.LatestFacts!.WizardSubject, wizard)))
                break;
            long now = Now();
            if (current.LatestFacts?.ObservedUtc.Ticks > released &&
                W101PotionsEvidence.ReadBorrow(current, bindings.Target, now) is { } sample)
            {
                after = sample;
                verified = W101PotionsEvidence.Recovered(before, after, started, released, now);
                if (verified) break;
            }
            if (remainingMs == 0) break;
            int delayMs = Math.Min(pollMs, remainingMs);
            await bindings.Delay(delayMs, token).ConfigureAwait(false);
            remainingMs -= delayMs;
        }
        var evidence = Path.Combine(context.Directory, "potion-recovery.json");
        GameExperiments.WriteAtomic(evidence, new { before, after, dispatchStartedUtcTicks = started,
            releasedUtcTicks = released, receipt, verified });
        return new(verified ? OperationState.Completed : OperationState.Unknown,
            verified ? "potion-flask-consumed" : "potion-released-recovery-unverified", [evidence]);
    }

    private static async Task<OperationOutcome> ExecuteCombatEncounterAsync(
        OperationContext context,
        W101ProgressionSessionState session,
        W101ProgressionStepBindings bindings,
        CancellationToken token)
    {
        if (bindings.CombatRuntime is null)
            return new OperationOutcome(OperationState.Failed, "combat-runtime-not-configured", []);

        var battleJob = W101CombatBattleOperation.Prepare(
            bindings.Target,
            enableCombatActions: true,
            bindings.CombatRuntime with { Hub = bindings.Router?.Hub ?? bindings.CombatRuntime.Hub });
        var battleOutcome = await battleJob.Execute(context, token).ConfigureAwait(false);

        if (battleOutcome.State == OperationState.Completed)
        {
            session.ObjectiveAtBattleEnd = session.LastTrackedObjective;
            session.BattleEndedUtcTicks = DateTime.UtcNow.Ticks;
            session.CurrentDungeonFloorCleared = false;

            if (bindings.ObservePostCombatAnomalies is not null)
            {
                var anomalies = await bindings.ObservePostCombatAnomalies(session, token).ConfigureAwait(false);
                foreach (var anomaly in anomalies)
                {
                    await DistillCombatAnomalyAsync(anomaly, session, bindings, token).ConfigureAwait(false);
                }
            }
        }

        return battleOutcome;
    }

    private static async Task<OperationOutcome> ExecuteDeckSwapAsync(
        OperationContext context,
        W101ProgressionDecisionView decision,
        DataBorrow borrow,
        W101ProgressionSessionState session,
        W101ProgressionStepBindings bindings,
        CancellationToken token)
    {
        if (bindings.DeckRuntime is null)
            return new OperationOutcome(OperationState.Failed, "deck-runtime-not-configured", []);

        string toTag = ReadString(decision.ActionPayload, "to") ?? "MobAoE";
        int level = ReadFactInt(borrow, "wizard.level") ?? 1;
        var currentEquipped = session.ActiveDeckCards
            .GroupBy(c => c.Name, StringComparer.OrdinalIgnoreCase)
            .Select(g => (g.Key, g.Count()))
            .ToArray();
        var plan = W101DeckApplyOperation.SynthesizePlan(
            session.WizardSchool,
            level,
            toTag,
            currentEquipped: currentEquipped,
            hasFeint: session.HasFeintTrained,
            sunEnchantBonus: session.HighestSunEnchantBonus);
        if (plan is null)
            return new OperationOutcome(OperationState.Failed, $"deck-plan-synthesis-failed:{toTag}", []);

        var deckJob = W101DeckApplyOperation.Prepare(
            bindings.Target,
            enableActions: true,
            bindings.DeckRuntime,
            plan,
            session);
        return await deckJob.Execute(context, token).ConfigureAwait(false);
    }

    private static async Task<OperationOutcome> ExecuteCommonsRefillAsync(
        OperationContext context,
        W101ProgressionDecisionView decision,
        W101ProgressionSessionState session,
        W101ProgressionStepBindings bindings,
        Func<bool> ready,
        CancellationToken token)
    {
        var pose = bindings.ReadPose();
        if (!ZonesRoughlyEqual(pose.Zone, "COMMONS"))
        {
            var navOutcome = await RunNavigationLegChildAsync(context, decision, session, bindings, token).ConfigureAwait(false);
            if (navOutcome.State != OperationState.Completed)
                return navOutcome;
            pose = bindings.ReadPose();
            if (!ZonesRoughlyEqual(pose.Zone, "COMMONS"))
                return OperationOutcome.Completed($"commons-refill-transit:{pose.Zone}");
        }

        // Approach Fairegrounds / Potion Vendor & interact
        var step = await bindings.MoveTowardWaypoint(context, (180.0, -90.0, 0.0), "Tier1CertifiedCorridor", ready, token).ConfigureAwait(false);
        if (!step.ReleasedAllKeys)
        {
            context.Input!.RequireRecovery("Commons refill movement release was not confirmed.");
            return new OperationOutcome(OperationState.CleanupFailed, "commons-refill-move-release-unconfirmed", []);
        }
        var interact = await bindings.SendKeyPulse(context, "X", ready, token).ConfigureAwait(false);
        if (!interact.InputReleased)
        {
            context.Input!.RequireRecovery("Commons refill interact release was not confirmed.");
            return new OperationOutcome(OperationState.CleanupFailed, "commons-refill-interact-release-unconfirmed", []);
        }

        return OperationOutcome.Completed("commons-potion-refill-completed");
    }

    private static async Task<OperationOutcome> ExecuteInventoryOrGoldDetourAsync(
        OperationContext context,
        W101ProgressionDecisionView decision,
        DataBorrow borrow,
        W101ProgressionSessionState session,
        W101ProgressionStepBindings bindings,
        CancellationToken token)
    {
        if (bindings.InventoryRuntime is null)
            return new OperationOutcome(OperationState.Failed, "inventory-runtime-not-configured", []);

        var pose = bindings.ReadPose();
        if (!ZonesRoughlyEqual(pose.Zone, "BAZAAR"))
        {
            var navOutcome = await RunNavigationLegChildAsync(context, decision, session, bindings, token).ConfigureAwait(false);
            if (navOutcome.State != OperationState.Completed)
                return navOutcome;
            pose = bindings.ReadPose();
            if (!ZonesRoughlyEqual(pose.Zone, "BAZAAR"))
                return OperationOutcome.Completed($"detour-transit-in-progress:{pose.Zone}");
        }

        int level = ReadFactInt(borrow, "wizard.level") ?? 1;
        var invJob = W101InventoryCleanupOperation.Prepare(
            bindings.Target,
            enableActions: true,
            bindings.InventoryRuntime,
            session.WizardSchool,
            level,
            session);
        return await invJob.Execute(context, token).ConfigureAwait(false);
    }

    private static async Task<OperationOutcome> ExecuteMilestoneDetourAsync(
        OperationContext context,
        W101ProgressionDecisionView decision,
        W101ProgressionSessionState session,
        W101ProgressionStepBindings bindings,
        Func<bool> ready,
        CancellationToken token)
    {
        string milestone = ReadString(decision.ActionPayload, "milestone") ?? string.Empty;
        string expectedZone = milestone switch
        {
            "TrainFeintLv26" => "SCHOOL_OF_DEATH",
            "FarmSkyIronHastaLv30" => "AQUILA",
            "TrainGargantuanLv50" => "CELESTIA_BASE_CAMP",
            "FarmWaterworksGearLv60" => "CRAB_ALLEY",
            "TrainColossalLv64" => "ZAFARIA_BAOBAB",
            "FarmDarkmoorGearLv100" => "DARKMOOR",
            "TrainEpicLv110" => "ARCANUM",
            _ => ReadString(decision.ActionPayload, "target_zone") ?? "RAVENWOOD",
        };

        var pose = bindings.ReadPose();
        if (!ZonesRoughlyEqual(pose.Zone, expectedZone))
        {
            var navOutcome = await RunNavigationLegChildAsync(context, decision, session, bindings, token).ConfigureAwait(false);
            if (navOutcome.State != OperationState.Completed)
                return navOutcome;
            pose = bindings.ReadPose();
            if (!ZonesRoughlyEqual(pose.Zone, expectedZone))
                return OperationOutcome.Completed($"detour-transit-in-progress:{pose.Zone}");
        }

        // Arrived in the milestone destination zone -> approach trainer/sigil and interact!
        var approachOutcome = await RunNavigationLegChildAsync(context, decision, session, bindings, token).ConfigureAwait(false);
        if (approachOutcome.State != OperationState.Completed)
            return approachOutcome;

        if (bindings.TrainerLearnBounds is { } learnRect && milestone.StartsWith("Train", StringComparison.Ordinal))
        {
            var click = await bindings.ClickControl(context, learnRect, ready, token).ConfigureAwait(false);
            if (!click.InputReleased)
            {
                context.Input!.RequireRecovery("Trainer spell learn click release was not confirmed.");
                return new OperationOutcome(OperationState.CleanupFailed, "trainer-learn-release-unconfirmed", []);
            }
        }

        return OperationOutcome.Completed($"milestone-completed:{milestone}");
    }

    private static async Task<OperationOutcome> ExecuteSigilEntryAsync(
        OperationContext context,
        W101ProgressionDecisionView decision,
        W101ProgressionSessionState session,
        W101ProgressionStepBindings bindings,
        Func<bool> ready,
        CancellationToken token)
    {
        string? targetZone = ReadString(decision.ActionPayload, "zone");
        string? sigilName = ReadString(decision.ActionPayload, "target");
        if (string.IsNullOrWhiteSpace(targetZone) || string.IsNullOrWhiteSpace(sigilName) ||
            bindings.ResolveSigilEntry?.Invoke(targetZone, sigilName) is not { } entry ||
            string.IsNullOrWhiteSpace(entry.ExteriorZone) || string.IsNullOrWhiteSpace(entry.Prompt) ||
            string.IsNullOrWhiteSpace(entry.InteriorZone) || SameZone(entry.ExteriorZone, entry.InteriorZone))
            return new OperationOutcome(OperationState.Failed, $"sigil-entry-binding-unavailable:{sigilName}", []);

        static bool SameZone(string? first, string second) => string.Equals(first, second, StringComparison.OrdinalIgnoreCase);
        bool FreshPose(W101NavigationPose pose, DataBorrow observation, long now) =>
            !pose.Loading && observation.Grounded && observation.ObservedUtcTicks <= now &&
            observation.CanAct(now, pose.TransitionEpoch) && SameZone(observation.Location, pose.Zone);

        var startPose = bindings.ReadPose();
        if (!FreshPose(startPose, bindings.BorrowTruth(), DateTime.UtcNow.Ticks))
            return new OperationOutcome(OperationState.Failed, "sigil-approach-location-unverified", []);
        if (!SameZone(startPose.Zone, entry.ExteriorZone))
        {
            return await RunNavigationLegChildAsync(context, decision, session, bindings, token).ConfigureAwait(false);
        }

        long? interactionUtcTicks = null;
        async Task<RoutineReceipt> SendAtEntrance(OperationContext owner, string key, Func<bool> gate, CancellationToken ct)
        {
            if (key != "X")
                return await bindings.SendKeyPulse(owner, key, gate, ct).ConfigureAwait(false);
            var pose = bindings.ReadPose();
            var observed = bindings.BorrowTruth();
            long now = DateTime.UtcNow.Ticks;
            if (!gate() || !FreshPose(pose, observed, now) || pose.TransitionEpoch != startPose.TransitionEpoch ||
                !SameZone(pose.Zone, entry.ExteriorZone) || !string.Equals(pose.ActivePrompt, entry.Prompt, StringComparison.OrdinalIgnoreCase))
                throw new InvalidOperationException("sigil-entrance-prompt-unverified");
            var receipt = await bindings.SendKeyPulse(owner, key, gate, ct).ConfigureAwait(false);
            if (receipt.InputReleased && !receipt.Accepted)
                throw new InvalidOperationException("sigil-entrance-interaction-rejected");
            if (receipt.Accepted && receipt.InputReleased) interactionUtcTicks = now;
            return receipt;
        }

        var navOutcome = await RunNavigationLegChildAsync(context, decision, session,
            bindings with { SendKeyPulse = SendAtEntrance }, token).ConfigureAwait(false);
        if (navOutcome.State != OperationState.Completed || interactionUtcTicks is not long enteredAfter)
            return navOutcome;

        for (int poll = 0; poll < bindings.SigilEntryPolls; poll++)
        {
            token.ThrowIfCancellationRequested();
            var pose = bindings.ReadPose();
            var observed = bindings.BorrowTruth();
            if (ready() && pose.TransitionEpoch > startPose.TransitionEpoch && observed.ObservedUtcTicks >= enteredAfter &&
                FreshPose(pose, observed, DateTime.UtcNow.Ticks))
            {
                if (!SameZone(pose.Zone, entry.InteriorZone))
                    return new OperationOutcome(OperationState.Failed, $"sigil-unexpected-landing:{pose.Zone}", navOutcome.Artifacts);
                session.InDungeonInstance = true;
                session.ActiveDungeonName = sigilName;
                session.CurrentDungeonFloor = 0;
                session.CurrentDungeonFloorCleared = false;
                return OperationOutcome.Completed($"entered-sigil-instance:{sigilName}", navOutcome.Artifacts);
            }
            await bindings.Delay(bindings.PollMilliseconds, token).ConfigureAwait(false);
        }

        return new OperationOutcome(OperationState.Failed, $"sigil-instance-entry-timeout:{sigilName}", navOutcome.Artifacts);
    }

    private static async Task<OperationOutcome> ExecuteDungeonInteriorStepAsync(
        OperationContext context,
        DataBorrow borrow,
        W101ProgressionSessionState session,
        W101ProgressionStepBindings bindings,
        Func<bool> ready,
        CancellationToken token)
    {
        var facts = borrow.LatestFacts?.Values;
        double hpRatio = ReadFactRatio(borrow, "health", "health.max", 1.0);
        double manaRatio = ReadFactRatio(borrow, "mana", "mana.max", 1.0);
        int potions = MaelstromDataHub.ReadUsablePotions(facts) ?? borrow.ResourcesDomain?.Potions ?? 0;
        bool inCombat = borrow.InCombat;
        bool dialogue = ReadFactBool(borrow, "dialogue") ?? false;
        string? puzzlePrompt = ReadFactString(facts, "dungeon.puzzle_prompt");
        bool freshDungeonFacts = W101ProgressionConductorOperation.FreshTargetFacts(
            borrow, W101QuestStep.TargetBinding(bindings.Target), session.BattleEndedUtcTicks, DateTime.UtcNow.Ticks);
        bool objDone = freshDungeonFacts && ReadFactBool(borrow, "dungeon.objective_complete") == true;
        session.CurrentDungeonFloorCleared = freshDungeonFacts && ReadFactBool(borrow, "dungeon.room_cleared") == true;
        int totalFloors = Math.Max(1, ReadFactInt(borrow, "dungeon.total_floors") ?? session.TotalDungeonFloors);
        session.TotalDungeonFloors = totalFloors;

        var redWisp = ReadWispCoords(facts, "dungeon.red_wisp");
        var blueWisp = ReadWispCoords(facts, "dungeon.blue_wisp");

        var dungeonCtx = new
        {
            dungeon_name = session.ActiveDungeonName ?? borrow.Location ?? "Dungeon",
            current_floor_index = Math.Max(0, session.CurrentDungeonFloor),
            total_expected_floors = totalFloors,
            is_boss_room = (ReadFactBool(borrow, "dungeon.is_boss_room") ?? false) || (session.CurrentDungeonFloor + 1 >= totalFloors),
            boss_name = ReadFactString(facts, "dungeon.boss_name"),
            boss_school = string.IsNullOrWhiteSpace(session.TargetEnemySchool) ? ReadFactString(facts, "dungeon.boss_school") : session.TargetEnemySchool,
            wizard_school = session.WizardSchool,
            active_deck_tag = session.ActiveDeckTag,
            in_combat = inCombat,
            dialogue_open = dialogue,
            room_puzzle_prompt = puzzlePrompt,
            room_cleared = session.CurrentDungeonFloorCleared,
            dungeon_objective_complete = objDone,
            health_ratio = hpRatio,
            mana_ratio = manaRatio,
            potions_available = potions,
            red_wisp_nearby = redWisp,
            blue_wisp_nearby = blueWisp,
            quest_arrow_active = ReadFactBool(borrow, "quest.guide_arrow_active") ?? true,
            quest_arrow_heading_rad = ReadFactDouble(facts, "quest.guide_arrow_heading") ?? 0.0,
        };

        string reqJson = JsonSerializer.Serialize(new { context = dungeonCtx });
        string decJson;
        if (bindings.Router is not null)
        {
            var routed = await bindings.Router.DispatchAsync(
                new CapabilityRequest("dungeon.evaluate", CombatTurnRequestJson: reqJson),
                token).ConfigureAwait(false);
            decJson = routed.Payload as string ?? string.Empty;
        }
        else
        {
            decJson = MaelstromRustBridge.EvaluateDungeonInstanceJson(reqJson);
        }

        if (string.IsNullOrWhiteSpace(decJson))
            return new OperationOutcome(OperationState.Failed, "dungeon-evaluation-unavailable", []);

        using var doc = JsonDocument.Parse(decJson);
        if (!doc.RootElement.TryGetProperty("action", out var actionEl))
            return new OperationOutcome(OperationState.Failed, "dungeon-decision-malformed", []);

        string actionName = actionEl.ValueKind == JsonValueKind.String
            ? (actionEl.GetString() ?? string.Empty)
            : actionEl.EnumerateObject().First().Name;
        JsonElement actionBody = actionEl.ValueKind == JsonValueKind.Object
            ? actionEl.EnumerateObject().First().Value
            : actionEl;

        switch (actionName)
        {
            case "ExecuteCombatRoom":
                return await ExecuteCombatEncounterAsync(context, session, bindings, token).ConfigureAwait(false);

            case "AdvanceDungeonDialogue":
                return await ExecuteDialogueAdvanceAsync(context, session, bindings, ready, token).ConfigureAwait(false);

            case "DrinkPotionBeforeRoom":
                return await ExecuteConsumePotionAsync(context, bindings, ready, token).ConfigureAwait(false);

            case "CollectDungeonWisp":
                {
                    var wp = ReadTuple3(actionBody, "waypoint") ?? (0.0, 0.0, 0.0);
                    var step = await bindings.MoveTowardWaypoint(context, wp, "DungeonWispCollect", ready, token).ConfigureAwait(false);
                    if (!step.ReleasedAllKeys)
                    {
                        context.Input!.RequireRecovery("Dungeon wisp collection movement release unconfirmed.");
                        return new OperationOutcome(OperationState.CleanupFailed, "dungeon-wisp-release-unconfirmed", []);
                    }
                    return OperationOutcome.Completed("collected-dungeon-wisp");
                }

            case "SwapDungeonDeck":
                {
                    string toTag = ReadString(actionBody, "to") ?? "BossFeint";
                    using var swapDoc = JsonDocument.Parse(JsonSerializer.Serialize(new { from = session.ActiveDeckTag, to = toTag }));
                    var syntheticSwap = new W101ProgressionDecisionView("Dungeon", "SwapDeckProfile", swapDoc.RootElement.Clone(), "Dungeon deck swap");
                    var swapOutcome = await ExecuteDeckSwapAsync(context, syntheticSwap, borrow, session, bindings, token).ConfigureAwait(false);
                    if (swapOutcome.State == OperationState.Completed)
                        session.ActiveDeckTag = toTag;
                    return swapOutcome;
                }

            case "SolveRoomPuzzle":
                {
                    string prompt = ReadString(actionBody, "prompt") ?? "Puzzle";
                    var pulse = await bindings.SendKeyPulse(context, "X", ready, token).ConfigureAwait(false);
                    if (!pulse.InputReleased)
                    {
                        context.Input!.RequireRecovery("Dungeon puzzle interact release unconfirmed.");
                        return new OperationOutcome(OperationState.CleanupFailed, "dungeon-puzzle-release-unconfirmed", []);
                    }
                    return OperationOutcome.Completed($"solved-dungeon-puzzle:{prompt}");
                }

            case "AdvanceToNextFloor":
                {
                    int nextFloor = (int)(ReadDouble(actionBody, "next_floor_index") ?? (session.CurrentDungeonFloor + 1));
                    var step = await bindings.MoveTowardWaypoint(context, (0.0, 120.0, 0.0), "DungeonFloorAdvance", ready, token).ConfigureAwait(false);
                    if (!step.ReleasedAllKeys)
                    {
                        context.Input!.RequireRecovery("Dungeon floor advance release unconfirmed.");
                        return new OperationOutcome(OperationState.CleanupFailed, "dungeon-advance-release-unconfirmed", []);
                    }
                    session.CurrentDungeonFloor = nextFloor;
                    session.CurrentDungeonFloorCleared = false;
                    return OperationOutcome.Completed($"advanced-dungeon-floor:{nextFloor}");
                }

            case "EngageFloorEncounter":
                {
                    if (bindings.CombatRuntime is null)
                        return new OperationOutcome(OperationState.Failed, "combat-runtime-not-configured", []);
                    if (session.BattleEndedUtcTicks > 0 && (!freshDungeonFacts ||
                        W101ProgressionConductorOperation.CheckBattleCredit(session, borrow, W101QuestStep.TargetBinding(bindings.Target),
                            "EngageQuestMobs", DateTime.UtcNow.Ticks) is not null ||
                        session.LastTrackedObjective?.Action is not (W101QuestIntentAction.Defeat or W101QuestIntentAction.DefeatAndCollect or W101QuestIntentAction.Assault)))
                        return new OperationOutcome(OperationState.Interrupted, "awaiting-dungeon-encounter-objective", []);
                    string targetName = ReadString(actionBody, "target_name") ?? "Dungeon Encounter";
                    long approachStarted = DateTime.UtcNow.Ticks;
                    var step = await bindings.MoveTowardWaypoint(context, (0.0, 180.0, 0.0), "DungeonPullEncounter", ready, token).ConfigureAwait(false);
                    if (!step.ReleasedAllKeys)
                    {
                        context.Input!.RequireRecovery("Dungeon encounter pull release unconfirmed.");
                        return new OperationOutcome(OperationState.CleanupFailed, "dungeon-pull-release-unconfirmed", []);
                    }
                    var after = bindings.BorrowTruth();
                    if (!step.InterruptedByCombat && !(W101ProgressionConductorOperation.FreshTargetFacts(after,
                        W101QuestStep.TargetBinding(bindings.Target), approachStarted, DateTime.UtcNow.Ticks) &&
                        (ReadFactBool(after, "combat.hand_visible") == true || ReadFactBool(after, "combat.planning_visible") == true)))
                        return new OperationOutcome(OperationState.Interrupted, "awaiting-dungeon-combat-observation", []);
                    return OperationOutcome.Completed($"engaged-dungeon-floor:{targetName}");
                }

            case "ExitCompletedDungeon":
            case "EmergencyExitDungeon":
                {
                    string exitKey = session.ActiveDetourBookmark is { MarkPlaced: true } ? "R" : "END";
                    var exitReceipt = await bindings.SendKeyPulse(context, exitKey, ready, token).ConfigureAwait(false);
                    if (!exitReceipt.InputReleased)
                    {
                        context.Input!.RequireRecovery("Dungeon exit key release unconfirmed.");
                        return new OperationOutcome(OperationState.CleanupFailed, "dungeon-exit-release-unconfirmed", []);
                    }
                    session.InDungeonInstance = false;
                    session.ActiveDungeonName = null;
                    session.CurrentDungeonFloor = 0;
                    session.CurrentDungeonFloorCleared = false;
                    if (exitKey == "R")
                        session.ActiveDetourBookmark = null;
                    return OperationOutcome.Completed($"exited-dungeon:{actionName}");
                }

            default:
                return new OperationOutcome(OperationState.Failed, $"unsupported-dungeon-action:{actionName}", []);
        }
    }

    private static async Task<OperationOutcome> RunNavigationLegChildAsync(
        OperationContext context,
        W101ProgressionDecisionView decision,
        W101ProgressionSessionState session,
        W101ProgressionStepBindings bindings,
        CancellationToken token)
    {
        var navRuntime = new W101NavigationLegRuntime(
            bindings.IsCurrent,
            bindings.Activity,
            bindings.Ready,
            bindings.BorrowTruth,
            bindings.ReadPose,
            bindings.SendKeyPulse,
            bindings.MoveTowardWaypoint,
            bindings.Clock,
            bindings.Delay,
            Router: bindings.Router,
            PackAssetDirectory: bindings.PackAssetDirectory);

        var navJob = W101NavigationLegOperation.Prepare(
            bindings.Target,
            enableActions: true,
            decision,
            navRuntime,
            session);
        return await navJob.Execute(context, token).ConfigureAwait(false);
    }

    private static async Task DistillCombatAnomalyAsync(
        W101ObservedCombatAnomaly anomaly,
        W101ProgressionSessionState session,
        W101ProgressionStepBindings bindings,
        CancellationToken token)
    {
        string reqJson = JsonSerializer.Serialize(new
        {
            observation = new
            {
                boss_name = anomaly.BossName,
                active_round = anomaly.ActiveRound,
                trigger_spell_type = anomaly.TriggerSpellType,
                anomaly = anomaly.AnomalyPayload,
            },
        });

        bool ok;
        if (bindings.Router is not null)
        {
            var outcome = await bindings.Router.DispatchAsync(
                new CapabilityRequest(
                    "combat.distill-encounter",
                    AssetDirectory: bindings.PackAssetDirectory,
                    CombatTurnRequestJson: reqJson),
                token).ConfigureAwait(false);
            ok = outcome.Executed;
        }
        else
        {
            string updatedJson = MaelstromRustBridge.DistillCombatEncounterJson(reqJson);
            ok = !string.IsNullOrWhiteSpace(updatedJson) && !updatedJson.Contains("\"error\"", StringComparison.Ordinal);
            if (ok && !string.IsNullOrWhiteSpace(bindings.PackAssetDirectory))
            {
                string fullDir = Path.GetFullPath(bindings.PackAssetDirectory);
                Directory.CreateDirectory(fullDir);
                File.WriteAllText(Path.Combine(fullDir, "combat_knowledge.json"), updatedJson);
            }
        }

        if (ok)
        {
            string entry = $"{anomaly.BossName}:{anomaly.SummaryTag}";
            if (!session.DistilledCombatEncounters.Contains(entry, StringComparer.OrdinalIgnoreCase))
                session.DistilledCombatEncounters.Add(entry);
        }
    }

    private static bool ZonesRoughlyEqual(string a, string b)
    {
        string na = new(a.Where(char.IsLetterOrDigit).Select(char.ToUpperInvariant).ToArray());
        string nb = new(b.Where(char.IsLetterOrDigit).Select(char.ToUpperInvariant).ToArray());
        return na.Length > 0 && (na.Contains(nb, StringComparison.Ordinal) || nb.Contains(na, StringComparison.Ordinal));
    }

    private static string? ReadString(JsonElement el, string prop) =>
        el.ValueKind == JsonValueKind.Object && el.TryGetProperty(prop, out var v) && v.ValueKind == JsonValueKind.String
            ? v.GetString()
            : null;

    private static double? ReadDouble(JsonElement el, string prop) =>
        el.ValueKind == JsonValueKind.Object && el.TryGetProperty(prop, out var v) && v.ValueKind == JsonValueKind.Number && v.TryGetDouble(out double d)
            ? d
            : null;

    private static (double, double, double)? ReadTuple3(JsonElement el, string prop)
    {
        if (el.ValueKind == JsonValueKind.Object && el.TryGetProperty(prop, out var arr) &&
            arr.ValueKind == JsonValueKind.Array && arr.GetArrayLength() >= 3 &&
            arr[0].TryGetDouble(out double x) && arr[1].TryGetDouble(out double y) && arr[2].TryGetDouble(out double z))
        {
            return (x, y, z);
        }
        return null;
    }

    private static int? ReadFactInt(DataBorrow borrow, string key) =>
        ReadFactDouble(borrow.LatestFacts?.Values, key) is { } d ? (int)Math.Round(d) : null;

    private static bool? ReadFactBool(DataBorrow borrow, string key) =>
        borrow.LatestFacts?.Values is { } f && f.TryGetValue(key, out var el)
            ? el.ValueKind switch
            {
                JsonValueKind.True => true,
                JsonValueKind.False => false,
                _ => null,
            }
            : null;

    private static double? ReadFactDouble(IReadOnlyDictionary<string, JsonElement>? facts, string key) =>
        facts is not null && facts.TryGetValue(key, out var el) && el.ValueKind == JsonValueKind.Number && el.TryGetDouble(out double d)
            ? d
            : null;

    private static string? ReadFactString(IReadOnlyDictionary<string, JsonElement>? facts, string key) =>
        facts is not null && facts.TryGetValue(key, out var el) && el.ValueKind == JsonValueKind.String
            ? el.GetString()
            : null;

    private static double ReadFactRatio(DataBorrow borrow, string curKey, string maxKey, double fallback)
    {
        var f = borrow.LatestFacts?.Values;
        if (ReadFactDouble(f, curKey) is { } cur && ReadFactDouble(f, maxKey) is > 0 and var max)
            return Math.Clamp(cur / max, 0.0, 1.0);
        return fallback;
    }

    private static double[]? ReadWispCoords(IReadOnlyDictionary<string, JsonElement>? facts, string key)
    {
        if (facts is null || !facts.TryGetValue(key, out var el))
            return null;
        if (el.ValueKind == JsonValueKind.Array && el.GetArrayLength() >= 3 &&
            el[0].TryGetDouble(out double x) && el[1].TryGetDouble(out double y) && el[2].TryGetDouble(out double z))
        {
            return [x, y, z];
        }
        return null;
    }
}
