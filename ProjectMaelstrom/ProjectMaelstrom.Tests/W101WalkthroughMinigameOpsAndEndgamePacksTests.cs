using System.Text.Json;
using ProjectMaelstrom.Data;
using ProjectMaelstrom.Routing;
using ProjectMaelstrom.Utilities;

namespace ProjectMaelstrom.Tests;

public sealed class W101WalkthroughMinigameOpsAndEndgamePacksTests : IDisposable
{
    private readonly string _tempDir = Path.Combine(Path.GetTempPath(), "maelstrom-walk-fish-arc4-" + Guid.NewGuid().ToString("N"));
    private readonly WizwalkerTarget _target;

    public W101WalkthroughMinigameOpsAndEndgamePacksTests()
    {
        Directory.CreateDirectory(_tempDir);
        string exe = Path.Combine(_tempDir, "WizardGraphicalClient.exe");
        File.WriteAllText(exe, "inert test binary");
        _target = new WizwalkerTarget(123, 77, 100, "WizardGraphicalClient", exe, GameExperiments.Digest(exe));
    }

    private static GroundingSnapshot MakeGrounding(string zone, long epoch)
    {
        long now = DateTime.UtcNow.Ticks;
        return new GroundingSnapshot(
            SchemaVersion: 1,
            TransitionEpoch: epoch,
            Grounded: true,
            PendingPostTransition: false,
            Location: zone,
            Source: "test",
            MetaTags: Array.Empty<string>(),
            SourceObservedUtcTicks: now,
            GroundedUtcTicks: now,
            IsStale: false,
            EnergyRegenMonitorActive: false,
            EnergyPercent: null,
            ReflexRuns: 0,
            ShortTermRuns: 0,
            LongTermRuns: 0);
    }

