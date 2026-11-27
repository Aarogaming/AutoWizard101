using System.Text.Json;
using ProjectMaelstrom.Data;
using ProjectMaelstrom.Onboarding;
using ProjectMaelstrom.Routing;
using ProjectMaelstrom.Utilities;

namespace ProjectMaelstrom.Tests;

public sealed class W101NavigationProgressionIntegrationTests : IDisposable
{
    private readonly string _tempDir = Path.Combine(Path.GetTempPath(), "maelstrom-nav-prog-" + Guid.NewGuid().ToString("N"));
    private readonly WizwalkerTarget _target;

    public W101NavigationProgressionIntegrationTests()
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
    public async Task SoftcodedWorldTopologyPackPersistsThroughSaveLoadAndDistillsTier2QuestArrowAnchorToTier1()
    {
        string packDir = Path.Combine(_tempDir, "w101-pack");
        using var initialHub = new MaelstromDataHub();
        var initialRouter = new MaelstromCapabilityRouter(initialHub);

        var defaultTopoOutcome = await initialRouter.DispatchAsync(new CapabilityRequest("nav.topology-default"));
        Assert.True(defaultTopoOutcome.Executed);
        string defaultTopoJson = Assert.IsType<string>(defaultTopoOutcome.Payload);
        Assert.Contains("UNICORN_WAY", defaultTopoJson);

        var saveOutcome = await initialRouter.DispatchAsync(new CapabilityRequest(
            "onboard.save-pack",
            Context: "wizard101",
            AssetDirectory: packDir,
            WorldTopologyJson: defaultTopoJson));
        Assert.True(saveOutcome.Executed);
        Assert.True(File.Exists(Path.Combine(packDir, "world_topology.json")));

        using var hub = new MaelstromDataHub();
        var router = new MaelstromCapabilityRouter(hub);
        var loadOutcome = await router.DispatchAsync(new CapabilityRequest(
            "onboard.load-pack",
            AssetDirectory: packDir));
        Assert.True(loadOutcome.Executed);
        var manifest = Assert.IsType<OnboardedPackManifest>(loadOutcome.Payload);
        Assert.Equal("world_topology.json", manifest.WorldTopologyFile);
        Assert.NotNull(hub.Borrow().WorldTopologyPackJson);

        // Publish Quest Helper compass arrow facts in Firecat Alley for an unmapped NPC ("Private Quinn")
        var facts = new Dictionary<string, JsonElement>
        {
            ["wizard.level"] = JsonSerializer.SerializeToElement(8),
            ["health"] = JsonSerializer.SerializeToElement(600.0),
            ["health.max"] = JsonSerializer.SerializeToElement(600.0),
            ["mana"] = JsonSerializer.SerializeToElement(80.0),
            ["mana.max"] = JsonSerializer.SerializeToElement(80.0),
            ["quest.guide_arrow_active"] = JsonSerializer.SerializeToElement(true),
            ["quest.guide_arrow_heading"] = JsonSerializer.SerializeToElement(0.0),
        };
        hub.PublishFacts(new JobFacts("wizard101", W101QuestStep.TargetBinding(_target), DateTime.UtcNow, facts, "test"));
        hub.PublishGrounding(MakeGrounding("FIRECAT_ALLEY", 4));

        var session = new W101ProgressionSessionState();
        var sentKeys = new List<string>();
        var observedTiers = new List<string>();
        var pose = new W101NavigationPose("FIRECAT_ALLEY", 100.0, -200.0, 0.0, 0.0, 4, Loading: false);
        double clock = 1000;

        using var decisionDoc = JsonDocument.Parse("""{"zone":"FIRECAT_ALLEY","target":"Private Quinn","archetype":"TalkToNpc"}""");
        var goalDecision = new W101ProgressionDecisionView(
            "Arc1WizardCityToDragonspyre",
            "NavigateAndInteract",
            decisionDoc.RootElement.Clone(),
            "Talk to Private Quinn");

        var navRuntime = new W101NavigationLegRuntime(
            _ => true,
            () => 1u,
            (_, _) => true,
            () => hub.Borrow(),
            () => pose,
            (_, key, _, _) =>
            {
                sentKeys.Add(key);
                clock += 20;
                return Task.FromResult(new RoutineReceipt("p-" + key, key, clock, Accepted: true, InputReleased: true));
            },
            (_, wp, tier, _, _) =>
            {
                observedTiers.Add(tier);
                clock += 50;
                pose = new W101NavigationPose(
                    "FIRECAT_ALLEY",
                    wp.X,
                    wp.Y,
                    wp.Z,
                    0.0,
                    4,
                    Loading: false,
                    InCombat: false,
                    ActivePrompt: "Talk to Private Quinn");
                return Task.FromResult(new W101WaypointStepResult(
                    Reached: true,
                    Stalled: false,
                    InterruptedByCombat: false,
                    ReleasedAllKeys: true,
                    EndPose: pose));
            },
            () => clock,
            (_, _) => { clock += 15; return Task.CompletedTask; },
            Router: router,
            PackAssetDirectory: packDir);

        await using var scheduler = new OperationScheduler(_tempDir, Path.Combine(_tempDir, "locks-tier2"));
        var job = W101NavigationLegOperation.Prepare(_target, enableActions: true, goalDecision, navRuntime, session);
        var outcome = await scheduler.Submit(job.Request, job.Execute).Completion;

        Assert.Equal(OperationState.Completed, outcome.State);
        Assert.Contains("Tier2QuestArrowServo", observedTiers);
        Assert.Contains("X", sentKeys);
        Assert.Contains("FIRECAT_ALLEY/Private Quinn", session.DistilledAnchors);

        // Now turn OFF the quest arrow and verify Private Quinn is permanently promoted to Tier 1 in both Hub & disk!
        string persistedTopology = File.ReadAllText(Path.Combine(packDir, "world_topology.json"));
        Assert.Contains("Private Quinn", persistedTopology);

        var noArrowFacts = new Dictionary<string, JsonElement>
        {
            ["quest.guide_arrow_active"] = JsonSerializer.SerializeToElement(false),
        };
        hub.PublishFacts(new JobFacts("wizard101", W101QuestStep.TargetBinding(_target), DateTime.UtcNow, noArrowFacts, "test"));

        string secondLegReq = W101ProgressionConductorOperation.BuildNavigationLegRequestFromBorrow(
            hub.Borrow(),
            goalDecision,
            session,
            new W101NavigationPose("FIRECAT_ALLEY", 0, 0, 0, 0, 4, false));
        var secondPlan = await router.DispatchAsync(new CapabilityRequest("nav.plan-leg", CombatTurnRequestJson: secondLegReq));
        Assert.True(secondPlan.Executed);
        string secondPlanJson = Assert.IsType<string>(secondPlan.Payload);
        Assert.Contains("Tier1CertifiedCorridor", secondPlanJson);
        Assert.Contains("Private Quinn", secondPlanJson);
    }

