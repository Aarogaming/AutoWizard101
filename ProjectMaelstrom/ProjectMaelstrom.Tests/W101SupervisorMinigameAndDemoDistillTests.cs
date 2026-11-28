using System.Text.Json;
using ProjectMaelstrom.Data;
using ProjectMaelstrom.Onboarding;
using ProjectMaelstrom.Routing;
using ProjectMaelstrom.Utilities;

namespace ProjectMaelstrom.Tests;

public sealed class W101SupervisorMinigameAndDemoDistillTests : IDisposable
{
    private readonly string _tempDir = Path.Combine(Path.GetTempPath(), "maelstrom-sup-demo-" + Guid.NewGuid().ToString("N"));
    private readonly WizwalkerTarget _target;

    public W101SupervisorMinigameAndDemoDistillTests()
    {
        Directory.CreateDirectory(_tempDir);
        string exe = Path.Combine(_tempDir, "WizardGraphicalClient.exe");
        File.WriteAllText(exe, "inert test binary");
        _target = new WizwalkerTarget(123, 77, 100, "WizardGraphicalClient", exe, GameExperiments.Digest(exe));
    }

    [Fact]
    public async Task NormalModeAutoResumesAfterSustainedMouseQuietAndVisibleCountdownWhileSafeModeAndLatchesRefuse()
    {
        using var hub = new MaelstromDataHub();
        var router = new MaelstromCapabilityRouter(hub);

        void PublishActiveQuest(bool hasQuest)
        {
            var dict = new Dictionary<string, JsonElement>
            {
                ["wizard.level"] = JsonSerializer.SerializeToElement(15),
                ["health"] = JsonSerializer.SerializeToElement(600.0),
                ["health.max"] = JsonSerializer.SerializeToElement(600.0),
                ["mana"] = JsonSerializer.SerializeToElement(100.0),
                ["mana.max"] = JsonSerializer.SerializeToElement(100.0),
                ["nativeIdle"] = JsonSerializer.SerializeToElement(true),
            };
            if (hasQuest)
            {
                dict["quest.objective"] = JsonSerializer.SerializeToElement("Talk to Lady Oriel in Unicorn Way");
                dict["quest.area"] = JsonSerializer.SerializeToElement("UNICORN_WAY");
                dict["quest.target"] = JsonSerializer.SerializeToElement("Lady Oriel");
                dict["quest.action"] = JsonSerializer.SerializeToElement("Talk");
            }
            hub.PublishFacts(new JobFacts("wizard101", W101QuestStep.TargetBinding(_target), DateTime.UtcNow, dict, "test"));
        }

        // 1. NORMAL (fluid) mode: mouse bump pauses -> second bump at +1500ms resets quiet window -> 3000ms quiet + 3000ms countdown -> auto-resumes!
        PublishActiveQuest(true);
        uint activityTick = 10u;
        double clock = 1000.0;
        var countdownTicks = new List<double>();
        int stepsExecuted = 0;
        int delayCallsDuringPause = 0;

        var normalSupervisory = new W101SupervisoryOptions(
            Mode: W101OperatingMode.Normal,
            IsFocused: () => true,
            OnPreResumeCountdown: remaining => countdownTicks.Add(remaining));

        var normalRuntime = new W101ProgressionRuntime(
            _ => true,
            () => activityTick,
            (_, _) => true,
            () => hub.Borrow(),
            (_, decision, _, _) =>
            {
                stepsExecuted++;
                clock += 50;
                if (stepsExecuted == 1)
                {
                    // Simulate user moving mouse right after step 1!
                    activityTick++;
                }
                else
                {
                    PublishActiveQuest(false);
                }
                return Task.FromResult(OperationOutcome.Completed($"step:{decision.ActionKind}"));
            },
            () => clock,
            (ms, _) =>
            {
                clock += ms;
                delayCallsDuringPause++;
                if (delayCallsDuringPause == 3)
                {
                    // Second mouse bump mid-quiet window resets the 3s timer!
                    activityTick++;
                }
                return Task.CompletedTask;
            },
            Router: router);

        await using var scheduler = new OperationScheduler(_tempDir, Path.Combine(_tempDir, "locks-sup"));
        var normalJob = W101ProgressionConductorOperation.Prepare(
            _target,
            enableActions: true,
            normalRuntime,
            new W101ProgressionSessionState(),
            new W101ProgressionLimits(MaximumCycles: 8, TimeoutSeconds: 120, PollMilliseconds: 500, Supervisory: normalSupervisory));

        var normalOutcome = await scheduler.Submit(normalJob.Request, normalJob.Execute).Completion;
        Assert.Equal(OperationState.Completed, normalOutcome.State);
        Assert.Equal(2, stepsExecuted);
        Assert.NotEmpty(countdownTicks); // Visible pre-resume countdown fired!
        Assert.True(clock >= 1000.0 + 1500.0 + 3000.0 + 3000.0); // Verified >=3s quiet after second bump + >=3s countdown!

        // 2. SAFE mode: identical mouse bump pauses and NEVER auto-resumes!
        PublishActiveQuest(true);
        uint safeAct = 20u;
        int safeSteps = 0;
        var safeSupervisory = new W101SupervisoryOptions(Mode: W101OperatingMode.Safe);
        var safeRuntime = new W101ProgressionRuntime(
            _ => true,
            () => safeAct,
            (_, _) => true,
            () => hub.Borrow(),
            (_, _, _, _) =>
            {
                safeSteps++;
                safeAct++; // Mouse bump after step 1
                return Task.FromResult(OperationOutcome.Completed("step-1"));
            },
            () => clock,
            (ms, _) => { clock += ms; return Task.CompletedTask; },
            Router: router);

        var safeJob = W101ProgressionConductorOperation.Prepare(
            _target,
            enableActions: true,
            safeRuntime,
            new W101ProgressionSessionState(),
            new W101ProgressionLimits(MaximumCycles: 6, TimeoutSeconds: 60, PollMilliseconds: 500, Supervisory: safeSupervisory));

        var safeOutcome = await scheduler.Submit(safeJob.Request, safeJob.Execute).Completion;
        Assert.Equal(OperationState.Failed, safeOutcome.State);
        Assert.Contains("safe-mode", safeOutcome.Message);
        Assert.Equal(1, safeSteps);

        // 3. Explicit Pause Latch in NORMAL mode: never auto-clears!
        PublishActiveQuest(true);
        bool explicitPauseLatched = true;
        var latchedSupervisory = new W101SupervisoryOptions(
            Mode: W101OperatingMode.Normal,
            IsExplicitlyPaused: () => explicitPauseLatched);
        var latchedJob = W101ProgressionConductorOperation.Prepare(
            _target,
            enableActions: true,
            safeRuntime,
            new W101ProgressionSessionState(),
            new W101ProgressionLimits(MaximumCycles: 4, TimeoutSeconds: 30, PollMilliseconds: 250, Supervisory: latchedSupervisory));

        var latchedOutcome = await scheduler.Submit(latchedJob.Request, latchedJob.Execute).Completion;
        Assert.Equal(OperationState.Cancelled, latchedOutcome.State);
        Assert.Contains("explicit-pause-latched", latchedOutcome.Message);
    }

