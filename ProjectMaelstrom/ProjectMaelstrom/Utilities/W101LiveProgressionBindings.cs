using System.Text.Json;
using ProjectMaelstrom.Data;
using ProjectMaelstrom.Routing;

namespace ProjectMaelstrom.Utilities;

/// <summary>
/// Raw Spellbook Deck UI element observed from a live UI-tree or anchor scan (`[left, top, right, bottom]` pixels).
/// </summary>
internal sealed record W101RawDeckSlotElement(
    string SpellName,
    int CopiesEquipped,
    int[]? AddPixelRect = null,
    int[]? RemovePixelRect = null);

/// <summary>
/// Raw Backpack / Bazaar UI item element observed from a live UI-tree or anchor scan (`[left, top, right, bottom]` pixels).
/// </summary>
internal sealed record W101RawInventoryItemElement(
    W101InventoryUiItem Item,
    int[]? SlotPixelRect = null);

/// <summary>
/// Timing and safety tolerances for closed-loop <see cref="PathFollower"/> steering bursts.
/// </summary>
internal sealed record W101LiveSteeringLimits(
    double CorridorClearance = 90.0,
    double ArrivalRadius = 24.0,
    double VerticalTolerance = 30.0,
    double StuckMs = 600.0,
    double MinimumProgress = 4.0,
    int PulseDurationMs = 95,
    int MaxClosedLoopTicks = 48,
    int InterSampleDelayMs = 45);

