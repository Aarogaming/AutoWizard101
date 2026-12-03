using System.Text.Json;
using ProjectMaelstrom.Data;
using ProjectMaelstrom.Routing;
using ProjectMaelstrom.Utilities;

namespace ProjectMaelstrom.Tests;

public sealed class W101E2EProgressionDeckInventoryCombatTests : IDisposable
{
    private readonly string _tempDir = Path.Combine(Path.GetTempPath(), "maelstrom-e2e-" + Guid.NewGuid().ToString("N"));
    private readonly WizwalkerTarget _target;

    public W101E2EProgressionDeckInventoryCombatTests()
    {
        Directory.CreateDirectory(_tempDir);
        string exe = Path.Combine(_tempDir, "WizardGraphicalClient.exe");
        File.WriteAllText(exe, "inert test binary");
        _target = new WizwalkerTarget(123, 77, 100, "WizardGraphicalClient", exe, GameExperiments.Digest(exe));
    }

    [Fact]
    public async Task ProgressionConductorProjectsDataBorrowAndChainsPotionDeckSwapAndQuestExecution()
    {
        using var wiredHub = new MaelstromDataHub();
        var wiredRouter = new MaelstromCapabilityRouter(wiredHub);

        int phase = 0;
        void PublishFacts(double health, double maxHealth, int potions, string objective)
        {
            var dict = new Dictionary<string, JsonElement>
            {
                ["wizard.level"] = JsonSerializer.SerializeToElement(32),
                ["gold.current"] = JsonSerializer.SerializeToElement(12_000),
                ["health"] = JsonSerializer.SerializeToElement(health),
                ["health.max"] = JsonSerializer.SerializeToElement(maxHealth),
                ["mana"] = JsonSerializer.SerializeToElement(150.0),
                ["mana.max"] = JsonSerializer.SerializeToElement(150.0),
                ["potions"] = JsonSerializer.SerializeToElement(potions),
                ["inventory"] = JsonSerializer.SerializeToElement(15),
                ["inventory.capacity"] = JsonSerializer.SerializeToElement(80),
                ["nativeIdle"] = JsonSerializer.SerializeToElement(true),
                ["dialogue"] = JsonSerializer.SerializeToElement(false),
                ["quest.objective"] = JsonSerializer.SerializeToElement(objective),
                ["quest.area"] = JsonSerializer.SerializeToElement("Mount Olympus"),
                ["quest.target"] = JsonSerializer.SerializeToElement("Zeus Sky Father"),
                ["quest.action"] = JsonSerializer.SerializeToElement("Defeat"),
            };
            wiredHub.PublishFacts(new JobFacts("wizard101", W101QuestStep.TargetBinding(_target), DateTime.UtcNow, dict, "test-observer"));
        }

        // Initial state: depressed HP (200/1000 = 20%) with a potion available -> ConsumePotion first!
        PublishFacts(200, 1000, 2, "Defeat Zeus Sky Father in Mount Olympus (0 of 1)");

        // Verify zero-JSON router auto-projection works directly from DataBorrow
        var directAutoEval = await wiredRouter.DispatchAsync(new CapabilityRequest("progression.evaluate"));
        Assert.True(directAutoEval.Executed);
        Assert.Contains("ConsumePotion", Assert.IsType<string>(directAutoEval.Payload));

        var session = new W101ProgressionSessionState
        {
            WizardSchool = "Storm",
            ActiveDeckTag = "MobAoE",
            HasFeintTrained = true,
            HasSkyIronHasta = true,
        };

        var executedActions = new List<string>();
        double clock = 1000;
        var runtime = new W101ProgressionRuntime(
            _ => true,
            () => 1u,
            (_, _) => true,
            () => wiredHub.Borrow(),
            (_, decision, _, _) =>
            {
                executedActions.Add(decision.ActionKind);
                clock += 50;
                phase++;
                if (phase == 1)
                {
                    // Potion consumed -> HP restored to 1000/1000, single boss objective (0 of 1) -> SwapDeckProfile or EngageQuestMobs
                    PublishFacts(1000, 1000, 1, "Defeat Zeus Sky Father in Mount Olympus (0 of 1)");
                }
                else
                {
                    // Quest cleared -> no active quest -> IdleAwaitQuest terminates cleanly
                    var idleDict = new Dictionary<string, JsonElement>
                    {
                        ["wizard.level"] = JsonSerializer.SerializeToElement(32),
                        ["health"] = JsonSerializer.SerializeToElement(1000.0),
                        ["health.max"] = JsonSerializer.SerializeToElement(1000.0),
                        ["mana"] = JsonSerializer.SerializeToElement(150.0),
                        ["mana.max"] = JsonSerializer.SerializeToElement(150.0),
                        ["nativeIdle"] = JsonSerializer.SerializeToElement(true),
                    };
                    wiredHub.PublishFacts(new JobFacts("wizard101", W101QuestStep.TargetBinding(_target), DateTime.UtcNow, idleDict, "test-observer"));
                }
                return Task.FromResult(OperationOutcome.Completed($"done:{decision.ActionKind}"));
            },
            () => clock,
            (_, _) => { clock += 25; return Task.CompletedTask; },
            Router: wiredRouter);

        await using var scheduler = new OperationScheduler(_tempDir, Path.Combine(_tempDir, "locks-prog"));
        var job = W101ProgressionConductorOperation.Prepare(
            _target,
            enableActions: true,
            runtime,
            session,
            new W101ProgressionLimits(MaximumCycles: 6, TimeoutSeconds: 30));

        var receipt = await scheduler.Submit(job.Request, job.Execute).Completion;
        Assert.Equal(OperationState.Completed, receipt.State);
        Assert.Equal("ConsumePotion", executedActions[0]);
        Assert.True(executedActions.Count >= 2);
    }

