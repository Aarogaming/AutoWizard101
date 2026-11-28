using System.Drawing;
using System.Text.Json;
using ProjectMaelstrom.Data;
using ProjectMaelstrom.Routing;
using ProjectMaelstrom.Utilities;

namespace ProjectMaelstrom.Tests;

public sealed class W101FairgroundsAndWholeGameTests : IDisposable
{
    private readonly string _tempDir = Path.Combine(Path.GetTempPath(), "maelstrom-wholegame-" + Guid.NewGuid().ToString("N"));
    private readonly WizwalkerTarget _target;

    public W101FairgroundsAndWholeGameTests()
    {
        Directory.CreateDirectory(_tempDir);
        string exe = Path.Combine(_tempDir, "WizardGraphicalClient.exe");
        File.WriteAllText(exe, "inert test binary");
        _target = new WizwalkerTarget(789, 99, 300, "WizardGraphicalClient", exe, GameExperiments.Digest(exe));
    }

    public void Dispose()
    {
        try
        {
            if (Directory.Exists(_tempDir))
                Directory.Delete(_tempDir, recursive: true);
        }
        catch
        {
        }
    }

    [Fact]
    public async Task FairgroundsMinigameOperationPlaysAllEightGamesAndBlocksCrownsViaRouter()
    {
        using var hub = new MaelstromDataHub();
        var router = new MaelstromCapabilityRouter(hub);
        var sentKeys = new List<string>();
        var clicks = new List<(RectangleF Rect, bool Right)>();
        var hotShotsCharges = new List<(PointF Target, int HoldMs)>();
        double clock = 1000;
        long ticks = 100;

        await using var scheduler = new OperationScheduler(_tempDir, Path.Combine(_tempDir, "locks-fg"));

        async Task RunOneGameAsync(string name, W101FairgroundsMinigameSnapshot playSnap)
        {
            int call = 0;
            var runtime = new W101FairgroundsMinigameRuntime(
                _ => true,
                () => 1u,
                (_, _) => true,
                (_, _) =>
                {
                    call++;
                    var snap = call == 1
                        ? playSnap with { SnapshotId = $"{name}-play-{ticks}", ObservedUtcTicks = ++ticks, CleanupConfirmed = true }
                        : new W101FairgroundsMinigameSnapshot($"{name}-reward-{ticks}", ++ticks, true, name, RewardDialogOpen: true);
                    return Task.FromResult(snap);
                },
                (_, key, _, _) => { sentKeys.Add(key); return Task.FromResult(new RoutineReceipt("k", key, clock += 10, true, true)); },
                (_, rect, right, _, _) => { clicks.Add((rect, right)); return Task.FromResult(new RoutineReceipt("c", "click", clock += 10, true, true)); },
                () => clock,
                (_, _) => Task.CompletedTask,
                Router: router,
                ChargeReleaseControl: (_, pt, hold, _, _) =>
                {
                    hotShotsCharges.Add((pt, hold));
                    return Task.FromResult(new RoutineReceipt("h", "charge-release", clock += hold, true, true));
                });

            var job = W101FairgroundsMinigameOperation.Prepare(_target, enableActions: true, runtime, new W101FairgroundsMinigameOptions(MaxSteps: 8));
            var outcome = await scheduler.Submit(job.Request, job.Execute).Completion;
            Assert.Equal(OperationState.Completed, outcome.State);
            Assert.Equal($"fairgrounds-completed:{name}", outcome.Message);
        }

        // 1. PotionMotion: swap two adjacent match-3 tiles ([0,0]=1,[0,1]=1,[0,2]=2,[0,3]=1)
        var potionGrid = new byte[64];
        potionGrid[0] = 1;
        potionGrid[1] = 1;
        potionGrid[2] = 2;
        potionGrid[3] = 1;
        await RunOneGameAsync("PotionMotion", new("pm", 1, true, "PotionMotion", GridRows: 8, GridCols: 8, GridCells: potionGrid));

        // 2. Conjuration: known revealed pair in slots 1 and 4 -> FlipMemoryPair
        await RunOneGameAsync("Conjuration", new("cj", 1, true, "Conjuration", MemorySlots:
        [
            new { slot_index = 0, revealed_symbol = (int?)null, matched = false },
            new { slot_index = 1, revealed_symbol = (int?)7, matched = false },
            new { slot_index = 4, revealed_symbol = (int?)7, matched = false },
        ]));

        // 3. SorceryStones: connected cluster of color 3 -> ClickStoneCluster
        var stoneGrid = new byte[64];
        stoneGrid[0] = 3;
        stoneGrid[1] = 3;
        stoneGrid[8] = 3;
        await RunOneGameAsync("SorceryStones", new("ss", 1, true, "SorceryStones", GridRows: 8, GridCols: 8, GridCells: stoneGrid));

        // 4. ChooChooZoo: target tile clockwise/counterclockwise rotate
        await RunOneGameAsync("ChooChooZoo", new("cc", 1, true, "ChooChooZoo", ChooTargetTile: [2, 3], ChooRightClick: true));
        Assert.Contains(clicks, c => c.Right);

        // 5. DuelingDiego: low barrel incoming -> Jump (UP)
        await RunOneGameAsync("DuelingDiego", new("dd", 1, true, "DuelingDiego", DiegoHazardDist: 0.18, DiegoHazardIsLow: true));
        Assert.Contains("UP", sentKeys);

        // 6. DoodleDug: BFS toward gem on grid
        await RunOneGameAsync("DoodleDug", new("dg", 1, true, "DoodleDug", GridRows: 9, GridCols: 9, DoodlePlayer: [4, 4], DoodleGems: [[4, 2]]));

        // 7. SkullRiders: move + fire at target
        await RunOneGameAsync("SkullRiders", new("sr", 1, true, "SkullRiders", RiderY: 0.5, RiderTargetY: 0.2, RiderFireReady: true));

        // 8. HotShots: charge-and-release against urgent threat
        await RunOneGameAsync("HotShots", new("hs", 1, true, "HotShots", HotShotsOrigin: [0.5, 0.9], HotShotsTargets:
        [
            new { x = 0.72, y = 0.30, is_threat = true, urgency = 10 },
        ]));
        Assert.NotEmpty(hotShotsCharges);

        // Crown Shop prompt blocks immediately with ESCAPE
        sentKeys.Clear();
        var crownRuntime = new W101FairgroundsMinigameRuntime(
            _ => true,
            () => 1u,
            (_, _) => true,
            (_, _) => Task.FromResult(new W101FairgroundsMinigameSnapshot("fg-crown", ++ticks, true, "HotShots", ActivePromptText: "Buy Game Energy for 100 Crowns?")),
            (_, key, _, _) => { sentKeys.Add(key); return Task.FromResult(new RoutineReceipt("k", key, clock += 10, true, true)); },
            (_, rect, right, _, _) => Task.FromResult(new RoutineReceipt("c", "click", clock += 10, true, true)),
            () => clock,
            (_, _) => Task.CompletedTask,
            Router: router);
        var crownJob = W101FairgroundsMinigameOperation.Prepare(_target, enableActions: true, crownRuntime);
        var crownOutcome = await scheduler.Submit(crownJob.Request, crownJob.Execute).Completion;
        Assert.Equal(OperationState.Completed, crownOutcome.State);
        Assert.NotNull(crownOutcome.Message);
        Assert.StartsWith("fairgrounds-crown-blocked:", crownOutcome.Message!);
        Assert.Contains("ESCAPE", sentKeys);
    }

