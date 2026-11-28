using System.Text.Json;
using ProjectMaelstrom.Data;
using ProjectMaelstrom.Routing;
using ProjectMaelstrom.Utilities;

namespace ProjectMaelstrom.Tests;

public sealed class W101FullDispatcherDungeonReplayTests : IDisposable
{
    private readonly string _tempDir = Path.Combine(Path.GetTempPath(), "maelstrom-disp-replay-" + Guid.NewGuid().ToString("N"));
    private readonly WizwalkerTarget _target;

    public W101FullDispatcherDungeonReplayTests()
    {
        Directory.CreateDirectory(_tempDir);
        string exe = Path.Combine(_tempDir, "WizardGraphicalClient.exe");
        File.WriteAllText(exe, "inert test binary");
        _target = new WizwalkerTarget(123, 77, 100, "WizardGraphicalClient", exe, GameExperiments.Digest(exe));
    }

    private static GroundingSnapshot MakeGrounding(string zone, long epoch, IReadOnlyList<string>? tags = null)
    {
        long now = DateTime.UtcNow.Ticks;
        return new GroundingSnapshot(
            SchemaVersion: 1,
            TransitionEpoch: epoch,
            Grounded: true,
            PendingPostTransition: false,
            Location: zone,
            Source: "test",
            MetaTags: tags ?? Array.Empty<string>(),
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
    public void CountedBattleRepeatsOnlyAfterFreshMatchingJournalEvidence()
    {
        long now = DateTime.UtcNow.Ticks;
        string target = W101QuestStep.TargetBinding(_target);
        const string first = "Defeat Lost Souls and Collect Ribbons in Haunted Tower (1 of 3)";
        DataBorrow Journal(string? objective, long stamp, string? targetId = null, long epoch = 2)
        {
            var values = new Dictionary<string, JsonElement>();
            if (objective != null) values["quest.objective"] = JsonSerializer.SerializeToElement(objective);
            var facts = new JobFacts("wizard101", targetId ?? target, new DateTime(stamp, DateTimeKind.Utc), values, "reviewed-w101-ui-tree");
            return new(1, 2, now, 2000, false, true, "Haunted Tower", ["dungeon"], null, facts, LatestFactsEpoch: epoch);
        }
        var session = new W101ProgressionSessionState();
        string? Check(DataBorrow borrow, string action = "EngageQuestMobs") =>
            W101ProgressionConductorOperation.CheckBattleCredit(session, borrow, target, action, now + 10);
        Assert.Null(Check(Journal(first, now - 1)));
        session.ObjectiveAtBattleEnd = session.LastTrackedObjective;
        session.BattleEndedUtcTicks = now;
        Assert.Equal("awaiting-post-battle-journal", Check(Journal(first, now)));
        Assert.Equal("awaiting-post-battle-journal", Check(Journal(null, now + 1)));
        Assert.Equal("awaiting-post-battle-journal", Check(Journal(first, now + 1, "another-client")));
        Assert.Equal("awaiting-post-battle-journal", Check(Journal(first, now + 1, epoch: 1)));
        Assert.Equal("awaiting-post-battle-journal", Check(Journal(first, now + 11)));
        Assert.Null(Check(Journal(first, now + 1)));
        var incomplete = Journal(first.Replace("1 of 3", "2/3"), now + 2);
        Assert.Null(Check(incomplete));
        using var request = JsonDocument.Parse(W101ProgressionConductorOperation.BuildProgressionRequestFromBorrow(incomplete, session));
        var tracked = request.RootElement.GetProperty("context").GetProperty("active_quest");
        Assert.Equal("DefeatAndCollect", tracked.GetProperty("archetype").GetString());
        Assert.Equal("Lost Souls", tracked.GetProperty("target_entity_or_landmark").GetString());
        Assert.Equal(2, tracked.GetProperty("current_count").GetInt32());
        Assert.Equal("tracked-count-changed-inconsistently", Check(Journal(first, now + 3)));
        Assert.Equal("awaiting-next-journal-objective", Check(Journal(first.Replace("1 of 3", "3 of 3"), now + 4), "IdleAwaitQuest"));
        Assert.Equal("awaiting-observed-defeat-count", Check(Journal(first.Replace(" (1 of 3)", ""), now + 5)));
        Assert.Null(Check(Journal("Talk To Penny in Haunted Tower", now + 6), "NavigateAndInteract"));
        Assert.Equal(W101QuestIntentAction.Talk, session.LastTrackedObjective!.Action);
        Assert.Null(Check(Journal("Defeat Nightshade in Haunted Tower", now + 7)));
        Assert.False(session.CurrentDungeonFloorCleared);
    }

    [Fact]
    public async Task StepDispatcherChainsTutorialDialogueMultiHopMilestoneDungeonWispsDeckSwapAndBossDistillation()
    {
        string packDir = Path.Combine(_tempDir, "pack-e2e");
        Directory.CreateDirectory(packDir);

        using var hub = new MaelstromDataHub();
        var router = new MaelstromCapabilityRouter(hub);
        var session = new W101ProgressionSessionState
        {
            WizardSchool = "Fire",
            ActiveDeckTag = "MobAoE",
            HasSkyIronHasta = true,
            TotalDungeonFloors = 2,
        };

        var sentKeys = new List<string>();
        var clickedRects = new List<RectangleF>();
        var moveModes = new List<string>();
        var pose = new W101NavigationPose("UNICORN_WAY", -150, 300, 0, 0, 10, Loading: false);
        double clock = 1000;

        int dialogueRemaining = 2;
        bool tutorialActive = true;
        bool wispCollected = false;
        bool sawMidTransitUncompletedFeint = false;

        void SyncWorldTruth(string zone, IReadOnlyList<string> tags, Dictionary<string, JsonElement> extraFacts)
        {
            bool safeIdle = !tags.Contains("dungeon", StringComparer.OrdinalIgnoreCase) &&
                            !tags.Contains("combat", StringComparer.OrdinalIgnoreCase);
            var baseFacts = new Dictionary<string, JsonElement>
            {
                ["wizard.level"] = JsonSerializer.SerializeToElement(28),
                ["gold.current"] = JsonSerializer.SerializeToElement(15_000),
                ["health"] = JsonSerializer.SerializeToElement(500.0),
                ["health.max"] = JsonSerializer.SerializeToElement(500.0),
                ["mana"] = JsonSerializer.SerializeToElement(100.0),
                ["mana.max"] = JsonSerializer.SerializeToElement(100.0),
                ["potions"] = JsonSerializer.SerializeToElement(2),
                ["inventory"] = JsonSerializer.SerializeToElement(12),
                ["inventory.capacity"] = JsonSerializer.SerializeToElement(80),
                ["nativeIdle"] = JsonSerializer.SerializeToElement(safeIdle),
                ["dialogue"] = JsonSerializer.SerializeToElement(dialogueRemaining > 0),
                ["teleport.commons_ready"] = JsonSerializer.SerializeToElement(true),
            };
            foreach (var kv in extraFacts)
                baseFacts[kv.Key] = kv.Value;

            hub.PublishGrounding(MakeGrounding(zone, pose.TransitionEpoch, tags));
            hub.PublishFacts(new JobFacts("wizard101", W101QuestStep.TargetBinding(_target), DateTime.UtcNow, baseFacts, "test"));
        }

        // Start in Tutorial + Dialogue + Level 28 without Feint trained
        SyncWorldTruth("UNICORN_WAY", ["tutorial:first-cast"], new()
        {
            ["quest.objective"] = JsonSerializer.SerializeToElement("Enter Mount Olympus in Aquila"),
            ["quest.area"] = JsonSerializer.SerializeToElement("AQUILA"),
            ["quest.target"] = JsonSerializer.SerializeToElement("Mount Olympus"),
            ["quest.action"] = JsonSerializer.SerializeToElement("Enter"),
        });

        // General Spellbook UI mock supporting both AddCard and RemoveCard across MobAoE / BossFeint / SchoolPrism
        bool spellbookOpen = false;
        string? archmastery = "Fire";
        var copyCounts = new Dictionary<string, int>(StringComparer.OrdinalIgnoreCase);
        var deckRectActions = new Dictionary<RectangleF, Action>();
        int deckSnapId = 0;

        var allCandidateSpellNames = new[] { "MobAoE", "BossFeint", "SchoolPrism" }
            .SelectMany(tag => W101DeckApplyOperation.SynthesizePlan("Fire", 28, tag, hasFeint: true)!.TargetCombatCards.Select(c => c.Name))
            .Distinct(StringComparer.OrdinalIgnoreCase)
            .ToArray();

        var deckRuntime = new W101DeckApplyRuntime(
            _ => true,
            () => 1u,
            (_, _) => true,
            (_, _) =>
            {
                deckRectActions.Clear();
                var slots = new List<W101DeckUiCardSlot>();
                for (int i = 0; i < allCandidateSpellNames.Length; i++)
                {
                    string captured = allCandidateSpellNames[i];
                    int curCopies = copyCounts.GetValueOrDefault(captured);
                    var addRect = new RectangleF(0.10f, 0.03f * (i + 1), 0.03f, 0.02f);
                    var remRect = new RectangleF(0.20f, 0.03f * (i + 1), 0.03f, 0.02f);
                    deckRectActions[addRect] = () => copyCounts[captured] = copyCounts.GetValueOrDefault(captured) + 1;
                    deckRectActions[remRect] = () => copyCounts[captured] = Math.Max(0, copyCounts.GetValueOrDefault(captured) - 1);
                    slots.Add(new W101DeckUiCardSlot(captured, curCopies, addRect, curCopies > 0 ? remRect : null));
                }
                var archBtn = new RectangleF(0.8f, 0.8f, 0.04f, 0.04f);
                deckRectActions[archBtn] = () => archmastery = "Fire";
                return Task.FromResult(new W101DeckUiSnapshot(
                    $"ds-{++deckSnapId}",
                    DateTime.UtcNow.Ticks + deckSnapId,
                    true,
                    spellbookOpen,
                    archmastery,
                    slots,
                    new Dictionary<string, RectangleF> { ["Fire"] = archBtn }));
            },
            (_, key, _, _) =>
            {
                if (key == "P") spellbookOpen = !spellbookOpen;
                return Task.FromResult(new RoutineReceipt("dk-" + key, key, clock += 10, true, true));
            },
            (_, rect, _, _) =>
            {
                if (deckRectActions.TryGetValue(rect, out var act)) act();
                return Task.FromResult(new RoutineReceipt("dk-click", "click", clock += 10, true, true));
            },
            () => clock,
            (_, _) => Task.CompletedTask);

        // Minimal 1-turn victorious CombatTurnRuntime for boss fight + cheat distillation
        var combatStates = new (W101CombatPhase Phase, int Round)[]
        {
            (W101CombatPhase.Planning, 1),
            (W101CombatPhase.Planning, 1),
            (W101CombatPhase.Planning, 1),
            (W101CombatPhase.Victory, 1),
        };
        int combatReads = 0;
        int observedDispatches = 0;
        var combatSent = new List<W101CombatDispatch>();
        long baseUtc = DateTime.UtcNow.Ticks;
        string? deckTagDuringBossFight = null;

        var combatRuntime = new W101CombatTurnRuntime(
            _ => true,
            () => 1u,
            (_, _) => true,
            (_, _, _, _) =>
            {
                int idx = combatReads++;
                clock += 100;
                var st = combatStates[Math.Min(idx, combatStates.Length - 1)];
                var snap = new W101CombatSnapshot(
                    "snap-apollo-" + idx,
                    _target,
                    "enc-apollo",
                    st.Round,
                    "1280x720.client",
                    baseUtc + (long)(clock * TimeSpan.TicksPerMillisecond),
                    st.Phase,
                    [
                        new("pass-" + idx, "pass", W101CombatControlRole.Pass, new(.5f, .8f, .1f, .1f), true),
                        new("card-" + idx, "meteor-r1", W101CombatControlRole.Card, new(.2f, .7f, .1f, .2f), true),
                        new("wiz-" + idx, "wizard-1", W101CombatControlRole.Self, new(.25f, .4f, .1f, .1f), true, Alive: true),
                    ],
                    CleanupConfirmed: true,
                    PlayerSubjectId: "wizard-1");

                if (observedDispatches < combatSent.Count)
                {
                    var last = combatSent[^1];
                    observedDispatches = combatSent.Count;
                    snap = snap with
                    {
                        ActionObserved = new(
                            1,
                            "wizard-1",
                            W101CombatActionOutcome.SpellCast,
                            last.Control.SubjectId,
                            null,
                            snap.ObservedUtcTicks),
                    };
                }
                return Task.FromResult(snap);
            },
            (snap, _) =>
            {
                deckTagDuringBossFight = session.ActiveDeckTag;
                return Task.FromResult<W101CombatTurnPlan?>(new(snap.Id, W101CombatPlanKind.Card, "meteor-r1"));
            },
            (action, _, gate, _) =>
            {
                Assert.True(gate());
                combatSent.Add(action);
                clock += 30;
                return Task.FromResult(new RoutineReceipt(action.ProposalId, action.ActionId, clock, true, true));
            },
            () => clock,
            () => baseUtc + (long)(clock * TimeSpan.TicksPerMillisecond),
            (delay, ct) =>
            {
                ct.ThrowIfCancellationRequested();
                clock += delay;
                return Task.CompletedTask;
            });

        var trainerBtn = new RectangleF(0.50f, 0.60f, 0.08f, 0.05f);
        var tutorialBtn = new RectangleF(0.50f, 0.75f, 0.08f, 0.05f);

        var bindings = new W101ProgressionStepBindings(
            Target: _target,
            IsCurrent: _ => true,
            Activity: () => 1u,
            Ready: (_, _) => true,
            BorrowTruth: () => hub.Borrow(),
            ReadPose: () => pose,
            SendKeyPulse: (_, key, _, _) =>
            {
                sentKeys.Add(key);
                clock += 20;
                if (key == "SPACE" && dialogueRemaining > 0)
                {
                    dialogueRemaining--;
                    SyncWorldTruth(pose.Zone, [], new()
                    {
                        ["quest.objective"] = JsonSerializer.SerializeToElement("Enter Mount Olympus in Aquila"),
                        ["quest.area"] = JsonSerializer.SerializeToElement("AQUILA"),
                        ["quest.target"] = JsonSerializer.SerializeToElement("Mount Olympus"),
                        ["quest.action"] = JsonSerializer.SerializeToElement("Enter"),
                    });
                }
                else if (key == "END")
                {
                    // Hop 1 of TrainFeintLv26: RecallToCommons lands in COMMONS (not yet SCHOOL_OF_DEATH!)
                    pose = new W101NavigationPose("COMMONS", 0, 0, 0, 0, pose.TransitionEpoch + 1, Loading: false);
                    SyncWorldTruth("COMMONS", [], new()
                    {
                        ["quest.objective"] = JsonSerializer.SerializeToElement("Enter Mount Olympus in Aquila"),
                        ["quest.area"] = JsonSerializer.SerializeToElement("AQUILA"),
                        ["quest.target"] = JsonSerializer.SerializeToElement("Mount Olympus"),
                        ["quest.action"] = JsonSerializer.SerializeToElement("Enter"),
                    });
                }
                else if (key == "X" && pose.Zone == "AQUILA" && !session.InDungeonInstance)
                {
                    // Sigil entered -> advance epoch into interior Mount Olympus dungeon with 60% HP and a red wisp!
                    pose = new W101NavigationPose("AQUILA_INTERIOR", 0, 0, 0, 0, pose.TransitionEpoch + 1, Loading: false);
                    SyncWorldTruth("AQUILA_INTERIOR", ["dungeon"], new()
                    {
                        ["health"] = JsonSerializer.SerializeToElement(300.0),
                        ["health.max"] = JsonSerializer.SerializeToElement(500.0),
                        ["dungeon.red_wisp"] = JsonSerializer.SerializeToElement(new[] { 40.0, 60.0, 0.0 }),
                        ["dungeon.is_boss_room"] = JsonSerializer.SerializeToElement(true),
                        ["dungeon.boss_name"] = JsonSerializer.SerializeToElement("Apollo"),
                        ["dungeon.boss_school"] = JsonSerializer.SerializeToElement("Fire"),
                        ["quest.objective"] = JsonSerializer.SerializeToElement("Defeat Apollo in Mount Olympus"),
                        ["quest.area"] = JsonSerializer.SerializeToElement("AQUILA_INTERIOR"),
                        ["quest.target"] = JsonSerializer.SerializeToElement("Apollo"),
                        ["quest.action"] = JsonSerializer.SerializeToElement("Defeat"),
                    });
                }
                return Task.FromResult(new RoutineReceipt("p-" + key, key, clock, true, true));
            },
            ClickControl: (_, rect, _, _) =>
            {
                clickedRects.Add(rect);
                clock += 20;
                if (rect == tutorialBtn && tutorialActive)
                {
                    tutorialActive = false;
                    SyncWorldTruth(pose.Zone, [], new()
                    {
                        ["quest.objective"] = JsonSerializer.SerializeToElement("Enter Mount Olympus in Aquila"),
                        ["quest.area"] = JsonSerializer.SerializeToElement("AQUILA"),
                        ["quest.target"] = JsonSerializer.SerializeToElement("Mount Olympus"),
                        ["quest.action"] = JsonSerializer.SerializeToElement("Enter"),
                    });
                }
                else if (rect == trainerBtn)
                {
                    // After training Feint in SCHOOL_OF_DEATH, advance wizard to AQUILA exterior for sigil entry!
                    pose = new W101NavigationPose("AQUILA", 200, 600, 35, 0, pose.TransitionEpoch + 1, Loading: false);
                    SyncWorldTruth("AQUILA", [], new()
                    {
                        ["quest.objective"] = JsonSerializer.SerializeToElement("Enter Mount Olympus in Aquila"),
                        ["quest.area"] = JsonSerializer.SerializeToElement("AQUILA"),
                        ["quest.target"] = JsonSerializer.SerializeToElement("Mount Olympus"),
                        ["quest.action"] = JsonSerializer.SerializeToElement("Enter"),
                    });
                }
                return Task.FromResult(new RoutineReceipt("click", "click", clock, true, true));
            },
            MoveTowardWaypoint: (_, wp, mode, _, _) =>
            {
                moveModes.Add(mode);
                clock += 30;
                pose = pose with { X = wp.X, Y = wp.Y, Z = wp.Z };
                if (pose.Zone == "AQUILA") pose = pose with { ActivePrompt = "Mount Olympus" };
                if (pose.Zone is "COMMONS" or "NIGHTSIDE" && !session.HasFeintTrained)
                {
                    // Walk each real topology hop (COMMONS -> NIGHTSIDE -> SCHOOL_OF_DEATH)
                    // and verify Feint was NOT prematurely marked trained during intermediate hops!
                    sawMidTransitUncompletedFeint = true;
                    string nextHopZone = pose.Zone == "COMMONS" ? "NIGHTSIDE" : "SCHOOL_OF_DEATH";
                    pose = new W101NavigationPose(nextHopZone, 0, 100, 0, 0, pose.TransitionEpoch + 1, Loading: false);
                    SyncWorldTruth(nextHopZone, [], new()
                    {
                        ["quest.objective"] = JsonSerializer.SerializeToElement("Enter Mount Olympus in Aquila"),
                        ["quest.area"] = JsonSerializer.SerializeToElement("AQUILA"),
                        ["quest.target"] = JsonSerializer.SerializeToElement("Mount Olympus"),
                        ["quest.action"] = JsonSerializer.SerializeToElement("Enter"),
                    });
                }
                else if (mode == "DungeonWispCollect" && !wispCollected)
                {
                    wispCollected = true;
                    // Wisp healed wizard to 100% -> next dungeon step swaps deck to SchoolPrism!
                    SyncWorldTruth("AQUILA_INTERIOR", ["dungeon"], new()
                    {
                        ["health"] = JsonSerializer.SerializeToElement(500.0),
                        ["health.max"] = JsonSerializer.SerializeToElement(500.0),
                        ["dungeon.is_boss_room"] = JsonSerializer.SerializeToElement(true),
                        ["dungeon.boss_name"] = JsonSerializer.SerializeToElement("Apollo"),
                        ["dungeon.boss_school"] = JsonSerializer.SerializeToElement("Fire"),
                        ["quest.objective"] = JsonSerializer.SerializeToElement("Defeat Apollo in Mount Olympus"),
                        ["quest.area"] = JsonSerializer.SerializeToElement("AQUILA_INTERIOR"),
                        ["quest.target"] = JsonSerializer.SerializeToElement("Apollo"),
                        ["quest.action"] = JsonSerializer.SerializeToElement("Defeat"),
                    });
                }
                else if (mode == "DungeonPullEncounter")
                {
                    // Pulled boss -> enter active combat!
                    SyncWorldTruth("AQUILA_INTERIOR", ["dungeon", "combat"], new()
                    {
                        ["combat.hand_visible"] = JsonSerializer.SerializeToElement(true),
                        ["quest.objective"] = JsonSerializer.SerializeToElement("Defeat Apollo in Mount Olympus"),
                        ["quest.area"] = JsonSerializer.SerializeToElement("AQUILA_INTERIOR"),
                        ["quest.target"] = JsonSerializer.SerializeToElement("Apollo"),
                        ["quest.action"] = JsonSerializer.SerializeToElement("Defeat"),
                    });
                }
                return Task.FromResult(new W101WaypointStepResult(true, false, false, true, pose));
            },
            Clock: () => clock,
            Delay: (_, _) => { clock += 10; return Task.CompletedTask; },
            CombatRuntime: combatRuntime,
            DeckRuntime: deckRuntime,
            ObservePostCombatAnomalies: (_, _) =>
            {
                // Quest cleared after defeating Apollo, and Apollo triggered an anti-blade cheat!
                SyncWorldTruth("AQUILA_INTERIOR", [], new());
                return Task.FromResult<IReadOnlyList<W101ObservedCombatAnomaly>>(
                [
                    new W101ObservedCombatAnomaly(
                        BossName: "Apollo",
                        ActiveRound: 1,
                        TriggerSpellType: "BladeSelf",
                        AnomalyPayload: "RemovedPlayerBlades",
                        SummaryTag: "ForbidBlades"),
                ]);
            },
            Router: router,
            PackAssetDirectory: packDir,
            TutorialConfirmBounds: tutorialBtn,
            TrainerLearnBounds: trainerBtn,
            ResolveSigilEntry: (zone, name) => (zone, name) == ("AQUILA", "Mount Olympus")
                ? ("AQUILA", "Mount Olympus", "AQUILA_INTERIOR") : null);

        var progRuntime = W101ProgressionStepDispatcher.CreateRuntime(bindings);
        await using var scheduler = new OperationScheduler(_tempDir, Path.Combine(_tempDir, "locks-full"));
        var job = W101ProgressionConductorOperation.Prepare(
            _target,
            enableActions: true,
            progRuntime,
            session,
            new W101ProgressionLimits(MaximumCycles: 20, TimeoutSeconds: 60));

        var outcome = await scheduler.Submit(job.Request, job.Execute).Completion;
        Assert.True(outcome.State == OperationState.Completed, $"Expected Completed, got {outcome.State}: {outcome.Message}");

        // Verify all stages executed in sequence:
        Assert.Contains(tutorialBtn, clickedRects); // 1. CompleteTutorialPrompt
        Assert.Contains("SPACE", sentKeys); // 2. AdvanceDialogue
        Assert.True(sawMidTransitUncompletedFeint); // 3a. Multi-hop transit did NOT prematurely complete TrainFeintLv26
        Assert.True(session.HasFeintTrained); // 3b. TrainFeintLv26 completed upon reaching SCHOOL_OF_DEATH + clicking trainerBtn
        Assert.Contains("DungeonWispCollect", moveModes); // 4. Collected dungeon red health wisp before boss!
        Assert.Equal("SchoolPrism", deckTagDuringBossFight); // 5a. Swapped BossFeint -> SchoolPrism before same-school Fire boss!
        Assert.Equal("MobAoE", session.ActiveDeckTag); // 5b. Restored MobAoE automatically once boss cleared in safe room!
        Assert.Contains("Apollo:ForbidBlades", session.DistilledCombatEncounters); // 6. Distilled boss cheat into combat_knowledge.json!
        Assert.True(session.BattleEndedUtcTicks > 0);
        Assert.False(session.CurrentDungeonFloorCleared);
        Assert.True(File.Exists(Path.Combine(packDir, "combat_knowledge.json")));
        Assert.Contains("Apollo", File.ReadAllText(Path.Combine(packDir, "combat_knowledge.json")));
    }

    [Fact]
    public async Task OfflineProgressionReplayRunnerReplaysMultiZoneDetourDungeonAndDistillationsDeterministically()
    {
        var trace = new W101ProgressionReplayTrace(
            SchemaVersion: 1,
            TraceId: "trace-unicorn-to-olympus-01",
            WizardSchool: "Storm",
            InitialDeckTag: "MobAoE",
            Frames:
            [
                // Frame 0: Questing in Firecat Alley with Quest Arrow -> distills Private Quinn
                new W101ProgressionReplayFrame(
                    "f0",
                    "FIRECAT_ALLEY",
                    210,
                    -420,
                    0,
                    0,
                    1,
                    Loading: false,
                    MetaTags: [],
                    Facts: new Dictionary<string, JsonElement>
                    {
                        ["wizard.level"] = JsonSerializer.SerializeToElement(20),
                        ["health"] = JsonSerializer.SerializeToElement(900.0),
                        ["health.max"] = JsonSerializer.SerializeToElement(900.0),
                        ["mana"] = JsonSerializer.SerializeToElement(120.0),
                        ["mana.max"] = JsonSerializer.SerializeToElement(120.0),
                        ["inventory"] = JsonSerializer.SerializeToElement(20),
                        ["inventory.capacity"] = JsonSerializer.SerializeToElement(80),
                        ["quest.guide_arrow_active"] = JsonSerializer.SerializeToElement(true),
                        ["quest.guide_arrow_heading"] = JsonSerializer.SerializeToElement(0.5),
                        ["quest.objective"] = JsonSerializer.SerializeToElement("Talk to Private Quinn in Firecat Alley"),
                        ["quest.area"] = JsonSerializer.SerializeToElement("FIRECAT_ALLEY"),
                        ["quest.target"] = JsonSerializer.SerializeToElement("Private Quinn"),
                        ["quest.action"] = JsonSerializer.SerializeToElement("Talk"),
                    },
                    DistillArrivedQuestTarget: true),

                // Frame 1: Safe sidewalk idle (`nativeIdle=true`) with backpack 79/80 in Firecat Alley -> DivertToInventoryCleanup places Mark + FastTravel!
                new W101ProgressionReplayFrame(
                    "f1",
                    "FIRECAT_ALLEY",
                    210,
                    -420,
                    0,
                    0,
                    1,
                    Loading: false,
                    MetaTags: [],
                    Facts: new Dictionary<string, JsonElement>
                    {
                        ["wizard.level"] = JsonSerializer.SerializeToElement(20),
                        ["health"] = JsonSerializer.SerializeToElement(900.0),
                        ["health.max"] = JsonSerializer.SerializeToElement(900.0),
                        ["mana"] = JsonSerializer.SerializeToElement(120.0),
                        ["mana.max"] = JsonSerializer.SerializeToElement(120.0),
                        ["inventory"] = JsonSerializer.SerializeToElement(79),
                        ["inventory.capacity"] = JsonSerializer.SerializeToElement(80),
                        ["nativeIdle"] = JsonSerializer.SerializeToElement(true),
                        ["teleport.commons_ready"] = JsonSerializer.SerializeToElement(true),
                    }),

                // Frame 2: Inside boss room of dungeon (Storm wizard vs. Storm Zeus) -> SwapDungeonDeck to SchoolPrism + distill cheat!
                new W101ProgressionReplayFrame(
                    "f2",
                    "MOUNT_OLYMPUS_BOSS",
                    0,
                    0,
                    0,
                    0,
                    3,
                    Loading: false,
                    MetaTags: ["dungeon"],
                    Facts: new Dictionary<string, JsonElement>
                    {
                        ["wizard.level"] = JsonSerializer.SerializeToElement(32),
                        ["health"] = JsonSerializer.SerializeToElement(900.0),
                        ["health.max"] = JsonSerializer.SerializeToElement(900.0),
                        ["mana"] = JsonSerializer.SerializeToElement(120.0),
                        ["mana.max"] = JsonSerializer.SerializeToElement(120.0),
                        ["inventory"] = JsonSerializer.SerializeToElement(15),
                        ["inventory.capacity"] = JsonSerializer.SerializeToElement(80),
                        ["dungeon.is_boss_room"] = JsonSerializer.SerializeToElement(true),
                        ["dungeon.boss_name"] = JsonSerializer.SerializeToElement("Zeus Sky Father"),
                        ["dungeon.boss_school"] = JsonSerializer.SerializeToElement("Storm"),
                        ["quest.objective"] = JsonSerializer.SerializeToElement("Talk to Zeus Altar in Mount Olympus"),
                        ["quest.area"] = JsonSerializer.SerializeToElement("MOUNT_OLYMPUS_BOSS"),
                        ["quest.target"] = JsonSerializer.SerializeToElement("Zeus Altar"),
                        ["quest.action"] = JsonSerializer.SerializeToElement("Talk"),
                    },
                    DistillCombatAnomaly: new W101ObservedCombatAnomaly(
                        "Zeus Sky Father",
                        3,
                        "TrapEnemy",
                        "RemovedEnemyTraps",
                        "ForbidTraps")),
            ]);

        string tracePath = Path.Combine(_tempDir, "replay-trace.json");
        string reportPath = Path.Combine(_tempDir, "replay-report.json");
        await File.WriteAllTextAsync(
            tracePath,
            JsonSerializer.Serialize(trace, new JsonSerializerOptions(JsonSerializerDefaults.Web) { WriteIndented = true }));

        var fileReport = await W101ProgressionReplayRunner.ReplayFilesAsync(tracePath, reportPath);
        Assert.True(fileReport.Succeeded);
        Assert.True(File.Exists(reportPath));
        Assert.Equal(3, fileReport.Steps.Count);
        Assert.Equal("ApproachInZoneTarget", fileReport.Steps[0].PlannedNavigationLegKind);
        Assert.Equal("ExecuteFastTravel", fileReport.Steps[1].PlannedNavigationLegKind);
        Assert.NotNull(fileReport.Steps[1].ActiveBookmark);
        Assert.Equal("SwapDungeonDeck", fileReport.Steps[2].DungeonActionKind);
        Assert.Equal("SchoolPrism", fileReport.FinalDeckTag);
        Assert.Contains("FIRECAT_ALLEY/Private Quinn", fileReport.DistilledTopologyAnchors);
        Assert.Contains("Zeus Sky Father:ForbidTraps", fileReport.DistilledCombatEncounters);

        // Also verify capability router endpoint "progression.replay" produces identical results
        using var hub = new MaelstromDataHub();
        var router = new MaelstromCapabilityRouter(hub);
        var routed = await router.DispatchAsync(new CapabilityRequest(
            "progression.replay",
            CombatTurnRequestJson: await File.ReadAllTextAsync(tracePath)));
        Assert.True(routed.Executed);
        var routedReport = Assert.IsType<W101ProgressionReplayReport>(routed.Payload);
        Assert.Equal(fileReport.FinalDeckTag, routedReport.FinalDeckTag);
        Assert.Equal(fileReport.DistilledCombatEncounters, routedReport.DistilledCombatEncounters);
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