/// <summary>
/// Live Client Observation, Closed-Loop <see cref="PathFollower"/> Steering, and UI Reader Binder.
/// Connects reviewed <see cref="W101UiTreeResult"/> readings, <see cref="W101ResourceFacts"/>,
/// <see cref="PathFollower"/>, <see cref="W101NavigationInput"/> release verification, and
/// Spellbook/Backpack raw client rectangles directly to <see cref="W101ProgressionStepBindings"/>.
/// </summary>
internal static class W101LiveProgressionBindings
{
    /// <summary>
    /// Validates and ingests a restored <see cref="W101UiTreeResult"/> into <paramref name="hub"/>,
    /// returning the projected <see cref="W101NavigationPose"/>. Refuses uncleaned or unhooked reads.
    /// </summary>
    internal static W101NavigationPose IngestUiTreeIntoDataHub(
        W101UiTreeResult reading,
        MaelstromDataHub hub,
        long transitionEpoch,
        IReadOnlyDictionary<string, JsonElement>? extraFacts = null,
        long? receivedUtcTicks = null)
    {
        ArgumentNullException.ThrowIfNull(reading);
        ArgumentNullException.ThrowIfNull(hub);

        long received = receivedUtcTicks ?? DateTime.UtcNow.Ticks;
        long nowTicks = reading.ObservedUtcTicks > 0 ? reading.ObservedUtcTicks : received;
        if (reading.Loading == true)
        {
            var loadingBorrow = hub.PublishLoadingTransition(true, nowTicks);
            return ProjectNavigationPose(reading, loadingBorrow);
        }

        if (reading.Status != "observed" || !reading.CleanupConfirmed || !reading.HookRestored || reading.Loading != false)
        {
            return ProjectNavigationPose(null, hub.Borrow());
        }

        hub.PublishLoadingTransition(false, nowTicks);

        string? zoneName = ExtractZoneName(reading);
        long acquiredTicks = reading.StatesObservedUtcTicks > 0 && reading.StatesObservedUtcTicks <= nowTicks ? reading.StatesObservedUtcTicks : nowTicks;
        var panels = reading.CombatContext is { } observed && W101UiTreeOperation.ValidCombatPanels(observed, reading.StatesObservedUtcTicks, nowTicks, nowTicks)
            ? observed : null;
        var tags = new List<string>();
        if (panels?.PlanningVisible == true || panels?.HandVisible == true) tags.Add("combat");

        if (!string.IsNullOrWhiteSpace(zoneName))
        {
            hub.PublishGrounding(new GroundingSnapshot(
                SchemaVersion: 1,
                TransitionEpoch: transitionEpoch,
                Grounded: true,
                PendingPostTransition: false,
                Location: zoneName,
                Source: W101FactsMapper.UiProducer,
                MetaTags: tags,
                SourceObservedUtcTicks: acquiredTicks,
                GroundedUtcTicks: nowTicks,
                IsStale: false,
                EnergyRegenMonitorActive: false,
                EnergyPercent: null,
                ReflexRuns: 0,
                ShortTermRuns: 0,
                LongTermRuns: 0));
        }

        var facts = new Dictionary<string, JsonElement>(StringComparer.OrdinalIgnoreCase);
        if (!string.IsNullOrWhiteSpace(zoneName)) facts["zone"] = JsonSerializer.SerializeToElement(zoneName);
        if (panels is not null)
        {
            facts["combat.hand_visible"] = JsonSerializer.SerializeToElement(panels.HandVisible);
            facts["combat.planning_visible"] = JsonSerializer.SerializeToElement(panels.PlanningVisible);
        }
        W101ResourceFacts.Add(facts, reading.Resources, acquiredTicks);
        var subject = W101WizardFacts.AddObserved(facts, reading, received);
        if (subject is null && reading.WizardReference is { } reference &&
            W101WizardFacts.Add(facts, reading, reading.WizardSubject, reference, received))
            subject = reading.WizardSubject;
        if (subject is not null && reading.WizardSubject is { } reported && !W101WizardFacts.SameSubject(subject, reported))
        {
            subject = null;
            facts.Remove("gold.current");
            facts.Remove("wizard.level");
        }

        foreach (var (name, key) in new[]
                 {
                     ("interactionPrompt", "interactionPrompt"),
                     ("dialogue", "dialogue"),
                     ("menu", "menu"),
                     ("nativeIdle", "nativeIdle"),
                 })
        {
            if (reading.StableStates.TryGetValue(key, out var val) && val is not null)
                facts[name] = JsonSerializer.SerializeToElement(val.Value);
        }

        if (!string.IsNullOrWhiteSpace(reading.StableQuestContext?.ObjectiveText))
            facts["quest.objective"] = JsonSerializer.SerializeToElement(reading.StableQuestContext.ObjectiveText);

        if (reading.PoseCandidate?.Position is { } pos)
        {
            facts["player.x"] = JsonSerializer.SerializeToElement(pos.X);
            facts["player.y"] = JsonSerializer.SerializeToElement(pos.Y);
            facts["player.z"] = JsonSerializer.SerializeToElement(pos.Z);
        }
        if (reading.PoseCandidate?.YawRadians is { } yaw && double.IsFinite(yaw))
            facts["player.yaw"] = JsonSerializer.SerializeToElement(yaw);

        if (extraFacts is not null)
        {
            foreach (var kv in extraFacts)
                if (!kv.Key.Equals(W101PotionsEvidence.ObservationFact, StringComparison.OrdinalIgnoreCase))
                    facts[kv.Key] = kv.Value;
        }

        if (subject?.VerifiedCharacterId is { } owner &&
            W101PotionsEvidence.ReadObservation(reading, reading.Target, reading.RunId, received) is { } potion &&
            potion.Flask.WizardId == owner)
            facts[W101PotionsEvidence.ObservationFact] = JsonSerializer.SerializeToElement(potion);

        var updatedBorrow = hub.PublishFacts(new JobFacts(
            "wizard101",
            W101QuestStep.TargetBinding(reading.Target),
            new DateTime(acquiredTicks, DateTimeKind.Utc),
            facts,
            W101FactsMapper.UiProducer, subject));

        return ProjectNavigationPose(reading, updatedBorrow);
    }

