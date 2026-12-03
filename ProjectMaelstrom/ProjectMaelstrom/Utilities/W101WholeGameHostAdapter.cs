using System.Globalization;
using System.Runtime.InteropServices;
using System.Text.Json;
using ProjectMaelstrom.Data;
using ProjectMaelstrom.Routing;

namespace ProjectMaelstrom.Utilities;

/// <summary>
/// Single host integration adapter (<c>Step 1 + Step 2</c>) wiring <see cref="W101WholeGameConductor"/>,
/// <see cref="W101LiveFrameObservers"/>, <see cref="W101AcousticSplashListener"/>, and
/// <see cref="W101LiveQualificationHarness"/> into <see cref="JobDeckRoutines.Create"/> and headless CLI handlers
/// without mutating concurrent shared host files prematurely.
/// </summary>
internal static class W101WholeGameHostAdapter
{
    internal static W101WholeGameBindings BuildLiveBindings(
        WizwalkerTarget target,
        MaelstromDataHub hub,
        MaelstromCapabilityRouter router,
        string? repoRoot = null,
        Func<Bitmap?>? captureFrame = null,
        W101AcousticSplashListener? acousticListener = null,
        Func<OperationContext, string, Func<bool>, CancellationToken, Task<RoutineReceipt>>? sendKeyPulse = null,
        Func<OperationContext, RectangleF, Func<bool>, CancellationToken, Task<RoutineReceipt>>? clickControl = null,
        Func<OperationContext, (double X, double Y, double Z), string, Func<bool>, CancellationToken, Task<W101WaypointStepResult>>? moveTowardWaypoint = null,
        W101CombatTurnRuntime? combatTurnRuntime = null,
        Func<W101NavigationPose>? readNavigationPose = null,
        Func<OperationContext, int, Func<bool>, CancellationToken, Task<RoutineReceipt>>? switchWizardSlot = null,
        Func<uint>? readActivity = null,
        Func<double>? clock = null,
        Func<long>? utcTicks = null)
    {
        ArgumentNullException.ThrowIfNull(target);
        ArgumentNullException.ThrowIfNull(hub);
        ArgumentNullException.ThrowIfNull(router);

        var activeClock = clock ?? (() => FrameTimeline.TimestampMs());
        var activeTicks = utcTicks ?? (() => DateTime.UtcNow.Ticks);
        var activityReader = readActivity ?? (() => 0u);
        var hudCalib = W101LiveFrameObservers.LoadHudCalibration(repoRoot, "w101");
        var acoustic = acousticListener;

        var keySender = sendKeyPulse ?? ((ctx, key, ready, tok) =>
            SendKeyPulseAsync(ctx, target, key, activeClock, ready, tok));
        var clicker = clickControl ?? ((ctx, rect, ready, tok) =>
            ClickNormalizedAsync(ctx, target, rect, activeClock, ready, tok));
        var mover = moveTowardWaypoint ?? ((ctx, wp, zone, ready, tok) =>
            Task.FromResult(new W101WaypointStepResult(
                Reached: false,
                Stalled: false,
                InterruptedByCombat: false,
                ReleasedAllKeys: true,
                EndPose: readNavigationPose?.Invoke() ?? new W101NavigationPose(zone, wp.X, wp.Y, wp.Z, 0, 0, false))));

        Func<Bitmap?>? frameProvider = captureFrame ?? (() => CaptureTargetBitmap(target));

        async Task<W101FishingSnapshot> ObserveFishing(OperationContext _, CancellationToken tok)
        {
            tok.ThrowIfCancellationRequested();
            using var bmp = frameProvider();
            if (bmp is null)
            {
                return new W101FishingSnapshot(
                    Guid.NewGuid().ToString("N"),
                    activeTicks(),
                    CleanupConfirmed: true,
                    CurrentEnergy: hub.Borrow().ResourcesDomain?.EnergyCurrent ?? 0,
                    LureArmed: false,
                    WaitingForBite: false,
                    SplashCueTimestampMs: acoustic?.ConsumeSplashIfRecent(activeClock(), 250));
            }
            var (bgra, w, h) = W101LiveFrameObservers.ExtractBgra(bmp);
            return W101LiveFrameObservers.InspectFishingBgra(
                bgra, w, h, Guid.NewGuid().ToString("N"), activeTicks(), acoustic, hudCalib, null, activeClock());
        }

        async Task<W101SilverChestSnapshot> ObserveChest(OperationContext _, CancellationToken tok)
        {
            tok.ThrowIfCancellationRequested();
            using var bmp = frameProvider();
            if (bmp is null)
                return new W101SilverChestSnapshot(Guid.NewGuid().ToString("N"), activeTicks(), true, false, false);
            var (bgra, w, h) = W101LiveFrameObservers.ExtractBgra(bmp);
            return W101LiveFrameObservers.InspectSilverChestBgra(
                bgra, w, h, Guid.NewGuid().ToString("N"), activeTicks(), "ShockALock", 0, hudCalib);
        }

        async Task<W101PetGameSnapshot> ObservePet(OperationContext _, CancellationToken tok)
        {
            tok.ThrowIfCancellationRequested();
            using var bmp = frameProvider();
            int energy = hub.Borrow().ResourcesDomain?.EnergyCurrent ?? 0;
            if (bmp is null)
                return new W101PetGameSnapshot(Guid.NewGuid().ToString("N"), activeTicks(), true, "MazeGame", energy);
            var (bgra, w, h) = W101LiveFrameObservers.ExtractBgra(bmp);
            return W101LiveFrameObservers.InspectPetGameBgra(
                bgra, w, h, "MazeGame", energy, Guid.NewGuid().ToString("N"), activeTicks(), hudCalib);
        }

        async Task<W101FairgroundsMinigameSnapshot> ObserveFairgrounds(OperationContext _, CancellationToken tok)
        {
            tok.ThrowIfCancellationRequested();
            using var bmp = frameProvider();
            if (bmp is null)
                return new W101FairgroundsMinigameSnapshot(Guid.NewGuid().ToString("N"), activeTicks(), true, "PotionMotion");
            var (bgra, w, h) = W101LiveFrameObservers.ExtractBgra(bmp);
            return W101LiveFrameObservers.InspectFairgroundsBgra(
                bgra, w, h, "PotionMotion", Guid.NewGuid().ToString("N"), activeTicks(), hudCalib);
        }

        async Task<W101DeckUiSnapshot> ObserveDeck(OperationContext _, CancellationToken tok)
        {
            tok.ThrowIfCancellationRequested();
            using var bmp = frameProvider();
            if (bmp is null)
                return new W101DeckUiSnapshot(Guid.NewGuid().ToString("N"), activeTicks(), true, false, null, []);
            var (bgra, w, h) = W101LiveFrameObservers.ExtractBgra(bmp);
            return W101LiveFrameObservers.InspectDeckUiBgra(bgra, w, h, Guid.NewGuid().ToString("N"), activeTicks(), hudCalib);
        }

        async Task<W101InventoryUiSnapshot> ObserveInventory(OperationContext _, CancellationToken tok)
        {
            tok.ThrowIfCancellationRequested();
            var res = hub.Borrow().ResourcesDomain;
            using var bmp = frameProvider();
            if (bmp is null)
            {
                return new W101InventoryUiSnapshot(
                    Guid.NewGuid().ToString("N"), activeTicks(), true, false,
                    res?.GoldCurrent ?? 0, res?.GoldMax ?? 500000, res?.BackpackMax ?? 150, false, [],
                    GoldObservedFromScreen: false);
            }
            var (bgra, w, h) = W101LiveFrameObservers.ExtractBgra(bmp);
            return W101LiveFrameObservers.InspectInventoryUiBgra(
                bgra, w, h, Guid.NewGuid().ToString("N"), activeTicks(),
                res?.GoldCurrent ?? 0, res?.GoldMax ?? 500000, res?.BackpackMax ?? 150, false, [], hudCalib,
                goldObservedFromScreen: false);
        }

        var slotSwitcher = switchWizardSlot ?? (async (ctx, slotIndex, ready, tok) =>
        {
            if (slotIndex < 0 || slotIndex >= hudCalib.CharacterSlots.Count)
                return new RoutineReceipt(Guid.NewGuid().ToString("N"), "switch-slot-invalid", activeClock(), false, true);
            var clickSlot = await clicker(ctx, hudCalib.CharacterSlots[slotIndex], ready, tok).ConfigureAwait(false);
            if (!clickSlot.Accepted)
                return clickSlot;
            await Task.Delay(120, tok).ConfigureAwait(false);
            return await clicker(ctx, hudCalib.CharacterPlayButton, ready, tok).ConfigureAwait(false);
        });

        return new W101WholeGameBindings(
            Target: target,
            IsCurrent: t => t.IsCurrent(),
            Activity: activityReader,
            Ready: (t, baseline) => t.IsCurrent() && activityReader() == baseline,
            Hub: hub,
            Router: router,
            SendKeyPulse: keySender,
            ClickControl: clicker,
            MoveTowardWaypoint: mover,
            Clock: activeClock,
            UtcTicks: activeTicks,
            Delay: (ms, ct) => Task.Delay(ms, ct),
            ReadNavigationPose: readNavigationPose,
            CombatTurnRuntime: combatTurnRuntime,
            ObserveDeckUi: ObserveDeck,
            ObserveInventoryUi: ObserveInventory,
            ObserveSilverChestUi: ObserveChest,
            ObserveFishingPond: ObserveFishing,
            ObserveFairgroundsGame: ObserveFairgrounds,
            ObservePetGame: ObservePet,
            CaptureCanaryTooltip: frameProvider,
            CanaryRoi: hudCalib.GardenCanaryRoi,
            SwitchWizardSlot: slotSwitcher,
            AcousticListener: acoustic);
    }