    [Fact]
    public async Task DeckApplySynthesizesRemovalFirstDiffVerifiesClicksAndPopulatesSessionDeck()
    {
        var currentEquipped = new (string SpellName, int Copies)[]
        {
            ("Obsolete Wand Hit", 2),
        };

        var plan = W101DeckApplyOperation.SynthesizePlan(
            wizardSchool: "Fire",
            wizardLevel: 35,
            targetTag: "MobAoE",
            currentEquipped: currentEquipped,
            hasFeint: true);

        Assert.NotNull(plan);
        Assert.NotEmpty(plan!.TargetCombatCards);
        Assert.Equal("RemoveCard", plan.DiffSteps[0].Kind);
        Assert.Equal("Obsolete Wand Hit", plan.DiffSteps[0].SpellOrSchool);

        // Simulate live Spellbook state machine verifying every single click delta
        bool spellbookOpen = false;
        string? archmastery = "Fire";
        var copyCounts = plan.TargetCombatCards
            .GroupBy(c => c.Name, StringComparer.OrdinalIgnoreCase)
            .Select(g => g.Key)
            .Append("Obsolete Wand Hit")
            .Distinct(StringComparer.OrdinalIgnoreCase)
            .ToDictionary(name => name, name => name == "Obsolete Wand Hit" ? 2 : 0, StringComparer.OrdinalIgnoreCase);

        var rectToAction = new Dictionary<RectangleF, Action>();
        double clock = 500;
        int snapSeq = 0;

        W101DeckUiSnapshot BuildSnapshot()
        {
            rectToAction.Clear();
            var slots = new List<W101DeckUiCardSlot>();
            int idx = 0;
            foreach (var kv in copyCounts)
            {
                idx++;
                var addRect = new RectangleF(0.10f, 0.05f * idx, 0.05f, 0.04f);
                var remRect = new RectangleF(0.50f, 0.05f * idx, 0.05f, 0.04f);
                string spell = kv.Key;
                rectToAction[addRect] = () => copyCounts[spell]++;
                rectToAction[remRect] = () => copyCounts[spell] = Math.Max(0, copyCounts[spell] - 1);
                slots.Add(new W101DeckUiCardSlot(spell, kv.Value, addRect, remRect));
            }
            var pipBtn = new RectangleF(0.80f, 0.20f, 0.04f, 0.04f);
            rectToAction[pipBtn] = () => archmastery = "Fire";
            return new W101DeckUiSnapshot(
                $"deck-ui-{++snapSeq}",
                DateTime.UtcNow.Ticks,
                CleanupConfirmed: true,
                SpellbookOpen: spellbookOpen,
                ActiveArchmasterySchool: archmastery,
                Cards: slots,
                ArchmasteryPipButtons: new Dictionary<string, RectangleF>(StringComparer.OrdinalIgnoreCase)
                {
                    ["Fire"] = pipBtn,
                    ["Life"] = pipBtn,
                    ["Death"] = pipBtn,
                });
        }

        var session = new W101ProgressionSessionState { WizardSchool = "Fire", ActiveDeckTag = "BossFeint" };
        var runtime = new W101DeckApplyRuntime(
            _ => true,
            () => 1u,
            (_, _) => true,
            (_, _) => { clock += 20; return Task.FromResult(BuildSnapshot()); },
            (_, key, ready, _) =>
            {
                Assert.True(ready());
                if (key == "P") spellbookOpen = !spellbookOpen;
                clock += 20;
                return Task.FromResult(new RoutineReceipt("key-p", "deck.key", clock, true, true));
            },
            (_, rect, ready, _) =>
            {
                Assert.True(ready());
                if (rectToAction.TryGetValue(rect, out var mutate)) mutate();
                clock += 20;
                return Task.FromResult(new RoutineReceipt("click-card", "deck.click", clock, true, true));
            },
            () => clock,
            (_, _) => { clock += 10; return Task.CompletedTask; });

        await using var scheduler = new OperationScheduler(_tempDir, Path.Combine(_tempDir, "locks-deck"));
        var job = W101DeckApplyOperation.Prepare(_target, true, runtime, plan, session);
        var receipt = await scheduler.Submit(job.Request, job.Execute).Completion;

        Assert.Equal(OperationState.Completed, receipt.State);
        Assert.False(spellbookOpen);
        Assert.Equal(0, copyCounts["Obsolete Wand Hit"]);
        Assert.Equal("MobAoE", session.ActiveDeckTag);
        Assert.Equal(plan.TargetCombatCards.Count, session.ActiveDeckCards.Count);
    }

