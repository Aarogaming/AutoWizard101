using System.Text.Json;
using ProjectMaelstrom.Data;
using ProjectMaelstrom.Routing;
using ProjectMaelstrom.Utilities;

namespace ProjectMaelstrom.Tests;

public sealed class W101LiveBindingsSideActivityAndPacksTests : IDisposable
{
    private readonly string _tempDir = Path.Combine(Path.GetTempPath(), "maelstrom-live-side-" + Guid.NewGuid().ToString("N"));
    private readonly WizwalkerTarget _target;

    public W101LiveBindingsSideActivityAndPacksTests()
    {
        Directory.CreateDirectory(_tempDir);
        string exe = Path.Combine(_tempDir, "WizardGraphicalClient.exe");
        File.WriteAllText(exe, "inert test binary");
        _target = new WizwalkerTarget(123, 77, 100, "WizardGraphicalClient", exe, GameExperiments.Digest(exe));
    }

    [Fact]
    public void LiveUiTreeIngestionProjectsVitalsQuestPoseAndRefusesUncleanedReads()
    {
        using var hub = new MaelstromDataHub();
        long ticks = DateTime.UtcNow.Ticks;

        using var zoneDoc = JsonDocument.Parse("""{"zoneName":"WizardCity/WC_Streets/WC_Unicorn"}""");
        var validReading = new W101UiTreeResult(
            SchemaVersion: 1,
            RunId: "run-live-1",
            Operation: W101UiTreeOperation.Version,
            SourceSha256: "src",
            Target: _target,
            Status: "observed",
            Code: "ok",
            Loading: false,
            States: new() { ["nativeIdle"] = true, ["dialogue"] = false, ["interactionPrompt"] = true, ["menu"] = false },
            ObservedUtcTicks: ticks,
            StatesObservedUtcTicks: ticks,
            DurationMs: 45,
            CleanupConfirmed: true,
            HookRestored: true,
            LoadingSamples: 2,
            TreeSamples: 2,
            TreeFailures: 0,
            StableStates: new() { ["nativeIdle"] = true, ["dialogue"] = false, ["interactionPrompt"] = true, ["menu"] = false },
            QuestContext: new W101QuestContext("Talk to Lady Oriel in Unicorn Way", null, false),
            StableQuestContext: new W101QuestContext("Talk to Lady Oriel in Unicorn Way", null, false),
            StableInteractionTitle: "Lady Oriel",
            PoseCandidate: new W101PoseCandidate(
                "layout-v1",
                "observed",
                true,
                true,
                new W101PosePoint(310.0, -140.0, 0.0),
                1.25,
                ticks,
                4,
                64,
                zoneDoc.RootElement.Clone()),
            Resources: new W101ResourceReading(
                "observed",
                ticks,
                new Dictionary<string, W101ResourcePair>
                {
                    ["health"] = new(820, 1000),
                    ["mana"] = new(95, 120),
                    ["energy"] = new(92, 100),
                    ["potions"] = new(2, 3),
                }));

        var pose = W101LiveProgressionBindings.IngestUiTreeIntoDataHub(validReading, hub, transitionEpoch: 7);
        Assert.Equal("WizardCity/WC_Streets/WC_Unicorn", pose.Zone);
        Assert.Equal(310.0, pose.X);
        Assert.Equal(-140.0, pose.Y);
        Assert.Equal(7, pose.TransitionEpoch);
        Assert.Equal("Lady Oriel", pose.ActivePrompt);

        var borrow = hub.Borrow();
        Assert.True(borrow.Grounded);
        Assert.NotNull(borrow.LatestFacts);
        Assert.Equal("Talk to Lady Oriel in Unicorn Way", borrow.LatestFacts!.Values["quest.objective"].GetString());
        Assert.Equal(92.0, borrow.LatestFacts.Values["energy"].GetDouble());

        // Uncleaned read (CleanupConfirmed = false) must NOT overwrite grounded truth!
        using var badZoneDoc = JsonDocument.Parse("""{"zoneName":"CORRUPTED_ZONE"}""");
        var uncleanedReading = validReading with
        {
            CleanupConfirmed = false,
            PoseCandidate = validReading.PoseCandidate! with { ZoneCandidate = badZoneDoc.RootElement.Clone() },
        };
        W101LiveProgressionBindings.IngestUiTreeIntoDataHub(uncleanedReading, hub, transitionEpoch: 99);
        Assert.Equal("WizardCity/WC_Streets/WC_Unicorn", hub.Borrow().Location);
        Assert.Equal(7, hub.Borrow().TransitionEpoch);

        // Pixel-to-normalized UI snapshot builders
        var deckSnap = W101LiveProgressionBindings.BuildDeckUiSnapshot(
            "deck-1",
            ticks,
            new Size(1280, 720),
            spellbookOpen: true,
            activeArchmasterySchool: "Death",
            [new W101RawDeckSlotElement("Deer Knight", 2, [128, 72, 256, 144], [640, 500, 704, 572])]);
        Assert.Single(deckSnap.Cards);
        Assert.NotNull(deckSnap.Cards[0].AddTileBounds);
        Assert.Equal(0.10f, deckSnap.Cards[0].AddTileBounds!.Value.X, 2);

        var invSnap = W101LiveProgressionBindings.BuildInventoryUiSnapshot(
            "inv-1",
            ticks,
            new Size(1000, 1000),
            backpackOpen: true,
            currentGold: 25_000,
            maxGold: 300_000,
            backpackCapacity: 80,
            bazaarAccessible: true,
            [new W101RawInventoryItemElement(new W101InventoryUiItem("i1", "Sky Iron Hasta", "Wand", IsEquipped: true, IsLocked: true), [100, 200, 200, 300])],
            equipPixelRect: [400, 800, 500, 850]);
        Assert.NotNull(invSnap.Items[0].SlotBounds);
        Assert.NotNull(invSnap.EquipButtonBounds);
    }