    internal static JobRoutine[] CreateExtendedRoutines(
        Func<W101WholeGameBindings> resolveBindings,
        Func<bool> actionsEnabled,
        Func<JobCardSpec, JobFacts?, PreparedDeckJob>? quest = null,
        W101ModuleCardAdapter? w101Modules = null,
        Func<JobCardSpec, JobFacts?, PreparedDeckJob>? travel = null,
        Func<JobCardSpec, JobFacts?, PreparedDeckJob>? dance = null,
        Func<JobCardSpec, JobFacts?, string?>? danceBlock = null,
        Func<JobCardSpec, JobFacts?, PreparedDeckJob>? battle = null,
        Func<JobCardSpec, JobFacts?, string?>? battleBlock = null,
        Func<JobCardSpec, JobFacts?, PreparedDeckJob>? fairgrounds = null,
        Func<JobCardSpec, JobFacts?, string?>? fairgroundsBlock = null,
        Func<JobCardSpec, JobFacts?, PreparedDeckJob>? potions = null,
        Func<JobCardSpec, JobFacts?, string?>? potionsBlock = null,
        Func<JobCardSpec, JobFacts?, PreparedDeckJob>? inventory = null,
        Func<JobCardSpec, JobFacts?, string?>? inventoryBlock = null,
        Func<JobCardSpec, JobFacts?, PreparedDeckJob>? farming = null,
        Func<JobCardSpec, JobFacts?, string?>? farmingBlock = null,
        Func<WizwalkerTarget?>? inspectCurrentWizard = null,
        Func<W101UiTreeResult?>? inspectionEvidence = null,
        Func<JobCardSpec, JobFacts?, string?>? autopilotBlock = null,
        Func<JobCardSpec, JobFacts?, string?>? dailyCircuitBlock = null,
        Func<JobCardSpec, JobFacts?, string?>? fishingBlock = null,
        Func<JobCardSpec, JobFacts?, string?>? silverChestBlock = null,
        Func<JobCardSpec, JobFacts?, string?>? petGameBlock = null,
        Func<JobCardSpec, JobFacts?, string?>? unifiedFairgroundsBlock = null,
        bool includePetGames = true)
    {
        ArgumentNullException.ThrowIfNull(resolveBindings);
        ArgumentNullException.ThrowIfNull(actionsEnabled);

        return JobDeckRoutines.Create(
            quest: quest,
            w101Modules: w101Modules,
            travel: travel,
            dance: dance,
            danceBlock: danceBlock,
            battle: battle,
            battleBlock: battleBlock,
            fairgrounds: fairgrounds,
            fairgroundsBlock: fairgroundsBlock,
            potions: potions,
            potionsBlock: potionsBlock,
            inventory: inventory,
            inventoryBlock: inventoryBlock,
            farming: farming,
            farmingBlock: farmingBlock,
            inspectCurrentWizard: inspectCurrentWizard,
            inspectionEvidence: inspectionEvidence,
            autopilot: (card, _) =>
            {
                var b = resolveBindings();
                int maxTicks = ParseBoundedInt(card.Settings, "maxTicks", 16, 1, 128);
                int timeout = ParseBoundedInt(card.Settings, "timeoutSeconds", 180, 5, 900);
                return W101WholeGameConductor.ComposeAutopilotJob(
                    b, actionsEnabled(), new W101AutopilotOptions(timeout, maxTicks));
            },
            autopilotBlock: autopilotBlock,
            dailyCircuit: (card, _) =>
            {
                var b = resolveBindings();
                int timeout = ParseBoundedInt(card.Settings, "timeoutSeconds", 120, 5, 600);
                double wilt = double.TryParse(card.Settings?.GetValueOrDefault("wiltElderThreshold", "0.80"),
                    NumberStyles.Float, CultureInfo.InvariantCulture, out var w)
                    ? Math.Clamp(w, 0.50, 0.98)
                    : 0.80;
                string reqPath = card.Settings?.GetValueOrDefault("requestFile") ?? string.Empty;
                string reqJson = !string.IsNullOrWhiteSpace(reqPath) && File.Exists(reqPath)
                    ? File.ReadAllText(reqPath)
                    : JsonSerializer.Serialize(new { wizards = Array.Empty<object>(), current_utc_seconds = DateTimeOffset.UtcNow.ToUnixTimeSeconds() });
                return W101WholeGameConductor.ComposeDailyCircuitJob(
                    b, actionsEnabled(), reqJson, new W101DailyCircuitOptions(timeout, true, wilt));
            },
            dailyCircuitBlock: dailyCircuitBlock,
            fishing: (card, _) =>
            {
                var b = resolveBindings();
                int maxFish = ParseBoundedInt(card.Settings, "maxFish", 4, 1, 30);
                int energyCost = ParseBoundedInt(card.Settings, "lureEnergyCost", 3, 1, 20);
                int slot = ParseBoundedInt(card.Settings, "lureSlotIndex", 0, 0, 9);
                int timeout = ParseBoundedInt(card.Settings, "timeoutSeconds", 90, 5, 300);
                string? school = card.Settings?.GetValueOrDefault("preferredSchool");
                var rt = new W101FishingRuntime(
                    b.IsCurrent, b.Activity, b.Ready,
                    b.ObserveFishingPond ?? ((_, _) => Task.FromResult(new W101FishingSnapshot(Guid.NewGuid().ToString("N"), b.UtcTicks(), true, 0, false, false))),
                    b.SendKeyPulse, b.ClickControl, b.Clock, b.Delay, b.Router, b.AcousticListener);
                return W101FishingOperation.Prepare(b.Target, actionsEnabled(), rt,
                    new W101FishingOptions(maxFish, 32, energyCost, slot, string.IsNullOrWhiteSpace(school) ? null : school.Trim(), timeout));
            },
            fishingBlock: fishingBlock,
            silverChest: (card, _) =>
            {
                var b = resolveBindings();
                int maxSteps = ParseBoundedInt(card.Settings, "maxSteps", 12, 1, 64);
                int maxFailures = ParseBoundedInt(card.Settings, "maxFailures", 2, 1, 5);
                int timeout = ParseBoundedInt(card.Settings, "timeoutSeconds", 45, 5, 180);
                var rt = new W101SilverChestRuntime(
                    b.IsCurrent, b.Activity, b.Ready,
                    b.ObserveSilverChestUi ?? ((_, _) => Task.FromResult(new W101SilverChestSnapshot(Guid.NewGuid().ToString("N"), b.UtcTicks(), true, false, false))),
                    b.SendKeyPulse, b.ClickControl, b.Clock, b.Delay, b.Router);
                return W101SilverChestOperation.Prepare(b.Target, actionsEnabled(), rt,
                    new W101SilverChestLimits(maxSteps, maxFailures, timeout));
            },
            silverChestBlock: silverChestBlock,
            petGame: includePetGames ? (card, _) =>
            {
                var b = resolveBindings();
                string gameName = card.RoutineId switch
                {
                    "w101.pet.maze" => "MazeGame",
                    "w101.pet.cannon" => "CannonGame",
                    "w101.pet.dropping" => "GobblerDrop",
                    _ => "DanceGame",
                };
                var rt = new W101PetGameRuntime(
                    b.IsCurrent, b.Activity, b.Ready,
                    b.ObservePetGame ?? ((_, _) => Task.FromResult(new W101PetGameSnapshot(Guid.NewGuid().ToString("N"), b.UtcTicks(), true, gameName, 0))),
                    b.SendKeyPulse, b.ClickControl, b.Clock, b.Delay, b.Router);
                return W101PetGameOperation.Prepare(b.Target, actionsEnabled(), rt, new W101PetGameOptions(AuthorizeLiveSnackFeeding: false));
            } : null,
            petGameBlock: includePetGames ? petGameBlock : null,
            unifiedFairgrounds: (card, _) =>
            {
                var b = resolveBindings();
                int maxSteps = ParseBoundedInt(card.Settings, "maxSteps", 64, 1, 400);
                int timeout = ParseBoundedInt(card.Settings, "timeoutSeconds", 120, 5, 400);
                var rt = new W101FairgroundsMinigameRuntime(
                    b.IsCurrent, b.Activity, b.Ready,
                    b.ObserveFairgroundsGame ?? ((_, _) => Task.FromResult(new W101FairgroundsMinigameSnapshot(Guid.NewGuid().ToString("N"), b.UtcTicks(), true, "PotionMotion"))),
                    b.SendKeyPulse,
                    b.ClickMouseWithButton ?? ((ctx, rect, _, ready, tok) => b.ClickControl(ctx, rect, ready, tok)),
                    b.Clock, b.Delay, b.Router, b.ChargeReleaseControl);
                return W101FairgroundsMinigameOperation.Prepare(b.Target, actionsEnabled(), rt, new W101FairgroundsMinigameOptions(maxSteps, timeout));
            },
            unifiedFairgroundsBlock: unifiedFairgroundsBlock);
    }