    [Fact]
    public async Task AutopilotExecutesSilverChestFishingAndFairgroundsAcrossWholeGameLoop()
    {
        using var hub = new MaelstromDataHub();
        var router = new MaelstromCapabilityRouter(hub);
        double clock = 30_000;
        int silverChestRuns = 0, fishingRuns = 0, fairgroundsRuns = 0, sideRuns = 0;

        // Exercise live MaelstromDataHub DataContextSnapshot flags (SilverChestOpen / FishingPondActive)
        // plus Fairgrounds & Side-Activity transitions inside one bounded W101AutopilotOperation sweep!
        string BuildWholeGameTick(int tick) => tick switch
        {
            0 => JsonSerializer.Serialize(new { snapshot = new { silver_chest_active = true, current_zone = "UNICORN_WAY", is_safe_from_mobs = true } }),
            1 => JsonSerializer.Serialize(new { snapshot = new { fishing_pond_active = true, current_energy = 30, max_energy = 100, current_zone = "COMMONS", is_safe_from_mobs = true } }),
            2 => JsonSerializer.Serialize(new { snapshot = new { fairgrounds_game_active = "SorceryStones", current_zone = "PET_PAVILION", is_safe_from_mobs = true } }),
            3 => JsonSerializer.Serialize(new { snapshot = new { current_energy = 95, max_energy = 100, current_zone = "COMMONS", is_safe_from_mobs = true } }),
            _ => JsonSerializer.Serialize(new { snapshot = new { current_energy = 10, max_energy = 100, current_zone = "COMMONS", is_safe_from_mobs = true } }),
        };

        var runtime = new W101AutopilotRuntime(
            _ => true,
            () => 1u,
            (_, _) => true,
            () => hub.Borrow(),
            (_, key, _, _) => Task.FromResult(new RoutineReceipt("k", key, clock += 10, true, true)),
            (_, _, _, _) => Task.FromResult(new RoutineReceipt("c", "click", clock += 10, true, true)),
            (_, wp, _, _, _) => Task.FromResult(new W101WaypointStepResult(true, false, false, true, new("COMMONS", wp.X, wp.Y, wp.Z, 0, 1, false))),
            () => clock,
            (_, _) => Task.CompletedTask,
            Router: router,
            ExecuteSideActivity: (_, _, _) => { sideRuns++; return Task.FromResult(OperationOutcome.Completed("garden-tended")); },
            BuildTickRequestJson: BuildWholeGameTick,
            ExecuteSilverChest: (_, _, _) => { silverChestRuns++; return Task.FromResult(OperationOutcome.Completed("shock-a-lock-solved")); },
            ExecuteFishingSession: (_, _, _) => { fishingRuns++; return Task.FromResult(OperationOutcome.Completed("caught-2-fish")); },
            ExecuteFairgroundsMiniGame: (_, game, _, _) => { Assert.Equal("SorceryStones", game); fairgroundsRuns++; return Task.FromResult(OperationOutcome.Completed("fairgrounds-completed:SorceryStones")); });

        // Also check MaelstromDataHub DataContextSnapshot SilverChestOpen/FishingPondActive projection cleanly!
        hub.PublishContext(c => c with { SilverChestOpen = true, FishingPondActive = false, Zone = "UNICORN_WAY" });
        string chestBorrowJson = W101AutopilotOperation.BuildSnapshotRequestFromBorrow(hub.Borrow());
        Assert.Contains("\"silver_chest_active\":true", chestBorrowJson);

        hub.PublishContext(c => c with { SilverChestOpen = false, FishingPondActive = true, Zone = "COMMONS" });
        string fishBorrowJson = W101AutopilotOperation.BuildSnapshotRequestFromBorrow(hub.Borrow());
        Assert.Contains("\"fishing_pond_active\":true", fishBorrowJson);

        await using var scheduler = new OperationScheduler(_tempDir, Path.Combine(_tempDir, "locks-whole"));
        var job = W101AutopilotOperation.Prepare(_target, enableActions: true, runtime, new W101AutopilotOptions(MaxTicksPerRun: 8));
        var outcome = await scheduler.Submit(job.Request, job.Execute).Completion;

        Assert.Equal(OperationState.Completed, outcome.State);
        Assert.Equal(1, silverChestRuns);
        Assert.Equal(1, fishingRuns);
        Assert.Equal(1, fairgroundsRuns);
        Assert.Equal(1, sideRuns);
    }