    /// <summary>
    /// Projects a <see cref="W101UiTreeResult"/> and <see cref="DataBorrow"/> into a bounded <see cref="W101NavigationPose"/>.
    /// </summary>
    internal static W101NavigationPose ProjectNavigationPose(W101UiTreeResult? reading, DataBorrow borrow)
    {
        var facts = borrow.LatestFacts?.Values;
        string zone = ExtractZoneName(reading)
            ?? borrow.Location
            ?? ReadString(facts, "zone")
            ?? "COMMONS";

        double x = reading?.PoseCandidate?.Position?.X ?? ReadDouble(facts, "player.x") ?? 0.0;
        double y = reading?.PoseCandidate?.Position?.Y ?? ReadDouble(facts, "player.y") ?? 0.0;
        double z = reading?.PoseCandidate?.Position?.Z ?? ReadDouble(facts, "player.z") ?? 0.0;
        double yaw = reading?.PoseCandidate?.YawRadians ?? ReadDouble(facts, "player.yaw") ?? 0.0;
        bool loading = reading?.Loading == true || borrow.Loading;
        bool inCombat = borrow.InCombat;
        string? prompt = reading?.StableInteractionTitle ?? reading?.InteractionTitle;

        return new W101NavigationPose(
            Zone: zone,
            X: x,
            Y: y,
            Z: z,
            YawRad: yaw,
            TransitionEpoch: borrow.TransitionEpoch,
            Loading: loading,
            InCombat: inCombat,
            ActivePrompt: prompt);
    }