    internal static async Task<object> ExecuteWholeGameCommandAsync(
        string subCommand,
        OperationScheduler scheduler,
        W101WholeGameBindings? bindings,
        string repoRoot,
        bool enableActions = false,
        string? payloadJson = null,
        CancellationToken token = default)
    {
        ArgumentNullException.ThrowIfNull(scheduler);

        if (string.Equals(subCommand, "qualify-preflight", StringComparison.OrdinalIgnoreCase))
        {
            return W101LiveQualificationHarness.RunPreflight(repoRoot, bindings?.Target);
        }

        if (string.Equals(subCommand, "account-schedule-status", StringComparison.OrdinalIgnoreCase))
        {
            return ReadAccountScheduleStatus(repoRoot, payloadJson, bindings?.UtcTicks);
        }

        if (bindings is null)
            throw new InvalidOperationException($"Command '{subCommand}' requires active W101WholeGameBindings.");

        if (string.Equals(subCommand, "account-schedule", StringComparison.OrdinalIgnoreCase))
        {
            var opts = ParseAccountScheduleCommandOptions(payloadJson, Path.Combine(repoRoot, "account-schedule-state.json"));
            var state = await W101AccountScheduleRunner.RunScheduleAsync(
                scheduler,
                bindings,
                enableActions,
                opts.DailyCircuitRequestJson,
                opts.CheckpointPath,
                opts.ScheduleOptions,
                token: token).ConfigureAwait(false);
            return new
            {
                command = subCommand,
                checkpointPath = opts.CheckpointPath,
                enableActions,
                state,
            };
        }

        if (string.Equals(subCommand, "estate-tapestry", StringComparison.OrdinalIgnoreCase))
        {
            string zone = string.IsNullOrWhiteSpace(payloadJson) ? "Krokotopia" : payloadJson;
            var outcome = await W101WholeGameConductor.PlanEstateTapestryAsync(bindings.Router, zone, null, token).ConfigureAwait(false);
            return new { command = subCommand, executed = outcome.Executed, reason = outcome.Reason, payload = outcome.Payload };
        }

        if (string.Equals(subCommand, "world-classify", StringComparison.OrdinalIgnoreCase))
        {
            string req = string.IsNullOrWhiteSpace(payloadJson) ? "{\"prompt_title\":\"Mini Game Sigil\"}" : payloadJson;
            var outcome = await bindings.Router.DispatchAsync(
                new CapabilityRequest("world.classify-prompt", CombatTurnRequestJson: req), token).ConfigureAwait(false);
            return new { command = subCommand, executed = outcome.Executed, reason = outcome.Reason, payload = outcome.Payload };
        }

        PreparedDeckJob job = subCommand.ToLowerInvariant() switch
        {
            "whole-game-autopilot" => W101WholeGameConductor.ComposeAutopilotJob(bindings, enableActions),
            "daily-circuit" => W101WholeGameConductor.ComposeDailyCircuitJob(
                bindings, enableActions,
                string.IsNullOrWhiteSpace(payloadJson) ? "{\"wizards\":[]}" : payloadJson),
            "fishing-live" => W101FishingOperation.Prepare(
                bindings.Target, enableActions,
                new W101FishingRuntime(
                    bindings.IsCurrent, bindings.Activity, bindings.Ready,
                    bindings.ObserveFishingPond ?? ((_, _) => Task.FromResult(new W101FishingSnapshot(Guid.NewGuid().ToString("N"), bindings.UtcTicks(), true, 0, false, false))),
                    bindings.SendKeyPulse, bindings.ClickControl, bindings.Clock, bindings.Delay, bindings.Router, bindings.AcousticListener)),
            "silver-chest" => W101SilverChestOperation.Prepare(
                bindings.Target, enableActions,
                new W101SilverChestRuntime(
                    bindings.IsCurrent, bindings.Activity, bindings.Ready,
                    bindings.ObserveSilverChestUi ?? ((_, _) => Task.FromResult(new W101SilverChestSnapshot(Guid.NewGuid().ToString("N"), bindings.UtcTicks(), true, false, false))),
                    bindings.SendKeyPulse, bindings.ClickControl, bindings.Clock, bindings.Delay, bindings.Router)),
            "pet-game" => W101PetGameOperation.Prepare(
                bindings.Target, enableActions,
                new W101PetGameRuntime(
                    bindings.IsCurrent, bindings.Activity, bindings.Ready,
                    bindings.ObservePetGame ?? ((_, _) => Task.FromResult(new W101PetGameSnapshot(Guid.NewGuid().ToString("N"), bindings.UtcTicks(), true, "MazeGame", 0))),
                    bindings.SendKeyPulse, bindings.ClickControl, bindings.Clock, bindings.Delay, bindings.Router)),
            "fairgrounds-unified" => W101FairgroundsMinigameOperation.Prepare(
                bindings.Target, enableActions,
                new W101FairgroundsMinigameRuntime(
                    bindings.IsCurrent, bindings.Activity, bindings.Ready,
                    bindings.ObserveFairgroundsGame ?? ((_, _) => Task.FromResult(new W101FairgroundsMinigameSnapshot(Guid.NewGuid().ToString("N"), bindings.UtcTicks(), true, "PotionMotion"))),
                    bindings.SendKeyPulse,
                    bindings.ClickMouseWithButton ?? ((ctx, rect, _, ready, tok) => bindings.ClickControl(ctx, rect, ready, tok)),
                    bindings.Clock, bindings.Delay, bindings.Router, bindings.ChargeReleaseControl)),
            _ => throw new ArgumentException($"Unsupported whole-game command: {subCommand}", nameof(subCommand)),
        };

        var ticket = scheduler.Submit(job.Request, job.Execute);
        using var reg = token.Register(ticket.Cancel);
        return await ticket.Completion.ConfigureAwait(false);
    }