    [Fact]
    public async Task InventoryCleanupProtectsVisuallyLockedItemsEquipsUpgradeLocksItAndSyncsStats()
    {
        bool backpackOpen = false;
        int gold = 10_000;

        // Build a synthetic 64x64 BGRA frame where slot 0's top-right corner is bright gold (locked padlock!)
        int fw = 64, fh = 64;
        byte[] frame = new byte[fw * fh * 4];
        for (int y = 0; y < fh; y++)
        {
            for (int x = 0; x < fw; x++)
            {
                int idx = (y * fw + x) * 4;
                // Slot 0 occupies [0.0..0.5, 0.0..0.5] -> pixels [0..32, 0..32]; top-right badge is gold
                if (x is >= 18 and < 32 && y is >= 0 and < 14)
                {
                    frame[idx + 0] = 20;  // B
                    frame[idx + 1] = 200; // G
                    frame[idx + 2] = 245; // R (bright gold!)
                    frame[idx + 3] = 255;
                }
                else
                {
                    frame[idx + 0] = 30;
                    frame[idx + 1] = 30;
                    frame[idx + 2] = 30;
                    frame[idx + 3] = 255;
                }
            }
        }

        var items = new List<W101InventoryUiItem>
        {
            // Item 0: IsLocked=false in raw metadata, BUT has a gold padlock badge in FrameBgra -> MUST NOT be sold!
            new("locked-stitch-hat", "Stitch Hat", "Hat", "Fire", 1, IsEquipped: false, IsLocked: false,
                BazaarGoldValue: 500, DamagePercent: 0, SlotBounds: new RectangleF(0.0f, 0.0f, 0.5f, 0.5f)),
            // Item 1: Currently equipped starter wand
            new("old-wand", "Novice Wand", "Wand", "Fire", 1, IsEquipped: true, IsLocked: true,
                DamagePercent: 1, SlotBounds: new RectangleF(0.5f, 0.0f, 0.4f, 0.4f)),
            // Item 2: Unlocked Sky Iron Hasta upgrade (+10% dmg) -> should be Equipped AND Locked!
            new("sky-iron", "Sky Iron Hasta", "Wand", null, 30, IsEquipped: false, IsLocked: false,
                DamagePercent: 10, PiercePercent: 3, SlotBounds: new RectangleF(0.0f, 0.5f, 0.4f, 0.4f)),
            // Item 3: Unlocked junk trash -> should be QuickSold / BazaarSold!
            new("junk-1", "Broken Goblet", "Trash", null, 1, IsEquipped: false, IsLocked: false,
                BazaarGoldValue: 150, QuickSellGoldValue: 50, SlotBounds: new RectangleF(0.5f, 0.5f, 0.4f, 0.4f)),
        };

        var equipBtn = new RectangleF(0.85f, 0.85f, 0.08f, 0.05f);
        var lockBtn = new RectangleF(0.85f, 0.75f, 0.08f, 0.05f);
        var quickSellBtn = new RectangleF(0.85f, 0.65f, 0.08f, 0.05f);
        string? selectedItemId = null;
        double clock = 800;
        int seq = 0;

        var session = new W101ProgressionSessionState { WizardSchool = "Fire" };
        var runtime = new W101InventoryCleanupRuntime(
            _ => true,
            () => 1u,
            (_, _) => true,
            (_, _) =>
            {
                clock += 20;
                return Task.FromResult(new W101InventoryUiSnapshot(
                    $"inv-{++seq}",
                    DateTime.UtcNow.Ticks,
                    CleanupConfirmed: true,
                    BackpackOpen: backpackOpen,
                    CurrentGold: gold,
                    MaxGold: 50_000,
                    BackpackCapacity: 80,
                    BazaarAccessible: false,
                    Items: items.ToArray(),
                    FrameBgra: frame,
                    FrameWidth: fw,
                    FrameHeight: fh,
                    EquipButtonBounds: equipBtn,
                    LockButtonBounds: lockBtn,
                    QuickSellButtonBounds: quickSellBtn));
            },
            (_, key, ready, _) =>
            {
                Assert.True(ready());
                if (key == "B") backpackOpen = !backpackOpen;
                clock += 20;
                return Task.FromResult(new RoutineReceipt("key-b", "inv.key", clock, true, true));
            },
            (_, rect, ready, _) =>
            {
                Assert.True(ready());
                clock += 20;
                var hitItem = items.FirstOrDefault(i => i.SlotBounds == rect);
                if (hitItem is not null)
                {
                    selectedItemId = hitItem.ItemId;
                }
                else if (selectedItemId is not null)
                {
                    int idx = items.FindIndex(i => i.ItemId == selectedItemId);
                    if (idx >= 0)
                    {
                        var cur = items[idx];
                        if (rect == equipBtn)
                        {
                            for (int k = 0; k < items.Count; k++)
                                if (items[k].Category == cur.Category && items[k].IsEquipped)
                                    items[k] = items[k] with { IsEquipped = false };
                            items[idx] = cur with { IsEquipped = true };
                        }
                        else if (rect == lockBtn)
                        {
                            items[idx] = cur with { IsLocked = true };
                        }
                        else if (rect == quickSellBtn)
                        {
                            gold += cur.QuickSellGoldValue;
                            items.RemoveAt(idx);
                        }
                    }
                }
                return Task.FromResult(new RoutineReceipt("inv-click", "inv.click", clock, true, true));
            },
            () => clock,
            (_, _) => { clock += 10; return Task.CompletedTask; });

        await using var scheduler = new OperationScheduler(_tempDir, Path.Combine(_tempDir, "locks-inv"));
        var job = W101InventoryCleanupOperation.Prepare(_target, true, runtime, "Fire", 35, session);
        var receipt = await scheduler.Submit(job.Request, job.Execute).Completion;

        Assert.Equal(OperationState.Completed, receipt.State);
        Assert.False(backpackOpen);
        // Visually locked Stitch Hat MUST survive untouched!
        Assert.Contains(items, i => i.ItemId == "locked-stitch-hat");
        // Sky Iron Hasta MUST be both Equipped and Locked!
        var skyIron = Assert.Single(items, i => i.ItemId == "sky-iron");
        Assert.True(skyIron.IsEquipped);
        Assert.True(skyIron.IsLocked);
        // Trash item sold!
        Assert.DoesNotContain(items, i => i.ItemId == "junk-1");
        // Stats synced back to progression session!
        Assert.True(session.HasSkyIronHasta);
        Assert.Equal(0.10, session.GearDamageBonus, 4);
    }