    [Fact]
    public async Task WholeGameConductorComposesTapestryDeckApplyChestFishingFairgroundsAndDailyCircuit()
    {
        using var hub = new MaelstromDataHub();
        var router = new MaelstromCapabilityRouter(hub);
        Assert.Contains("estate.plan-tapestry", router.Registry.List().Select(d => d.Name));

        // 1. Estate Tapestry fast-travel planning + Crown Shop blocking
        var bazaarTap = await W101WholeGameConductor.PlanEstateTapestryAsync(router, "BAZAAR");
        Assert.True(bazaarTap.Executed);
        string tapJson = Assert.IsType<string>(bazaarTap.Payload);
        Assert.Contains("UseTapestryTeleport", tapJson);
        Assert.Contains("Bazaar Tapestry", tapJson);

        var crownTap = await W101WholeGameConductor.PlanEstateTapestryAsync(router, "BAZAAR", "Unlock Castle Magic slot for 250 Crowns?");
        Assert.True(crownTap.Executed);
        Assert.Contains("AbortCrownPrompt", Assert.IsType<string>(crownTap.Payload));

        // 2. Compose real W101AutopilotOperation across BossFeint DeckSynthesis, SilverChest (ShockALock reward),
        //    Fishing (reward), and Fairgrounds (SorceryStones reward) via W101WholeGameConductor!
        double clock = 40_000;
        long ticks = 500;
        int chestObs = 0, fishObs = 0, fgObs = 0;

        string BuildComposedTick(int tick) => tick switch
        {
            0 => JsonSerializer.Serialize(new { snapshot = new { wizard_level = 30, wizard_school = "Fire", active_boss_name = "Luska Charmbeak", active_deck_tag = "MobAoE", is_safe_from_mobs = true } }),
            1 => JsonSerializer.Serialize(new { snapshot = new { silver_chest_active = true, current_zone = "UNICORN_WAY", is_safe_from_mobs = true } }),
            2 => JsonSerializer.Serialize(new { snapshot = new { fishing_pond_active = true, current_energy = 50, max_energy = 100, current_zone = "COMMONS", is_safe_from_mobs = true } }),
            3 => JsonSerializer.Serialize(new { snapshot = new { fairgrounds_game_active = "SorceryStones", current_zone = "PET_PAVILION", is_safe_from_mobs = true } }),
            _ => JsonSerializer.Serialize(new { snapshot = new { wizard_level = 30, wizard_school = "Fire", gear_damage_bonus = 0.50, has_feint_trained = true, has_sky_iron_hasta = true, is_safe_from_mobs = true } }),
        };

        var bindings = new W101WholeGameBindings(
            _target,
            _ => true,
            () => 1u,
            (_, _) => true,
            hub,
            router,
            (_, key, _, _) => Task.FromResult(new RoutineReceipt("k-" + key, key, clock += 10, true, true)),
            (_, rect, _, _) => Task.FromResult(new RoutineReceipt("c", "click", clock += 10, true, true)),
            (_, wp, _, _, _) => Task.FromResult(new W101WaypointStepResult(true, false, false, true, new("COMMONS", wp.X, wp.Y, wp.Z, 0, 1, false))),
            () => clock,
            () => DateTime.UtcNow.Ticks,
            (_, _) => Task.CompletedTask,
            ObserveSilverChestUi: (_, _) =>
            {
                chestObs++;
                return Task.FromResult(new W101SilverChestSnapshot($"sc-{++ticks}", ticks, true, ChestUiOpen: false, RewardDialogOpen: chestObs == 1));
            },
            ObserveFishingPond: (_, _) =>
            {
                fishObs++;
                return Task.FromResult(new W101FishingSnapshot(
                    $"fs-{++ticks}",
                    ticks,
                    true,
                    CurrentEnergy: fishObs == 1 ? 47 : 0,
                    LureArmed: true,
                    WaitingForBite: false,
                    RewardDialogOpen: fishObs == 1));
            },
            ObserveFairgroundsGame: (_, _) =>
            {
                fgObs++;
                return Task.FromResult(new W101FairgroundsMinigameSnapshot($"fg-{++ticks}", ticks, true, "SorceryStones", RewardDialogOpen: true));
            },
            OverrideTickRequestJson: BuildComposedTick);

        await using var scheduler = new OperationScheduler(_tempDir, Path.Combine(_tempDir, "locks-conductor"));
        var autoJob = W101WholeGameConductor.ComposeAutopilotJob(bindings, enableActions: true, new W101AutopilotOptions(MaxTicksPerRun: 8));
        var autoOut = await scheduler.Submit(autoJob.Request, autoJob.Execute).Completion;

        Assert.Equal(OperationState.Completed, autoOut.State);
        Assert.Equal("autopilot-idle-ready", autoOut.Message);
        Assert.Equal("BossFeint", hub.Borrow().IntentDomain?.TargetDeckTag);
        Assert.Equal(2, chestObs);
        Assert.Equal(2, fishObs);
        Assert.Equal(1, fgObs);

        // 3. Compose DailyCircuitJob through the exact same W101WholeGameBindings
        string dailyReq = JsonSerializer.Serialize(new
        {
            wizards = new object[]
            {
                new
                {
                    slot_index = 0,
                    wizard_name = "WholeGameWizard",
                    is_active_slot = true,
                    current_energy = 140,
                    max_energy = 140,
                    has_energy_gear_set = true,
                    is_energy_gear_equipped = false,
                    has_blacksmiths_fjord = true,
                    forge_ready = true,
                    current_amber = 12,
                },
            },
        });
        var dailyJob = W101WholeGameConductor.ComposeDailyCircuitJob(bindings, enableActions: true, dailyReq);
        var dailyOut = await scheduler.Submit(dailyJob.Request, dailyJob.Execute).Completion;
        Assert.Equal(OperationState.Completed, dailyOut.State);
        Assert.Equal("daily-circuit-completed", dailyOut.Message);
    }