    private static int ParseBoundedInt(Dictionary<string, string>? settings, string key, int fallback, int min, int max)
    {
        if (settings is not null && settings.TryGetValue(key, out string? raw) && int.TryParse(raw, out int parsed))
            return Math.Clamp(parsed, min, max);
        return fallback;
    }

    private static Bitmap? CaptureTargetBitmap(WizwalkerTarget target)
    {
        try
        {
            if (!target.IsCurrent())
                return null;
            var size = WindowObserver.GetCaptureSize(target.Window);
            if (size.Width <= 0 || size.Height <= 0)
                return null;
            var img = W101ModuleObserver.CaptureAsync(target, size, () => target.IsCurrent(), CancellationToken.None)
                .GetAwaiter().GetResult();
            using var ms = new MemoryStream(img.Png);
            return new Bitmap(ms);
        }
        catch
        {
            return null;
        }
    }

    /// <summary>
    /// Read-only inspection of the persisted <see cref="W101AccountScheduleRunner"/> checkpoint
    /// and daily-circuit eligibility; dispatches zero inputs and submits no scheduler work.
    /// </summary>
    internal static object ReadAccountScheduleStatus(
        string defaultRoot,
        string? payloadJson = null,
        Func<long>? utcTicks = null,
        bool running = false,
        string? lastError = null)
    {
        var opts = ParseAccountScheduleCommandOptions(payloadJson, Path.Combine(defaultRoot, "account-schedule-state.json"));
        var state = W101AccountScheduleRunner.LoadCheckpoint(opts.CheckpointPath);
        long nowTicks = (utcTicks ?? (() => DateTime.UtcNow.Ticks))();
        bool due = W101AccountScheduleRunner.IsDailyCircuitDue(
            nowTicks, state, opts.ScheduleOptions.DailyCircuitIntervalMinutes);
        return new
        {
            command = "account-schedule-status",
            checkpointPath = opts.CheckpointPath,
            checkpointExists = File.Exists(opts.CheckpointPath),
            isDailyCircuitDue = due,
            running,
            lastError,
            state,
        };
    }