    /// <summary>
    /// Executes one closed-loop <see cref="PathFollower"/> waypoint segment using supervised
    /// <c>W</c>/<c>A</c>/<c>D</c> pulses, <see cref="PathFollower.RecordApplied"/> progress/stall
    /// accounting, mid-walk combat-pull interruption, and mandatory <see cref="W101NavigationInput.ReleaseAsync"/>
    /// key-up verification.
    /// </summary>
    internal static async Task<W101WaypointStepResult> ExecuteClosedLoopWaypointStepAsync(
        OperationContext context,
        WizwalkerTarget target,
        (double X, double Y, double Z) goal,
        Func<CancellationToken, Task<W101NavigationPose>> samplePoseAsync,
        Func<bool> ready,
        Func<double> clock,
        Func<int, CancellationToken, Task> delay,
        Func<string, bool, bool>? sendKey = null,
        W101LiveSteeringLimits? limits = null,
        CancellationToken token = default)
    {
        ArgumentNullException.ThrowIfNull(context);
        ArgumentNullException.ThrowIfNull(target);
        ArgumentNullException.ThrowIfNull(samplePoseAsync);
        ArgumentNullException.ThrowIfNull(ready);
        ArgumentNullException.ThrowIfNull(clock);
        ArgumentNullException.ThrowIfNull(delay);

        limits ??= new W101LiveSteeringLimits();
        sendKey ??= (key, release) => W101ModuleInput.Send(target, key, release);

        bool Owned() =>
            !token.IsCancellationRequested &&
            context.Request.WritesGame &&
            !context.Request.DelegatedInput &&
            context.Input is { CanDispatch: true } &&
            ReferenceEquals(context.Input, GameInputLease.Current) &&
            ready();

        var startPose = await samplePoseAsync(token).ConfigureAwait(false);
        if (startPose.InCombat)
            return new W101WaypointStepResult(false, false, InterruptedByCombat: true, ReleasedAllKeys: true, startPose);

        double initialDist = Math.Sqrt(Math.Pow(goal.X - startPose.X, 2) + Math.Pow(goal.Y - startPose.Y, 2));
        if (initialDist <= limits.ArrivalRadius && Math.Abs(goal.Z - startPose.Z) <= limits.VerticalTolerance)
            return new W101WaypointStepResult(Reached: true, Stalled: false, InterruptedByCombat: false, ReleasedAllKeys: true, startPose);

        string contextId = $"{W101QuestStep.TargetBinding(target)}.epoch.{startPose.TransitionEpoch}";
        var follower = new PathFollower(
            [
                new PathPoint(startPose.X, startPose.Y, startPose.Z, limits.CorridorClearance),
                new PathPoint(goal.X, goal.Y, goal.Z, limits.CorridorClearance),
            ],
            new PathFollowerOptions(
                Zone: startPose.Zone,
                Context: contextId,
                Lookahead: Math.Max(40.0, limits.ArrivalRadius * 2.5),
                ArrivalRadius: limits.ArrivalRadius,
                VerticalTolerance: limits.VerticalTolerance,
                StuckMs: limits.StuckMs,
                MinimumProgress: limits.MinimumProgress,
                MaximumSampleGapMs: Math.Max(500.0, limits.PulseDurationMs * 4.0),
                IntentLifetimeMs: Math.Max(150.0, limits.PulseDurationMs * 2.0),
                MaximumSampleAgeMs: 250.0));

        bool allKeysReleased = true;
        var currentPose = startPose;

        for (int tick = 0; tick < limits.MaxClosedLoopTicks; tick++)
        {
            if (!Owned())
                return new W101WaypointStepResult(false, false, false, allKeysReleased, currentPose);

            if (tick > 0)
                currentPose = await samplePoseAsync(token).ConfigureAwait(false);

            if (currentPose.InCombat)
                return new W101WaypointStepResult(false, false, InterruptedByCombat: true, ReleasedAllKeys: allKeysReleased, currentPose);

            double nowMs = clock();
            var obs = new PathObservation(
                currentPose.X,
                currentPose.Y,
                currentPose.Z,
                currentPose.YawRad,
                nowMs,
                currentPose.Zone,
                contextId,
                Fresh: true,
                Loading: currentPose.Loading,
                Focused: Owned());

            var motion = follower.Observe(obs, nowMs);
            if (motion.State == "arrived")
                return new W101WaypointStepResult(Reached: true, Stalled: false, InterruptedByCombat: false, ReleasedAllKeys: allKeysReleased, currentPose);

            if (motion.State == "confirm")
            {
                await delay(limits.InterSampleDelayMs, token).ConfigureAwait(false);
                continue;
            }

            if (motion.State is "blocked" or "invalidated")
                return new W101WaypointStepResult(Reached: false, Stalled: true, InterruptedByCombat: false, ReleasedAllKeys: allKeysReleased, currentPose);

            if (motion.State != "follow")
            {
                await delay(limits.InterSampleDelayMs, token).ConfigureAwait(false);
                continue;
            }

            double dispatchedMs = clock();
            bool acceptedAny = false;

            if (motion.Turn != 0)
            {
                string turnKey = motion.Turn > 0 ? "A" : "D";
                int turnMs = (int)Math.Clamp(Math.Abs(motion.HeadingError) * 180.0, 35.0, limits.PulseDurationMs);
                var (turnAccepted, turnReleased) = await ExecuteGuardedKeyHoldAsync(
                    context, turnKey, turnMs, Owned, sendKey, delay, token).ConfigureAwait(false);
                acceptedAny |= turnAccepted;
                allKeysReleased &= turnReleased;
                if (!turnReleased)
                    return new W101WaypointStepResult(false, false, false, false, currentPose);
            }

            bool forwardApplied = false;
            if (motion.Forward)
            {
                var (fwdAccepted, fwdReleased) = await ExecuteGuardedKeyHoldAsync(
                    context, "W", limits.PulseDurationMs, Owned, sendKey, delay, token).ConfigureAwait(false);
                acceptedAny |= fwdAccepted;
                forwardApplied = fwdAccepted;
                allKeysReleased &= fwdReleased;
                if (!fwdReleased)
                    return new W101WaypointStepResult(false, false, false, false, currentPose);
            }

            double releasedMs = Math.Max(dispatchedMs, clock());
            follower.RecordApplied(
                motion,
                new PathMotionReceipt(
                    SequenceId: motion.SequenceId,
                    DispatchAccepted: acceptedAny,
                    ReportedMs: releasedMs,
                    DispatchedMs: acceptedAny ? dispatchedMs : null,
                    MotionObservedMs: null,
                    ReleasedMs: acceptedAny ? releasedMs : null,
                    ForwardApplied: acceptedAny ? forwardApplied : null));
        }

        double endDist = Math.Sqrt(Math.Pow(goal.X - currentPose.X, 2) + Math.Pow(goal.Y - currentPose.Y, 2));
        bool reachedAtEnd = endDist <= limits.ArrivalRadius && Math.Abs(goal.Z - currentPose.Z) <= limits.VerticalTolerance;
        return new W101WaypointStepResult(
            Reached: reachedAtEnd,
            Stalled: !reachedAtEnd,
            InterruptedByCombat: false,
            ReleasedAllKeys: allKeysReleased,
            EndPose: currentPose);
    }