    [Fact]
    public async Task MaintenanceDetourPlacesLocationMarkRecallsToCommonsAndReturnsViaRecallToMark()
    {
        using var hub = new MaelstromDataHub();
        var router = new MaelstromCapabilityRouter(hub);

        var facts = new Dictionary<string, JsonElement>
        {
            ["health"] = JsonSerializer.SerializeToElement(500.0),
            ["health.max"] = JsonSerializer.SerializeToElement(500.0),
            ["mana"] = JsonSerializer.SerializeToElement(90.0),
            ["mana.max"] = JsonSerializer.SerializeToElement(100.0),
            ["teleport.commons_ready"] = JsonSerializer.SerializeToElement(true),
        };
        hub.PublishFacts(new JobFacts("wizard101", W101QuestStep.TargetBinding(_target), DateTime.UtcNow, facts, "test"));
        hub.PublishGrounding(MakeGrounding("UNICORN_WAY", 10));

        var session = new W101ProgressionSessionState();
        var sentKeys = new List<string>();
        var pose = new W101NavigationPose("UNICORN_WAY", -180.0, 420.0, 0.0, 0.0, 10, Loading: false);
        double clock = 2000;

        var navRuntime = new W101NavigationLegRuntime(
            _ => true,
            () => 1u,
            (_, _) => true,
            () => hub.Borrow(),
            () => pose,
            (_, key, _, _) =>
            {
                sentKeys.Add(key);
                clock += 25;
                if (key == "END")
                {
                    pose = new W101NavigationPose("COMMONS", 0.0, 0.0, 0.0, 0.0, pose.TransitionEpoch + 1, Loading: false);
                    hub.PublishGrounding(MakeGrounding("COMMONS", pose.TransitionEpoch));
                }
                else if (key == "R")
                {
                    pose = new W101NavigationPose("UNICORN_WAY", -180.0, 420.0, 0.0, 0.0, pose.TransitionEpoch + 1, Loading: false);
                    hub.PublishGrounding(MakeGrounding("UNICORN_WAY", pose.TransitionEpoch));
                }
                return Task.FromResult(new RoutineReceipt("p-" + key, key, clock, Accepted: true, InputReleased: true));
            },
            (_, wp, _, _, _) =>
            {
                clock += 40;
                pose = pose with { X = wp.X, Y = wp.Y, Z = wp.Z };
                return Task.FromResult(new W101WaypointStepResult(true, false, false, true, pose));
            },
            () => clock,
            (_, _) => { clock += 15; return Task.CompletedTask; },
            Router: router);

        await using var scheduler = new OperationScheduler(_tempDir, Path.Combine(_tempDir, "locks-detour"));

        // Step 1: DivertToInventoryCleanup from deep Unicorn Way -> places Mark ("M") + Recalls to Commons ("END")
        using var cleanupDoc = JsonDocument.Parse("""{"backpack_used":78,"backpack_max":80}""");
        var detourDecision = new W101ProgressionDecisionView(
            "Arc1WizardCityToDragonspyre",
            "DivertToInventoryCleanup",
            cleanupDoc.RootElement.Clone(),
            "Backpack nearly full");

        var detourJob = W101NavigationLegOperation.Prepare(_target, enableActions: true, detourDecision, navRuntime, session);
        var detourOutcome = await scheduler.Submit(detourJob.Request, detourJob.Execute).Completion;

        Assert.Equal(OperationState.Completed, detourOutcome.State);
        Assert.Equal(new[] { "M", "END" }, sentKeys);
        Assert.NotNull(session.ActiveDetourBookmark);
        Assert.Equal("UNICORN_WAY", session.ActiveDetourBookmark!.OriginZone);
        Assert.True(session.ActiveDetourBookmark.MarkPlaced);
        Assert.Equal("COMMONS", pose.Zone);

        // Step 2: Cleanup finished -> ProgressionConductor resumes questing in Unicorn Way -> RecallToMark ("R") pops bookmark!
        sentKeys.Clear();
        using var resumeDoc = JsonDocument.Parse("""{"zone":"UNICORN_WAY","target":"Lady Oriel","archetype":"TalkToNpc"}""");
        var resumeDecision = new W101ProgressionDecisionView(
            "Arc1WizardCityToDragonspyre",
            "NavigateAndInteract",
            resumeDoc.RootElement.Clone(),
            "Resume questing in Unicorn Way");

        var returnJob = W101NavigationLegOperation.Prepare(_target, enableActions: true, resumeDecision, navRuntime, session);
        var returnOutcome = await scheduler.Submit(returnJob.Request, returnJob.Execute).Completion;

        Assert.Equal(OperationState.Completed, returnOutcome.State);
        Assert.Equal(new[] { "R" }, sentKeys);
        Assert.Null(session.ActiveDetourBookmark);
        Assert.False(session.InMaintenanceDetour);
        Assert.Equal("UNICORN_WAY", pose.Zone);
    }