    [Fact]
    public async Task SilverChestBfsAndFishingReflexRouteCleanlyThroughCapabilityRouter()
    {
        using var hub = new MaelstromDataHub();
        var router = new MaelstromCapabilityRouter(hub);

        // 1. Silver Chest 3x1 ShockALock BFS solver
        string chestReq = """
        {
          "puzzle_type": "ShockALock",
          "failures_so_far": 0,
          "max_failures": 2,
          "shock_a_lock": {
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
        }
        """;
        var chestOut = await router.DispatchAsync(new CapabilityRequest("chest.solve", CombatTurnRequestJson: chestReq));
        Assert.True(chestOut.Executed);
        string chestPlan = Assert.IsType<string>(chestOut.Payload);
        Assert.Contains("RotateShockALockTiles", chestPlan);
        Assert.Contains("\"clicks\":1", chestPlan);

        // 2. Acoustic Fishing sub-150ms Goertzel splash strike
        string fishReq = """
        {
          "now_ms": 5110.0,
          "waiting_for_bite": true,
          "splash_cue_timestamp_ms": 5000.0
        }
        """;
        var fishOut = await router.DispatchAsync(new CapabilityRequest("fishing.evaluate", CombatTurnRequestJson: fishReq));
        Assert.True(fishOut.Executed);
        string fishDec = Assert.IsType<string>(fishOut.Payload);
        Assert.Contains("StrikeBobber", fishDec);
        Assert.Contains("\"within_150ms_sla\":true", fishDec);
    }