    /// <summary>
    /// Converts raw pixel-space Spellbook UI elements into a normalized <see cref="W101DeckUiSnapshot"/>.
    /// </summary>
    internal static W101DeckUiSnapshot BuildDeckUiSnapshot(
        string snapshotId,
        long observedUtcTicks,
        Size clientSize,
        bool spellbookOpen,
        string? activeArchmasterySchool,
        IReadOnlyList<W101RawDeckSlotElement> elements,
        IReadOnlyDictionary<string, int[]>? rawArchmasteryButtons = null,
        bool cleanupConfirmed = true)
    {
        var slots = elements
            .Select(e => new W101DeckUiCardSlot(
                e.SpellName,
                e.CopiesEquipped,
                NormalizePixelRect(e.AddPixelRect, clientSize),
                NormalizePixelRect(e.RemovePixelRect, clientSize)))
            .ToArray();

        Dictionary<string, RectangleF>? archButtons = null;
        if (rawArchmasteryButtons is not null)
        {
            archButtons = new Dictionary<string, RectangleF>(StringComparer.OrdinalIgnoreCase);
            foreach (var kv in rawArchmasteryButtons)
            {
                if (NormalizePixelRect(kv.Value, clientSize) is { } norm)
                    archButtons[kv.Key] = norm;
            }
        }

        return new W101DeckUiSnapshot(
            Id: snapshotId,
            ObservedUtcTicks: observedUtcTicks,
            CleanupConfirmed: cleanupConfirmed,
            SpellbookOpen: spellbookOpen,
            ActiveArchmasterySchool: activeArchmasterySchool,
            Cards: slots,
            ArchmasteryPipButtons: archButtons);
    }

    /// <summary>
    /// Converts raw pixel-space Backpack/Bazaar item elements + optional BGRA frame into a normalized,
    /// padlock-corroborated <see cref="W101InventoryUiSnapshot"/>.
    /// </summary>
    internal static W101InventoryUiSnapshot BuildInventoryUiSnapshot(
        string snapshotId,
        long observedUtcTicks,
        Size clientSize,
        bool backpackOpen,
        int currentGold,
        int maxGold,
        int backpackCapacity,
        bool bazaarAccessible,
        IReadOnlyList<W101RawInventoryItemElement> elements,
        byte[]? frameBgra = null,
        int[]? equipPixelRect = null,
        int[]? lockPixelRect = null,
        int[]? bankPixelRect = null,
        int[]? quickSellPixelRect = null,
        int[]? bazaarSellPixelRect = null,
        int[]? goldSinkBuyPixelRect = null,
        bool cleanupConfirmed = true)
    {
        var normalizedItems = elements
            .Select(e => e.SlotPixelRect is not null && NormalizePixelRect(e.SlotPixelRect, clientSize) is { } rect
                ? e.Item with { SlotBounds = rect }
                : e.Item)
            .ToArray();

        var rawSnap = new W101InventoryUiSnapshot(
            Id: snapshotId,
            ObservedUtcTicks: observedUtcTicks,
            CleanupConfirmed: cleanupConfirmed,
            BackpackOpen: backpackOpen,
            CurrentGold: currentGold,
            MaxGold: maxGold,
            BackpackCapacity: backpackCapacity,
            BazaarAccessible: bazaarAccessible,
            Items: normalizedItems,
            FrameBgra: frameBgra,
            FrameWidth: clientSize.Width,
            FrameHeight: clientSize.Height,
            EquipButtonBounds: NormalizePixelRect(equipPixelRect, clientSize),
            LockButtonBounds: NormalizePixelRect(lockPixelRect, clientSize),
            MoveToBankButtonBounds: NormalizePixelRect(bankPixelRect, clientSize),
            QuickSellButtonBounds: NormalizePixelRect(quickSellPixelRect, clientSize),
            BazaarSellButtonBounds: NormalizePixelRect(bazaarSellPixelRect, clientSize),
            GoldSinkBuyButtonBounds: NormalizePixelRect(goldSinkBuyPixelRect, clientSize));

        var corroborated = W101InventoryCleanupOperation.CorroborateLocksWithVision(rawSnap);
        return rawSnap with { Items = corroborated };
    }