    [Theory]
    [InlineData(true)]
    [InlineData(false)]
    public async Task InventorySaleIsNotVerifiedWhenTheItemListIsMerelyLost(bool backpackStaysOpen)
    {
        bool backpackOpen = true;
        bool sellClicked = false;
        var sellBtn = new RectangleF(0.85f, 0.65f, 0.08f, 0.05f);
        W101InventoryUiItem[] items =
        [
            new("worn-wand", "Novice Wand", "Wand", "Fire", 1, IsEquipped: true, IsLocked: true,
                DamagePercent: 1, SlotBounds: new RectangleF(0.0f, 0.0f, 0.4f, 0.4f)),
            new("junk-1", "Broken Goblet", "Trash", null, 1,
                BazaarGoldValue: 150, QuickSellGoldValue: 50, SlotBounds: new RectangleF(0.5f, 0.5f, 0.4f, 0.4f)),
        ];
        double clock = 800;
        int seq = 0;
        var runtime = new W101InventoryCleanupRuntime(
            _ => true,
            () => 1u,
            (_, _) => true,
            (_, _) =>
            {
                clock += 20;
                // After the sale click the reader reports nothing, as it would for a covered or closed list.
                return Task.FromResult(new W101InventoryUiSnapshot(
                    $"lost-{++seq}", DateTime.UtcNow.Ticks, CleanupConfirmed: true,
                    BackpackOpen: backpackOpen && (!sellClicked || backpackStaysOpen),
                    CurrentGold: 10_000, MaxGold: 50_000, BackpackCapacity: 80, BazaarAccessible: false,
                    Items: sellClicked ? [] : items,
                    QuickSellButtonBounds: sellBtn));
            },
            (_, key, _, _) =>
            {
                if (key == "B") backpackOpen = !backpackOpen;
                clock += 20;
                return Task.FromResult(new RoutineReceipt("key-b", "inv.key", clock, true, true));
            },
            (_, rect, _, _) =>
            {
                sellClicked |= rect == sellBtn;
                clock += 20;
                return Task.FromResult(new RoutineReceipt("inv-click", "inv.click", clock, true, true));
            },
            () => clock,
            (_, _) => { clock += 10; return Task.CompletedTask; });

        await using var scheduler = new OperationScheduler(_tempDir, Path.Combine(_tempDir, "locks-lost"));
        var job = W101InventoryCleanupOperation.Prepare(_target, true, runtime, "Fire", 35);
        var receipt = await scheduler.Submit(job.Request, job.Execute).Completion;

        Assert.True(sellClicked);
        Assert.Equal(OperationState.Failed, receipt.State);
        Assert.Equal("inventory-postcondition-unverified:QuickSell:junk-1", receipt.Message);
    }