    internal sealed record W101AccountScheduleCommandOptions(
        string CheckpointPath,
        string DailyCircuitRequestJson,
        W101AccountScheduleOptions ScheduleOptions);

    /// <summary>
    /// Parses bounded account-schedule parameters from an optional JSON payload.
    /// Clamps cycle and interval limits to prevent unbounded runs and requires a concrete checkpoint path.
    /// </summary>
    internal static W101AccountScheduleCommandOptions ParseAccountScheduleCommandOptions(
        string? payloadJson,
        string defaultCheckpointPath)
    {
        string checkpointPath = Path.GetFullPath(defaultCheckpointPath);
        string dailyRequestJson = "{\"wizards\":[]}";
        int intervalMinutes = 240;
        int maxCycles = 2;
        bool enableDaily = true;
        bool enableAutopilot = true;

        if (!string.IsNullOrWhiteSpace(payloadJson))
        {
            using var doc = JsonDocument.Parse(payloadJson);
            if (doc.RootElement.ValueKind == JsonValueKind.Object)
            {
                var root = doc.RootElement;
                if (root.TryGetProperty("checkpointPath", out var cpEl) &&
                    cpEl.ValueKind == JsonValueKind.String &&
                    !string.IsNullOrWhiteSpace(cpEl.GetString()))
                {
                    checkpointPath = Path.GetFullPath(cpEl.GetString()!);
                }
                if (root.TryGetProperty("dailyCircuitRequestJson", out var reqEl) &&
                    reqEl.ValueKind == JsonValueKind.String &&
                    !string.IsNullOrWhiteSpace(reqEl.GetString()))
                {
                    dailyRequestJson = reqEl.GetString()!;
                }
                if (root.TryGetProperty("dailyCircuitIntervalMinutes", out var intEl) &&
                    intEl.ValueKind == JsonValueKind.Number &&
                    intEl.TryGetInt32(out int parsedInt))
                    intervalMinutes = Math.Clamp(parsedInt, 1, 1440);
                if (root.TryGetProperty("maxScheduleCycles", out var cycEl) &&
                    cycEl.ValueKind == JsonValueKind.Number &&
                    cycEl.TryGetInt32(out int parsedCycles))
                    maxCycles = Math.Clamp(parsedCycles, 1, 16);
                if (root.TryGetProperty("enableDailyCircuit", out var edEl) && edEl.ValueKind is JsonValueKind.True or JsonValueKind.False)
                    enableDaily = edEl.GetBoolean();
                if (root.TryGetProperty("enableQuestAutopilot", out var eaEl) && eaEl.ValueKind is JsonValueKind.True or JsonValueKind.False)
                    enableAutopilot = eaEl.GetBoolean();
            }
        }

        return new W101AccountScheduleCommandOptions(
            checkpointPath,
            dailyRequestJson,
            new W101AccountScheduleOptions(intervalMinutes, maxCycles, enableDaily, enableAutopilot));
    }