    [Fact]
    public async Task PromptClassifierFairgroundsVisionBridgeAndAccountScheduleRunnerWorkEndToEnd()
    {
        using var hub = new MaelstromDataHub();
        var router = new MaelstromCapabilityRouter(hub);
        Assert.Contains("world.classify-prompt", router.Registry.List().Select(d => d.Name));

        // 1. world.classify-prompt over Router + FFI
        var amberOut = await router.DispatchAsync(new CapabilityRequest("world.classify-prompt", Label: "Press X to Collect Amber"));
        Assert.True(amberOut.Executed);
        Assert.Contains("ReagentHarvest", Assert.IsType<string>(amberOut.Payload));

        var crownOut = await router.DispatchAsync(new CapabilityRequest("world.classify-prompt", Label: "Buy Mega Snack Pack for 500 Crowns"));
        Assert.True(crownOut.Executed);
        Assert.Contains("\"crown_blocked\":true", Assert.IsType<string>(crownOut.Payload));

        // 2. Autopilot triggers immediate ESCAPE when HUD interaction prompt is a Crown Shop modal,
        //    and HarvestSafeReagentOrChest when HUD shows "Press X to Collect Amber"
        var hudReagentOut = await router.DispatchAsync(new CapabilityRequest(
            "autopilot.evaluate-tick",
            CombatTurnRequestJson: JsonSerializer.Serialize(new
            {
                snapshot = new
                {
                    interact_prompt_text = "Press X to Collect Amber",
                    is_safe_from_mobs = true,
                },
            })));
        Assert.True(hudReagentOut.Executed);
        Assert.Contains("HarvestSafeReagentOrChest", Assert.IsType<string>(hudReagentOut.Payload));

        // 3. W101FairgroundsVisionBridge converts PotionMotion labels & SorceryStonesGridObservation -> minigame.evaluate moves
        string[][] potionLabels =
        [
            ["red", "red", "blue", "red", "green", "cyan", "pink"],
            ["yellow", "green", "cyan", "blue", "pink", "red", "orange"],
            ["blue", "yellow", "green", "cyan", "orange", "pink", "red"],
            ["cyan", "blue", "orange", "green", "red", "yellow", "green"],
            ["green", "cyan", "pink", "yellow", "blue", "orange", "cyan"],
            ["orange", "pink", "yellow", "red", "cyan", "blue", "green"],
        ];
        var potionSnap = W101FairgroundsVisionBridge.FromPotionMotionLabels("pm-vis-1", 1000, potionLabels);
        var potionPlan = MaelstromRustBridge.EvaluateMinigameJson(W101FairgroundsMinigameOperation.BuildMinigameRequestJson(potionSnap));
        Assert.Contains("SwapPotionTiles", potionPlan);

        var stonesGrid = new SorceryStonesVisualGrid(new Size(640, 480), new PointF(100, 100), new SizeF(32, 32), 3, 3);
        var stonesObs = new SorceryStonesGridObservation(
            new ModuleVisualFrame("frame-ss", 1000, new Size(640, 480), new RoutineBinding(W101QuestStep.TargetBinding(_target), "geom", "run"), "test"),
            stonesGrid,
            [
                [new SorceryStone(SorceryStoneState.Ordinary, 3), new SorceryStone(SorceryStoneState.Ordinary, 3), new SorceryStone(SorceryStoneState.Ordinary, 2)],
                [new SorceryStone(SorceryStoneState.Ordinary, 3), new SorceryStone(SorceryStoneState.Ordinary, 1), new SorceryStone(SorceryStoneState.Ordinary, 2)],
                [new SorceryStone(SorceryStoneState.Empty), new SorceryStone(SorceryStoneState.Empty), new SorceryStone(SorceryStoneState.Empty)],
            ]);
        var stoneSnap = W101FairgroundsVisionBridge.FromSorceryStonesObservation("ss-vis-1", 2000, stonesObs);
        var stonePlan = MaelstromRustBridge.EvaluateMinigameJson(W101FairgroundsMinigameOperation.BuildMinigameRequestJson(stoneSnap));
        Assert.Contains("ClickStoneCluster", stonePlan);

        // 4. W101AccountScheduleRunner runs cycle 0 DailyCircuit, persists checkpoint, then runs cycle 1 QuestAutopilot!
        double clock = 50_000;
        long utcTicks = new DateTime(2026, 11, 28, 12, 0, 0, DateTimeKind.Utc).Ticks;
        string checkpointPath = Path.Combine(_tempDir, "account-schedule-state.json");
        var bindings = new W101WholeGameBindings(
            _target,
            _ => true,
            () => 1u,
            (_, _) => true,
            hub,
            router,
            (_, key, _, _) => Task.FromResult(new RoutineReceipt("k-" + key, key, clock += 10, true, true)),
            (_, rect, _, _) => Task.FromResult(new RoutineReceipt("c", "click", clock += 10, true, true)),
            (_, wp, _, _, _) => Task.FromResult(new W101WaypointStepResult(true, false, false, true, new("COMMONS", wp.X, wp.Y, wp.Z, 0, 1, false))),
            () => clock,
            () => utcTicks += TimeSpan.FromSeconds(30).Ticks,
            (_, _) => Task.CompletedTask,
            OverrideTickRequestJson: _ => JsonSerializer.Serialize(new { snapshot = new { is_safe_from_mobs = true, current_energy = 10, max_energy = 100 } }));

        string dailyReq = JsonSerializer.Serialize(new
        {
            wizards = new object[]
            {
                new { slot_index = 0, wizard_name = "CronWizard", is_active_slot = true, current_energy = 120, max_energy = 120, current_amber = 10 },
            },
        });

        await using var scheduler = new OperationScheduler(_tempDir, Path.Combine(_tempDir, "locks-sched"));
        var schedState = await W101AccountScheduleRunner.RunScheduleAsync(
            scheduler,
            bindings,
            enableActions: true,
            dailyReq,
            checkpointPath,
            new W101AccountScheduleOptions(DailyCircuitIntervalMinutes: 240, MaxScheduleCycles: 2));

        Assert.Equal(1, schedState.DailyCircuitSweepsCompleted);
        Assert.Equal(1, schedState.AutopilotRunsCompleted);
        Assert.Equal("quest-autopilot", schedState.LastMode);
        Assert.True(File.Exists(checkpointPath));
        var reloaded = W101AccountScheduleRunner.LoadCheckpoint(checkpointPath);
        Assert.Equal(1, reloaded.DailyCircuitSweepsCompleted);
        Assert.Equal(1, reloaded.AutopilotRunsCompleted);
    }
}