    [Fact]
    public void LiveCombatFactAdapterPlansDeathPrismAndEnchantedAttacksFromGeneralUiContext()
    {
        var pips7 = new Dictionary<string, int>
        {
            ["generic"] = 2,
            ["power"] = 2,
            ["balance"] = 0,
            ["death"] = 1,
            ["fire"] = 0,
            ["ice"] = 0,
            ["life"] = 0,
            ["myth"] = 0,
            ["storm"] = 0,
            ["shadow"] = 0,
        };

        var uiControls = new[]
        {
            new W101CombatUiControl(0, 0, "CombatPlanningPhaseWindow", "planning-container", [0, 0, 1280, 720], true, true),
            new W101CombatUiControl(1, 0, "Hand", "hand-container", [200, 500, 1080, 700], true, true),
            new W101CombatUiControl(2, 1, "Card0", "hand-descendant", [300, 520, 400, 680], true, true),
            new W101CombatUiControl(3, 1, "Card1", "hand-descendant", [450, 520, 550, 680], true, true),
            new W101CombatUiControl(4, 0, "SelfSeat", "combatant-container", [200, 350, 350, 480], true, true),
            new W101CombatUiControl(5, 0, "BossSeat", "combatant-container", [800, 100, 950, 250], true, true),
        };

        // Death wizard vs Death boss (80% Death resist in default CombatKnowledgePack) with Wraith + Death Prism!
        var cards = new[]
        {
            new W101CombatCardCandidate(
                ControlIndex: 2,
                TemplateId: 40001,
                SpellId: 9001,
                TemplateName: "Wraith",
                SpellType: "Drain",
                SchoolId: W101LiveCombatFactAdapter.DeathSchool,
                Accuracy: 85,
                EnchantmentId: 0,
                Treasure: false,
                GrayedCandidate: false,
                CastableCandidate: true,
                CheckedCandidate: false,
                Selected: null,
                Effects: [new W101CombatEffectCandidate(2, 510, 0, W101LiveCombatFactAdapter.DeathSchool, 8, 0, 0, false)]),
            new W101CombatCardCandidate(
                ControlIndex: 3,
                TemplateId: 40002,
                SpellId: 9002,
                TemplateName: "Death Prism",
                SpellType: "Ward",
                SchoolId: W101LiveCombatFactAdapter.DeathSchool,
                Accuracy: 100,
                EnchantmentId: 0,
                Treasure: false,
                GrayedCandidate: false,
                CastableCandidate: true,
                CheckedCandidate: false,
                Selected: null,
                Effects: [new W101CombatEffectCandidate(31, 0, 0, W101LiveCombatFactAdapter.DeathSchool, 8, 0, 0, false)]),
        };

        var participants = new[]
        {
            new W101CombatParticipantCandidate(4, "1001", "80001", 0, true, W101LiveCombatFactAdapter.DeathSchool, 900, 1200, false, pips7, true, null),
            new W101CombatParticipantCandidate(5, "2002", "80002", 1, false, W101LiveCombatFactAdapter.DeathSchool, 1500, 1500, false,
                new Dictionary<string, int>
                {
                    ["generic"] = 2, ["power"] = 0, ["balance"] = 0, ["death"] = 0, ["fire"] = 0,
                    ["ice"] = 0, ["life"] = 0, ["myth"] = 0, ["storm"] = 0, ["shadow"] = 0,
                }, true, null),
        };

        var uiContext = new W101CombatUiContext(
            SchemaVersion: 1,
            Qualification: "source-layout-only",
            GeometrySpace: "raw",
            MetadataQualified: false,
            CastabilityKnown: true,
            PlanningVisible: true,
            HandVisible: true,
            Controls: uiControls,
            FieldCandidates: new W101CombatFieldCandidates(1, "deimos-development-df2283f", "source-layout-only", false, null, null, null, cards, participants, [], 512, 12),
            DuelCandidates: new W101CombatDuelCandidates(1, "deimos-development-df2283f", "source-layout-only", false, "matched", null, "5555", "planning", 2, 1, ["1001", "2002"], null, null, 128, 4));

        // Note: Self and Enemy have Enabled=false in BindPlanning during the Planning phase!
        var snapshot = new W101CombatSnapshot(
            "snap-necro-1",
            _target,
            "5555",
            1,
            "1280x720.client",
            DateTime.UtcNow.Ticks,
            W101CombatPhase.Planning,
            [
                new("1001", "1001", W101CombatControlRole.Self, new(.2f, .5f, .1f, .1f), Enabled: false, Alive: true),
                new("2002", "2002", W101CombatControlRole.Enemy, new(.6f, .2f, .1f, .1f), Enabled: false, Alive: true),
                new("spell:9001", "spell:9001", W101CombatControlRole.Card, new(.25f, .75f, .08f, .15f), Enabled: true),
                new("spell:9002", "spell:9002", W101CombatControlRole.Card, new(.35f, .75f, .08f, .15f), Enabled: true),
                new("pass", "pass", W101CombatControlRole.Pass, new(.5f, .85f, .08f, .06f), Enabled: true),
            ],
            CleanupConfirmed: true,
            PlayerSubjectId: "1001");

        var plan = W101LiveCombatFactAdapter.Plan(snapshot, uiContext, "1001", new W101LiveCombatOptions(UseDefaultW101Pack: true));
        Assert.NotNull(plan);
        Assert.Equal(W101CombatPlanKind.Card, plan!.Kind);
        // Selects Death Prism ("spell:9002") targeting Death boss ("2002") before spending pips on Wraith!
        Assert.Equal("spell:9002", plan.ControlSubjectId);
        Assert.Equal("2002", plan.TargetSubjectId);
    }

