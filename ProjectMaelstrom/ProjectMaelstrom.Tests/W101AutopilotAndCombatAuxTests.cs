using System.Drawing;
using System.Text.Json;
using ProjectMaelstrom.Data;
using ProjectMaelstrom.Routing;
using ProjectMaelstrom.Utilities;

namespace ProjectMaelstrom.Tests;

public sealed class W101AutopilotAndCombatAuxTests : IDisposable
{
    private readonly string _tempDir = Path.Combine(Path.GetTempPath(), "maelstrom-autopilot-" + Guid.NewGuid().ToString("N"));
    private readonly WizwalkerTarget _target;

    public W101AutopilotAndCombatAuxTests()
    {
        Directory.CreateDirectory(_tempDir);
        string exe = Path.Combine(_tempDir, "WizardGraphicalClient.exe");
        File.WriteAllText(exe, "inert test binary");
        _target = new WizwalkerTarget(456, 88, 200, "WizardGraphicalClient", exe, GameExperiments.Digest(exe));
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
    public void CombatPlanningEvaluatesAuxPetWillCastTcDemandReshuffleAndSmartDiscardViaRustFfi()
    {
        var player = new CombatantState(
            Name: "Player",
            School: "Fire",
            CurrentHp: 220, // Low HP triggers EmergencyHeal TC demand when no heal is in hand
            MaxHp: 1000,
            NormalPips: 3,
            PowerPips: 1,
            ShadowPips: 0,
            IsBoss: false,
            IsClient: true,
            BattleSlot: 4,
            ActiveBlades: [],
            ActiveShields: [],
            ActiveTraps: [],
            ActiveWeaknesses: []);

        var enemies = new[]
        {
            new CombatantState(
                "Boss",
                "Ice",
                1500,
                1500,
                3,
                1,
                0,
                true,
                false,
                0,
                ActiveBlades: [],
                ActiveShields: [],
                ActiveTraps: [],
                ActiveWeaknesses: []),
        };

        // Hand is clogged with 7 unaffordable/low-value cards + 1 Feint (must protect Feint during smart discard!)
        var handCards = new[]
        {
            new W101CombatPlanningCard("card-0", new CombatCardState("Sun Serpent", "Fire", "Attack", PipCost: 10, BaseDamage: 1100, HandIndex: 0), W101CombatControlRole.Enemy),
            new W101CombatPlanningCard("card-1", new CombatCardState("Fire Dragon", "Fire", "Attack", PipCost: 7, BaseDamage: 700, IsAoe: true, HandIndex: 1), W101CombatControlRole.Enemy),
            new W101CombatPlanningCard("card-2", new CombatCardState("Feint", "Death", "Trap", PipCost: 1, HandIndex: 2, IsCastable: false, TrapPercent: 70), W101CombatControlRole.Enemy),
            new W101CombatPlanningCard("card-3", new CombatCardState("Fire Beetle", "Fire", "Attack", PipCost: 1, BaseDamage: 90, HandIndex: 3, IsCastable: false), W101CombatControlRole.Enemy),
            new W101CombatPlanningCard("card-4", new CombatCardState("Fire Trap", "Fire", "Trap", PipCost: 0, HandIndex: 4, IsCastable: false, TrapPercent: 25), W101CombatControlRole.Enemy),
            new W101CombatPlanningCard("card-5", new CombatCardState("Lava Lord", "Fire", "Attack", PipCost: 9, BaseDamage: 950, IsAoe: true, HandIndex: 5), W101CombatControlRole.Enemy),
            new W101CombatPlanningCard("card-6", new CombatCardState("Helephant", "Fire", "Attack", PipCost: 6, BaseDamage: 625, HandIndex: 6, IsCastable: false), W101CombatControlRole.Enemy),
        };

        var controls = new List<W101CombatControl>
        {
            new("self-1", "player-4", W101CombatControlRole.Self, new RectangleF(0.1f, 0.7f, 0.1f, 0.1f), true, true),
            new("enemy-0", "boss-0", W101CombatControlRole.Enemy, new RectangleF(0.1f, 0.1f, 0.1f, 0.1f), true, true),
            new("pass-1", "pass", W101CombatControlRole.Pass, new RectangleF(0.8f, 0.8f, 0.08f, 0.05f), true),
        };
        controls.AddRange(handCards.Select((c, i) =>
            new W101CombatControl($"ctrl-{i}", c.SubjectId, W101CombatControlRole.Card, new RectangleF(0.2f + i * 0.08f, 0.75f, 0.07f, 0.1f), Enabled: false)));

        var snapshot = new W101CombatSnapshot(
            Id: "snap-aux-1",
            Target: _target,
            EncounterId: "enc-1",
            Round: 3,
            GeometryId: "geom-1",
            ObservedUtcTicks: 5000,
            Phase: W101CombatPhase.Planning,
            Controls: [.. controls],
            CleanupConfirmed: true,
            PlayerSubjectId: "player-4");

        var facts = new W101CombatPlanningFacts(
            SnapshotId: "snap-aux-1",
            Player: new W101CombatPlanningParticipant("player-4", player),
            Enemies: [new W101CombatPlanningParticipant("boss-0", enemies[0])],
            Hand: handCards,
            RemainingDeck: []); // 0 cards left -> triggers Reshuffle readiness signal

        // 1. EvaluateAux returns Rust Sideboard TC demand, smart DiscardSelector slot, and Pet Will-Cast
        var aux = W101CombatPlanning.EvaluateAux(snapshot, facts, useStarterQuiver: true, includeStarterSpritePet: true);
        Assert.NotNull(aux);
        Assert.True(aux!.HasPetWillCast);
        Assert.Equal("Sprite", aux.PetWillCastSpellName);
        Assert.Equal("EmergencyHealNeeded", aux.TcDemandReason);
        Assert.NotNull(aux.RecommendedTcName);
        Assert.NotNull(aux.DiscardForTcSubjectId);
        // Smart DiscardSelector preserves Trap/Feint ("card-2") and picks a non-vital discard candidate
        Assert.NotEqual("card-2", aux.DiscardForTcSubjectId);

        // 1b. Deck exhaustion (RemainingDeck = []) + Reshuffle card in hand -> ReshuffleNeeded = true
        var reshuffleFacts = facts with
        {
            Hand = [new W101CombatPlanningCard("card-r", new CombatCardState("Reshuffle", "Balance", "Blade", PipCost: 4, BuffPercent: 0, HandIndex: 0), W101CombatControlRole.Self)],
        };
        var reshuffleAux = W101CombatPlanning.EvaluateAux(snapshot, reshuffleFacts, useStarterQuiver: true);
        Assert.NotNull(reshuffleAux);
        Assert.True(reshuffleAux!.ReshuffleNeeded);

        // 2. Plan() on the clogged unplayable hand consults Rust DiscardSelector rather than discarding Feint
        var plan = W101CombatPlanning.Plan(snapshot, facts, allowDiscard: true);
        Assert.NotNull(plan);
        Assert.Equal(W101CombatPlanKind.Discard, plan!.Kind);
        Assert.NotEqual("card-2", plan.ControlSubjectId);
    }

    [Fact]
    public async Task AutopilotOrchestratorRunsReagentPickupBossDeckSwapCombatAndDialogueThroughRouter()
    {
        using var hub = new MaelstromDataHub();
        var router = new MaelstromCapabilityRouter(hub);

        // Verify capability registration
        Assert.Contains("autopilot.evaluate-tick", router.Registry.List().Select(d => d.Name));

        var sentKeys = new List<string>();
        var swappedDecks = new List<string>();
        var combatRuns = 0;
        double clock = 10_000;

        // Simulated multi-tick world state:
        // Tick 0: Safe Rare reagent nearby -> HarvestSafeReagentOrChest (X)
        // Tick 1: Known boss Luska Charmbeak while MobAoE equipped -> SwapDeckProfile (BossFeint)
        // Tick 2: In combat with Pet Will-Cast + TC hints -> ExecuteCombatBattle
        // Tick 3: Post-battle NPC dialogue open -> AdvanceQuestDialogue (SPACE)
        // Tick 4: Idle cleanly -> IdleReady
        string BuildTickPayload(int tick) => tick switch
        {
            0 => JsonSerializer.Serialize(new
            {
                snapshot = new
                {
                    wizard_level = 60,
                    wizard_school = "Fire",
                    current_zone = "WATERWORKS",
                    quest_tracker_line = "Defeat Luska Charmbeak in Waterworks",
                    active_boss_name = "Luska Charmbeak",
                    active_deck_tag = "MobAoE",
                    is_safe_from_mobs = true,
                    nearby_collectible = new { name = "Deep Mushroom", distance = 18.0, nearest_hostile_distance = 50.0 },
                },
            }),
            1 => JsonSerializer.Serialize(new
            {
                snapshot = new
                {
                    wizard_level = 60,
                    wizard_school = "Fire",
                    current_zone = "WATERWORKS",
                    quest_tracker_line = "Defeat Luska Charmbeak in Waterworks",
                    active_boss_name = "Luska Charmbeak",
                    active_deck_tag = "MobAoE",
                    is_safe_from_mobs = true,
                },
            }),
            2 => JsonSerializer.Serialize(new
            {
                snapshot = new
                {
                    wizard_level = 60,
                    wizard_school = "Fire",
                    current_zone = "WATERWORKS",
                    in_combat = true,
                    health_ratio = 0.92,
                    mana_ratio = 0.84,
                    pet_will_cast_ready = true,
                    tc_draw_recommended = true,
                    active_deck_tag = "BossFeint",
                },
            }),
            3 => JsonSerializer.Serialize(new
            {
                snapshot = new
                {
                    wizard_level = 60,
                    wizard_school = "Fire",
                    current_zone = "WATERWORKS",
                    dialogue_open = true,
                },
            }),
            _ => JsonSerializer.Serialize(new
            {
                snapshot = new
                {
                    wizard_level = 60,
                    wizard_school = "Fire",
                    current_zone = "WATERWORKS",
                    is_safe_from_mobs = true,
                    has_feint_trained = true,
                    has_sky_iron_hasta = true,
                    highest_sun_enchant_bonus = 225,
                    gear_damage_bonus = 0.50,
                    current_energy = 10,
                    max_energy = 100,
                },
            }),
        };

        var runtime = new W101AutopilotRuntime(
            _ => true,
            () => 1u,
            (_, _) => true,
            () => hub.Borrow(),
            (_, key, _, _) => { sentKeys.Add(key); return Task.FromResult(new RoutineReceipt("k-" + key, key, clock += 15, true, true)); },
            (_, _, _, _) => Task.FromResult(new RoutineReceipt("c", "click", clock += 15, true, true)),
            (_, wp, _, _, _) => Task.FromResult(new W101WaypointStepResult(true, false, false, true, new("WATERWORKS", wp.X, wp.Y, wp.Z, 0, 1, false))),
            () => clock,
            (_, _) => Task.CompletedTask,
            Router: router,
            ExecuteCombatBattle: (_, wantPet, wantTc, _, _) =>
            {
                combatRuns++;
                Assert.True(wantPet);
                Assert.True(wantTc);
                return Task.FromResult(OperationOutcome.Completed("battle-victory"));
            },
            SwapDeckProfile: (_, tag, _, _) =>
            {
                swappedDecks.Add(tag);
                return Task.FromResult(true);
            },
            BuildTickRequestJson: BuildTickPayload);

        await using var scheduler = new OperationScheduler(_tempDir, Path.Combine(_tempDir, "locks-autopilot"));
        var job = W101AutopilotOperation.Prepare(_target, enableActions: true, runtime, new W101AutopilotOptions(MaxTicksPerRun: 8));
        var outcome = await scheduler.Submit(job.Request, job.Execute).Completion;

        Assert.Equal(OperationState.Completed, outcome.State);
        Assert.Equal("autopilot-idle-ready", outcome.Message);
        Assert.Contains("X", sentKeys); // Tick 0 reagent pickup
        Assert.Contains("BossFeint", swappedDecks); // Tick 1 Luska BossFeint swap
        Assert.Equal(1, combatRuns); // Tick 2 auto-battle execution
        Assert.Contains("SPACE", sentKeys); // Tick 3 post-battle dialogue turn-in
        Assert.Equal("BossFeint", hub.Borrow().IntentDomain?.TargetDeckTag);
    }

    [Fact]
    public async Task CombatPerceptionBridgeCorroboratesHandVisionPrunesSpentDeckAndDistillsBossCheats()
    {
        using var hub = new MaelstromDataHub();
        var router = new MaelstromCapabilityRouter(hub);

        // Build 64x48 BGRA frame: slot 0 bright/castable + gold trim (enchanted), slot 1 dark/unusable
        const int w = 64;
        const int h = 48;
        byte[] bgra = new byte[w * h * 4];
        for (int y = 0; y < h; y++)
        {
            for (int x = 0; x < 32; x++)
            {
                int idx = (y * w + x) * 4;
                bgra[idx + 0] = 0;
                bgra[idx + 1] = 210; // saturated warm yellow/gold border+fill
                bgra[idx + 2] = 245;
                bgra[idx + 3] = 255;
            }
        }

        var fullDeck = new[]
        {
            new CombatCardState("Meteor Strike", "Fire", "Attack", PipCost: 4, BaseDamage: 300, IsAoe: true),
            new CombatCardState("Fireblade", "Fire", "Blade", PipCost: 0, BuffPercent: 35),
            new CombatCardState("Phoenix", "Fire", "Attack", PipCost: 5, BaseDamage: 515),
        };

        var playerPre = new CombatantState(
            "Player",
            "Fire",
            1000,
            1000,
            3,
            1,
            IsClient: true,
            BattleSlot: 4,
            ActiveBlades: [new CombatModifier("Fireblade", "Fire", 35, "Blade")],
            ActiveShields: [],
            ActiveTraps: [],
            ActiveWeaknesses: []);
        var bossPre = new CombatantState(
            "Mysterious Cheat Boss",
            "Storm",
            1200,
            1200,
            3,
            0,
            IsBoss: true,
            BattleSlot: 0,
            ActiveBlades: [],
            ActiveShields: [],
            ActiveTraps: [],
            ActiveWeaknesses: []);

        var observedPre = new W101ObservedCombatFrame(
            SnapshotId: "perc-1",
            Target: _target,
            EncounterId: "enc-perc",
            Round: 2,
            GeometryId: "geom-1",
            ObservedUtcTicks: 8000,
            Phase: W101CombatPhase.Planning,
            PlayerSubjectId: "player-4",
            Player: playerPre,
            Enemies: [new W101CombatPlanningParticipant("boss-0", bossPre)],
            Hand:
            [
                new W101CombatPlanningCard("c0", new CombatCardState("Fireblade", "Fire", "Blade", PipCost: 0, BuffPercent: 35, HandIndex: 0), W101CombatControlRole.Self),
                new W101CombatPlanningCard("c1", new CombatCardState("Phoenix", "Fire", "Attack", PipCost: 5, BaseDamage: 515, HandIndex: 1), W101CombatControlRole.Enemy),
            ],
            Controls:
            [
                new("self-1", "player-4", W101CombatControlRole.Self, new RectangleF(0.05f, 0.7f, 0.1f, 0.1f), true, true),
                new("enemy-0", "boss-0", W101CombatControlRole.Enemy, new RectangleF(0.05f, 0.1f, 0.1f, 0.1f), true, true),
                new("ctrl-0", "c0", W101CombatControlRole.Card, new RectangleF(0.0f, 0.0f, 0.48f, 1.0f), true),
                new("ctrl-1", "c1", W101CombatControlRole.Card, new RectangleF(0.5f, 0.0f, 0.48f, 1.0f), true),
            ],
            FullDeck: fullDeck,
            SpentCardSubjects: ["Meteor Strike"],
            FrameBgra: bgra,
            FrameWidth: w,
            FrameHeight: h);

        var (snap, preFacts) = W101CombatPerceptionBridge.BuildSnapshotAndFacts(observedPre);
        Assert.Equal(2, preFacts.RemainingDeck!.Count); // Meteor Strike pruned from remaining deck
        Assert.DoesNotContain(preFacts.RemainingDeck, c => c.Name == "Meteor Strike");
        Assert.False(snap.Controls.First(c => c.SubjectId == "c1").Enabled); // Dark slot 1 disabled by BGRA hand vision

        // Simulate boss stripping our blade after we cast a non-Attack Fireblade -> DetectDistillableAnomalyJson
        var postFacts = preFacts with
        {
            Player = preFacts.Player with
            {
                Model = preFacts.Player.Model with { ActiveBlades = [] },
            },
        };
        var playedBladePlan = new W101CombatTurnPlan(snap.Id, W101CombatPlanKind.Card, "c0", "player-4");
        string? anomalyJson = W101CombatPerceptionBridge.DetectDistillableAnomalyJson(
            "Mysterious Cheat Boss",
            2,
            preFacts,
            postFacts,
            playedBladePlan);
        Assert.NotNull(anomalyJson);
        Assert.Contains("RemovedPlayerBlades", anomalyJson!);

        // Autopilot loop executes Inventory cleanup, Milestone detour, W101DeckApply deck synthesis,
        // Combat battle + anomaly distillation, and Navigation arrival + anchor distillation seamlessly!
        int invCalls = 0, msCalls = 0;
        double clock = 20_000;
        string BuildLoopTick(int tick) => tick switch
        {
            0 => JsonSerializer.Serialize(new { snapshot = new { wizard_level = 26, wizard_school = "Fire", backpack_used = 75, backpack_max = 80, is_safe_from_mobs = true } }),
            1 => JsonSerializer.Serialize(new { snapshot = new { wizard_level = 26, wizard_school = "Fire", has_feint_trained = false, is_safe_from_mobs = true } }),
            2 => JsonSerializer.Serialize(new { snapshot = new { wizard_level = 26, wizard_school = "Fire", has_feint_trained = true, active_boss_name = "Luska Charmbeak", active_deck_tag = "MobAoE", is_safe_from_mobs = true } }),
            3 => JsonSerializer.Serialize(new { snapshot = new { wizard_level = 26, wizard_school = "Fire", has_feint_trained = true, in_combat = true, health_ratio = 0.90, mana_ratio = 0.80 } }),
            4 => JsonSerializer.Serialize(new { snapshot = new { wizard_level = 26, wizard_school = "Fire", has_feint_trained = true, current_zone = "UNICORN_WAY", quest_tracker_line = "Talk to Lady Oriel in Unicorn Way", is_safe_from_mobs = true } }),
            _ => JsonSerializer.Serialize(new { snapshot = new { wizard_level = 26, wizard_school = "Fire", has_feint_trained = true, is_safe_from_mobs = true } }),
        };

        var loopRuntime = new W101AutopilotRuntime(
            _ => true,
            () => 1u,
            (_, _) => true,
            () => hub.Borrow(),
            (_, key, _, _) => Task.FromResult(new RoutineReceipt("k-" + key, key, clock += 10, true, true)),
            (_, _, _, _) => Task.FromResult(new RoutineReceipt("c", "click", clock += 10, true, true)),
            (_, wp, _, _, _) => Task.FromResult(new W101WaypointStepResult(true, false, false, true, new("UNICORN_WAY", wp.X, wp.Y, wp.Z, 0, 1, false))),
            () => clock,
            (_, _) => Task.CompletedTask,
            Router: router,
            ExecuteCombatBattle: (_, _, _, _, _) => Task.FromResult(OperationOutcome.Completed("victory")),
            BuildTickRequestJson: BuildLoopTick,
            ExecuteInventoryCleanup: (_, kind, _, _) => { invCalls++; return Task.FromResult(OperationOutcome.Completed("inv-" + kind)); },
            ExecuteMilestoneDetour: (_, ms, _, _) => { msCalls++; return Task.FromResult(OperationOutcome.Completed("ms-" + ms)); },
            ObserveCombatAnomalyJson: _ => anomalyJson,
            BuildArrivedAnchorJson: (_, targetName) => JsonSerializer.Serialize(new
            {
                zone = "UNICORN_WAY",
                target_name = targetName,
                x = 320.0,
                y = -110.0,
                z = 0.0,
                observed_prompt = $"Talk to {targetName}",
                is_sigil = false,
            }));

        await using var scheduler = new OperationScheduler(_tempDir, Path.Combine(_tempDir, "locks-e2e-distill"));
        var job = W101AutopilotOperation.Prepare(_target, enableActions: true, loopRuntime, new W101AutopilotOptions(MaxTicksPerRun: 10));
        var outcome = await scheduler.Submit(job.Request, job.Execute).Completion;

        Assert.Equal(OperationState.Completed, outcome.State);
        Assert.Equal("autopilot-idle-ready", outcome.Message);
        Assert.Equal(1, invCalls);
        Assert.Equal(1, msCalls);
        var finalBorrow = hub.Borrow();
        Assert.Equal("BossFeint", finalBorrow.IntentDomain?.TargetDeckTag);
        Assert.Contains("Mysterious Cheat Boss", finalBorrow.KnowledgeDomain?.DistilledEncounters ?? []);
        Assert.Contains("Lady Oriel", finalBorrow.KnowledgeDomain?.DistilledAnchors ?? []);
    }

    [Fact]
    public void AutopilotCarriesAReadingBrieflyThenTreatsItAsUnread()
    {
        using var hub = new MaelstromDataHub();
        var readAt = DateTime.UtcNow;
        hub.PublishFacts(new JobFacts("wizard101", "window-1", readAt, new()
        {
            ["health_ratio"] = JsonSerializer.SerializeToElement(0.8),
            ["mana_ratio"] = JsonSerializer.SerializeToElement(0.6),
        }, "test"));
        // A later frame with no gauges in it must not refresh the old reading.
        hub.PublishFacts(new JobFacts("wizard101", "window-1", readAt.AddSeconds(6), new()
        {
            ["area"] = JsonSerializer.SerializeToElement("Commons"),
        }, "test"));

        JsonElement At(double seconds)
        {
            using var doc = JsonDocument.Parse(W101AutopilotOperation.BuildSnapshotRequestFromBorrow(
                hub.Borrow(), readAt.AddSeconds(seconds).Ticks));
            return doc.RootElement.GetProperty("snapshot").Clone();
        }

        var recent = At(3);
        Assert.Equal(0.8, recent.GetProperty("health_ratio").GetDouble(), 3);
        Assert.Equal(0.6, recent.GetProperty("mana_ratio").GetDouble(), 3);
        var old = At(6);
        Assert.Equal(JsonValueKind.Null, old.GetProperty("health_ratio").ValueKind);
        Assert.Equal(JsonValueKind.Null, old.GetProperty("mana_ratio").ValueKind);
    }

    [Fact]
    public async Task AutopilotNeverDefaultsUnreadVitalsToFullAndHoldsCombatUntilBothGaugesAreRead()
    {
        using var hub = new MaelstromDataHub();
        var router = new MaelstromCapabilityRouter(hub);

        // 1. Fresh hub without observed vitals MUST serialize null (never 1.0) in BuildSnapshotRequestFromBorrow.
        string initialJson = W101AutopilotOperation.BuildSnapshotRequestFromBorrow(hub.Borrow());
        using (var doc = JsonDocument.Parse(initialJson))
        {
            var snap = doc.RootElement.GetProperty("snapshot");
            Assert.Equal(JsonValueKind.Null, snap.GetProperty("health_ratio").ValueKind);
            Assert.Equal(JsonValueKind.Null, snap.GetProperty("mana_ratio").ValueKind);
        }

        // 2. Partial reading (only health observed) still leaves mana_ratio null.
        hub.PublishResources(r => r with
        {
            ObservedVitals = new DataObservedVitalsSnapshot(HealthRatio: 0.91, ManaRatio: null),
        });
        string partialJson = W101AutopilotOperation.BuildSnapshotRequestFromBorrow(hub.Borrow());
        using (var doc = JsonDocument.Parse(partialJson))
        {
            var snap = doc.RootElement.GetProperty("snapshot");
            Assert.Equal(0.91, snap.GetProperty("health_ratio").GetDouble(), 3);
            Assert.Equal(JsonValueKind.Null, snap.GetProperty("mana_ratio").ValueKind);
        }

        // 3. Running W101AutopilotOperation with in_combat=true and unread vitals executes ZERO combat turns.
        int combatRuns = 0;
        double clock = 50_000;
        string BuildUnreadCombatTick(int tick) => tick switch
        {
            0 => JsonSerializer.Serialize(new
            {
                snapshot = new
                {
                    wizard_level = 60,
                    wizard_school = "Fire",
                    current_zone = "WATERWORKS",
                    in_combat = true,
                    health_ratio = 0.91,
                    // mana_ratio omitted -> unread!
                },
            }),
            _ => JsonSerializer.Serialize(new
            {
                snapshot = new
                {
                    wizard_level = 60,
                    wizard_school = "Fire",
                    current_zone = "COMMONS",
                    is_safe_from_mobs = true,
                    current_energy = 5,
                    max_energy = 100,
                },
            }),
        };

        var runtime = new W101AutopilotRuntime(
            _ => true,
            () => 1u,
            (_, _) => true,
            () => hub.Borrow(),
            (_, key, _, _) => Task.FromResult(new RoutineReceipt("k-" + key, key, clock += 10, true, true)),
            (_, _, _, _) => Task.FromResult(new RoutineReceipt("c", "click", clock += 10, true, true)),
            (_, wp, _, _, _) => Task.FromResult(new W101WaypointStepResult(true, false, false, true, new("COMMONS", wp.X, wp.Y, wp.Z, 0, 1, false))),
            () => clock,
            (_, _) => Task.CompletedTask,
            Router: router,
            ExecuteCombatBattle: (_, _, _, _, _) =>
            {
                combatRuns++;
                return Task.FromResult(OperationOutcome.Completed("unexpected-combat"));
            },
            BuildTickRequestJson: BuildUnreadCombatTick);

        await using var scheduler = new OperationScheduler(_tempDir, Path.Combine(_tempDir, "locks-unread-vitals"));
        var job = W101AutopilotOperation.Prepare(_target, enableActions: true, runtime, new W101AutopilotOptions(MaxTicksPerRun: 4));
        var outcome = await scheduler.Submit(job.Request, job.Execute).Completion;

        Assert.Equal(OperationState.Completed, outcome.State);
        Assert.Equal(0, combatRuns);
    }
}