    [Fact]
    public async Task ClosedLoopPathFollowerSteeringReachesWaypointDetectsStallsAndInterruptsOnCombatPull()
    {
        await using var scheduler = new OperationScheduler(_tempDir, Path.Combine(_tempDir, "locks-steer"));
        var req = OperationRequestSnapshot.Freeze(new(
            Guid.NewGuid().ToString("N"),
            W101NavigationLegOperation.Id,
            W101NavigationLegOperation.Version,
            30,
            true,
            W101QuestStep.TargetBinding(_target),
            new Dictionary<string, string>()));

        var limits = new W101LiveSteeringLimits(
            CorridorClearance: 80.0,
            ArrivalRadius: 20.0,
            StuckMs: 250.0,
            MinimumProgress: 5.0,
            PulseDurationMs: 90,
            MaxClosedLoopTicks: 24,
            InterSampleDelayMs: 20);

        var outcome = await scheduler.Submit(req, async (ctx, ct) =>
        {
            double clock = 1000;
            double simX = 0.0, simY = 0.0, simYaw = Math.PI / 2.0; // Facing +Y toward (0, 100)
            var keyPresses = new List<(string Key, bool Release)>();

            // Case 1: Advancing along +Y reaches (0, 100) cleanly with all keys released
            var reachRes = await W101LiveProgressionBindings.ExecuteClosedLoopWaypointStepAsync(
                ctx,
                _target,
                (0.0, 100.0, 0.0),
                _ => Task.FromResult(new W101NavigationPose("UNICORN_WAY", simX, simY, 0.0, simYaw, 1, false)),
                () => true,
                () => clock,
                (ms, _) => { clock += ms; return Task.CompletedTask; },
                (key, release) =>
                {
                    keyPresses.Add((key, release));
                    if (key == "W" && release)
                        simY = Math.Min(100.0, simY + 35.0);
                    return true;
                },
                limits,
                ct);

            Assert.True(reachRes.Reached);
            Assert.False(reachRes.Stalled);
            Assert.True(reachRes.ReleasedAllKeys);
            Assert.Contains(keyPresses, k => k.Key == "W" && !k.Release);
            Assert.Contains(keyPresses, k => k.Key == "W" && k.Release);

            // Case 2: Snagged against geometry (0 progress across pulses) -> PathFollower detects forward-progress-stalled!
            var stallRes = await W101LiveProgressionBindings.ExecuteClosedLoopWaypointStepAsync(
                ctx,
                _target,
                (0.0, 250.0, 0.0),
                _ => Task.FromResult(new W101NavigationPose("UNICORN_WAY", 0.0, 100.0, 0.0, simYaw, 1, false)),
                () => true,
                () => clock,
                (ms, _) => { clock += ms; return Task.CompletedTask; },
                (_, _) => true, // Key accepted, but position remains frozen at (0, 100)!
                limits,
                ct);

            Assert.False(stallRes.Reached);
            Assert.True(stallRes.Stalled);
            Assert.True(stallRes.ReleasedAllKeys);

            // Case 3: Pulled into combat on tick 2 -> immediately halts with InterruptedByCombat
            int pullTick = 0;
            var pullRes = await W101LiveProgressionBindings.ExecuteClosedLoopWaypointStepAsync(
                ctx,
                _target,
                (0.0, 250.0, 0.0),
                _ =>
                {
                    pullTick++;
                    return Task.FromResult(new W101NavigationPose("UNICORN_WAY", 0.0, 120.0, 0.0, simYaw, 1, false, InCombat: pullTick >= 2));
                },
                () => true,
                () => clock,
                (ms, _) => { clock += ms; return Task.CompletedTask; },
                (_, _) => true,
                limits,
                ct);

            Assert.True(pullRes.InterruptedByCombat);
            Assert.True(pullRes.ReleasedAllKeys);

            return OperationOutcome.Completed("closed-loop-cases-verified");
        }).Completion;

        Assert.Equal(OperationState.Completed, outcome.State);
    }