    [Fact]
    public async Task CombatInputAcceptsEnchantCardAndApplyEnchantProposalsUnderSingleLease()
    {
        var sentPoints = new List<(Point Pt, bool Release)>();
        double clock = 100;
        var inputRuntime = new W101CombatInputRuntime(
            _ => true,
            _ => new Size(1280, 720),
            (_, pt, release) => { sentPoints.Add((pt, release)); return true; },
            () => clock,
            (_, _) => { clock += 40; return Task.CompletedTask; });
        var combatInput = new W101CombatInput(_target, "1280x720.client", new Size(1280, 720), inputRuntime);

        await using var scheduler = new OperationScheduler(_tempDir, Path.Combine(_tempDir, "locks-combat-in"));
        var req = OperationRequestSnapshot.Freeze(new(
            Guid.NewGuid().ToString("N"),
            W101CombatTurnOperation.Id,
            W101CombatTurnOperation.Version,
            15,
            true,
            W101QuestStep.TargetBinding(_target),
            new Dictionary<string, string>()));

        var receipt = await scheduler.Submit(req, async (ctx, ct) =>
        {
            var enchantCtrl = new W101CombatControl("c-epic", "spell:1", W101CombatControlRole.Card, new(.40f, .75f, .08f, .15f), true);
            var baseCtrl = new W101CombatControl("c-hit", "spell:2", W101CombatControlRole.Card, new(.50f, .75f, .08f, .15f), true);

            var r1 = await combatInput.DispatchAsync(
                new W101CombatDispatch("p-1", W101CombatTurnOperation.EnchantCard, "snap-1", "1280x720.client", enchantCtrl),
                ctx,
                () => true,
                ct);
            var r2 = await combatInput.DispatchAsync(
                new W101CombatDispatch("p-2", W101CombatTurnOperation.ApplyEnchant, "snap-1", "1280x720.client", baseCtrl),
                ctx,
                () => true,
                ct);

            Assert.True(r1.Accepted && r1.InputReleased);
            Assert.True(r2.Accepted && r2.InputReleased);
            return OperationOutcome.Completed("enchant-dispatched");
        }).Completion;

        Assert.Equal(OperationState.Completed, receipt.State);
        Assert.Equal(4, sentPoints.Count); // 2 down+up pairs
    }