    [Fact]
    public async Task MidTransitCombatPullReleasesKeysCleanlyAndThreeStageStallLadderBlocksSnaggedEdge()
    {
        using var hub = new MaelstromDataHub();
        var router = new MaelstromCapabilityRouter(hub);

        var facts = new Dictionary<string, JsonElement>
        {
            ["health"] = JsonSerializer.SerializeToElement(500.0),
            ["health.max"] = JsonSerializer.SerializeToElement(500.0),
            ["mana"] = JsonSerializer.SerializeToElement(100.0),
            ["mana.max"] = JsonSerializer.SerializeToElement(100.0),
            ["teleport.commons_ready"] = JsonSerializer.SerializeToElement(true),
        };
        hub.PublishFacts(new JobFacts("wizard101", W101QuestStep.TargetBinding(_target), DateTime.UtcNow, facts, "test"));
        hub.PublishGrounding(MakeGrounding("COMMONS", 20));

        await using var scheduler = new OperationScheduler(_tempDir, Path.Combine(_tempDir, "locks-stall"));

        // Part A: Pulled into street combat mid-transit -> releases movement keys and completes cleanly for combat handoff
        var combatSession = new W101ProgressionSessionState();
        var combatPose = new W101NavigationPose("COMMONS", 10, 10, 0, 0, 20, Loading: false);
        double clock = 3000;

        using var goalDoc = JsonDocument.Parse("""{"zone":"UNICORN_WAY","target":"Rattlebones","archetype":"BossSigilInstance"}""");
        var portalGoal = new W101ProgressionDecisionView(
            "Arc1WizardCityToDragonspyre",
            "EnterSigilInstance",
            goalDoc.RootElement.Clone(),
            "Head to Rattlebones Tower");

        var pullRuntime = new W101NavigationLegRuntime(
            _ => true,
            () => 1u,
            (_, _) => true,
            () => hub.Borrow(),
            () => combatPose,
            (_, key, _, _) => Task.FromResult(new RoutineReceipt("p-" + key, key, clock += 10, true, true)),
            (_, _, _, _, _) =>
            {
                combatPose = combatPose with { InCombat = true };
                return Task.FromResult(new W101WaypointStepResult(
                    Reached: false,
                    Stalled: false,
                    InterruptedByCombat: true,
                    ReleasedAllKeys: true,
                    EndPose: combatPose));
            },
            () => clock,
            (_, _) => Task.CompletedTask,
            Router: router);

        var pullJob = W101NavigationLegOperation.Prepare(_target, enableActions: true, portalGoal, pullRuntime, combatSession);
        var pullOutcome = await scheduler.Submit(pullJob.Request, pullJob.Execute).Completion;
        Assert.Equal(OperationState.Completed, pullOutcome.State);
        Assert.Equal("interrupted-by-combat-keys-released", pullOutcome.Message);

        // Part B: 3 consecutive geometry stalls escalate Stage 1 -> Stage 2 -> Stage 3 (blocks edge + fast-travel reset)
        var stallSession = new W101ProgressionSessionState();
        var stallPose = new W101NavigationPose("UNICORN_WAY", 40, -90, 0, 0, 25, Loading: false);
        hub.PublishGrounding(MakeGrounding("UNICORN_WAY", 25));
        var stallKeys = new List<string>();
        var moveModes = new List<string>();

        using var cycDoc = JsonDocument.Parse("""{"zone":"UNICORN_WAY","target":"Lady Oriel","archetype":"TalkToNpc"}""");
        var cycGoal = new W101ProgressionDecisionView(
            "Arc1WizardCityToDragonspyre",
            "NavigateAndInteract",
            cycDoc.RootElement.Clone(),
            "Talk to Lady Oriel");

        var stallRuntime = new W101NavigationLegRuntime(
            _ => true,
            () => 1u,
            (_, _) => true,
            () => hub.Borrow(),
            () => stallPose,
            (_, key, _, _) =>
            {
                stallKeys.Add(key);
                if (key == "END")
                {
                    stallPose = new W101NavigationPose("COMMONS", 0, 0, 0, 0, stallPose.TransitionEpoch + 1, Loading: false);
                }
                return Task.FromResult(new RoutineReceipt("p-" + key, key, clock += 15, true, true));
            },
            (_, _, mode, _, _) =>
            {
                moveModes.Add(mode);
                if (mode == "StallStage2Bypass")
                {
                    // Lateral sidestep executes, then subsequent corridor retry stalls a 3rd time
                    return Task.FromResult(new W101WaypointStepResult(true, false, false, true, stallPose));
                }
                return Task.FromResult(new W101WaypointStepResult(
                    Reached: false,
                    Stalled: true,
                    InterruptedByCombat: false,
                    ReleasedAllKeys: true,
                    EndPose: stallPose));
            },
            () => clock,
            (_, _) => Task.CompletedTask,
            Router: router);

        var stallJob = W101NavigationLegOperation.Prepare(_target, enableActions: true, cycGoal, stallRuntime, stallSession);
        var stallOutcome = await scheduler.Submit(stallJob.Request, stallJob.Execute).Completion;

        Assert.Equal(OperationState.Completed, stallOutcome.State);
        Assert.Contains("S", stallKeys); // Stage 1 reverse
        Assert.Contains("StallStage2Bypass", moveModes); // Stage 2 lateral sidestep
        Assert.Contains("END", stallKeys); // Stage 3 fast-travel reset
        Assert.Contains(
            stallSession.BlockedNavigationEdges,
            e => e.From == "UNICORN_WAY" && e.To == "Lady Oriel");
        Assert.Equal(0, stallSession.ConsecutiveNavStalls);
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
