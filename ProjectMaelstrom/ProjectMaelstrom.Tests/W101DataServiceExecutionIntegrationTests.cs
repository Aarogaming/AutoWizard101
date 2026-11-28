using System.Text.Json;
using ProjectMaelstrom.Data;
using ProjectMaelstrom.Routing;
using ProjectMaelstrom.Utilities;

namespace ProjectMaelstrom.Tests;

public sealed class W101DataServiceExecutionIntegrationTests : IDisposable
{
    private readonly string _tempDir = Path.Combine(
        Path.GetTempPath(),
        "maelstrom-data-exec-" + Guid.NewGuid().ToString("N"));
    private readonly WizwalkerTarget _target;

    public W101DataServiceExecutionIntegrationTests()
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
    public async Task ProgressionConductorStreamsCategorizedGovernanceIntentActionsAndKnowledgeToTopicSubscribers()
    {
        using var hub = new MaelstromDataHub();
        var router = new MaelstromCapabilityRouter(hub);

        var govEvents = new List<DataServiceEvent>();
        var intentEvents = new List<DataServiceEvent>();
        var actionEvents = new List<DataServiceEvent>();
        var knowledgeEvents = new List<DataServiceEvent>();

        using var govSub = hub.SubscribeTopics(DataTopic.Governance, ev =>
        {
            Assert.Equal(DataTopic.Governance, ev.ChangedTopics);
            govEvents.Add(ev);
        });
        using var intentSub = hub.SubscribeTopics(DataTopic.Intent, ev =>
        {
            Assert.Equal(DataTopic.Intent, ev.ChangedTopics);
            intentEvents.Add(ev);
        });
        using var actionSub = hub.SubscribeTopics(DataTopic.Actions, ev =>
        {
            Assert.Equal(DataTopic.Actions, ev.ChangedTopics);
            actionEvents.Add(ev);
        });
        using var knowledgeSub = hub.SubscribeTopics(DataTopic.Knowledge, ev =>
        {
            Assert.Equal(DataTopic.Knowledge, ev.ChangedTopics);
            knowledgeEvents.Add(ev);
        });

        void PublishQuestFacts(bool hasQuest)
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
                dict["quest.objective"] = JsonSerializer.SerializeToElement("Talk to Sohomer Sunblade in Triton Avenue");
                dict["quest.area"] = JsonSerializer.SerializeToElement("TRITON_AVENUE");
                dict["quest.target"] = JsonSerializer.SerializeToElement("Sohomer Sunblade");
                dict["quest.action"] = JsonSerializer.SerializeToElement("Talk");
            }
            hub.PublishFacts(new JobFacts("wizard101", W101QuestStep.TargetBinding(_target), DateTime.UtcNow, dict, "test"));
        }

        PublishQuestFacts(true);

        uint activityTick = 1u;
        double clock = 1000.0;
        int stepsExecuted = 0;

        var supervisory = new W101SupervisoryOptions(
            Mode: W101OperatingMode.Normal,
            IsFocused: () => true);

        var runtime = new W101ProgressionRuntime(
            _ => true,
            () => activityTick,
            (_, _) => true,
            () => hub.Borrow(),
            (_, decision, sessionState, _) =>
            {
                stepsExecuted++;
                clock += 50.0;
                if (stepsExecuted == 1)
                {
                    sessionState.DistilledAnchors.Add("TRITON_AVENUE/Sohomer Sunblade");
                    activityTick++; // Mouse-activity bump after step 1 triggers ImplicitlyPaused -> 3000ms quiet -> 3000ms ResumePending countdown -> Running
                }
                else
                {
                    PublishQuestFacts(false);
                }
                return Task.FromResult(OperationOutcome.Completed($"done:{decision.ActionKind}"));
            },
            () => clock,
            (ms, _) =>
            {
                clock += ms;
                return Task.CompletedTask;
            },
            Router: router,
            Hub: hub);

        await using var scheduler = new OperationScheduler(_tempDir, Path.Combine(_tempDir, "locks-stream"));
        var job = W101ProgressionConductorOperation.Prepare(
            _target,
            enableActions: true,
            runtime,
            new W101ProgressionSessionState { WizardSchool = "Fire" },
            new W101ProgressionLimits(MaximumCycles: 8, TimeoutSeconds: 120, PollMilliseconds: 500, Supervisory: supervisory));

        var outcome = await scheduler.Submit(job.Request, job.Execute).Completion;
        Assert.Equal(OperationState.Completed, outcome.State);
        Assert.Equal(2, stepsExecuted);

        // Also record a short walkthrough and flush-distill to synthesize an anchor + card into KnowledgeDomain!
        string packDir = Path.Combine(_tempDir, "taught-triton-pack");
        var startOut = await router.DispatchAsync(new CapabilityRequest(
            "learn.record-walkthrough",
            CombatTurnRequestJson: """{"action":"start","session_name":"TritonStreamTeach"}"""));
        Assert.True(startOut.Executed);

        void PublishPose(double x, double y, string? prompt, bool dialogueOpen)
        {
            var dict = new Dictionary<string, JsonElement>
            {
                ["zone"] = JsonSerializer.SerializeToElement("TRITON_AVENUE"),
                ["player.x"] = JsonSerializer.SerializeToElement(x),
                ["player.y"] = JsonSerializer.SerializeToElement(y),
                ["player.z"] = JsonSerializer.SerializeToElement(0.0),
                ["dialogue"] = JsonSerializer.SerializeToElement(dialogueOpen),
            };
            if (prompt is not null)
                dict["ui.prompt_text"] = JsonSerializer.SerializeToElement(prompt);

            hub.PublishGrounding(MakeGrounding("TRITON_AVENUE", 2));
            hub.PublishFacts(new JobFacts("wizard101", W101QuestStep.TargetBinding(_target), DateTime.UtcNow, dict, "test"));
        }

        PublishPose(20.0, 40.0, null, dialogueOpen: false);
        await router.DispatchAsync(new CapabilityRequest(
            "learn.record-walkthrough",
            CombatTurnRequestJson: """{"action":"observe","timestamp_ms":100}"""));

        PublishPose(200.0, 160.0, "Talk to Sohomer Sunblade", dialogueOpen: false);
        await router.DispatchAsync(new CapabilityRequest(
            "learn.record-walkthrough",
            CombatTurnRequestJson: """{"action":"observe","timestamp_ms":600}"""));

        PublishPose(200.0, 160.0, "Talk to Sohomer Sunblade", dialogueOpen: true);
        await router.DispatchAsync(new CapabilityRequest(
            "learn.record-walkthrough",
            CombatTurnRequestJson: """{"action":"observe","timestamp_ms":750}"""));

        var flushOut = await router.DispatchAsync(new CapabilityRequest(
            "learn.record-walkthrough",
            AssetDirectory: packDir,
            CombatTurnRequestJson: """{"action":"flush-distill"}"""));
        Assert.True(flushOut.Executed);

        // Governance assertions
        Assert.Contains(govEvents, ev => ev.Borrow.GovernanceDomain?.DispatchState == "ImplicitlyPaused");
        Assert.Contains(govEvents, ev => ev.Borrow.GovernanceDomain is { DispatchState: "ResumePending", CountdownRemainingMs: > 0 });
        Assert.Contains(govEvents, ev => ev.Borrow.GovernanceDomain is { DispatchState: "Running", MayDispatch: true });

        // Intent assertions
        Assert.Contains(intentEvents, ev => ev.Borrow.IntentDomain is
        {
            ProgressionStage: "Arc1WizardCityToDragonspyre",
            ActiveQuestZone: "TRITON_AVENUE",
            ActiveQuestTarget: "Sohomer Sunblade",
        });
        Assert.Contains(intentEvents, ev => !string.IsNullOrWhiteSpace(ev.Borrow.IntentDomain?.ActiveQuestAction));

        // Actions assertions
        Assert.Contains(actionEvents, ev => ev.Borrow.ActionsDomain is
        {
            InputLeaseHeld: true,
            ActiveActionKind: "NavigateAndInteract",
        });
        Assert.Contains(actionEvents, ev => ev.Borrow.ActionsDomain is
        {
            InputLeaseHeld: false,
            LastReceiptAccepted: true,
            LastReceiptReleased: true,
            LatchesClean: true,
        });

        // Knowledge assertions
        Assert.Contains(knowledgeEvents, ev =>
            ev.Borrow.KnowledgeDomain?.DistilledAnchors?.Contains("TRITON_AVENUE/Sohomer Sunblade") == true);
        Assert.Contains(knowledgeEvents, ev =>
            !string.IsNullOrWhiteSpace(ev.Borrow.KnowledgeDomain?.SynthesizedCardsJson));
    }

    [Fact]
    public async Task StatelessRouterEvaluatesProgressionAndNavigationPurelyFromDataServiceTruthWithoutSessionObject()
    {
        using var hub = new MaelstromDataHub();
        var router = new MaelstromCapabilityRouter(hub);

        var facts = new Dictionary<string, JsonElement>
        {
            ["wizard.level"] = JsonSerializer.SerializeToElement(115),
            ["health"] = JsonSerializer.SerializeToElement(8000.0),
            ["health.max"] = JsonSerializer.SerializeToElement(8000.0),
            ["mana"] = JsonSerializer.SerializeToElement(500.0),
            ["mana.max"] = JsonSerializer.SerializeToElement(500.0),
            ["nativeIdle"] = JsonSerializer.SerializeToElement(true),
            ["quest.objective"] = JsonSerializer.SerializeToElement("Defeat Malus"),
            ["quest.area"] = JsonSerializer.SerializeToElement("DREAMING_NIGHTMARE"),
            ["quest.target"] = JsonSerializer.SerializeToElement("Nightmare"),
        };
        hub.PublishFacts(new JobFacts("wizard101", W101QuestStep.TargetBinding(_target), DateTime.UtcNow, facts, "test"));
        hub.PublishResources(r => r with
        {
            WizardSchool = "Death",
            HighestSunEnchantBonus = 275,
            GearDamageBonus = 0.85,
            ActiveDeckTag = "SchoolPrism",
        });
        hub.PublishIntent(i => i with
        {
            TargetEnemySchool = "Death",
        });

        // 1. Zero-JSON, zero-session-object evaluation picks up Lv115 + HighestSunEnchantBonus=275 from ResourcesDomain -> TrainEpicLv110!
        var milestoneEval = await router.DispatchAsync(new CapabilityRequest("progression.evaluate"));
        Assert.True(milestoneEval.Executed);
        string milestoneJson = Assert.IsType<string>(milestoneEval.Payload);
        Assert.Contains("TrainEpicLv110", milestoneJson);

        // 2. Bump HighestSunEnchantBonus=300 with ActiveDeckTag=MobAoE -> TargetEnemySchool==WizardSchool=="Death" triggers SwapDeckProfile -> SchoolPrism!
        hub.PublishResources(r => r with
        {
            HighestSunEnchantBonus = 300,
            ActiveDeckTag = "MobAoE",
        });
        var deckEval = await router.DispatchAsync(new CapabilityRequest("progression.evaluate"));
        Assert.True(deckEval.Executed);
        string deckJson = Assert.IsType<string>(deckEval.Payload);
        Assert.Contains("SwapDeckProfile", deckJson);
        Assert.Contains("SchoolPrism", deckJson);

        // 3. With ActiveDeckTag=SchoolPrism aligned, evaluate quest action and plan navigation leg from ARCANUM -> DREAMING_NIGHTMARE with session: null!
        hub.PublishResources(r => r with { ActiveDeckTag = "SchoolPrism" });
        var questEval = await router.DispatchAsync(new CapabilityRequest("progression.evaluate"));
        Assert.True(questEval.Executed);
        string questJson = Assert.IsType<string>(questEval.Payload);
        var goalDecision = W101ProgressionConductorOperation.ParseDecisionJson(questJson);
        Assert.NotNull(goalDecision);
        Assert.Equal("EngageQuestMobs", goalDecision!.ActionKind);

        string navReq = W101ProgressionConductorOperation.BuildNavigationLegRequestFromBorrow(
            hub.Borrow(),
            goalDecision,
            session: null,
            poseOverride: new W101NavigationPose("ARCANUM", 0, 0, 0, 0, 12, false));

        var legOut = await router.DispatchAsync(new CapabilityRequest("nav.plan-leg", CombatTurnRequestJson: navReq));
        Assert.True(legOut.Executed);
        string legJson = Assert.IsType<string>(legOut.Payload);
        Assert.Contains("WALLARU_HOPE_SPRINGS", legJson);
        Assert.Contains("Tier1CertifiedCorridor", legJson);
    }

    [Fact]
    public async Task SilverChestCrownBlockAndFishingReceiptsPublishGovernanceAndActionsUpdates()
    {
        using var hub = new MaelstromDataHub();
        var router = new MaelstromCapabilityRouter(hub);
        await using var scheduler = new OperationScheduler(_tempDir, Path.Combine(_tempDir, "locks-minigames"));

        double clock = 2000.0;
        var chestRuntime = new W101SilverChestRuntime(
            _ => true,
            () => 1u,
            (_, _) => true,
            (_, _) => Task.FromResult(new W101SilverChestSnapshot(
                "chest-crown",
                DateTime.UtcNow.Ticks,
                CleanupConfirmed: true,
                ChestUiOpen: true,
                RewardDialogOpen: false,
                ActivePromptText: "Buy Silver Key for 100 Crowns?")),
            (_, key, ready, _) =>
            {
                Assert.True(ready());
                clock += 15.0;
                return Task.FromResult(new RoutineReceipt("k-" + key, key, clock, Accepted: true, InputReleased: true));
            },
            (_, _, _, _) => Task.FromResult(new RoutineReceipt("click", "chest.click", clock, Accepted: true, InputReleased: true)),
            () => clock,
            (_, _) => { clock += 10.0; return Task.CompletedTask; },
            Router: router);

        var chestJob = W101SilverChestOperation.Prepare(_target, enableActions: true, chestRuntime);
        var chestOutcome = await scheduler.Submit(chestJob.Request, chestJob.Execute).Completion;
        Assert.Equal(OperationState.Completed, chestOutcome.State);
        Assert.Contains("crown-prompt-blocked", chestOutcome.Message);
        Assert.Equal(1, hub.Borrow().GovernanceDomain?.CrownPromptsBlocked);

        int fishStep = 0;
        double fishClock = 5000.0;
        var fishingRuntime = new W101FishingRuntime(
            _ => true,
            () => 1u,
            (_, _) => true,
            (_, _) => Task.FromResult(fishStep switch
            {
                0 => new W101FishingSnapshot("f-0", DateTime.UtcNow.Ticks, true, CurrentEnergy: 12, LureArmed: false, WaitingForBite: false),
                1 => new W101FishingSnapshot("f-1", DateTime.UtcNow.Ticks, true, CurrentEnergy: 12, LureArmed: true, WaitingForBite: false),
                2 => new W101FishingSnapshot("f-2", DateTime.UtcNow.Ticks, true, CurrentEnergy: 9, LureArmed: false, WaitingForBite: true, SplashCueTimestampMs: fishClock - 85.0),
                _ => new W101FishingSnapshot("f-3", DateTime.UtcNow.Ticks, true, CurrentEnergy: 9, LureArmed: false, WaitingForBite: false, RewardDialogOpen: true),
            }),
            (_, key, ready, _) =>
            {
                Assert.True(ready());
                if (key == "1") fishStep = 1;
                else if (key == "SPACE") fishStep = 3;
                else if (key == "X") fishStep = 4;
                fishClock += 15.0;
                return Task.FromResult(new RoutineReceipt("fk-" + key, key, fishClock, Accepted: true, InputReleased: true));
            },
            (_, _, ready, _) =>
            {
                Assert.True(ready());
                fishStep = 2;
                fishClock += 20.0;
                return Task.FromResult(new RoutineReceipt("fcast", "pond.cast", fishClock, Accepted: true, InputReleased: true));
            },
            () => fishClock,
            (_, _) => { fishClock += 10.0; return Task.CompletedTask; },
            Router: router);

        var fishJob = W101FishingOperation.Prepare(
            _target,
            enableActions: true,
            fishingRuntime,
            new W101FishingOptions(MaxFishToCatch: 1));
        var fishOutcome = await scheduler.Submit(fishJob.Request, fishJob.Execute).Completion;
        Assert.Equal(OperationState.Completed, fishOutcome.State);

        var actions = hub.Borrow().ActionsDomain;
        Assert.NotNull(actions);
        Assert.Equal(W101FishingOperation.Id, actions!.LastReceiptAction);
        Assert.True(actions.LastReceiptAccepted);
        Assert.True(actions.LastReceiptReleased);
        Assert.True(actions.LatchesClean);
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