    [Theory]
    [InlineData(false, "gold-sink-gold-not-observed-from-screen", false)]
    [InlineData(true, "gold-sink-purchase-unverified", true)]
    public async Task InventoryCleanupBuysFromGoldSinkOnlyWhenGoldWasReadFromScreen(
        bool fromScreen, string expected, bool clicked)
    {
        bool backpackOpen = true;
        int clicksDispatched = 0;
        double clock = 100;
        var buyBtn = new RectangleF(0.80f, 0.80f, 0.10f, 0.05f);

        var runtime = new W101InventoryCleanupRuntime(
            _ => true,
            () => 1u,
            (_, _) => true,
            (_, _) =>
            {
                clock += 20;
                return Task.FromResult(new W101InventoryUiSnapshot(
                    "inv-stored-gold",
                    DateTime.UtcNow.Ticks,
                    CleanupConfirmed: true,
                    BackpackOpen: backpackOpen,
                    CurrentGold: 49_500,
                    MaxGold: 50_000,
                    BackpackCapacity: 80,
                    BazaarAccessible: true,
                    Items: [],
                    GoldSinkBuyButtonBounds: buyBtn,
                    GoldObservedFromScreen: fromScreen));
            },
            (_, key, ready, _) =>
            {
                Assert.True(ready());
                if (key == "B") backpackOpen = !backpackOpen;
                clock += 20;
                return Task.FromResult(new RoutineReceipt("key-b", "inv.key", clock, true, true));
            },
            (_, _, _, _) =>
            {
                clicksDispatched++;
                clock += 20;
                return Task.FromResult(new RoutineReceipt("click-buy", "inv.click", clock, true, true));
            },
            () => clock,
            (_, _) => Task.CompletedTask);

        await using var scheduler = new OperationScheduler(_tempDir, Path.Combine(_tempDir, "locks-inv-goldsink"));
        var job = W101InventoryCleanupOperation.Prepare(_target, enableActions: true, runtime, "Fire", 30);
        var receipt = await scheduler.Submit(job.Request, job.Execute).Completion;

        Assert.Equal(OperationState.Failed, receipt.State);
        Assert.Equal(expected, receipt.Message);
        Assert.Equal(clicked, clicksDispatched > 0);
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
