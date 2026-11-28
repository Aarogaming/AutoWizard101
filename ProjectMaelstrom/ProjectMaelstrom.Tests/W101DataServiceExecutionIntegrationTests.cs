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

    [Fact]
    public async Task InventoryCleanupAndNavigationLegPublishResourcesIntentContextAndActionsToInspectorAndHud()
    {
        using var hub = new MaelstromDataHub();
        var router = new MaelstromCapabilityRouter(hub);
        using var hud = new OverlayHudForm();
        hud.BindToDataHub(hub);

        await using var scheduler = new OperationScheduler(_tempDir, Path.Combine(_tempDir, "locks-ops"));

        // 1. Seed initial grounding & execute bounded Inventory Cleanup with Hub attached
        hub.PublishGrounding(MakeGrounding("BAZAAR", epoch: 5));

        double invClock = 1000.0;
        bool bagOpen = true;
        var items = new List<W101InventoryUiItem>
        {
            new(
                "item-hat-starter",
                "Starter Straw Hat",
                "Hat",
                LevelRequirement: 1,
                IsEquipped: true,
                IsLocked: true,
                SlotBounds: new RectangleF(0.10f, 0.20f, 0.08f, 0.08f)),
            new(
                "item-trash-boot",
                "Worn Sandals",
                "Trash",
                LevelRequirement: 1,
                IsEquipped: false,
                IsLocked: false,
                IsCrownOrRaidGear: false,
                IsAuctionable: false,
                QuickSellGoldValue: 35,
                SlotBounds: new RectangleF(0.22f, 0.20f, 0.08f, 0.08f)),
        };
        int gold = 12_400;

        var invRuntime = new W101InventoryCleanupRuntime(
            _ => true,
            () => 1u,
            (_, _) => true,
            (_, _) => Task.FromResult(new W101InventoryUiSnapshot(
                "inv-1",
                DateTime.UtcNow.Ticks,
                CleanupConfirmed: true,
                BackpackOpen: bagOpen,
                CurrentGold: gold,
                MaxGold: 50_000,
                BackpackCapacity: 80,
                BazaarAccessible: false,
                Items: items.ToArray(),
                QuickSellButtonBounds: new RectangleF(0.60f, 0.70f, 0.12f, 0.06f))),
            (_, key, ready, _) =>
            {
                Assert.True(ready());
                if (key == "B") bagOpen = !bagOpen;
                invClock += 10.0;
                return Task.FromResult(new RoutineReceipt("invk-" + key, key, invClock, Accepted: true, InputReleased: true));
            },
            (_, rect, ready, _) =>
            {
                Assert.True(ready());
                if (Math.Abs(rect.X - 0.60f) < 0.02f && items.Count > 1)
                {
                    items.RemoveAt(1);
                    gold += 35;
                }
                invClock += 12.0;
                return Task.FromResult(new RoutineReceipt("invc", "inv.click", invClock, Accepted: true, InputReleased: true));
            },
            () => invClock,
            (_, _) => { invClock += 5.0; return Task.CompletedTask; },
            Hub: hub);

        var sessionState = new W101ProgressionSessionState { WizardSchool = "Fire" };
        var invJob = W101InventoryCleanupOperation.Prepare(_target, enableActions: true, invRuntime, "Fire", 5, sessionState);
        var invOutcome = await scheduler.Submit(invJob.Request, invJob.Execute).Completion;
        Assert.Equal(OperationState.Completed, invOutcome.State);

        var afterInv = hub.Borrow();
        Assert.Equal(12_435, afterInv.ResourcesDomain?.GoldCurrent);
        Assert.Equal(1, afterInv.ResourcesDomain?.BackpackUsed);
        Assert.Equal(80, afterInv.ResourcesDomain?.BackpackMax);
        Assert.Equal(W101InventoryCleanupOperation.Id, afterInv.ActionsDomain?.LastReceiptAction);
        Assert.True(afterInv.ActionsDomain?.LastReceiptAccepted);

        // 2. Execute bounded Navigation Leg across zones via Router + Hub (COMMONS -> UNICORN_WAY portal)
        var pose = new W101NavigationPose("COMMONS", 0.0, 0.0, 0.0, 0.0, 12L, false);
        hub.PublishGrounding(MakeGrounding("COMMONS", epoch: 12));

        double navClock = 2000.0;
        bool movedToPortal = false;
        using var navDecisionDoc = JsonDocument.Parse("""{"zone":"UNICORN_WAY","target":"Lady Oriel","archetype":"TalkToNpc"}""");
        var navDecision = new W101ProgressionDecisionView(
            "Arc1WizardCityToDragonspyre",
            "NavigateAndInteract",
            navDecisionDoc.RootElement.Clone(),
            "Travel from Commons to Unicorn Way");

        var navRuntime = new W101NavigationLegRuntime(
            _ => true,
            () => 1u,
            (_, _) => true,
            () => hub.Borrow(),
            () =>
            {
                if (movedToPortal && pose.TransitionEpoch == 12L)
                    pose = new W101NavigationPose("UNICORN_WAY", 10.0, 10.0, 0.0, 0.0, 13L, false);
                return pose;
            },
            (_, key, ready, _) =>
            {
                Assert.True(ready());
                navClock += 15.0;
                pose = new W101NavigationPose("UNICORN_WAY", 10.0, 10.0, 0.0, 0.0, 13L, false);
                return Task.FromResult(new RoutineReceipt("nk-" + key, key, navClock, Accepted: true, InputReleased: true));
            },
            (_, wp, _, ready, _) =>
            {
                Assert.True(ready());
                navClock += 20.0;
                movedToPortal = true;
                pose = pose with { X = wp.X, Y = wp.Y, Z = wp.Z };
                return Task.FromResult(new W101WaypointStepResult(Reached: true, Stalled: false, InterruptedByCombat: false, ReleasedAllKeys: true, EndPose: pose));
            },
            () => navClock,
            (_, _) => { navClock += 10.0; return Task.CompletedTask; },
            Router: router,
            Hub: hub);

        var navJob = W101NavigationLegOperation.Prepare(_target, enableActions: true, navDecision, navRuntime, sessionState);
        var navOutcome = await scheduler.Submit(navJob.Request, navJob.Execute).Completion;
        Assert.Equal(OperationState.Completed, navOutcome.State);
        Assert.Equal("UNICORN_WAY", hub.Borrow().ContextDomain?.Zone);
        Assert.Equal(13L, hub.Borrow().TransitionEpoch);

        // 3. Verify data.inspect capability + DataHubInspector counters + Summary text + OverlayHudForm binding
        var inspectJsonOut = await router.DispatchAsync(new CapabilityRequest("data.inspect", CombatTurnRequestJson: """{"max_events":12}"""));
        Assert.True(inspectJsonOut.Executed);
        string inspectJson = Assert.IsType<string>(inspectJsonOut.Payload);
        using (var doc = JsonDocument.Parse(inspectJson))
        {
            Assert.True(doc.RootElement.GetProperty("counters").GetProperty("resources_events").GetInt64() >= 2);
            Assert.True(doc.RootElement.GetProperty("counters").GetProperty("intent_events").GetInt64() >= 2);
            Assert.True(doc.RootElement.GetProperty("counters").GetProperty("actions_events").GetInt64() >= 4);
            Assert.Equal("Lady Oriel", doc.RootElement.GetProperty("intent").GetProperty("active_quest_target").GetString());
        }

        var inspectTextOut = await router.DispatchAsync(new CapabilityRequest("data.inspect", RouteFormat: "text"));
        Assert.True(inspectTextOut.Executed);
        string summaryText = Assert.IsType<string>(inspectTextOut.Payload);
        Assert.Contains("DataHub seq=", summaryText);
        Assert.Contains("Events total=", summaryText);
        Assert.Contains("gold=12435/50000", summaryText);
    }

    [Fact]
    public void HomeFormHudToggleDiagnosticsAndProgramHarnessRouterBoundariesWorkCleanly()
    {
        // Primary GUI/CLI switches stay in Program.cs and must NOT be swallowed by ProgramHarnessRouter
        Assert.False(ProgramHarnessRouter.TryRunPreBootstrap(Array.Empty<string>()));
        Assert.False(ProgramHarnessRouter.TryRunPreBootstrap(new[] { "--cli", "status" }));
        Assert.False(ProgramHarnessRouter.TryRunPostDevInit(Array.Empty<string>()));
        Assert.False(ProgramHarnessRouter.TryRunPostBootstrap(new[] { "--tools" }));
        Assert.False(ProgramHarnessRouter.TryRunPostBootstrap(new[] { "--legacy" }));

        using var home = new MaelstromHomeForm();
        home.DataHub.PublishGrounding(MakeGrounding("RAVENWOOD", epoch: 9));
        home.DataHub.PublishResources(r => r with { GoldCurrent = 7777, BackpackUsed = 12 });

        Assert.True(home.ToggleDataHubHud(showForm: false));
        Assert.False(home.ToggleDataHubHud(showForm: false));

        string diag = home.BuildDataHubDiagnosticsText();
        Assert.Contains("RAVENWOOD", diag);
        Assert.Contains("gold=7777/", diag);
        Assert.Contains("Registered Capabilities:", diag);
    }

    [Fact]
    public async Task CombatBattleAndTurnOperationsPublishCombatContextAndActionsToDataHub()
    {
        using var hub = new MaelstromDataHub();
        var observedTopics = new List<DataTopic>();
        using var sub = hub.SubscribeTopics(DataTopic.Context | DataTopic.Actions, ev => observedTopics.Add(ev.ChangedTopics));

        await using var scheduler = new OperationScheduler(_tempDir, Path.Combine(_tempDir, "locks-combat-hub"));
        long baseUtc = new DateTime(2026, 11, 27, 12, 0, 0, DateTimeKind.Utc).Ticks;
        double clock = 3000.0;
        int readCall = 0;

        var controls = new[]
        {
            new W101CombatControl("c-self", "wizard-1", W101CombatControlRole.Self, new RectangleF(0.10f, 0.80f, 0.08f, 0.08f), Enabled: true, Alive: true),
            new W101CombatControl("c-card", "card-meteor", W101CombatControlRole.Card, new RectangleF(0.35f, 0.72f, 0.10f, 0.12f), Enabled: true),
        };

        var runtime = new W101CombatTurnRuntime(
            _ => true,
            () => 1u,
            (_, _) => true,
            (_, target, _, _) =>
            {
                readCall++;
                clock += 150.0;
                long obsTicks = baseUtc + (long)(clock * TimeSpan.TicksPerMillisecond);
                if (readCall <= 2)
                {
                    return Task.FromResult(new W101CombatSnapshot(
                        $"snap-{readCall}",
                        target,
                        "duel-101",
                        Round: 1,
                        "1280x720",
                        obsTicks,
                        W101CombatPhase.Planning,
                        controls,
                        CleanupConfirmed: true,
                        PlayerSubjectId: "wizard-1"));
                }
                return Task.FromResult(new W101CombatSnapshot(
                    $"snap-{readCall}",
                    target,
                    "duel-101",
                    Round: 1,
                    "1280x720",
                    obsTicks,
                    W101CombatPhase.Victory,
                    controls,
                    CleanupConfirmed: true,
                    PlayerSubjectId: "wizard-1",
                    ActionObserved: new W101CombatActionObservation(1, "wizard-1", W101CombatActionOutcome.SpellCast, "card-meteor", null, obsTicks)));
            },
            (snap, _) => Task.FromResult<W101CombatTurnPlan?>(
                new W101CombatTurnPlan(snap.Id, W101CombatPlanKind.Card, "card-meteor", Rationale: "cast-aoe")),
            (action, _, ready, _) =>
            {
                Assert.True(ready());
                clock += 40.0;
                return Task.FromResult(new RoutineReceipt(action.ProposalId, action.ActionId, clock, Accepted: true, InputReleased: true));
            },
            () => clock,
            () => baseUtc + (long)(clock * TimeSpan.TicksPerMillisecond),
            (_, _) => { clock += 10.0; return Task.CompletedTask; },
            Hub: hub);

        var job = W101CombatBattleOperation.Prepare(_target, enableCombatActions: true, runtime, new W101CombatBattleLimits(MaximumTurns: 2));
        var outcome = await scheduler.Submit(job.Request, job.Execute).Completion;
        Assert.Equal(OperationState.Completed, outcome.State);

        var borrow = hub.Borrow();
        Assert.Contains(DataTopic.Context, observedTopics);
        Assert.Contains(DataTopic.Actions, observedTopics);
        Assert.False(borrow.ContextDomain?.InCombat ?? true);
        Assert.Equal(W101CombatBattleOperation.Id, borrow.ActionsDomain?.LastReceiptAction);
        Assert.True(borrow.ActionsDomain?.LastReceiptAccepted);
    }

    [Fact]
    public async Task PetDanceProductionRuntimePublishesActionsAndSafeGovernanceToDataHub()
    {
        using var hub = new MaelstromDataHub();
        var window = new GameWindow(5678, 1234, DateTime.UtcNow.Ticks, "WizardGraphicalClient", "Wizard101");
        var options = new PetDanceVisitOptions("target-pid", new Size(1282, 760), "pet-hub-ctx", PetDanceArena.WizardCity, Enabled: true);
        double clock = 4000.0;
        var exitCue = new PetDanceMenuText(options.Geometry, Array.Empty<PetDanceMenuWord>());

        using var runtime = new PetDanceProductionRuntime(
            window,
            options,
            "profile.json",
            _tempDir,
            inputTag: 9999,
            levelVision: null,
            playVision: null,
            menuInput: null,
            monitor: null,
            controlPermission: null,
            audioComparisonPath: null,
            readFrame: () => Task.FromResult<CapturedWindowFrame?>(new CapturedWindowFrame(
                new Bitmap(options.Geometry.Width, options.Geometry.Height), TimeSpan.FromMilliseconds(clock - 10))),
            readOcr: (_, _) => Task.FromResult(exitCue),
            runSpecialist: (_, _, _, _, _, _, _, _, _, _, _) =>
            {
                clock += 25.0;
                return Task.FromResult(new PetDanceSpecialistResult("report.json", true, true, 10, true, "five-results-observed", 5, 0));
            },
            isTargetCurrent: _ => true,
            getClientSize: _ => new Size(1282, 760),
            clock: () => clock,
            hub: hub);

        var opReq = new OperationRequest("pet-req-1", "w101.pet.dance", "v1", 60, true, "target-pid", new Dictionary<string, string>());
        var ctx = new OperationContext(opReq, _tempDir, null);
        var playPlan = new PetDanceVisitPlan(PetDanceLifecycleAction.TeacherHandoff, true, "teacher-handoff", "play-1", new RectangleF(400, 550, 100, 40), PetDanceArena.WizardCity);

        var specialist = await runtime.PlayAsync(ctx, playPlan, CancellationToken.None);
        Assert.Equal("w101.pet-dance", hub.Borrow().ActionsDomain?.LastReceiptAction);
        Assert.Equal("Running", hub.Borrow().GovernanceDomain?.DispatchState);
        Assert.False(hub.Borrow().GovernanceDomain?.SnackFeedingAuthorized ?? true);

        var finish = await runtime.FinishAsync(ctx, idleAlreadyVerified: true, CancellationToken.None);
        Assert.True(finish.IdleVerified);
        Assert.Equal("Idle", hub.Borrow().GovernanceDomain?.DispatchState);
        Assert.False(hub.Borrow().GovernanceDomain?.SnackFeedingAuthorized ?? true);
        Assert.Equal("w101.pet-dance.finish", hub.Borrow().ActionsDomain?.LastReceiptAction);
        Assert.True(hub.Borrow().ActionsDomain?.LastReceiptAccepted);
    }

    [Fact]
    public async Task ObservationPumpAndRouterMinigameSyncUpdateDataHubWithFailClosedGuards()
    {
        using var hub = new MaelstromDataHub();
        var pump = new MaelstromDataHubObservationPump(hub);
        Assert.Equal(1L, pump.CurrentEpoch);

        // Stale telemetry is rejected cleanly.
        var stale = new W101TelemetryData(
            X: 10.0,
            Y: 20.0,
            Z: 0.0,
            ZoneId: "WC_Commons",
            CurrentHealth: 500,
            MaxHealth: 1000,
            TimestampUtc: DateTime.UtcNow.AddSeconds(-30));
        Assert.False(pump.IngestTelemetry(stale));

        // Fresh telemetry updates ContextDomain + ResourcesDomain.
        var fresh = new W101TelemetryData(
            X: 120.5,
            Y: -45.0,
            Z: 0.0,
            Yaw: 1.25,
            ZoneId: "WC_Commons",
            CurrentHealth: 750,
            MaxHealth: 1000,
            CurrentMana: 50,
            MaxMana: 100,
            CurrentEnergy: 42,
            MaxEnergy: 60,
            InCombat: true,
            TimestampUtc: DateTime.UtcNow);
        Assert.True(pump.IngestTelemetry(fresh));

        var afterTelem = hub.Borrow();
        Assert.Equal("WC_Commons", afterTelem.ContextDomain?.Zone);
        Assert.True(afterTelem.ContextDomain?.InCombat);
        Assert.Equal(0.75, afterTelem.ResourcesDomain?.HealthRatio);
        Assert.Equal(0.50, afterTelem.ResourcesDomain?.ManaRatio);
        Assert.Equal(42, afterTelem.ResourcesDomain?.EnergyCurrent);
        Assert.Equal(60, afterTelem.ResourcesDomain?.EnergyMax);

        // Fail-closed UI tree guards reject unconfirmed cleanup or un-restored hook.
        var target = new WizwalkerTarget(901, 42, 88, "WizardGraphicalClient", Path.Combine(_tempDir, "WizardGraphicalClient.exe"), new string('0', 64));
        var emptyStates = new Dictionary<string, bool?>();
        long ticks = DateTime.UtcNow.Ticks;

        Assert.False(pump.IngestUiTree(new W101UiTreeResult(
            1, "run-1", "ui", new string('0', 64), target, "observed", "ok",
            Loading: false, emptyStates, ticks, ticks, 5,
            CleanupConfirmed: false, HookRestored: true, 0, 1, 0, emptyStates)));
        Assert.False(pump.IngestUiTree(new W101UiTreeResult(
            1, "run-2", "ui", new string('0', 64), target, "observed", "ok",
            Loading: false, emptyStates, ticks, ticks, 5,
            CleanupConfirmed: true, HookRestored: false, 0, 1, 0, emptyStates)));

        // Loading -> settled increments TransitionEpoch monotonically and clears IsLoading.
        Assert.True(pump.IngestUiTree(new W101UiTreeResult(
            1, "run-3", "ui", new string('0', 64), target, "observed", "loading",
            Loading: true, emptyStates, ticks + 10, ticks + 10, 5,
            CleanupConfirmed: true, HookRestored: true, 1, 0, 0, emptyStates)));
        Assert.Equal(2L, pump.CurrentEpoch);
        Assert.True(hub.Borrow().ContextDomain?.Loading);

        using var zoneDoc = JsonDocument.Parse("""{"zoneName":"WC_Ravenwood"}""");
        var pose = new W101PoseCandidate(
            "layout-1", "observed", true, false,
            new W101PosePoint(10.0, 20.0, 0.0), 0.5, ticks + 20, 1, 16,
            ZoneCandidate: zoneDoc.RootElement.Clone());
        Assert.True(pump.IngestUiTree(new W101UiTreeResult(
            1, "run-4", "ui", new string('0', 64), target, "observed", "ok",
            Loading: false, emptyStates, ticks + 20, ticks + 20, 5,
            CleanupConfirmed: true, HookRestored: true, 0, 1, 0, emptyStates,
            PoseCandidate: pose)));
        Assert.Equal(3L, pump.CurrentEpoch);
        var settled = hub.Borrow();
        Assert.False(settled.ContextDomain?.Loading);
        Assert.Equal(3L, settled.ContextDomain?.TransitionEpoch);
        Assert.Equal("WC_Ravenwood", settled.ContextDomain?.Zone);

        // Capability router syncs data.poll-telemetry, chest.solve, and fishing.evaluate with DataHub.
        var router = new MaelstromCapabilityRouter(hub);
        Assert.Contains(router.Registry.List(), d => d.Name == "data.poll-telemetry");
        var pollResult = await router.DispatchAsync(new CapabilityRequest("data.poll-telemetry"));
        Assert.NotEqual("unknown-capability", pollResult.Reason);

        string chestReq = """
        {
          "puzzle_type": "ShockALock",
          "failures_so_far": 0,
          "max_failures": 2,
          "reward_dialog_open": false,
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
          },
          "basket_x": 0.5,
          "falling_items": []
        }
        """;
        var chestRes = await router.DispatchAsync(new CapabilityRequest("chest.solve", CombatTurnRequestJson: chestReq));
        Assert.True(chestRes.Executed);
        Assert.True(hub.Borrow().ContextDomain?.SilverChestOpen);
        Assert.Equal("chest.solve", hub.Borrow().ActionsDomain?.LastReceiptAction);

        string chestDismissReq = """
        {
          "puzzle_type": "ShockALock",
          "failures_so_far": 0,
          "max_failures": 2,
          "reward_dialog_open": true,
          "basket_x": 0.5,
          "falling_items": []
        }
        """;
        var chestDismissRes = await router.DispatchAsync(new CapabilityRequest("chest.solve", CombatTurnRequestJson: chestDismissReq));
        Assert.True(chestDismissRes.Executed);
        Assert.False(hub.Borrow().ContextDomain?.SilverChestOpen);

        string fishReq = """
        {
          "now_ms": 5000.0,
          "current_energy": 12,
          "lure_energy_cost": 3,
          "lure_slot_index": 0,
          "lure_armed": false,
          "waiting_for_bite": false,
          "reward_dialog_open": false
        }
        """;
        var fishRes = await router.DispatchAsync(new CapabilityRequest("fishing.evaluate", CombatTurnRequestJson: fishReq));
        Assert.True(fishRes.Executed);
        Assert.True(hub.Borrow().ContextDomain?.FishingPondActive);
        Assert.Equal("fishing.evaluate", hub.Borrow().ActionsDomain?.LastReceiptAction);

        string fishDismissReq = """
        {
          "now_ms": 5200.0,
          "current_energy": 9,
          "lure_energy_cost": 3,
          "lure_slot_index": 0,
          "lure_armed": false,
          "waiting_for_bite": false,
          "reward_dialog_open": true
        }
        """;
        var fishDismissRes = await router.DispatchAsync(new CapabilityRequest("fishing.evaluate", CombatTurnRequestJson: fishDismissReq));
        Assert.True(fishDismissRes.Executed);
        Assert.False(hub.Borrow().ContextDomain?.FishingPondActive);
    }

    [Fact]
    public async Task ObservationSubscriberFeedsDataHubPumpAndDeckApplyPublishesResourcesToDataHub()
    {
        using var hub = new MaelstromDataHub();
        var pump = new MaelstromDataHubObservationPump(hub);
        string streamDir = Path.Combine(_tempDir, "obs-stream");
        Directory.CreateDirectory(streamDir);
        string obsPath = Path.Combine(streamDir, "ui-observations.jsonl");
        long t0 = DateTime.UtcNow.Ticks;

        await File.WriteAllLinesAsync(obsPath, new[]
        {
            JsonSerializer.Serialize(new
            {
                Kind = "loading",
                ObservedUtcTicks = t0,
                Loading = true
            }),
            JsonSerializer.Serialize(new
            {
                Kind = "loading",
                ObservedUtcTicks = t0 + 100,
                Loading = false
            }),
            JsonSerializer.Serialize(new
            {
                Kind = "tree",
                ObservedUtcTicks = t0 + 200,
                StatesObservedUtcTicks = t0 + 200,
                States = new Dictionary<string, bool?> { ["nativeIdle"] = true },
                StableStates = new Dictionary<string, bool?> { ["nativeIdle"] = true, ["dialogue"] = false },
                PoseCandidate = new
                {
                    LayoutId = "layout-stream",
                    Status = "observed",
                    LiveQualified = true,
                    MovementAuthorized = false,
                    Position = new { X = 44.0, Y = -12.0, Z = 0.0 },
                    YawRadians = 0.25,
                    ObservedUtcTicks = t0 + 200,
                    ReadCalls = 1,
                    ReadBytes = 16,
                    ZoneCandidate = new { zoneName = "WC_WizardCity_Hub" }
                }
            })
        });

        var subscriber = new W101ObservationSubscriber(streamDir);
        int ingested = subscriber.PollInto(pump, "w101-stream-test");
        Assert.Equal(3, ingested);
        var streamBorrow = hub.Borrow();
        Assert.False(streamBorrow.ContextDomain?.Loading);
        Assert.Equal(3L, streamBorrow.TransitionEpoch);
        Assert.Equal("WC_WizardCity_Hub", streamBorrow.ContextDomain?.Zone);
        Assert.Equal(44.0, streamBorrow.LatestFacts!.Values["player.x"].GetDouble());

        // Verify W101DeckApplyOperation publishes verified ResourcesDomain + IntentDomain + ActionsDomain updates.
        string exe = Path.Combine(_tempDir, "WizardGraphicalClient.exe");
        await File.WriteAllTextAsync(exe, "inert test binary");
        var target = new WizwalkerTarget(905, 55, 111, "WizardGraphicalClient", exe, GameExperiments.Digest(exe));
        var plan = new W101DeckBuildPlanView(
            "BossFeintBurst",
            new[] { new CombatCardState("Fire Cat", "Fire", "Attack", 1, BaseDamage: 90) },
            Array.Empty<W101DeckDiffStep>(),
            "{}");
        bool spellbookOpen = true;
        var deckRuntime = new W101DeckApplyRuntime(
            IsCurrent: _ => true,
            Activity: () => 1u,
            Ready: (_, _) => true,
            ReadUi: (_, _) => Task.FromResult(new W101DeckUiSnapshot(
                "snap-deck", DateTime.UtcNow.Ticks, CleanupConfirmed: true,
                SpellbookOpen: spellbookOpen, ActiveArchmasterySchool: null, Cards: Array.Empty<W101DeckUiCardSlot>())),
            SendKeyPulse: (_, key, ready, _) =>
            {
                Assert.True(ready());
                if (key == "P") spellbookOpen = !spellbookOpen;
                return Task.FromResult(new RoutineReceipt("k-" + key, key, 100.0, Accepted: true, InputReleased: true));
            },
            ClickControl: (_, _, _, _) => Task.FromResult(new RoutineReceipt("c", "click", 100.0, Accepted: true, InputReleased: true)),
            Clock: () => 100.0,
            Delay: (_, _) => Task.CompletedTask,
            Hub: hub);

        await using var scheduler = new OperationScheduler(_tempDir, Path.Combine(_tempDir, "locks-deck"));
        var job = W101DeckApplyOperation.Prepare(target, enableActions: true, deckRuntime, plan);
        var outcome = await scheduler.Submit(job.Request, job.Execute).Completion;

        Assert.Equal(OperationState.Completed, outcome.State);
        var deckBorrow = hub.Borrow();
        Assert.Equal("BossFeintBurst", deckBorrow.ResourcesDomain?.ActiveDeckTag);
        Assert.Equal(1, deckBorrow.ResourcesDomain?.ActiveDeckCardCount);
        Assert.Equal("BossFeintBurst", deckBorrow.IntentDomain?.TargetDeckTag);
        Assert.Equal(W101DeckApplyOperation.Id, deckBorrow.ActionsDomain?.LastReceiptAction);
        Assert.True(deckBorrow.ActionsDomain?.LastReceiptAccepted);

        // Verify W101ModuleOperation publishes start/finish receipts to DataHub ActionsDomain.
        double modClock = 10_000.0;
        int modActions = 0;
        var modTarget = W101QuestConversationTests.Target;
        var modBundle = W101ModuleBindings.Bundle("menu");
        var modBinding = modBundle.Bind("pid-" + modTarget.ProcessId + "-start-" + modTarget.StartedUtcTicks, "qualified-test-layout", "test");
        var modRuntime = new W101ModuleRuntime(
            () => true,
            (_, pending, _) =>
            {
                modClock += 200.0;
                bool menu = modActions > 0;
                var states = new Dictionary<string, bool?>
                {
                    ["interactionPrompt"] = false,
                    ["dialogue"] = false,
                    ["menu"] = menu,
                    ["nativeIdle"] = false,
                };
                var reading = W101QuestConversationTests.Read(modClock, null) with
                {
                    Target = modTarget,
                    States = states,
                    StableStates = new(states),
                    Loading = false,
                };
                return Task.FromResult(new W101ModuleSample(
                    reading,
                    new(OutsideReady: !menu, InteractionVerified: false, GameMenuVerified: menu),
                    pending));
            },
            (_, proposal, ready, _) =>
            {
                Assert.True(ready());
                modActions++;
                modClock += 10.0;
                return Task.FromResult(new RoutineReceipt(proposal.ProposalId!, proposal.ActionId!, modClock, true, true));
            },
            () => modClock,
            () => W101QuestConversationTests.Stamp(modClock),
            Hub: hub);

        var modJob = W101ModuleOperation.Prepare("menu", modTarget, modBinding, true, modRuntime, 8);
        var modReceipt = await scheduler.Submit(modJob.Request, modJob.Execute).Completion;
        Assert.Equal(OperationState.Completed, modReceipt.State);
        Assert.Equal("w101.module.menu", hub.Borrow().ActionsDomain?.LastReceiptAction);
        Assert.True(hub.Borrow().ActionsDomain?.LastReceiptAccepted);

        // Verify data.poll-telemetry supports incremental stream directory polling, shared HomeForm ObservationPump, and rich OverlayHudForm text.
        var router = new MaelstromCapabilityRouter(hub);
        string routerStreamDir = Path.Combine(_tempDir, "router-obs-stream");
        Directory.CreateDirectory(routerStreamDir);
        string routerObsPath = Path.Combine(routerStreamDir, "ui-observations.jsonl");
        long tRouter = DateTime.UtcNow.Ticks;
        await File.WriteAllLinesAsync(routerObsPath, new[]
        {
            JsonSerializer.Serialize(new { Kind = "loading", ObservedUtcTicks = tRouter, Loading = false }),
            JsonSerializer.Serialize(new
            {
                Kind = "tree",
                ObservedUtcTicks = tRouter + 50,
                StatesObservedUtcTicks = tRouter + 50,
                PoseCandidate = new
                {
                    LayoutId = "layout-router",
                    Status = "observed",
                    LiveQualified = true,
                    MovementAuthorized = false,
                    ZoneCandidate = new { zoneName = "WC_Golem_Court" }
                }
            })
        });

        var missingStreamRes = await router.DispatchAsync(new CapabilityRequest("data.poll-telemetry", RouteInput: Path.Combine(_tempDir, "does-not-exist")));
        Assert.False(missingStreamRes.Executed);
        Assert.Equal("stream-directory-not-found", missingStreamRes.Reason);

        var streamPoll1 = await router.DispatchAsync(new CapabilityRequest("data.poll-telemetry", Label: "w101-router-stream", RouteInput: routerStreamDir));
        Assert.True(streamPoll1.Executed);
        Assert.Equal("ingested-stream-observations:2", streamPoll1.Reason);
        Assert.Equal("WC_Golem_Court", hub.Borrow().ContextDomain?.Zone);

        var streamPoll2 = await router.DispatchAsync(new CapabilityRequest("data.poll-telemetry", Label: "w101-router-stream", RouteInput: routerStreamDir));
        Assert.False(streamPoll2.Executed);
        Assert.Equal("no-new-stream-observations", streamPoll2.Reason);

        hub.PublishContext(c => c with { SilverChestOpen = true });
        using var hud = new OverlayHudForm();
        hud.BindToDataHub(hub);
        string hudText = string.Join(" | ", hud.Controls.OfType<Label>().Select(l => l.Text));
        Assert.Contains("WC_Golem_Court", hudText);
        Assert.Contains("Chest", hudText);
        Assert.Contains("BossFeintBurst", hudText);
        Assert.Contains("w101.module.menu", hudText);

        using var home = new MaelstromHomeForm();
        Assert.Same(home.ObservationPump, home.CapabilityRouter.ObservationPump);
        Assert.False(home.IsHudAutoPolling);
        Assert.True(home.ToggleDataHubHud(showForm: false));
        Assert.True(home.IsHudAutoPolling);
        Assert.False(home.ToggleDataHubHud(showForm: false));
        Assert.False(home.IsHudAutoPolling);

        // Verify C# -> Rust FFI DataHub pre-seeded packs carry expanded Polaris topology & ForbidAuras boss rules.
        hub.PublishGrounding(MakeGrounding("ARCANUM", 4));
        var polarisLeg1 = await router.DispatchAsync(new CapabilityRequest(
            "nav.plan-leg",
            CombatTurnRequestJson: JsonSerializer.Serialize(new
            {
                current_zone = "ARCANUM",
                current_x = 0.0,
                current_y = 0.0,
                current_z = 0.0,
                goal_zone = "POLARIS_FORLORN_TAYG",
                goal_target = "Baba Yaga",
                mana_ratio = 1.0,
                commons_teleport_ready = true,
            })));
        Assert.True(polarisLeg1.Executed);
        string polarisLeg1Json = Assert.IsType<string>(polarisLeg1.Payload);
        Assert.Contains("POLARIS_WALRUSKBERG", polarisLeg1Json);

        hub.PublishGrounding(MakeGrounding("POLARIS_RIVER_OF_FROZEN_TEARS", 5));
        var polarisLeg2 = await router.DispatchAsync(new CapabilityRequest(
            "nav.plan-leg",
            CombatTurnRequestJson: JsonSerializer.Serialize(new
            {
                current_zone = "POLARIS_RIVER_OF_FROZEN_TEARS",
                current_x = 0.0,
                current_y = 0.0,
                current_z = 0.0,
                goal_zone = "POLARIS_FORLORN_TAYG",
                goal_target = "Baba Yaga",
                mana_ratio = 1.0,
                commons_teleport_ready = true,
            })));
        Assert.True(polarisLeg2.Executed);
        string polarisLeg2Json = Assert.IsType<string>(polarisLeg2.Payload);
        Assert.Contains("POLARIS_FORLORN_TAYG", polarisLeg2Json);

        string porfiryReq = """
        {
          "use_default_w101_pack": true,
          "evaluator": {
            "player_school": "Fire",
            "gear_damage_multiplier": 0.40,
            "critical_chance": 0.20,
            "critical_damage_bonus": 0.50
          },
          "pips": {
            "regular_pips": 4,
            "power_pips": 3,
            "shadow_pips": 0,
            "school_pips": [0, 0, 0, 0, 0, 0, 0],
            "shadow_gauge": null
          },
          "hand": [
            {
              "slot_index": 0,
              "name": "Frenzy",
              "school": "Star",
              "pip_cost": 0,
              "shadow_pip_cost": 0,
              "school_pip_cost": 0,
              "card_type": "BladeSelf",
              "base_damage": 0.0,
              "buff_percentage": 0.40,
              "heal_amount": 0.0,
              "is_pet_will_cast": false,
              "spellement_tier": null
            },
            {
              "slot_index": 1,
              "name": "Fire Dragon",
              "school": "Fire",
              "pip_cost": 7,
              "shadow_pip_cost": 0,
              "school_pip_cost": 0,
              "card_type": "DamageAoE",
              "base_damage": 785.0,
              "buff_percentage": 0.0,
              "heal_amount": 0.0,
              "is_pet_will_cast": false,
              "spellement_tier": null
            }
          ],
          "player": {
            "pedestal_index": 4,
            "name": "Pyro",
            "school": "Fire",
            "current_health": 5500.0,
            "max_health": 6000.0,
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
              "name": "Assistant Warden Porfiry",
              "school": "Balance",
              "current_health": 12400.0,
              "max_health": 12400.0,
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
        var porfiryTurn = await router.DispatchAsync(new CapabilityRequest("combat.evaluate-turn", CombatTurnRequestJson: porfiryReq));
        Assert.True(porfiryTurn.Executed);
        string porfiryTurnJson = Assert.IsType<string>(porfiryTurn.Payload);
        Assert.Contains("Fire Dragon", porfiryTurnJson);
        Assert.DoesNotContain("Frenzy", porfiryTurnJson);

        // Verify Fire/Life Amber gathering & PathA spellement priorities via data.amber-spellement-plan + DeckApply FFI.
        var amberPlanRes = await router.DispatchAsync(new CapabilityRequest(
            "data.amber-spellement-plan",
            CombatTurnRequestJson: JsonSerializer.Serialize(new
            {
                profile = new
                {
                    level = 110,
                    school = "Fire",
                    crafting_rank = "Visionary",
                    has_tartarus_unlocked = true,
                    has_olympus_unlocked = true,
                    has_marleybone_unlocked = true,
                    has_red_barn_farm = true,
                },
                mode = "Farming",
                dual_fire_life = true,
            })));
        Assert.True(amberPlanRes.Executed);
        string amberPlanJson = Assert.IsType<string>(amberPlanRes.Payload);
        Assert.Contains("CronusTartarus", amberPlanJson);
        Assert.Contains("Ratatoskr", amberPlanJson);
        Assert.Contains("Meteor Strike", amberPlanJson);
        Assert.Contains("PathA", amberPlanJson);
        Assert.Equal("MobAoE", hub.Borrow().IntentDomain?.TargetDeckTag);

        var firePolarisDeck = W101DeckApplyOperation.SynthesizePlan("Fire", 110, "MobAoE");
        Assert.NotNull(firePolarisDeck);
        Assert.Contains(firePolarisDeck!.TargetCombatCards, c => c.Name == "Meteor Strike" && c.IsAoe);

        var lifeSupportDeck = W101DeckApplyOperation.SynthesizePlan("Life", 110, "HealSupport");
        Assert.NotNull(lifeSupportDeck);
        Assert.Contains(lifeSupportDeck!.TargetCombatCards, c => c.Name == "Forest Lord" && c.IsAoe);
        Assert.Contains(lifeSupportDeck.TargetCombatCards, c => c.Name == "Pigsie" && c.SpellType == "Heal");
    }

    [Fact]
    public async Task TutorialToEndgameFullArcReplayWalksStagesMilestonesDeckSwapsAndDistillation()
    {
        var trace = new W101ProgressionReplayTrace(
            SchemaVersion: 1,
            TraceId: "tutorial-to-endgame-full-arc-trace",
            WizardSchool: "Fire",
            InitialDeckTag: "MobAoE",
            Frames:
            [
                // Frame 0: Tutorial combat intro -> Tutorial stage
                new W101ProgressionReplayFrame(
                    "tut",
                    "GOLEM_TOWER",
                    0,
                    0,
                    0,
                    0,
                    0,
                    Loading: false,
                    MetaTags: ["tutorial:tut_combat_intro"],
                    Facts: new Dictionary<string, JsonElement>
                    {
                        ["wizard.level"] = JsonSerializer.SerializeToElement(1),
                        ["health"] = JsonSerializer.SerializeToElement(400.0),
                        ["health.max"] = JsonSerializer.SerializeToElement(400.0),
                        ["mana"] = JsonSerializer.SerializeToElement(50.0),
                        ["mana.max"] = JsonSerializer.SerializeToElement(50.0),
                    }),

                // Frame 1: Arc 1 Lv 26 Fire wizard -> DivertToMilestone TrainFeintLv26
                new W101ProgressionReplayFrame(
                    "arc1-feint",
                    "WIZARD_CITY_COMMONS",
                    0,
                    0,
                    0,
                    0,
                    1,
                    Loading: false,
                    MetaTags: [],
                    Facts: new Dictionary<string, JsonElement>
                    {
                        ["wizard.level"] = JsonSerializer.SerializeToElement(26),
                        ["health"] = JsonSerializer.SerializeToElement(1200.0),
                        ["health.max"] = JsonSerializer.SerializeToElement(1200.0),
                        ["mana"] = JsonSerializer.SerializeToElement(150.0),
                        ["mana.max"] = JsonSerializer.SerializeToElement(150.0),
                        ["nativeIdle"] = JsonSerializer.SerializeToElement(true),
                        ["quest.objective"] = JsonSerializer.SerializeToElement("Defeat Rattlebones in Unicorn Way"),
                        ["quest.area"] = JsonSerializer.SerializeToElement("UNICORN_WAY"),
                        ["quest.target"] = JsonSerializer.SerializeToElement("Rattlebones"),
                        ["quest.action"] = JsonSerializer.SerializeToElement("Defeat"),
                    }),

                // Frame 2: Arc 2 Celestia Trial of the Spheres Lv 55 outdoor arrival -> Arc2CelestiaToKhrysalis + anchor distillation
                new W101ProgressionReplayFrame(
                    "arc2-celestia",
                    "CELESTIA_TRIAL_OF_THE_SPHERES",
                    125.0,
                    240.0,
                    0,
                    0.5,
                    2,
                    Loading: false,
                    MetaTags: [],
                    Facts: new Dictionary<string, JsonElement>
                    {
                        ["wizard.level"] = JsonSerializer.SerializeToElement(55),
                        ["health"] = JsonSerializer.SerializeToElement(2600.0),
                        ["health.max"] = JsonSerializer.SerializeToElement(2600.0),
                        ["mana"] = JsonSerializer.SerializeToElement(280.0),
                        ["mana.max"] = JsonSerializer.SerializeToElement(280.0),
                        ["quest.objective"] = JsonSerializer.SerializeToElement("Talk to Edith in Celestia Trial of the Spheres"),
                        ["quest.area"] = JsonSerializer.SerializeToElement("CELESTIA_TRIAL_OF_THE_SPHERES"),
                        ["quest.target"] = JsonSerializer.SerializeToElement("Edith"),
                        ["quest.action"] = JsonSerializer.SerializeToElement("Talk"),
                    },
                    DistillArrivedQuestTarget: true),

                // Frame 3: Arc 3 Polaris Lv 110 -> Arc3PolarisToEmpyrea + TrainEpicLv110 milestone
                new W101ProgressionReplayFrame(
                    "arc3-polaris",
                    "POLARIS_WALRUSKBERG",
                    10.0,
                    20.0,
                    0,
                    0,
                    3,
                    Loading: false,
                    MetaTags: [],
                    Facts: new Dictionary<string, JsonElement>
                    {
                        ["wizard.level"] = JsonSerializer.SerializeToElement(110),
                        ["health"] = JsonSerializer.SerializeToElement(6200.0),
                        ["health.max"] = JsonSerializer.SerializeToElement(6200.0),
                        ["mana"] = JsonSerializer.SerializeToElement(450.0),
                        ["mana.max"] = JsonSerializer.SerializeToElement(450.0),
                        ["nativeIdle"] = JsonSerializer.SerializeToElement(true),
                        ["quest.objective"] = JsonSerializer.SerializeToElement("Defeat Icebrood Mob (1/3) in Walruskberg Harbor"),
                        ["quest.area"] = JsonSerializer.SerializeToElement("POLARIS_WALRUSKBERG_HARBOR"),
                        ["quest.target"] = JsonSerializer.SerializeToElement("Icebrood Mob"),
                        ["quest.action"] = JsonSerializer.SerializeToElement("Defeat"),
                    }),

                // Frame 4: Arc 4 Endgame Wallaru The Dreaming Lv 170 boss (Fire vs Fire Malus) -> SwapDungeonDeck SchoolPrism + Malus cheat distill
                new W101ProgressionReplayFrame(
                    "arc4-wallaru",
                    "DREAMING_NIGHTMARE",
                    0,
                    0,
                    0,
                    0,
                    4,
                    Loading: false,
                    MetaTags: ["dungeon"],
                    Facts: new Dictionary<string, JsonElement>
                    {
                        ["wizard.level"] = JsonSerializer.SerializeToElement(170),
                        ["health"] = JsonSerializer.SerializeToElement(11500.0),
                        ["health.max"] = JsonSerializer.SerializeToElement(11500.0),
                        ["mana"] = JsonSerializer.SerializeToElement(650.0),
                        ["mana.max"] = JsonSerializer.SerializeToElement(650.0),
                        ["dungeon.is_boss_room"] = JsonSerializer.SerializeToElement(true),
                        ["dungeon.boss_name"] = JsonSerializer.SerializeToElement("Malus"),
                        ["dungeon.boss_school"] = JsonSerializer.SerializeToElement("Fire"),
                        ["quest.objective"] = JsonSerializer.SerializeToElement("Talk to Freddy Kroaker in The Dreaming"),
                        ["quest.area"] = JsonSerializer.SerializeToElement("DREAMING_NIGHTMARE"),
                        ["quest.target"] = JsonSerializer.SerializeToElement("Freddy Kroaker"),
                        ["quest.action"] = JsonSerializer.SerializeToElement("Talk"),
                    },
                    DistillCombatAnomaly: new W101ObservedCombatAnomaly(
                        "Malus",
                        2,
                        "TrapEnemy",
                        "RemovedEnemyTraps",
                        "ForbidTraps")),
            ]);

        W101ProgressionReplayReport report = await W101ProgressionReplayRunner.ReplayAsync(trace);
        Assert.True(report.Succeeded);
        Assert.Equal(5, report.FrameCount);
        Assert.Equal("Tutorial", report.Steps[0].ProgressionStage);
        Assert.Equal("Arc1WizardCityToDragonspyre", report.Steps[1].ProgressionStage);
        Assert.Equal("TakeMilestoneDetour", report.Steps[1].ProgressionAction);
        Assert.Contains("TrainFeintLv26", report.Steps[1].Rationale);
        Assert.Equal("Arc2CelestiaToKhrysalis", report.Steps[2].ProgressionStage);
        Assert.Equal("Arc3PolarisToEmpyrea", report.Steps[3].ProgressionStage);
        Assert.Equal("TakeMilestoneDetour", report.Steps[3].ProgressionAction);
        Assert.Contains("TrainEpicLv110", report.Steps[3].Rationale);
        Assert.Equal("Arc4Endgame", report.Steps[4].ProgressionStage);
        Assert.Equal("SwapDungeonDeck", report.Steps[4].DungeonActionKind);
        Assert.Equal("SchoolPrism", report.FinalDeckTag);
        Assert.Contains("CELESTIA_TRIAL_OF_THE_SPHERES/Edith", report.DistilledTopologyAnchors);
        Assert.Contains("Malus:ForbidTraps", report.DistilledCombatEncounters);

        // Verify all-7-school real AoE deck synthesis through the C# W101DeckApplyOperation surface.
        var stormMobDeck = W101DeckApplyOperation.SynthesizePlan("Storm", 110, "MobAoE");
        Assert.NotNull(stormMobDeck);
        Assert.Contains(stormMobDeck!.TargetCombatCards, c => c.Name == "Storm Lord" && c.IsAoe);

        var deathBossDeck = W101DeckApplyOperation.SynthesizePlan("Death", 110, "BossFeint");
        Assert.NotNull(deathBossDeck);
        Assert.Contains(deathBossDeck!.TargetCombatCards, c => c.Name == "Scarecrow" && c.IsAoe);
    }

    [Fact]
    public async Task WholeGameAllDomainsEndToEndReplayCoversQuestCombatGardenFishChestPetAndFairgrounds()
    {
        var hub = new MaelstromDataHub();
        var router = new MaelstromCapabilityRouter(hub);

        // 1. Verify unified Whole-Game replay trace crossing Progression -> Garden Replant -> Fishing -> PicturePuzzle Chest -> Pet Maze -> PotionMotion -> GobblerDrop
        var trace = new W101ProgressionReplayTrace(
            SchemaVersion: 1,
            TraceId: "whole-game-all-domains-e2e",
            WizardSchool: "Fire",
            InitialDeckTag: "MobAoE",
            Frames:
            [
                new W101ProgressionReplayFrame(
                    "quest-step",
                    "POLARIS_WALRUSKBERG",
                    0,
                    0,
                    0,
                    0,
                    0,
                    Loading: false,
                    MetaTags: [],
                    Facts: new Dictionary<string, JsonElement>
                    {
                        ["wizard.level"] = JsonSerializer.SerializeToElement(110),
                        ["nativeIdle"] = JsonSerializer.SerializeToElement(true),
                    }),
                new W101ProgressionReplayFrame(
                    "garden-replant",
                    "HOME",
                    0,
                    0,
                    0,
                    0,
                    1,
                    Loading: false,
                    MetaTags: [],
                    Facts: new Dictionary<string, JsonElement>
                    {
                        ["energy"] = JsonSerializer.SerializeToElement(95),
                        ["energy.max"] = JsonSerializer.SerializeToElement(100),
                        ["nativeIdle"] = JsonSerializer.SerializeToElement(true),
                        ["garden.empty_plots"] = JsonSerializer.SerializeToElement(4),
                        ["garden.replant_seed"] = JsonSerializer.SerializeToElement("Couch Potatoes"),
                    },
                    StepKind: "side"),
                new W101ProgressionReplayFrame(
                    "fishing-splash",
                    "WIZARD_CITY_COMMONS",
                    0,
                    0,
                    0,
                    0,
                    2,
                    Loading: false,
                    MetaTags: [],
                    Facts: new Dictionary<string, JsonElement>(),
                    StepKind: "fishing",
                    StepPayloadJson: JsonSerializer.Serialize(new
                    {
                        now_ms = 1090.0,
                        current_energy = 80,
                        lure_armed = true,
                        waiting_for_bite = true,
                        splash_cue_timestamp_ms = 1000.0,
                    })),
                new W101ProgressionReplayFrame(
                    "silver-chest-picture",
                    "WIZARD_CITY_COMMONS",
                    0,
                    0,
                    0,
                    0,
                    3,
                    Loading: false,
                    MetaTags: [],
                    Facts: new Dictionary<string, JsonElement>(),
                    StepKind: "chest",
                    StepPayloadJson: JsonSerializer.Serialize(new
                    {
                        puzzle_type = "PicturePuzzle",
                        picture_puzzle = new
                        {
                            rows = 2,
                            cols = 2,
                            tiles = new[] { 1, 0, 2, 3 },
                        },
                    })),
                new W101ProgressionReplayFrame(
                    "pet-maze",
                    "PET_PAVILION",
                    0,
                    0,
                    0,
                    0,
                    4,
                    Loading: false,
                    MetaTags: [],
                    Facts: new Dictionary<string, JsonElement>(),
                    StepKind: "pet",
                    StepPayloadJson: JsonSerializer.Serialize(new
                    {
                        game = "MazeGame",
                        current_energy = 50,
                        maze_width = 5,
                        maze_height = 5,
                        maze_player = new[] { 1, 1 },
                        maze_ghosts = new[] { new[] { 0, 1 } },
                        maze_snacks = new[] { new[] { 3, 1 } },
                    })),
                new W101ProgressionReplayFrame(
                    "fairgrounds-potion",
                    "FAIREGROUNDS",
                    0,
                    0,
                    0,
                    0,
                    5,
                    Loading: false,
                    MetaTags: [],
                    Facts: new Dictionary<string, JsonElement>(),
                    StepKind: "minigame",
                    StepPayloadJson: JsonSerializer.Serialize(new
                    {
                        game = "PotionMotion",
                        grid_rows = 4,
                        grid_cols = 4,
                        grid_cells = new[] { 1, 1, 2, 1, 2, 3, 4, 2, 3, 4, 1, 3, 4, 2, 3, 4 },
                    })),
                new W101ProgressionReplayFrame(
                    "fairgrounds-diego",
                    "FAIREGROUNDS",
                    0,
                    0,
                    0,
                    0,
                    6,
                    Loading: false,
                    MetaTags: [],
                    Facts: new Dictionary<string, JsonElement>(),
                    StepKind: "minigame",
                    StepPayloadJson: JsonSerializer.Serialize(new
                    {
                        game = "DuelingDiego",
                        diego_hazard_dist = 0.15,
                        diego_hazard_is_low = true,
                    })),
            ]);

        W101ProgressionReplayReport report = await W101ProgressionReplayRunner.ReplayAsync(trace);
        Assert.True(report.Succeeded);
        Assert.Equal(7, report.FrameCount);
        Assert.Equal("TakeMilestoneDetour", report.Steps[0].ProgressionAction);
        Assert.Equal("ExecuteGardenReplant", report.Steps[1].ProgressionAction);
        Assert.Equal("StrikeBobber", report.Steps[2].ProgressionAction);
        Assert.Equal("SwapPictureTiles", report.Steps[3].ProgressionAction);
        Assert.Equal("MoveMazeDirection", report.Steps[4].ProgressionAction);
        Assert.Equal("SwapPotionTiles", report.Steps[5].ProgressionAction);
        Assert.Equal("ExecuteDiegoMove", report.Steps[6].ProgressionAction);

        // 2. Verify W101PetGameOperation bounded execution (Maze move -> Exit & Skip Snack) + W101SilverChestOperation (PicturePuzzle solve -> Reward dismiss)
        await using var scheduler = new OperationScheduler(_tempDir, Path.Combine(_tempDir, "locks-whole-game"));
        int petObs = 0;
        var petKeys = new List<string>();
        double petClock = 1000.0;
        var petRuntime = new W101PetGameRuntime(
            t => ReferenceEquals(t, _target),
            () => 1u,
            (_, _) => true,
            (_, _) => Task.FromResult((petObs++) switch
            {
                0 => new W101PetGameSnapshot(
                    "p0",
                    DateTime.UtcNow.Ticks,
                    CleanupConfirmed: true,
                    Game: "MazeGame",
                    CurrentEnergy: 40,
                    MazeWidth: 5,
                    MazeHeight: 5,
                    MazePlayer: [1, 1],
                    MazeGhosts: [[0, 1]],
                    MazeSnacks: [[3, 1]]),
                _ => new W101PetGameSnapshot(
                    "p1",
                    DateTime.UtcNow.Ticks,
                    CleanupConfirmed: true,
                    Game: "MazeGame",
                    CurrentEnergy: 34,
                    SnacksCollected: 70,
                    RewardDialogOpen: true,
                    SelectedSnackName: "Fancy Yogurt"),
            }),
            (_, key, ready, _) =>
            {
                Assert.True(ready());
                petKeys.Add(key);
                petClock += 15.0;
                return Task.FromResult(new RoutineReceipt("pet-key-" + key, key, petClock, Accepted: true, InputReleased: true));
            },
            (_, bounds, ready, _) =>
            {
                Assert.True(ready());
                petClock += 15.0;
                return Task.FromResult(new RoutineReceipt("pet-click", $"{bounds}", petClock, Accepted: true, InputReleased: true));
            },
            () => petClock,
            (_, _) => { petClock += 10.0; return Task.CompletedTask; },
            Router: router);

        var petJob = W101PetGameOperation.Prepare(
            _target,
            enableActions: true,
            petRuntime,
            new W101PetGameOptions(AuthorizeLiveSnackFeeding: false, MaxSteps: 6, PollMilliseconds: 1));
        var petOut = await scheduler.Submit(petJob.Request, petJob.Execute).Completion;
        Assert.Equal(OperationState.Completed, petOut.State);
        Assert.Contains("RIGHT", petKeys);
        Assert.Equal("pet-game-complete-snack-skipped", petOut.Message);

        int chestObs = 0;
        var chestClicks = new List<RectangleF>();
        double chestClock = 3000.0;
        var chestRuntime = new W101SilverChestRuntime(
            t => ReferenceEquals(t, _target),
            () => 1u,
            (_, _) => true,
            (_, _) => Task.FromResult((chestObs++) switch
            {
                0 => new W101SilverChestSnapshot(
                    "c0",
                    DateTime.UtcNow.Ticks,
                    CleanupConfirmed: true,
                    ChestUiOpen: true,
                    RewardDialogOpen: false,
                    PuzzleType: "PicturePuzzle",
                    ShockALockGridJson: JsonSerializer.SerializeToElement(new
                    {
                        rows = 2,
                        cols = 2,
                        tiles = new[] { 1, 0, 2, 3 },
                    })),
                1 => new W101SilverChestSnapshot(
                    "c1",
                    DateTime.UtcNow.Ticks,
                    CleanupConfirmed: true,
                    ChestUiOpen: true,
                    RewardDialogOpen: true,
                    PuzzleType: "PicturePuzzle"),
                _ => new W101SilverChestSnapshot(
                    "c2",
                    DateTime.UtcNow.Ticks,
                    CleanupConfirmed: true,
                    ChestUiOpen: false,
                    RewardDialogOpen: false,
                    PuzzleType: "PicturePuzzle"),
            }),
            (_, key, ready, _) =>
            {
                Assert.True(ready());
                chestClock += 15.0;
                return Task.FromResult(new RoutineReceipt("chest-k-" + key, key, chestClock, Accepted: true, InputReleased: true));
            },
            (_, rect, ready, _) =>
            {
                Assert.True(ready());
                chestClicks.Add(rect);
                chestClock += 15.0;
                return Task.FromResult(new RoutineReceipt("chest-c", $"{rect}", chestClock, Accepted: true, InputReleased: true));
            },
            () => chestClock,
            (_, _) => { chestClock += 10.0; return Task.CompletedTask; },
            Router: router);

        var chestJob = W101SilverChestOperation.Prepare(
            _target,
            enableActions: true,
            chestRuntime,
            new W101SilverChestLimits(MaxSteps: 6, PollMilliseconds: 1));
        var chestOut = await scheduler.Submit(chestJob.Request, chestJob.Execute).Completion;
        Assert.Equal(OperationState.Completed, chestOut.State);
        Assert.Equal(2, chestClicks.Count);
        Assert.Equal("silver-chest-solved-and-collected", chestOut.Message);
    }

    [Fact]
    public async Task HousingGardenCirclePlannerBuildsSingleLayer68UltraKingParsleyAnd66MarginSetups()
    {
        var hub = new MaelstromDataHub();
        var router = new MaelstromCapabilityRouter(hub);

        // 1. Modern Single-Layer Advanced-Movement 68-plot setup for Ultra King Parsley with center Garden Gnome anchor
        var res68 = await router.DispatchAsync(
            new CapabilityRequest(
                "housing.plan-garden-circle",
                CombatTurnRequestJson: JsonSerializer.Serialize(new
                {
                    preset = "CenterTarget68",
                    crop = "UltraKingParsley",
                    method = "SingleLayerAdvancedMovement",
                    center = new[] { 10.0, 20.0, 5.0 },
                    center_target_item = "Garden Gnome",
                })));
        Assert.True(res68.Executed);
        string json68 = Assert.IsType<string>(res68.Payload);
        using (var doc68 = JsonDocument.Parse(json68))
        {
            var root = doc68.RootElement;
            Assert.False(root.GetProperty("blocked_by_crown_guard").GetBoolean());
            Assert.Equal(68, root.GetProperty("target_plot_count").GetInt32());
            Assert.True(root.GetProperty("leaves_center_target_open").GetBoolean());
            Assert.Equal("Garden Gnome", root.GetProperty("center_target_item").GetString());
            Assert.Equal(5.0, root.GetProperty("single_layer_flat_z").GetDouble());
            Assert.True(root.GetProperty("effective_max_radius").GetDouble() < 25.0);

            foreach (var slot in root.GetProperty("slots").EnumerateArray())
            {
                double r = slot.GetProperty("radius_from_center").GetDouble();
                double z = slot.GetProperty("position")[2].GetDouble();
                Assert.True(r >= 3.0 && r < 25.0);
                Assert.Equal(5.0, z, precision: 5);
            }
        }

        // 2. Symmetric 66-plot Couch Potatoes margin setup + 3-bed 414/450 outdoor triangle cap + teleporter pad
        var res66 = await router.DispatchAsync(
            new CapabilityRequest(
                "housing.plan-garden-circle",
                CombatTurnRequestJson: JsonSerializer.Serialize(new
                {
                    preset = "Symmetric66",
                    crop = "CouchPotatoes",
                    method = "SingleLayerAdvancedMovement",
                    place_entry_teleporter = true,
                    planned_circle_count = 3,
                })));
        Assert.True(res66.Executed);
        string json66 = Assert.IsType<string>(res66.Payload);
        using (var doc66 = JsonDocument.Parse(json66))
        {
            var root = doc66.RootElement;
            Assert.Equal(66, root.GetProperty("target_plot_count").GetInt32());
            Assert.True(root.GetProperty("effective_max_radius").GetDouble() <= 23.0);
            Assert.Equal(132, root.GetProperty("replant_energy_tax").GetInt32());
            Assert.Equal(396, root.GetProperty("total_housing_spaces_used").GetInt32());
            Assert.True(root.GetProperty("fits_outdoor_item_cap").GetBoolean());
            Assert.True(root.GetProperty("prefers_plant_all").GetBoolean());
            Assert.True(root.GetProperty("prefers_48h_large_area_spells").GetBoolean());
            Assert.Equal(JsonValueKind.Array, root.GetProperty("triangle_shared_likes_center").ValueKind);
        }

        // 3. Verify Wilt-Revive fail-closed canary confidence (< 0.90) & >= 80% Elder cutoff over side.evaluate
        var wiltCutRes = await router.DispatchAsync(
            new CapabilityRequest(
                "side.evaluate",
                CombatTurnRequestJson: JsonSerializer.Serialize(new
                {
                    context = new
                    {
                        is_safe_from_mobs = true,
                        current_energy = 90,
                        max_energy = 100,
                        harvest_strategy = "WiltReviveInfiniteMature",
                        canary_progress_to_elder = 0.85,
                        canary_confidence = 0.96,
                        garden_plants = new[]
                        {
                            new
                            {
                                plant_id = 1,
                                name = "Ultra King Parsley",
                                stage = "Young",
                                position = new[] { 4.0, 0.0, 0.0 },
                                needs_bitmask = 1,
                                pest_rank = "None",
                                growth_progress = 0.85,
                            },
                        },
                    },
                })));
        Assert.True(wiltCutRes.Executed);
        Assert.Contains("DeferGardenVisit", Assert.IsType<string>(wiltCutRes.Payload));
    }

    [Fact]
    public async Task AcousticFishingListenerDetectsSplashViaRustGoertzelFfiAndStrikesWithin150MsSla()
    {
        using var hub = new MaelstromDataHub();
        var router = new MaelstromCapabilityRouter(hub);
        await using var scheduler = new OperationScheduler(_tempDir, Path.Combine(_tempDir, "locks-acoustic-fishing"));

        static float[] SynthesizeTone(double freqHz, double sampleRateHz, int count, double amplitude)
        {
            var buf = new float[count];
            for (int i = 0; i < count; i++)
                buf[i] = (float)(amplitude * Math.Sin(2.0 * Math.PI * freqHz * i / sampleRateHz));
            return buf;
        }

        const double sampleRate = 48_000.0;
        var humSamples = SynthesizeTone(440.0, sampleRate, 1024, 0.25);
        var splashSamples = SynthesizeTone(2200.0, sampleRate, 1024, 0.35);

        // 1. Verify fishing.detect-splash ignores 440 Hz background hum and detects 2200 Hz splash band.
        var humRes = await router.DispatchAsync(
            new CapabilityRequest(
                "fishing.detect-splash",
                CombatTurnRequestJson: JsonSerializer.Serialize(new
                {
                    sample_rate_hz = sampleRate,
                    now_ms = 1000.0,
                    samples = humSamples,
                })));
        Assert.True(humRes.Executed);
        using (var humDoc = JsonDocument.Parse(Assert.IsType<string>(humRes.Payload)))
            Assert.False(humDoc.RootElement.GetProperty("splash_detected").GetBoolean());

        var splashRes = await router.DispatchAsync(
            new CapabilityRequest(
                "fishing.detect-splash",
                CombatTurnRequestJson: JsonSerializer.Serialize(new
                {
                    sample_rate_hz = sampleRate,
                    now_ms = 2000.0,
                    samples = splashSamples,
                })));
        Assert.True(splashRes.Executed);
        using (var spDoc = JsonDocument.Parse(Assert.IsType<string>(splashRes.Payload)))
        {
            Assert.True(spDoc.RootElement.GetProperty("splash_detected").GetBoolean());
            Assert.Equal(2000.0, spDoc.RootElement.GetProperty("splash_cue_timestamp_ms").GetDouble());
            Assert.True(spDoc.RootElement.GetProperty("confidence").GetDouble() >= 0.8);
        }

        // 2. Drive W101AcousticSplashListener with IEEE float32 stereo bytes inside W101FishingOperation (no manual SplashCueTimestampMs!).
        double clock = 5000.0;
        using var listener = new W101AcousticSplashListener(createLoopback: null, clock: () => clock, debounceMs: 500.0);
        static byte[] ToStereoFloatBytes(float[] mono)
        {
            var bytes = new byte[mono.Length * 8];
            for (int i = 0; i < mono.Length; i++)
            {
                Buffer.BlockCopy(BitConverter.GetBytes(mono[i]), 0, bytes, i * 8, 4);
                Buffer.BlockCopy(BitConverter.GetBytes(mono[i]), 0, bytes, i * 8 + 4, 4);
            }
            return bytes;
        }

        var waveFmt = NAudio.Wave.WaveFormat.CreateIeeeFloatWaveFormat((int)sampleRate, 2);
        var humBytes = ToStereoFloatBytes(humSamples);
        var splashBytes = ToStereoFloatBytes(splashSamples);

        int phase = 0;
        var keysPressed = new List<string>();
        var fishingRuntime = new W101FishingRuntime(
            t => ReferenceEquals(t, _target),
            () => 1u,
            (_, _) => true,
            (_, _) =>
            {
                if (phase == 2)
                {
                    Assert.False(listener.FeedWaveBytes(humBytes, waveFmt, clock));
                    phase = 3;
                }
                else if (phase == 3)
                {
                    Assert.True(listener.FeedWaveBytes(splashBytes, waveFmt, clock - 60.0));
                }

                return Task.FromResult(phase switch
                {
                    0 => new W101FishingSnapshot("af-0", DateTime.UtcNow.Ticks, true, CurrentEnergy: 20, LureArmed: false, WaitingForBite: false),
                    1 => new W101FishingSnapshot("af-1", DateTime.UtcNow.Ticks, true, CurrentEnergy: 20, LureArmed: true, WaitingForBite: false),
                    2 or 3 => new W101FishingSnapshot("af-2", DateTime.UtcNow.Ticks, true, CurrentEnergy: 17, LureArmed: false, WaitingForBite: true),
                    _ => new W101FishingSnapshot("af-4", DateTime.UtcNow.Ticks, true, CurrentEnergy: 17, LureArmed: false, WaitingForBite: false, RewardDialogOpen: true),
                });
            },
            (_, key, ready, _) =>
            {
                Assert.True(ready());
                keysPressed.Add(key);
                if (key == "1") phase = 1;
                else if (key == "SPACE") phase = 4;
                else if (key == "X") phase = 5;
                clock += 15.0;
                return Task.FromResult(new RoutineReceipt("afk-" + key, key, clock, Accepted: true, InputReleased: true));
            },
            (_, _, ready, _) =>
            {
                Assert.True(ready());
                phase = 2;
                clock += 20.0;
                return Task.FromResult(new RoutineReceipt("af-cast", "fishing.cast", clock, Accepted: true, InputReleased: true));
            },
            () => clock,
            (_, _) => { clock += 10.0; return Task.CompletedTask; },
            Router: router,
            AcousticListener: listener);

        var job = W101FishingOperation.Prepare(
            _target,
            enableActions: true,
            fishingRuntime,
            new W101FishingOptions(MaxFishToCatch: 1, MaxSteps: 10, PollMilliseconds: 1));
        var outcome = await scheduler.Submit(job.Request, job.Execute).Completion;
        Assert.Equal(OperationState.Completed, outcome.State);
        Assert.Contains("1", keysPressed);
        Assert.Contains("SPACE", keysPressed);
        Assert.Contains("X", keysPressed);
        Assert.Contains("fishing-quota-completed:1-caught", outcome.Message);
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