    [Fact]
    public async Task DemonstrationDistillationPersistsRepeatableTier1CorridorsAndCardsIntoGamePack()
    {
        string packDir = Path.Combine(_tempDir, "taught-pack");
        Directory.CreateDirectory(packDir);

        using var hub = new MaelstromDataHub();
        var router = new MaelstromCapabilityRouter(hub);

        string demoReq = """
        {
          "demonstration": {
            "session_name": "TritonSohomerWalkthrough",
            "samples": [
              { "timestamp_ms": 100, "zone": "TRITON_AVENUE", "x": 20, "y": 40, "z": 0, "key": "W", "release": false },
              { "timestamp_ms": 600, "zone": "TRITON_AVENUE", "x": 180, "y": 140, "z": 0, "key": "W", "release": true },
              { "timestamp_ms": 700, "zone": "TRITON_AVENUE", "x": 180, "y": 140, "z": 0, "key": "W", "release": false },
              { "timestamp_ms": 1300, "zone": "TRITON_AVENUE", "x": 360, "y": 290, "z": 0, "key": "W", "release": true },
              { "timestamp_ms": 1450, "zone": "TRITON_AVENUE", "x": 365, "y": 295, "z": 0, "key": "X", "release": false, "prompt_text": "Talk to Sohomer Sunblade", "is_sigil": false }
            ]
          }
        }
        """;

        var distillOut = await router.DispatchAsync(new CapabilityRequest(
            "learn.distill-demonstration",
            AssetDirectory: packDir,
            CombatTurnRequestJson: demoReq));
        Assert.True(distillOut.Executed);
        Assert.True(File.Exists(Path.Combine(packDir, "world_topology.json")));
        Assert.True(File.Exists(Path.Combine(packDir, "synthesized_cards.json")));
        Assert.Contains("TritonSohomerWalkthrough", File.ReadAllText(Path.Combine(packDir, "synthesized_cards.json")));

        // Verify navigation leg planning immediately uses the taught Repeatable Tier-1 corridor with Quest Arrow OFF!
        using var goalDoc = JsonDocument.Parse("""{"zone":"TRITON_AVENUE","target":"Sohomer Sunblade","archetype":"TalkToNpc"}""");
        var goalDecision = new W101ProgressionDecisionView("Arc1", "NavigateAndInteract", goalDoc.RootElement.Clone(), "Talk to Sohomer");
        string navReq = W101ProgressionConductorOperation.BuildNavigationLegRequestFromBorrow(
            hub.Borrow(),
            goalDecision,
            new W101ProgressionSessionState(),
            new W101NavigationPose("TRITON_AVENUE", 0, 0, 0, 0, 1, false));

        var legOut = await router.DispatchAsync(new CapabilityRequest("nav.plan-leg", CombatTurnRequestJson: navReq));
        Assert.True(legOut.Executed);
        string legJson = Assert.IsType<string>(legOut.Payload);
        Assert.Contains("Tier1CertifiedCorridor", legJson);
        Assert.Contains("Sohomer Sunblade", legJson);
        Assert.Contains("180", legJson); // Taught intermediate corridor waypoint!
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
            // Ignore temp cleanup contention.
        }
    }
}