    internal static RectangleF? NormalizePixelRect(int[]? ltrb, Size clientSize)
    {
        if (ltrb is not { Length: >= 4 } || clientSize.Width <= 0 || clientSize.Height <= 0)
            return null;
        int left = ltrb[0], top = ltrb[1], right = ltrb[2], bottom = ltrb[3];
        int w = right - left, h = bottom - top;
        if (w <= 0 || h <= 0)
            return null;
        float nx = Math.Clamp(left / (float)clientSize.Width, 0f, 1f);
        float ny = Math.Clamp(top / (float)clientSize.Height, 0f, 1f);
        float nw = Math.Clamp(w / (float)clientSize.Width, 0.001f, 1f - nx);
        float nh = Math.Clamp(h / (float)clientSize.Height, 0.001f, 1f - ny);
        return new RectangleF(nx, ny, nw, nh);
    }

    private static async Task<(bool Accepted, bool Released)> ExecuteGuardedKeyHoldAsync(
        OperationContext context,
        string key,
        int durationMs,
        Func<bool> owned,
        Func<string, bool, bool> sendKey,
        Func<int, CancellationToken, Task> delay,
        CancellationToken token)
    {
        bool attempted = false, accepted = false, released = true;
        try
        {
            if (owned())
            {
                attempted = true;
                accepted = sendKey(key, false);
                if (accepted)
                {
                    await delay(Math.Clamp(durationMs, 15, 300), token).ConfigureAwait(false);
                }
                accepted &= owned();
            }
        }
        catch (OperationCanceledException)
        {
            accepted = false;
        }
        catch
        {
            accepted = false;
        }
        finally
        {
            if (attempted)
            {
                released = await W101NavigationInput.ReleaseAsync(() => sendKey(key, true)).ConfigureAwait(false);
                if (!released)
                    context.Input!.RequireRecovery($"W101 live closed-loop {key} key release was not confirmed.");
            }
        }
        return (accepted, released);
    }

    private static string? ExtractZoneName(W101UiTreeResult? reading)
    {
        if (reading?.PoseCandidate?.ZoneCandidate is { ValueKind: JsonValueKind.Object } zObj)
        {
            if (zObj.TryGetProperty("zoneName", out var zn) && zn.ValueKind == JsonValueKind.String && !string.IsNullOrWhiteSpace(zn.GetString()))
                return zn.GetString();
            if (zObj.TryGetProperty("displayName", out var dn) && dn.ValueKind == JsonValueKind.String && !string.IsNullOrWhiteSpace(dn.GetString()))
                return dn.GetString();
        }
        return null;
    }

    private static double? ReadDouble(IReadOnlyDictionary<string, JsonElement>? facts, string key) =>
        facts is not null && facts.TryGetValue(key, out var el) && el.ValueKind == JsonValueKind.Number && el.TryGetDouble(out double d) && double.IsFinite(d)
            ? d
            : null;

    private static string? ReadString(IReadOnlyDictionary<string, JsonElement>? facts, string key) =>
        facts is not null && facts.TryGetValue(key, out var el) && el.ValueKind == JsonValueKind.String
            ? el.GetString()
            : null;
}