    [Fact]
    public async Task SideActivityOperationEnforcesCrownAbortSnackAuthorizationGateAndArc1ToArc3DefaultPacks()
    {
        using var hub = new MaelstromDataHub();
        var router = new MaelstromCapabilityRouter(hub);

        // 1. Verify Arc 1-3 expanded default topology & combat packs through MaelstromCapabilityRouter
        var topoDefault = await router.DispatchAsync(new CapabilityRequest("nav.topology-default"));
        Assert.True(topoDefault.Executed);
        string topoJson = Assert.IsType<string>(topoDefault.Payload);
        Assert.Contains("Waterworks", topoJson);
        Assert.Contains("Mirror Lake", topoJson);
        Assert.Contains("Halfang Bristlecrown", topoJson);
        Assert.Contains("Castle Darkmoor", topoJson);

        var combatDefault = await router.DispatchAsync(new CapabilityRequest("combat.knowledge-default"));
        Assert.True(combatDefault.Executed);
        string combatJson = Assert.IsType<string>(combatDefault.Payload);
        Assert.Contains("Luska Charmbeak", combatJson);
        Assert.Contains("Sylster Glowstorm", combatJson);
        Assert.Contains("Shane von Shane", combatJson);
        Assert.Contains("Mass Death Prism", combatJson);

        // 2. Verify W101SideActivityOperation Crown Shop hard block + Snack Feeding Policy Gate
        var sentKeys = new List<string>();
        var clickedRects = new List<RectangleF>();
        var skipBtn = new RectangleF(0.35f, 0.80f, 0.08f, 0.05f);
        var feedBtn = new RectangleF(0.65f, 0.80f, 0.08f, 0.05f);
        double clock = 2000;

        var runtime = new W101SideActivityRuntime(
            _ => true,
            () => 1u,
            (_, _) => true,
            () => hub.Borrow(),
            () => new W101NavigationPose("PET_PAVILION", 0, 0, 0, 0, 1, false),
            (_, key, _, _) => { sentKeys.Add(key); return Task.FromResult(new RoutineReceipt("k-" + key, key, clock += 15, true, true)); },
            (_, rect, _, _) => { clickedRects.Add(rect); return Task.FromResult(new RoutineReceipt("c", "click", clock += 15, true, true)); },
            (_, wp, _, _, _) => Task.FromResult(new W101WaypointStepResult(true, false, false, true, new("PET_PAVILION", wp.X, wp.Y, wp.Z, 0, 1, false))),
            () => clock,
            (_, _) => Task.CompletedTask,
            Router: router,
            SkipSnackButtonBounds: skipBtn,
            FeedSnackButtonBounds: feedBtn);

        await using var scheduler = new OperationScheduler(_tempDir, Path.Combine(_tempDir, "locks-side"));

        // Case A: Crown prompt -> immediate ESCAPE dismiss!
        hub.PublishFacts(new JobFacts(
            "wizard101",
            W101QuestStep.TargetBinding(_target),
            DateTime.UtcNow,
            new Dictionary<string, JsonElement>
            {
                ["ui.prompt_text"] = JsonSerializer.SerializeToElement("Speed up slot for 75 Crowns?"),
            },
            "test"));

        var crownJob = W101SideActivityOperation.Prepare(_target, enableActions: true, runtime);
        var crownOut = await scheduler.Submit(crownJob.Request, crownJob.Execute).Completion;
        Assert.Equal(OperationState.Completed, crownOut.State);
        Assert.StartsWith("crown-prompt-blocked-and-dismissed:", crownOut.Message);
        Assert.Contains("ESCAPE", sentKeys);

        // Case B: Energy-cap Pet Pavilion run with default unattended options (AuthorizeLiveSnackFeeding = false) -> skips snack!
        sentKeys.Clear();
        clickedRects.Clear();
        var snacksJson = JsonSerializer.SerializeToElement(new[]
        {
            new
            {
                id = 1,
                name = "Shanta Pudding",
                rank = 7,
                school = "Fire",
                snack_class = "Dessert",
                base_xp = 20,
                stat_boosts = new object[][] { ["Will", 10] },
                quantity = 4,
            },
            new
            {
                id = 2,
                name = "Fancy Yogurt",
                rank = 9,
                school = "Fire",
                snack_class = "Dessert",
                base_xp = 50,
                stat_boosts = new object[][] { ["Power", 30] },
                quantity = 4,
            },
        });
        hub.PublishFacts(new JobFacts(
            "wizard101",
            W101QuestStep.TargetBinding(_target),
            DateTime.UtcNow,
            new Dictionary<string, JsonElement>
            {
                ["nativeIdle"] = JsonSerializer.SerializeToElement(true),
                ["energy"] = JsonSerializer.SerializeToElement(95.0),
                ["energy.max"] = JsonSerializer.SerializeToElement(100.0),
                ["pet.snacks"] = snacksJson,
            },
            "test"));

        var unauthJob = W101SideActivityOperation.Prepare(
            _target,
            enableActions: true,
            runtime,
            new W101ProgressionSessionState { WizardSchool = "Fire" },
            new W101SideActivityOptions(PetTrainingEnabled: true, AuthorizeLiveSnackFeeding: false));
        var unauthOut = await scheduler.Submit(unauthJob.Request, unauthJob.Execute).Completion;
        Assert.Equal(OperationState.Completed, unauthOut.State);
        Assert.Equal("pet-trained-snack-skipped-per-policy", unauthOut.Message);
        Assert.Contains(skipBtn, clickedRects);
        Assert.DoesNotContain(feedBtn, clickedRects);

        // Case C: Explicitly authorized live session (AuthorizeLiveSnackFeeding = true, AllowMegaSnacks = false) -> feeds Rank 7 Shanta Pudding!
        clickedRects.Clear();
        var authJob = W101SideActivityOperation.Prepare(
            _target,
            enableActions: true,
            runtime,
            new W101ProgressionSessionState { WizardSchool = "Fire" },
            new W101SideActivityOptions(PetTrainingEnabled: true, AuthorizeLiveSnackFeeding: true, MaxPermittedSnackRank: 7, AllowMegaSnacks: false));
        var authOut = await scheduler.Submit(authJob.Request, authJob.Execute).Completion;
        Assert.Equal(OperationState.Completed, authOut.State);
        Assert.Equal("pet-trained-and-fed:Shanta Pudding", authOut.Message);
        Assert.Contains(feedBtn, clickedRects);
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