    /// <summary>
    /// Fail-closed single-input-owner lease gate enforced before any native key or mouse dispatch.
    /// </summary>
    internal static bool HasDispatchLease(OperationContext? ctx) =>
        ctx is not null &&
        ctx.Request.WritesGame &&
        !ctx.Request.DelegatedInput &&
        ctx.Input is { CanDispatch: true } &&
        ReferenceEquals(ctx.Input, GameInputLease.Current);

    internal static async Task<RoutineReceipt> SendKeyPulseAsync(
        OperationContext ctx,
        WizwalkerTarget target,
        string key,
        Func<double> clock,
        Func<bool> ready,
        CancellationToken token,
        Func<WizwalkerTarget, string, bool, bool>? sendKey = null,
        Func<int, CancellationToken, Task>? delay = null)
    {
        var sender = sendKey ?? W101ModuleInput.Send;
        var wait = delay ?? Task.Delay;
        if (!HasDispatchLease(ctx) || !ready() || !sender(target, key, false))
            return new(Guid.NewGuid().ToString("N"), key, clock(), false, true);

        bool released = false;
        try
        {
            await wait(40, token).ConfigureAwait(false);
        }
        finally
        {
            released = sender(target, key, true);
        }
        return new(Guid.NewGuid().ToString("N"), key, clock(), true, released);
    }