    [Fact]
    public async Task WalkthroughRecorderPassivelyObservesPoseAndDialogueTransitionAndFlushesIntoRepeatableTier1Pack()
    {
        string packDir = Path.Combine(_tempDir, "taught-wallaru-pack");
        string traceDir = Path.Combine(_tempDir, "traces");
        using var hub = new MaelstromDataHub();
        var router = new MaelstromCapabilityRouter(hub);

        // 1. Start walkthrough session via CapabilityRouter
        var startOut = await router.DispatchAsync(new CapabilityRequest(
            "learn.record-walkthrough",
            CombatTurnRequestJson: """{"action":"start","session_name":"WallaruZanderTeach"}"""));
        Assert.True(startOut.Executed);

        void PublishPose(double x, double y, string? prompt, bool dialogueOpen)
        {
            var dict = new Dictionary<string, JsonElement>
            {
                ["zone"] = JsonSerializer.SerializeToElement("WALLARU_HOPE_SPRINGS"),
                ["player.x"] = JsonSerializer.SerializeToElement(x),
                ["player.y"] = JsonSerializer.SerializeToElement(y),
                ["player.z"] = JsonSerializer.SerializeToElement(0.0),
                ["dialogue"] = JsonSerializer.SerializeToElement(dialogueOpen),
            };
            if (prompt is not null)
                dict["ui.prompt_text"] = JsonSerializer.SerializeToElement(prompt);

            hub.PublishGrounding(MakeGrounding("WALLARU_HOPE_SPRINGS", 7));
            hub.PublishFacts(new JobFacts("wizard101", W101QuestStep.TargetBinding(_target), DateTime.UtcNow, dict, "test"));
        }

        // Sample 1: spawn point in Hope Springs
        PublishPose(10.0, 20.0, null, dialogueOpen: false);
        await router.DispatchAsync(new CapabilityRequest(
            "learn.record-walkthrough",
            CombatTurnRequestJson: """{"action":"observe","timestamp_ms":1000}"""));

        // Stationary jitter (< 12 units) is coalesced!
        PublishPose(12.0, 21.0, null, dialogueOpen: false);
        var coalesced = await router.DispatchAsync(new CapabilityRequest(
            "learn.record-walkthrough",
            CombatTurnRequestJson: """{"action":"observe","timestamp_ms":1100}"""));
        Assert.Contains("coalesced", coalesced.Reason);

        // Sample 2: walked along Hope Springs corridor
        PublishPose(150.0, 110.0, null, dialogueOpen: false);
        await router.DispatchAsync(new CapabilityRequest(
            "learn.record-walkthrough",
            CombatTurnRequestJson: """{"action":"observe","timestamp_ms":1700}"""));

        // Sample 3: approached Zander (prompt appears, then dialogue opens -> auto-confirms interaction!)
        PublishPose(310.0, 220.0, "Talk to Zander", dialogueOpen: false);
        await router.DispatchAsync(new CapabilityRequest(
            "learn.record-walkthrough",
            CombatTurnRequestJson: """{"action":"observe","timestamp_ms":2300}"""));

        PublishPose(310.0, 220.0, "Talk to Zander", dialogueOpen: true);
        await router.DispatchAsync(new CapabilityRequest(
            "learn.record-walkthrough",
            CombatTurnRequestJson: """{"action":"observe","timestamp_ms":2450}"""));

        // Flush and distill into packDir + traceDir!
        string flushCmd = JsonSerializer.Serialize(new
        {
            action = "flush-distill",
            trace_directory = traceDir,
        });
        var flushOut = await router.DispatchAsync(new CapabilityRequest(
            "learn.record-walkthrough",
            AssetDirectory: packDir,
            CombatTurnRequestJson: flushCmd));
        Assert.True(flushOut.Executed);

        var receipt = Assert.IsType<W101WalkthroughDistillReceipt>(flushOut.Payload);
        Assert.True(receipt.Succeeded);
        Assert.Equal(1, receipt.AnchorsDistilled);
        Assert.True(receipt.SynthesizedCardCount >= 1);
        Assert.NotNull(receipt.SavedTracePath);
        Assert.True(File.Exists(receipt.SavedTracePath!));
        Assert.True(File.Exists(Path.Combine(packDir, "world_topology.json")));
        Assert.True(File.Exists(Path.Combine(packDir, "synthesized_cards.json")));

        // Verify NavigationConductor immediately routes along the passively taught corridor with Quest Arrow OFF!
        using var goalDoc = JsonDocument.Parse("""{"zone":"WALLARU_HOPE_SPRINGS","target":"Zander","archetype":"TalkToNpc"}""");
        var goalDecision = new W101ProgressionDecisionView("Arc4Endgame", "NavigateAndInteract", goalDoc.RootElement.Clone(), "Talk to Zander");
        string navReq = W101ProgressionConductorOperation.BuildNavigationLegRequestFromBorrow(
            hub.Borrow(),
            goalDecision,
            new W101ProgressionSessionState(),
            new W101NavigationPose("WALLARU_HOPE_SPRINGS", 0, 0, 0, 0, 7, false));

        var legOut = await router.DispatchAsync(new CapabilityRequest("nav.plan-leg", CombatTurnRequestJson: navReq));
        Assert.True(legOut.Executed);
        string legJson = Assert.IsType<string>(legOut.Payload);
        Assert.Contains("Tier1CertifiedCorridor", legJson);
        Assert.Contains("Zander", legJson);
        Assert.Contains("150", legJson);
    }