    internal static async Task<RoutineReceipt> ClickNormalizedAsync(
        OperationContext ctx,
        WizwalkerTarget target,
        RectangleF bounds,
        Func<double> clock,
        Func<bool> ready,
        CancellationToken token)
    {
        if (!HasDispatchLease(ctx))
            return new(Guid.NewGuid().ToString("N"), "click", clock(), false, true);
        var size = GameWindows.ClientSize(target.Window);
        if (size.Width <= 0 || size.Height <= 0)
            return new(Guid.NewGuid().ToString("N"), "click-invalid-size", clock(), false, true);
        int x = Math.Clamp((int)Math.Floor((bounds.X + bounds.Width / 2.0) * size.Width), 0, size.Width - 1);
        int y = Math.Clamp((int)Math.Floor((bounds.Y + bounds.Height / 2.0) * size.Height), 0, size.Height - 1);
        var lParam = W101CombatInput.PackClientPoint(new Point(x, y));

        if (!ready() || !W101ControlScope.CanSendAddressedInput(target, false) ||
            SendMessageTimeoutW((nint)target.Handle, 0x201u, 1u, lParam, 0x23, 200, out _) == 0)
            return new(Guid.NewGuid().ToString("N"), "click", clock(), false, true);

        bool released = false;
        try
        {
            await Task.Delay(40, token).ConfigureAwait(false);
        }
        finally
        {
            released = W101ControlScope.CanSendAddressedInput(target, true) &&
                SendMessageTimeoutW((nint)target.Handle, 0x202u, 0u, lParam, 0x23, 200, out _) != 0;
        }
        return new(Guid.NewGuid().ToString("N"), "click", clock(), true, released);
    }

    [DllImport("user32.dll", SetLastError = true)]
    private static extern nint SendMessageTimeoutW(
        nint window, uint message, nuint wParam, nint lParam, uint flags, uint timeout, out nuint result);
}