    [Fact]
    public async Task SilverChestAndFishingBoundedOperationsSolveBfsStrikeWithin150MsBlockCrownsAndDelegateFromSideActivity()
    {
        using var hub = new MaelstromDataHub();
        var router = new MaelstromCapabilityRouter(hub);
        await using var scheduler = new OperationScheduler(_tempDir, Path.Combine(_tempDir, "locks-minigames"));

        // 1. Silver Chest Operation: 3x1 Shock-A-Lock BFS rotation -> reward dismiss -> close + Crown prompt hard-block!
        int chestPhase = 0;
        var chestClicks = new List<RectangleF>();
        var chestKeys = new List<string>();
        double clock = 2000.0;

        using var gridDoc = JsonDocument.Parse("""
        {
          "rows": 3,
          "cols": 1,
          "source_pos": [0, 0],
          "sink_pos": [2, 0],
          "grid": [
            [{ "tile_type": "Source", "current_rotation": 0, "fixed": true }],
            [{ "tile_type": "Straight", "current_rotation": 1, "fixed": false }],
            [{ "tile_type": "Sink", "current_rotation": 0, "fixed": true }]
          ]
        }
        """);
        var gridClone = gridDoc.RootElement.Clone();
        var midTileRect = new RectangleF(0.45f, 0.45f, 0.08f, 0.08f);

        var chestRuntime = new W101SilverChestRuntime(
            _ => true,
            () => 1u,
            (_, _) => true,
            (_, _) =>
            {
                clock += 20.0;
                return Task.FromResult(chestPhase switch
                {
                    0 => new W101SilverChestSnapshot(
                        "chest-0",
                        DateTime.UtcNow.Ticks,
                        CleanupConfirmed: true,
                        ChestUiOpen: true,
                        RewardDialogOpen: false,
                        ShockALockGridJson: gridClone,
                        TileBounds: new Dictionary<(int, int), RectangleF> { [(1, 0)] = midTileRect }),
                    1 => new W101SilverChestSnapshot(
                        "chest-1",
                        DateTime.UtcNow.Ticks,
                        CleanupConfirmed: true,
                        ChestUiOpen: false,
                        RewardDialogOpen: true),
                    _ => new W101SilverChestSnapshot(
                        "chest-2",
                        DateTime.UtcNow.Ticks,
                        CleanupConfirmed: true,
                        ChestUiOpen: false,
                        RewardDialogOpen: false),
                });
            },
            (_, key, ready, _) =>
            {
                Assert.True(ready());
                chestKeys.Add(key);
                if (key == "SPACE")
                    chestPhase = 2;
                clock += 20.0;
                return Task.FromResult(new RoutineReceipt("k-" + key, key, clock, Accepted: true, InputReleased: true));
            },
            (_, rect, ready, _) =>
            {
                Assert.True(ready());
                chestClicks.Add(rect);
                chestPhase = 1;
                clock += 20.0;
                return Task.FromResult(new RoutineReceipt("click-tile", "chest.tile", clock, Accepted: true, InputReleased: true));
            },
            () => clock,
            (_, _) => { clock += 15.0; return Task.CompletedTask; },
            Router: router);

        var chestJob = W101SilverChestOperation.Prepare(_target, enableActions: true, chestRuntime);
        var chestOutcome = await scheduler.Submit(chestJob.Request, chestJob.Execute).Completion;
        Assert.Equal(OperationState.Completed, chestOutcome.State);
        Assert.Contains("solved-and-collected", chestOutcome.Message);
        Assert.Single(chestClicks);
        Assert.Equal(midTileRect, chestClicks[0]);
        Assert.Contains("SPACE", chestKeys);

        // Verify Crown Shop "Buy Silver Key with 100 Crowns?" prompt is immediately blocked with ESCAPE!
        var crownChestRuntime = chestRuntime with
        {
            ObserveUi = (_, _) => Task.FromResult(new W101SilverChestSnapshot(
                "chest-crown",
                DateTime.UtcNow.Ticks,
                CleanupConfirmed: true,
                ChestUiOpen: true,
                RewardDialogOpen: false,
                ActivePromptText: "Buy Silver Key for 100 Crowns?")),
        };
        chestKeys.Clear();
        var crownChestJob = W101SilverChestOperation.Prepare(_target, enableActions: true, crownChestRuntime);
        var crownChestOutcome = await scheduler.Submit(crownChestJob.Request, crownChestJob.Execute).Completion;
        Assert.Equal(OperationState.Completed, crownChestOutcome.State);
        Assert.Contains("crown-prompt-blocked", crownChestOutcome.Message);
        Assert.Equal(new[] { "ESCAPE" }, chestKeys);

        // 2. Fishing Operation delegated through W101SideActivityOperation under a single lease!
        int fishStep = 0;
        var fishKeys = new List<string>();
        var fishClicks = new List<RectangleF>();
        double fishClock = 5000.0;

        var fishingRuntime = new W101FishingRuntime(
            _ => true,
            () => 1u,
            (_, _) => true,
            (_, _) =>
            {
                return Task.FromResult(fishStep switch
                {
                    0 => new W101FishingSnapshot("f-0", DateTime.UtcNow.Ticks, true, CurrentEnergy: 12, LureArmed: false, WaitingForBite: false),
                    1 => new W101FishingSnapshot("f-1", DateTime.UtcNow.Ticks, true, CurrentEnergy: 12, LureArmed: true, WaitingForBite: false),
                    2 => new W101FishingSnapshot("f-2", DateTime.UtcNow.Ticks, true, CurrentEnergy: 9, LureArmed: false, WaitingForBite: true, SplashCueTimestampMs: fishClock - 85.0),
                    _ => new W101FishingSnapshot("f-3", DateTime.UtcNow.Ticks, true, CurrentEnergy: 9, LureArmed: false, WaitingForBite: false, RewardDialogOpen: true),
                });
            },
            (_, key, ready, _) =>
            {
                Assert.True(ready());
                fishKeys.Add(key);
                if (key == "1") fishStep = 1;
                else if (key == "SPACE") fishStep = 3;
                else if (key == "X") fishStep = 4;
                fishClock += 15.0;
                return Task.FromResult(new RoutineReceipt("fk-" + key, key, fishClock, Accepted: true, InputReleased: true));
            },
            (_, rect, ready, _) =>
            {
                Assert.True(ready());
                fishClicks.Add(rect);
                fishStep = 2;
                fishClock += 20.0;
                return Task.FromResult(new RoutineReceipt("fcast", "pond.cast", fishClock, Accepted: true, InputReleased: true));
            },
            () => fishClock,
            (_, _) => { fishClock += 10.0; return Task.CompletedTask; },
            Router: router);

        var sideFacts = new Dictionary<string, JsonElement>
        {
            ["nativeIdle"] = JsonSerializer.SerializeToElement(true),
            ["energy"] = JsonSerializer.SerializeToElement(12.0),
            ["energy.max"] = JsonSerializer.SerializeToElement(100.0),
            ["fishing.pond_active"] = JsonSerializer.SerializeToElement(true),
        };
        hub.PublishGrounding(MakeGrounding("COMMONS", 3));
        hub.PublishFacts(new JobFacts("wizard101", W101QuestStep.TargetBinding(_target), DateTime.UtcNow, sideFacts, "test"));

        var sideRuntime = new W101SideActivityRuntime(
            _ => true,
            () => 1u,
            (_, _) => true,
            () => hub.Borrow(),
            () => new W101NavigationPose("COMMONS", 0, 0, 0, 0, 3, false),
            fishingRuntime.SendKeyPulse,
            fishingRuntime.ClickWater,
            (_, _, _, _, _) => Task.FromResult(new W101WaypointStepResult(true, false, false, true, new W101NavigationPose("COMMONS", 0, 0, 0, 0, 3, false))),
            () => fishClock,
            fishingRuntime.Delay,
            Router: router,
            FishingRuntime: fishingRuntime);

        var sideJob = W101SideActivityOperation.Prepare(
            _target,
            enableActions: true,
            sideRuntime,
            new W101ProgressionSessionState(),
            new W101SideActivityOptions(PetTrainingEnabled: false, FishingEnabled: true, PreferredFishSchool: "Ice"));
        var sideOutcome = await scheduler.Submit(sideJob.Request, sideJob.Execute).Completion;

        Assert.Equal(OperationState.Completed, sideOutcome.State);
        Assert.Contains("fishing", sideOutcome.Message);
        Assert.Equal(new[] { "1", "SPACE", "X" }, fishKeys);
        Assert.Single(fishClicks);
    }

    [Fact]
    public async Task Arc4EndgameTopologyAndCombatKnowledgePacksRouteWallaruAndEnforceEndgameBossRules()
    {
        using var hub = new MaelstromDataHub();
        var router = new MaelstromCapabilityRouter(hub);

        // 1. Plan navigation leg from ARCANUM to Wallaru Nightmare sigil ("FarmReaverGearLv170")
        using var goalDoc = JsonDocument.Parse("""{"zone":"DREAMING_NIGHTMARE","target":"Nightmare"}""");
        var goalDecision = new W101ProgressionDecisionView("Arc4Endgame", "EnterSigilInstance", goalDoc.RootElement.Clone(), "Enter Wallaru Nightmare");
        string navReq = W101ProgressionConductorOperation.BuildNavigationLegRequestFromBorrow(
            hub.Borrow(),
            goalDecision,
            new W101ProgressionSessionState(),
            new W101NavigationPose("ARCANUM", 0, 0, 0, 0, 12, false));

        var navOut = await router.DispatchAsync(new CapabilityRequest("nav.plan-leg", CombatTurnRequestJson: navReq));
        Assert.True(navOut.Executed);
        string navJson = Assert.IsType<string>(navOut.Payload);
        Assert.Contains("WALLARU_HOPE_SPRINGS", navJson);
        Assert.Contains("World Gate", navJson);

        // 2. Evaluate combat turn against Novus Aeon of Atavus with default softcoded pack -> skips Fireblade (ForbidBlades)!
        string combatReq = """
        {
          "use_default_w101_pack": true,
          "evaluator": {
            "player_school": "Fire",
            "gear_damage_multiplier": 0.45,
            "critical_chance": 0.25,
            "critical_damage_bonus": 0.50
          },
          "pips": {
            "regular_pips": 1,
            "power_pips": 3,
            "shadow_pips": 1,
            "school_pips": [0, 0, 0, 0, 0, 0, 0],
            "shadow_gauge": null
          },
          "hand": [
            {
              "slot_index": 0,
              "name": "Fireblade",
              "school": "Fire",
              "pip_cost": 0,
              "shadow_pip_cost": 0,
              "school_pip_cost": 0,
              "card_type": "BladeSelf",
              "base_damage": 0.0,
              "buff_percentage": 0.35,
              "heal_amount": 0.0,
              "is_pet_will_cast": false,
              "spellement_tier": null
            },
            {
              "slot_index": 1,
              "name": "Bull",
              "school": "Fire",
              "pip_cost": 6,
              "shadow_pip_cost": 0,
              "school_pip_cost": 0,
              "card_type": "DamageAoE",
              "base_damage": 1020.0,
              "buff_percentage": 0.0,
              "heal_amount": 0.0,
              "is_pet_will_cast": false,
              "spellement_tier": null
            }
          ],
          "player": {
            "pedestal_index": 4,
            "name": "Wizard",
            "school": "Fire",
            "current_health": 8500.0,
            "max_health": 8500.0,
            "is_alive": true,
            "blades": [],
            "traps": [],
            "wards": [],
            "school_resistance": 0.0,
            "critical_block_chance": 0.0,
            "cheats": [],
            "shadow_transformation": null
          },
          "enemies": [
            {
              "pedestal_index": 0,
              "name": "Aeon of Atavus",
              "school": "Balance",
              "current_health": 28000.0,
              "max_health": 28000.0,
              "is_alive": true,
              "blades": [],
              "traps": [],
              "wards": [],
              "school_resistance": 0.0,
              "critical_block_chance": 0.0,
              "cheats": [],
              "shadow_transformation": null
            }
          ]
        }
        """;
        var combatOut = await router.DispatchAsync(new CapabilityRequest("combat.evaluate-turn", CombatTurnRequestJson: combatReq));
        Assert.True(combatOut.Executed);
        string decJson = Assert.IsType<string>(combatOut.Payload);
        Assert.Contains("Bull", decJson);
        Assert.DoesNotContain("Fireblade", decJson);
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
            // Best-effort temp cleanup.
        }
    }
}
