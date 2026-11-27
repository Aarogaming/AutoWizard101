using System.Drawing;
using System.Drawing.Imaging;
using ProjectMaelstrom.Utilities;
using Xunit;

namespace ProjectMaelstrom.Tests;

public class MaelstromUnifiedHostTests
{
    [Fact]
    public void AppropriateCapture_ExtractsRequestedViewsAndGridPanesOnly()
    {
        using var realBmp = new Bitmap(90, 90, PixelFormat.Format32bppArgb);
        using var reducedBmp = new Bitmap(45, 45, PixelFormat.Format32bppArgb);
        using var frame = new CaptureFrameViews(
            new CaptureFrameStamp(Guid.NewGuid(), "test-window", 1, 10.0, 90, 90),
            new SharedLease<CaptureImage>(new CaptureImage(realBmp)),
            new SharedLease<CaptureImage>(new CaptureImage(reducedBmp)));

        var slices = MaelstromUnifiedHost.AppropriateCapture(
            frame,
            CaptureView.Both,
            [CaptureGridPane.Center, CaptureGridPane.BottomLeft]);

        try
        {
            Assert.Equal(4, slices.Count);
            var realCenter = slices.Single(s => s.View == CaptureView.Real && s.Pane == CaptureGridPane.Center);
            Assert.Equal(30, realCenter.Image.Width);
            Assert.Equal(30, realCenter.Image.Height);

            var redBottomLeft = slices.Single(s => s.View == CaptureView.Reduced && s.Pane == CaptureGridPane.BottomLeft);
            Assert.Equal(15, redBottomLeft.Image.Width);
            Assert.Equal(15, redBottomLeft.Image.Height);
        }
        finally
        {
            foreach (var slice in slices) slice.Dispose();
        }
    }

    [Fact]
    public void ValidateFreshRunMemoryAndDefragment_DetectsShiftsAndCompactsDeadBlocks()
    {
        var registry = new List<MemoryBlockSpec>
        {
            new("w101.ui_tree_root", "hook", 0x1000, 0x10, 64, "build-12fe6958", true, false, 10),
            new("w101.dead_pointer", "legacy", 0x2000, 0x20, 8, "build-12fe6958", true, false, 1),
            new("w101.combat_hand", "hybrid", 0x3000, 0x30, 128, "build-12fe6958", true, true, 8),
        };
        var clientSample = new Dictionary<string, (ulong Base, ulong Offset, bool Readable)>
        {
            ["w101.ui_tree_root"] = (0x1400, 0x28, true),
            ["w101.dead_pointer"] = (0x2000, 0x20, false),
        };

        var summary = MaelstromUnifiedHost.ValidateFreshRunMemoryAndDefragment(
            1,
            "build-12fe6958",
            "build-12fe6958",
            registry,
            clientSample);

        Assert.True(summary.BuildHashMatched);
        Assert.Single(summary.ShiftsDetected);
        Assert.Equal("w101.ui_tree_root", summary.ShiftsDetected[0].BlockId);
        Assert.Equal(0x18, summary.ShiftsDetected[0].OffsetDelta);
        Assert.Equal(1, summary.DefragmentedSlots);
        Assert.Equal(["w101.ui_tree_root"], summary.ActiveBlocks);
        Assert.Equal(["w101.combat_hand"], summary.DeducibleBlocks);
    }

    [Fact]
    public void RouteHereTo_FindsMultiHopGoogleMapsPathAndSharesFairgroundsLayout()
    {
        var route = MaelstromUnifiedHost.RouteHereTo("Ravenwood", "bazaar");
        Assert.True(route.Found);
        Assert.Equal("Ravenwood", route.Origin);
        Assert.Equal("OldeTown.Bazaar", route.Destination);
        Assert.Equal(3, route.Hops.Count);

        var buttons = MaelstromUnifiedHost.SharedFairgroundsButtonsNormalized();
        Assert.True(buttons.Play.Y > 0.7f);
    }

    [Fact]
    public async Task RunWithActiveRecoveryAsync_ReleasesInputsOnNonIdleStop()
    {
        var dir = Path.Combine(Path.GetTempPath(), "maelstrom-unified-rec-" + Guid.NewGuid().ToString("N"));
        Directory.CreateDirectory(dir);
        bool released = false;
        try
        {
            await Assert.ThrowsAsync<InvalidOperationException>(() =>
                MaelstromUnifiedHost.RunWithActiveRecoveryAsync(
                    dir,
                    _ => throw new InvalidOperationException("simulated mid-run fault"),
                    (c, _) => Task.FromResult(new InputRecoverySample(c.Id, Environment.TickCount64, 1, true, true, true, true)),
                    () => released = true,
                    CancellationToken.None));
            Assert.True(released);
        }
        finally
        {
            if (Directory.Exists(dir)) Directory.Delete(dir, true);
        }
    }

    [Fact]
    public void ExperienceLoop_EnforcesReceiptBeforeScoringAndQualifiesAbProfilesWithRollback()
    {
        var unverified = new MaelstromUnifiedHost.EpisodeRecord(
            "ep-bad", 1, "Ravenwood", "Fairegrounds", 100, 110, 0, 0, true, false,
            [new MaelstromUnifiedHost.EpisodeStepSample(10, 0, 0, 50, 10, true)]);
        Assert.Throws<InvalidOperationException>(() => MaelstromUnifiedHost.ScoreEpisode(unverified));

        var baselineEp = unverified with { EpisodeId = "ep-1", CleanupReceiptConfirmed = true, TraveledDistance = 130, RecoveryStops = 1 };
        var candidateEp = unverified with { EpisodeId = "ep-2", ProfileVersion = 2, CleanupReceiptConfirmed = true, TraveledDistance = 102, RecoveryStops = 0 };

        var store = new MaelstromUnifiedHost.ProfileVersionStore();
        store.Register(new(2, "tuned-v2", 1.2, 0.4, new DirectionFieldOptions(0.85, 0.55, 0.15)));
        var ab = store.QualifyAb(1, 2, [baselineEp], [candidateEp]);
        Assert.True(ab.Qualified);

        Assert.Throws<InvalidOperationException>(() => store.Adopt(2, ownerApproved: false));
        store.Adopt(2, ownerApproved: true);
        Assert.Equal(2, store.ActiveVersion);
        Assert.Equal(1, store.Rollback());
    }

    [Fact]
    public void SmoothSpeedProfile_MatchesSplineAndCurvatureDecelerationContract()
    {
        var profile = MaelstromUnifiedHost.SmoothSpeedProfile(
            [(0, 0), (80, 0), (80, 80)],
            samplesPerSegment: 8);
        Assert.Equal(17, profile.Count);
        Assert.Equal(0.0, profile[^1].TargetVelocity);
        Assert.Equal(0.0, profile[^1].SpeedScale);
        Assert.True(profile[4].LookaheadDistance >= profile[8].LookaheadDistance - 1e-6);

        // Verify native Rust FFI DLL parity when compiled & copied beside test host
        string ffiJson = MaelstromRustBridge.SmoothSpeedProfile("[[0,0],[80,0],[80,80]]", 8);
        Assert.Contains("\"target_velocity\":0.0", ffiJson);
    }

    [Fact]
    public void RoutineWrappersAndVisits_DelegateLayoutRoutingVoterAndInnovationGateToMaelstrom()
    {
        var layout = W101FairgroundsVisit.SharedNormalizedLayout();
        Assert.Equal(MaelstromUnifiedHost.SharedFairgroundsButtonsNormalized(), layout);

        var agreed = W101FairgroundsVisit.VerifyChannelAgreement(false, false);
        Assert.True(agreed.Agreed);
        var disagreed = W101FairgroundsVisit.VerifyChannelAgreement(true, false);
        Assert.False(disagreed.Agreed);
        Assert.True(disagreed.FallbackToVisual);

        var gateRoute = W101WorldGateVisit.PlanWorldGateRoute("TheCommons", "bazaar");
        Assert.True(gateRoute.Found);
        Assert.Equal("OldeTown.Bazaar", gateRoute.Destination);
        Assert.False(W101WorldGateVisit.VerifyGateChannelAgreement("Combat", "Idle").Agreed);

        var validJump = MaelstromUnifiedHost.EvaluateInnovationGate(0, 0, 20, 0, 100);
        Assert.True(validJump.Accepted);
        var teleportJump = MaelstromUnifiedHost.EvaluateInnovationGate(0, 0, 1000, 0, 10);
        Assert.False(teleportJump.Accepted);
    }

    [Fact]
    public void ContinuousDataSupply_UiTreeIngestionAndTriggeredOutputs_WorkAcrossFfi()
    {
        using var bridge = new MaelstromRustBridge();
        Assert.True(bridge.IsCreated);

        // New unreviewed build hash automatically flagged as candidate without bypassing review
        string memReport = bridge.ValidateMemory(
            100.0,
            """{"process_id":58724,"image_hash":"12fe6958-next","module_base":140700000000,"observed_blocks":[]}""");
        Assert.Contains("\"fresh_run_id\":1", memReport);

        string ingest = bridge.IngestUiTree(
            """{"timestamp_ms":120.0,"zone":"TheCommons","scene":"Outside","interaction_title":"World Gate","is_loading":false,"in_dialogue":false,"in_menu":false,"in_combat":false,"native_idle":true,"visible_controls":["btnIdle"],"passive_hook_kv":{"build_status":"candidate"}}""");
        Assert.Contains("\"ingested\":true", ingest);

        string triggers = bridge.PollTriggeredOutputs(drain: true);
        Assert.Contains("UiPromptDetected", triggers);
        Assert.Contains("World Gate", triggers);
    }

    [Fact]
    public void W101TimersAndRegenMonitor_TracksEnergyRegenTeleportsAndSigilAcrossFfi()
    {
        using var bridge = new MaelstromRustBridge();
        Assert.True(bridge.IsCreated);

        // Energy ticks (50 -> 51 over 5 min) + Home teleport cooldown + 15s Sigil countdown
        bridge.NotifyW101TimerEvent(0.0, "energy", 50.0, 100.0);
        bridge.NotifyW101TimerEvent(300_000.0, "energy", 51.0, 100.0);
        bridge.NotifyW101TimerEvent(300_000.0, "home_teleport");
        string active = bridge.NotifyW101TimerEvent(300_000.0, "sigil", 15.0);

        Assert.Contains("\"home_teleport_ready\":false", active);
        Assert.Contains("\"sigil_active\":true", active);
        Assert.Contains("\"energy_current\":51.0", active);

        string after = bridge.GetW101TimersSnapshot(430_000.0);
        Assert.Contains("\"home_teleport_ready\":true", after);
        Assert.Contains("\"sigil_active\":false", after);
        Assert.NotNull(JobFactCatalog.Find("energy.regen_per_min"));
        Assert.NotNull(JobFactCatalog.Find("teleport.home_ready"));
    }

    [Fact]
    public void DataServiceSubscriber_PublishesTruthFactsMonotonicallyToConsumers()
    {
        using var bridge = new MaelstromRustBridge();
        Assert.True(bridge.TickAndIsClean(100.0));

        using var subscriber = new MaelstromUnifiedHost.MaelstromDataSubscriber(
            bridge,
            gameId: "wizard101",
            targetId: "pid-58724");

        int notifications = 0;
        JobFacts? received = null;
        subscriber.Subscribe(f => { notifications++; received = f; });

        var first = subscriber.PollAndNotify();
        Assert.NotNull(first);
        Assert.Equal(1, notifications);
        Assert.Equal("maelstrom.data-service", received!.Source);
        Assert.True(received.Values.ContainsKey("energy.regen_per_min"));
        Assert.True(received.Values.ContainsKey("teleport.home_ready"));

        // Polling again without a new DataService sequence tick must not re-notify stale frame
        Assert.Null(subscriber.PollAndNotify());
        Assert.Equal(1, notifications);

        // Advancing runtime emits sequence 2 -> consumer receives fresh truth
        Assert.True(bridge.TickAndIsClean(200.0));
        var second = subscriber.PollAndNotify();
        Assert.NotNull(second);
        Assert.Equal(2, notifications);
    }

    [Fact]
    public async Task JobDeckHost_ConnectsToMaelstromDataServiceSubscriberEndToEnd()
    {
        var tempRoot = Path.Combine(Path.GetTempPath(), "maelstrom-host-ds-" + Guid.NewGuid().ToString("N"));
        Directory.CreateDirectory(tempRoot);
        try
        {
            await using var scheduler = new OperationScheduler(tempRoot, Path.Combine(tempRoot, "locks"));
            await using var host = new JobDeckHost(tempRoot, scheduler);
            var reply = host.Handle(new JobDeckRequest("data-service", System.Text.Json.JsonSerializer.SerializeToElement(new { })));
            Assert.True(reply.Ok);
            string json = System.Text.Json.JsonSerializer.Serialize(reply.Result);
            Assert.Contains("\"connected\":true", json);
            Assert.Contains("data_service_first", json);
            Assert.Contains("timers.energy_regen_per_min", json);
        }
        finally
        {
            if (Directory.Exists(tempRoot)) Directory.Delete(tempRoot, true);
        }
    }

    [Fact]
    public void HotTelemetryStruct_ReadsZeroAllocFromRustFfi()
    {
        using var bridge = new MaelstromRustBridge();
        Assert.True(bridge.TickAndIsClean(125.0));

        Assert.True(bridge.ReadHotTelemetry(out var hot));
        Assert.True(hot.Sequence >= 1);
        Assert.Equal(125.0, hot.TimestampMs);
        Assert.True(hot.IsClean);
        Assert.True(hot.HomeTeleportReady);
        Assert.True(hot.EnergyRegenPerMin >= 0.1);
        Assert.True(hot.RecommendedTickMs > 0);
    }

    [Fact]
    public void InteractionLayer_AllowsFrontendByDefaultAndGatesBackendPerGame()
    {
        var generic = new MaelstromUnifiedHost.BackendInteractionPolicy("generic");
        Assert.True(MaelstromUnifiedHost.AuthorizeInteraction(
            MaelstromUnifiedHost.InteractionChannel.FrontendUi, generic, buildHashMatched: false).Allowed);
        Assert.False(MaelstromUnifiedHost.AuthorizeInteraction(
            MaelstromUnifiedHost.InteractionChannel.BackendMemoryRead, generic).Allowed);
        Assert.False(MaelstromUnifiedHost.AuthorizeInteraction(
            MaelstromUnifiedHost.InteractionChannel.PacketOrBinaryInjection,
            MaelstromUnifiedHost.BackendInteractionPolicy.W101ExceptionDefault()).Allowed);

        var w101 = MaelstromUnifiedHost.BackendInteractionPolicy.W101ExceptionDefault();
        Assert.True(MaelstromUnifiedHost.AuthorizeInteraction(
            MaelstromUnifiedHost.InteractionChannel.BackendMemoryRead, w101).Allowed);
        Assert.False(MaelstromUnifiedHost.AuthorizeInteraction(
            MaelstromUnifiedHost.InteractionChannel.BackendHook, w101, buildHashMatched: false).Allowed);
    }

    [Fact]
    public async Task UiTreeObservation_StreamsIntoDataServiceTriggersAndTimerFacts()
    {
        var tempRoot = Path.Combine(Path.GetTempPath(), "maelstrom-uitree-ds-" + Guid.NewGuid().ToString("N"));
        Directory.CreateDirectory(tempRoot);
        try
        {
            await using var scheduler = new OperationScheduler(tempRoot, Path.Combine(tempRoot, "locks"));
            await using var host = new JobDeckHost(tempRoot, scheduler);
            var ticks = DateTime.UtcNow.Ticks;
            var reading = new W101UiTreeResult(
                SchemaVersion: 1,
                RunId: "run-1",
                Operation: W101UiTreeOperation.Version,
                SourceSha256: WizwalkerOperation.SourceSha256,
                Target: new WizwalkerTarget(58724, 1, ticks, "Wizard101", "WizardGraphicalClient.exe", "12fe6958"),
                Status: "observed",
                Code: "ok",
                Loading: false,
                States: new() { ["interactionPrompt"] = true, ["dialogue"] = false, ["menu"] = false, ["nativeIdle"] = true },
                ObservedUtcTicks: ticks,
                StatesObservedUtcTicks: ticks,
                DurationMs: 25,
                CleanupConfirmed: true,
                HookRestored: true,
                LoadingSamples: 1,
                TreeSamples: 3,
                TreeFailures: 0,
                StableStates: new() { ["interactionPrompt"] = true, ["dialogue"] = false, ["menu"] = false, ["nativeIdle"] = true },
                InteractionTitle: "Wooden Chest",
                StableInteractionTitle: "Wooden Chest");

            var facts = host.IngestUiTreeObservation(reading);
            Assert.NotNull(facts);
            Assert.True(facts!.Values.TryGetValue("world.wooden_chest_observed", out var chest) && chest.GetBoolean());
            Assert.True(facts.Values.ContainsKey("energy.regen_per_min"));
            Assert.True(facts.Values.ContainsKey("teleport.home_ready"));
        }
        finally
        {
            if (Directory.Exists(tempRoot)) Directory.Delete(tempRoot, true);
        }
    }

    [Fact]
    public async Task MultipleObservationSubscribers_TailSameStreamConcurrentlyIntoJobDeckHosts()
    {
        var tempRoot = Path.Combine(Path.GetTempPath(), "maelstrom-multi-sub-" + Guid.NewGuid().ToString("N"));
        var opDir = Path.Combine(tempRoot, "op-1");
        Directory.CreateDirectory(opDir);
        try
        {
            var obsPath = Path.Combine(opDir, "ui-observations.jsonl");
            using var writer = new StreamWriter(new FileStream(obsPath, FileMode.CreateNew, FileAccess.Write, FileShare.ReadWrite | FileShare.Delete))
            {
                AutoFlush = true
            };

            var ticks = DateTime.UtcNow.Ticks;
            await writer.WriteLineAsync($"{{\"kind\":\"loading\",\"observedUtcTicks\":{ticks},\"loading\":false}}");
            await writer.WriteLineAsync($"{{\"kind\":\"tree\",\"observedUtcTicks\":{ticks + 10},\"statesObservedUtcTicks\":{ticks + 5},\"states\":{{\"interactionPrompt\":true,\"dialogue\":false,\"menu\":false,\"nativeIdle\":true}},\"stableStates\":{{\"interactionPrompt\":true,\"dialogue\":false,\"menu\":false,\"nativeIdle\":true}},\"interactionTitle\":\"Wooden Chest\",\"stableInteractionTitle\":\"Wooden Chest\"}}");

            await using var schedulerA = new OperationScheduler(Path.Combine(tempRoot, "a"), Path.Combine(tempRoot, "locks-a"));
            await using var schedulerB = new OperationScheduler(Path.Combine(tempRoot, "b"), Path.Combine(tempRoot, "locks-b"));
            await using var hostA = new JobDeckHost(Path.Combine(tempRoot, "a"), schedulerA);
            await using var hostB = new JobDeckHost(Path.Combine(tempRoot, "b"), schedulerB);

            var subA = new W101ObservationSubscriber(opDir);
            var subB = new W101ObservationSubscriber(opDir);
            var subC = new W101ObservationSubscriber(opDir);

            Assert.Equal(1, subA.PollInto(hostA));
            Assert.Equal(1, subB.PollInto(hostB));
            var observedByC = new List<W101UiTreeResult>();
            Assert.Equal(1, subC.PollOnce(observedByC.Add));
            Assert.Single(observedByC);
            Assert.Equal("Wooden Chest", observedByC[0].StableInteractionTitle);
            Assert.False(subC.LatestLoading);

            // Second poll with no new lines emits 0 without duplicating
            Assert.Equal(0, subA.PollInto(hostA));
            Assert.Equal(0, subB.PollInto(hostB));

            // Writer appends another tree sample while all 3 subscribers are attached
            await writer.WriteLineAsync($"{{\"kind\":\"tree\",\"observedUtcTicks\":{ticks + 20},\"statesObservedUtcTicks\":{ticks + 15},\"states\":{{\"interactionPrompt\":true,\"dialogue\":false,\"menu\":false,\"nativeIdle\":true}},\"stableStates\":{{\"interactionPrompt\":true,\"dialogue\":false,\"menu\":false,\"nativeIdle\":true}},\"interactionTitle\":\"Silver Chest\",\"stableInteractionTitle\":\"Silver Chest\"}}");

            Assert.Equal(1, subA.PollInto(hostA));
            Assert.Equal(1, subB.PollInto(hostB));
            Assert.Equal(1, subC.PollOnce(observedByC.Add));
            Assert.Equal(2, observedByC.Count);
            Assert.Equal("Silver Chest", observedByC[1].StableInteractionTitle);
            Assert.Contains(opDir, W101ObservationSubscriber.DiscoverActiveStreams(tempRoot));
        }
        finally
        {
            if (Directory.Exists(tempRoot)) Directory.Delete(tempRoot, true);
        }
    }

    [Fact]
    public async Task StructuredObservationEvents_AndFactsSubscribeCli_PersistTimestampedJsonlAndDataServiceFacts()
    {
        var tempRoot = Path.Combine(Path.GetTempPath(), "maelstrom-cli-sub-" + Guid.NewGuid().ToString("N"));
        var opDir = Path.Combine(tempRoot, "operations", "op-live");
        Directory.CreateDirectory(opDir);
        try
        {
            var obsPath = Path.Combine(opDir, "ui-observations.jsonl");
            var ticks = DateTime.UtcNow.Ticks;
            await File.WriteAllLinesAsync(obsPath, new[]
            {
                $"{{\"kind\":\"loading\",\"observedUtcTicks\":{ticks},\"loading\":false}}",
                $"{{\"kind\":\"tree\",\"observedUtcTicks\":{ticks + 10},\"statesObservedUtcTicks\":{ticks + 5},\"states\":{{\"interactionPrompt\":true,\"dialogue\":false,\"menu\":false,\"nativeIdle\":true}},\"stableStates\":{{\"interactionPrompt\":true,\"dialogue\":false,\"menu\":false,\"nativeIdle\":true}},\"interactionTitle\":\"Wooden Chest\",\"stableInteractionTitle\":\"Wooden Chest\"}}"
            });

            // 1. JobDeckHost auto-discovery + structured JSONL persistence
            await using var scheduler = new OperationScheduler(tempRoot, Path.Combine(tempRoot, "locks"));
            await using var host = new JobDeckHost(tempRoot, scheduler);
            var hostLog = Path.Combine(tempRoot, "host.events.jsonl");
            Assert.True(host.DiscoverAndAttachActiveStream(hostLog, tempRoot));
            var events = host.PollSubscribedObservations();
            Assert.Equal(2, events.Count);
            Assert.Equal("loading", events[0].Kind);
            Assert.Equal("tree", events[1].Kind);
            Assert.True(events[1].SubscriberUtcTicks >= events[1].SourceObservedUtcTicks);
            Assert.NotNull(events[1].Facts);
            Assert.True(events[1].Facts!.ContainsKey("energy.regen_per_min"));
            Assert.True(events[1].Facts!.ContainsKey("world.wooden_chest_observed"));
            Assert.True(File.Exists(hostLog));
            Assert.Equal(2, (await File.ReadAllLinesAsync(hostLog)).Length);

            // 2. --cli facts-subscribe parses & writes structured output + default .events.jsonl
            var reportOut = Path.Combine(tempRoot, "subscribe-report.json");
            var parsed = MaelstromCli.Parse(new[]
            {
                "--cli", "facts-subscribe",
                "--output", reportOut,
                "--data-root", tempRoot,
                "--stream-dir", opDir,
                "--duration-seconds", "1"
            }, tempRoot);
            Assert.Equal("facts-subscribe", parsed.Command);
            Assert.Equal(Path.ChangeExtension(reportOut, ".events.jsonl"), parsed.LogJsonl);

            using var err = new StringWriter();
            var exitCode = await MaelstromCli.RunAsync(new[]
            {
                "--cli", "facts-subscribe",
                "--output", reportOut,
                "--data-root", tempRoot,
                "--stream-dir", opDir,
                "--duration-seconds", "1"
            }, err);
            Assert.True(exitCode == 0, $"Exit {exitCode}: {err}");
            Assert.True(File.Exists(reportOut));
            Assert.True(File.Exists(parsed.LogJsonl!));
            var reportText = await File.ReadAllTextAsync(reportOut);
            Assert.Contains("\"eventsCount\": 2", reportText);
            Assert.Contains("\"treeSamples\": 1", reportText);
            Assert.Contains("energy.regen_per_min", reportText);
        }
        finally
        {
            if (Directory.Exists(tempRoot)) Directory.Delete(tempRoot, true);
        }
    }

    [Fact]
    public async Task GroundingSubscriber_TieredClockGoesQuietWhenSatisfiedAndInvalidatesOnTransition()
    {
        var tempRoot = Path.Combine(Path.GetTempPath(), "maelstrom-grounding-" + Guid.NewGuid().ToString("N"));
        Directory.CreateDirectory(tempRoot);
        try
        {
            var obsPath = Path.Combine(tempRoot, "ui-observations.jsonl");
            using var writer = new StreamWriter(new FileStream(obsPath, FileMode.CreateNew, FileAccess.Write, FileShare.ReadWrite | FileShare.Delete))
            {
                AutoFlush = true
            };

            var ticks = DateTime.UtcNow.Ticks;
            int energyTicks = 0;
            var clock = new TierClockConfig(ReflexMs: 16, ShortTermMs: 250, LongTermMs: 2000, MaxGroundingStalenessMs: 5000);
            var subscriber = new W101GroundingSubscriber(
                tempRoot,
                clock,
                energyRegenTick: (_, _) => energyTicks++);

            // 1. Loading enters (true) then exits (false) -> TransitionEpoch advances & marks post-transition pending
            await writer.WriteLineAsync($"{{\"kind\":\"loading\",\"observedUtcTicks\":{ticks},\"loading\":true}}");
            await writer.WriteLineAsync($"{{\"kind\":\"loading\",\"observedUtcTicks\":{ticks + 10},\"loading\":false}}");
            await writer.WriteLineAsync($"{{\"kind\":\"tree\",\"observedUtcTicks\":{ticks + 20},\"statesObservedUtcTicks\":{ticks + 15},\"states\":{{\"interactionPrompt\":true,\"dialogue\":false,\"menu\":false,\"nativeIdle\":true}},\"stableStates\":{{\"interactionPrompt\":true,\"dialogue\":false,\"menu\":false,\"nativeIdle\":true}},\"interactionTitle\":\"Commons\",\"stableInteractionTitle\":\"Commons\"}}");

            var logPath = Path.Combine(tempRoot, "grounding.jsonl");
            var snap1 = subscriber.Step(0, jsonlSinkPath: logPath);
            Assert.True(snap1.Grounded);
            Assert.False(snap1.PendingPostTransition);
            Assert.Equal("Commons", snap1.Location);
            Assert.Contains("location:Commons", snap1.MetaTags);
            Assert.Equal(1, snap1.ShortTermRuns);
            Assert.Equal(1, energyTicks);

            // 2. Subsequent ShortTerm tick stays quiet because current epoch is already grounded & fresh
            var snap2 = subscriber.Step(300);
            Assert.Equal(1, snap2.ShortTermRuns);

            // 3. Energy reaches 100% -> LongTerm energy regen monitor goes quiet even past 2000ms interval
            subscriber.UpdateEnergyPercent(100.0);
            var snap3 = subscriber.Step(2500);
            Assert.False(snap3.EnergyRegenMonitorActive);
            Assert.Equal(1, energyTicks);

            // 4. Energy drops below 100% -> LongTerm energy regen monitor wakes back up
            subscriber.UpdateEnergyPercent(85.0);
            var snap4 = subscriber.Step(2600);
            Assert.True(snap4.EnergyRegenMonitorActive);
            Assert.Equal(2, energyTicks);

            // 5. On-demand "where am I" request wakes ShortTerm immediately
            subscriber.RequestWhereAmI();
            var snap5 = subscriber.Step(2620);
            Assert.Equal(2, snap5.ShortTermRuns);
            Assert.True(File.Exists(logPath));
        }
        finally
        {
            if (Directory.Exists(tempRoot)) Directory.Delete(tempRoot, true);
        }
    }

    [Fact]
    public void TemplateButtonFinder_LocatesLabeledButtonAcrossResolutionScaleAndPositionChanges()
    {
        using var template = new System.Drawing.Bitmap(32, 16);
        using (var g = System.Drawing.Graphics.FromImage(template))
        {
            g.Clear(System.Drawing.Color.FromArgb(30, 40, 90));
            g.FillRectangle(System.Drawing.Brushes.Gold, 4, 4, 24, 8);
            g.FillEllipse(System.Drawing.Brushes.Crimson, 12, 5, 8, 6);
        }

        // Frame at different resolution (640x360) with button moved to (420, 250) and scaled to 1.25x (40x20)
        using var frame = new System.Drawing.Bitmap(640, 360);
        using (var g = System.Drawing.Graphics.FromImage(frame))
        {
            g.Clear(System.Drawing.Color.FromArgb(18, 22, 28));
            g.InterpolationMode = System.Drawing.Drawing2D.InterpolationMode.Bilinear;
            g.DrawImage(template, new System.Drawing.Rectangle(420, 250, 40, 20));
        }

        // Even with a wrong stale hint region, full-frame fallback locates the scaled/moved button
        var match = TemplateButtonFinder.Find(
            frame,
            template,
            "play-button",
            hintRegion: new System.Drawing.Rectangle(0, 0, 80, 80),
            minConfidence: 0.85);

        Assert.NotNull(match);
        Assert.Equal("play-button", match!.Label);
        Assert.Equal(1.25, match.Scale, 2);
        Assert.InRange(match.PixelBounds.X, 417, 423);
        Assert.InRange(match.PixelBounds.Y, 247, 253);
        Assert.True(match.Confidence >= 0.85);

        // Absent button must return null
        using var blank = new System.Drawing.Bitmap(320, 180);
        using (var g = System.Drawing.Graphics.FromImage(blank)) g.Clear(System.Drawing.Color.DimGray);
        Assert.Null(TemplateButtonFinder.Find(blank, template, "play-button"));
    }

    [Fact]
    public void ContextAnchorRegistry_AndScreenBoundedLoop_AdaptToResizeAndStopOnScreenPredicate()
    {
        using var template = new System.Drawing.Bitmap(24, 12);
        using (var g = System.Drawing.Graphics.FromImage(template))
        {
            g.Clear(System.Drawing.Color.Navy);
            g.FillRectangle(System.Drawing.Brushes.Gold, 3, 3, 18, 6);
        }

        System.Drawing.Bitmap MakeFrame(int w, int h, int bx, int by, int bw, int bh)
        {
            var bmp = new System.Drawing.Bitmap(w, h);
            using var g = System.Drawing.Graphics.FromImage(bmp);
            g.Clear(System.Drawing.Color.FromArgb(20, 20, 24));
            g.DrawImage(template, new System.Drawing.Rectangle(bx, by, bw, bh));
            return bmp;
        }

        var registry = new ContextAnchorRegistry();
        long epoch = 1;
        bool predicateMet = false;
        int dispatched = 0;

        // 1. Run loop at 320x180 -> resolves anchor, dispatches once, stops immediately when predicate becomes true
        var result1 = ScreenBoundedActionLoop.Run(
            context: "fairgrounds",
            label: "play-button",
            registry: registry,
            captureFrame: () => MakeFrame(320, 180, 200, 120, 24, 12),
            template: template,
            currentEpoch: () => epoch,
            isLoading: () => false,
            dispatchAtAnchor: (anchor, _) =>
            {
                dispatched++;
                Assert.InRange(anchor.PixelBounds.X, 198, 202);
                predicateMet = true;
                return true;
            },
            untilSatisfied: _ => predicateMet);

        Assert.True(result1.Satisfied);
        Assert.Equal("screen-predicate-satisfied", result1.Reason);
        Assert.Equal(1, dispatched);
        Assert.Equal(1, registry.Count);

        // 2. Resolution changes to 640x360 and button moves/scales -> registry re-acquires automatically
        predicateMet = false;
        var result2 = ScreenBoundedActionLoop.Run(
            context: "fairgrounds",
            label: "play-button",
            registry: registry,
            captureFrame: () => MakeFrame(640, 360, 480, 260, 30, 15),
            template: template,
            currentEpoch: () => epoch,
            isLoading: () => false,
            dispatchAtAnchor: (anchor, _) =>
            {
                Assert.Equal(new System.Drawing.Size(640, 360), anchor.FrameSize);
                Assert.InRange(anchor.PixelBounds.X, 476, 484);
                predicateMet = true;
                return true;
            },
            untilSatisfied: _ => predicateMet);

        Assert.True(result2.Satisfied);
        Assert.Equal(1, result2.StepsExecuted);

        // 3. Loading screen starts -> loop aborts immediately without dispatching
        var aborted = ScreenBoundedActionLoop.Run(
            context: "fairgrounds",
            label: "play-button",
            registry: registry,
            captureFrame: () => MakeFrame(640, 360, 480, 260, 30, 15),
            template: template,
            currentEpoch: () => epoch,
            isLoading: () => true,
            dispatchAtAnchor: (_, _) => true,
            untilSatisfied: _ => false);

        Assert.False(aborted.Satisfied);
        Assert.Equal("aborted-loading-entered", aborted.Reason);
        Assert.Equal(0, aborted.StepsExecuted);
    }

    [Fact]
    public async Task MaelstromVisionEngine_RoutesOcrLabelLookupAndWhereAmIGrounding()
    {
        var engine = new ProjectMaelstrom.Vision.MaelstromVisionEngine();

        using var frame = new System.Drawing.Bitmap(400, 200);
        using (var g = System.Drawing.Graphics.FromImage(frame))
        {
            g.Clear(System.Drawing.Color.White);
            g.TextRenderingHint = System.Drawing.Text.TextRenderingHint.AntiAliasGridFit;
            using var font = new System.Drawing.Font("Segoe UI", 28, System.Drawing.FontStyle.Bold);
            g.DrawString("COMMONS", font, System.Drawing.Brushes.Black, new System.Drawing.PointF(90, 4));
            g.DrawString("PLAY", font, System.Drawing.Brushes.Black, new System.Drawing.PointF(140, 115));
        }

        if (engine.Ocr.IsAvailable)
        {
            var raw = await engine.Ocr.RecognizeAsync(frame);
            var playWord = await engine.FindControlByLabelAsync(frame, "PLAY");
            Assert.True(playWord is not null, $"OCR read: '{raw.Text}' ({raw.Words.Count} words)");
            Assert.InRange(playWord!.PixelBounds.Y, 100, 180);

            var grounded = await engine.ProbeWhereAmIAsync(tree: null, frame: frame);
            Assert.NotNull(grounded);
            Assert.Contains("COMMONS", grounded!.Location, StringComparison.OrdinalIgnoreCase);
            Assert.Contains("windows-media-ocr", grounded.Source);
        }
        else
        {
            // Fallback route when OS OCR language pack is unavailable
            var ticks = DateTime.UtcNow.Ticks;
            var tree = new W101UiTreeResult(
                1, "r1", W101UiTreeOperation.Version, string.Empty,
                new WizwalkerTarget(1, 1, ticks, "WizardGraphicalClient", string.Empty, string.Empty),
                "observed", "ok", false,
                new() { ["nativeIdle"] = true }, ticks, ticks, 0, true, true, 1, 1, 0,
                new() { ["nativeIdle"] = true },
                InteractionTitle: "Commons", StableInteractionTitle: "Commons");
            var grounded = await engine.ProbeWhereAmIAsync(tree, frame);
            Assert.NotNull(grounded);
            Assert.Equal("Commons", grounded!.Location);
        }
    }

    [Fact]
    public async Task MaelstromVisionVlm_AndDesktopUiAutomation_ParseCoordinatesAndInspectSafeHandles()
    {
        var (pt, parsedLabel) = ProjectMaelstrom.Vision.MaelstromVisionVlm.TryParseGroundingPayload("{\"x\": 0.42, \"y\": 0.78, \"label\": \"PLAY\"}");
        Assert.NotNull(pt);
        Assert.Equal(0.42f, pt!.Value.X, 2);
        Assert.Equal(0.78f, pt.Value.Y, 2);
        Assert.Equal("PLAY", parsedLabel);
        Assert.Null(ProjectMaelstrom.Vision.MaelstromVisionVlm.TryParseNormalizedPoint("{\"x\": 1.5, \"y\": 0.5}"));
        Assert.Empty(ProjectMaelstrom.Vision.DesktopUiAutomation.InspectChildControls(0));
        Assert.Null(ProjectMaelstrom.Vision.DesktopUiAutomation.FindControlByText(0, "Play"));

        var engine = new ProjectMaelstrom.Vision.MaelstromVisionEngine();
        using var tpl = new System.Drawing.Bitmap(20, 10);
        using (var g = System.Drawing.Graphics.FromImage(tpl))
        {
            g.Clear(System.Drawing.Color.DarkBlue);
            g.FillRectangle(System.Drawing.Brushes.Gold, 3, 3, 14, 4);
        }
        using var frame = new System.Drawing.Bitmap(160, 90);
        using (var g = System.Drawing.Graphics.FromImage(frame))
        {
            g.Clear(System.Drawing.Color.Black);
            g.DrawImage(tpl, new System.Drawing.Rectangle(90, 50, 20, 10));
        }

        var resolved = await engine.ResolveControlAsync(0, frame, "PLAY", template: tpl, context: "menu", transitionEpoch: 1);
        Assert.NotNull(resolved);
        Assert.Equal("tier2-template-anchor", resolved!.TierRoute);
    }

    [Fact]
    public async Task MaelstromVisionEngine_PublishesToDataServiceAndSubscribers()
    {
        using var bridge = new MaelstromRustBridge();
        using var dataSub = new MaelstromUnifiedHost.MaelstromDataSubscriber(bridge);
        JobFacts? latestFacts = null;
        dataSub.Subscribe(f => latestFacts = f);

        var visionEvents = new List<ProjectMaelstrom.Vision.VisionObservationEvent>();
        var engine = new ProjectMaelstrom.Vision.MaelstromVisionEngine(dataService: bridge, dataSubscriber: dataSub);
        engine.Subscribe(visionEvents.Add);

        using var tpl = new System.Drawing.Bitmap(20, 10);
        using (var g = System.Drawing.Graphics.FromImage(tpl))
        {
            g.Clear(System.Drawing.Color.DarkBlue);
            g.FillRectangle(System.Drawing.Brushes.Gold, 3, 3, 14, 4);
        }
        using var frame = new System.Drawing.Bitmap(160, 90);
        using (var g = System.Drawing.Graphics.FromImage(frame))
        {
            g.Clear(System.Drawing.Color.Black);
            g.DrawImage(tpl, new System.Drawing.Rectangle(90, 50, 20, 10));
        }

        var resolved = await engine.ResolveControlAsync(0, frame, "PLAY", template: tpl, context: "menu", transitionEpoch: 1);
        Assert.NotNull(resolved);
        Assert.Single(visionEvents);
        Assert.Equal("PLAY", visionEvents[0].Label);
        Assert.NotNull(latestFacts);
        Assert.Equal("maelstrom.data-service", latestFacts!.Source);
    }

    [Fact]
    public void EntityTrackletRegistry_TracksMovingEnemyAndPredictsVelocity()
    {
        using var bridge = new MaelstromRustBridge();
        var visionEvents = new List<ProjectMaelstrom.Vision.VisionObservationEvent>();
        var engine = new ProjectMaelstrom.Vision.MaelstromVisionEngine(dataService: bridge);
        engine.Subscribe(visionEvents.Add);

        long t0 = DateTime.UtcNow.Ticks;
        var t1 = engine.TrackEntity("lost-soul", new System.Drawing.RectangleF(0.20f, 0.40f, 0.08f, 0.12f), 0.92, t0);
        Assert.Equal(1, t1.HitCount);

        // Enemy moves +0.10 normalized X over 500 ms -> velocity ~ +0.20/sec
        long t500 = t0 + TimeSpan.FromMilliseconds(500).Ticks;
        var t2 = engine.TrackEntity("lost-soul", new System.Drawing.RectangleF(0.30f, 0.40f, 0.08f, 0.12f), 0.95, t500);
        Assert.Equal(t1.TrackId, t2.TrackId);
        Assert.Equal(2, t2.HitCount);
        Assert.InRange(t2.VelocityPerSecond.X, 0.18f, 0.22f);

        // Predict 500 ms ahead from center (0.34, 0.46) -> ~ (0.44, 0.46)
        var predicted = t2.PredictCenter(500);
        Assert.InRange(predicted.X, 0.42f, 0.46f);
        Assert.Equal(2, visionEvents.Count);
        Assert.Equal("tier2-entity-track", visionEvents[1].Route);
    }

    [Fact]
    public async Task ContextAnchorRegistry_DistillPatchFromPoint_FeedsTier2TemplateLookupWithoutVlm()
    {
        using var registry = new ContextAnchorRegistry();
        using var frame = new System.Drawing.Bitmap(200, 120);
        using (var g = System.Drawing.Graphics.FromImage(frame))
        {
            g.Clear(System.Drawing.Color.FromArgb(15, 20, 30));
            g.FillRectangle(System.Drawing.Brushes.Gold, 110, 60, 24, 16);
            g.FillEllipse(System.Drawing.Brushes.Crimson, 118, 64, 8, 8);
        }

        // Simulate one-shot VLM/teaching point -> distilled into Tier 2 template cache
        var distilled = registry.DistillPatchFromPoint("navigation", "CommonsGate", frame, new System.Drawing.PointF(122f / 200f, 68f / 120f), transitionEpoch: 1);
        Assert.NotNull(distilled);
        Assert.True(registry.TryGetDistilledTemplate("navigation", "CommonsGate", out var tpl));
        Assert.NotNull(tpl);

        // Next lookup resolves via Tier 2 template anchor on a shifted frame with VLM disabled
        var engine = new ProjectMaelstrom.Vision.MaelstromVisionEngine(anchors: registry);
        using var shiftedFrame = new System.Drawing.Bitmap(200, 120);
        using (var g = System.Drawing.Graphics.FromImage(shiftedFrame))
        {
            g.Clear(System.Drawing.Color.FromArgb(15, 20, 30));
            g.FillRectangle(System.Drawing.Brushes.Gold, 50, 30, 24, 16);
            g.FillEllipse(System.Drawing.Brushes.Crimson, 58, 34, 8, 8);
        }

        var hit = await engine.ResolveControlAsync(0, shiftedFrame, "CommonsGate", template: null, context: "navigation", transitionEpoch: 2, allowVlm: false);
        Assert.NotNull(hit);
        Assert.Equal("tier2-template-anchor", hit!.TierRoute);

        var parsedWp = ProjectMaelstrom.Vision.MaelstromVisionVlm.TryParseWaypointProposal(
            "{\"destination\":\"WizardCity/Commons\",\"x\":0.6,\"y\":0.55,\"intent\":\"travel\",\"rationale\":\"spiral door\"}",
            "qwen2.5vl:3b",
            120.0);
        Assert.Equal("WizardCity/Commons", parsedWp.DestinationNode);
        Assert.Equal("travel", parsedWp.ActionIntent);
        Assert.NotNull(parsedWp.NormalizedPoint);
    }

    [Fact]
    public async Task DataHub_AndCapabilityRouter_EnforceOwnerBorrowerFreshnessAndRouteCapabilities()
    {
        using var bridge = new MaelstromRustBridge();
        using var sub = new MaelstromUnifiedHost.MaelstromDataSubscriber(bridge);
        using var hub = new ProjectMaelstrom.Data.MaelstromDataHub(bridge: bridge, subscriber: sub, maxStalenessMs: 5000);
        var router = new ProjectMaelstrom.Routing.MaelstromCapabilityRouter(hub);

        using var tpl = new System.Drawing.Bitmap(20, 10);
        using (var g = System.Drawing.Graphics.FromImage(tpl))
        {
            g.Clear(System.Drawing.Color.Navy);
            g.FillRectangle(System.Drawing.Brushes.Gold, 3, 3, 14, 4);
        }
        using var frame = new System.Drawing.Bitmap(160, 90);
        using (var g = System.Drawing.Graphics.FromImage(frame))
        {
            g.Clear(System.Drawing.Color.Black);
            g.DrawImage(tpl, new System.Drawing.Rectangle(90, 50, 20, 10));
        }

        // 1. Before any fresh observation, action.bounded-click must refuse stale borrow
        bool clicked = false;
        var staleAttempt = await router.DispatchAsync(new ProjectMaelstrom.Routing.CapabilityRequest(
            "action.bounded-click", "menu", "PLAY", Frame: frame, Template: tpl,
            DispatchAtAnchor: (_, _) => { clicked = true; return true; },
            UntilSatisfied: _ => clicked));
        Assert.False(staleAttempt.Executed);
        Assert.Equal("stale-or-loading-borrow", staleAttempt.Reason);
        Assert.False(clicked);

        // 2. Vision resolves -> publishes fresh truth into DataHub -> learn.distill + action.bounded-click succeed
        var resolveOutcome = await router.DispatchAsync(new ProjectMaelstrom.Routing.CapabilityRequest(
            "vision.resolve", "menu", "PLAY", Frame: frame, Template: tpl));
        Assert.True(resolveOutcome.Executed);

        var actionOutcome = await router.DispatchAsync(new ProjectMaelstrom.Routing.CapabilityRequest(
            "action.bounded-click", "menu", "PLAY", Frame: frame, Template: tpl,
            DispatchAtAnchor: (_, _) => { clicked = true; return true; },
            UntilSatisfied: _ => clicked));
        Assert.True(actionOutcome.Executed);
        Assert.True(clicked);

        // 3. Loading transition invalidates borrow immediately
        hub.PublishLoadingTransition(true, DateTime.UtcNow.Ticks);
        var loadingBlocked = await router.DispatchAsync(new ProjectMaelstrom.Routing.CapabilityRequest(
            "action.bounded-click", "menu", "PLAY", Frame: frame, Template: tpl,
            DispatchAtAnchor: (_, _) => true,
            UntilSatisfied: _ => false));
        Assert.False(loadingBlocked.Executed);
        Assert.Equal("stale-or-loading-borrow", loadingBlocked.Reason);
    }

    [Fact]
    public async Task JobDeckHost_ExposesBorrowAndCapabilityRouterEndToEnd()
    {
        var tempRoot = Path.Combine(Path.GetTempPath(), "maelstrom-host-borrow-" + Guid.NewGuid().ToString("N"));
        Directory.CreateDirectory(tempRoot);
        try
        {
            await using var scheduler = new OperationScheduler(tempRoot, Path.Combine(tempRoot, "locks"));
            await using var host = new JobDeckHost(tempRoot, scheduler);

            var ticks = DateTime.UtcNow.Ticks;
            host.IngestUiTreeObservation(new W101UiTreeResult(
                1, "r1", W101UiTreeOperation.Version, string.Empty,
                new WizwalkerTarget(1, 1, ticks, "WizardGraphicalClient", string.Empty, string.Empty),
                "observed", "ok", false,
                new() { ["nativeIdle"] = true }, ticks, ticks, 0, true, true, 1, 1, 0,
                new() { ["nativeIdle"] = true },
                InteractionTitle: "Commons", StableInteractionTitle: "Commons"));

            var borrowReply = host.Handle(new JobDeckRequest("borrow", System.Text.Json.JsonSerializer.SerializeToElement(new { })));
            Assert.True(borrowReply.Ok);
            string borrowJson = System.Text.Json.JsonSerializer.Serialize(borrowReply.Result);
            Assert.Contains("\"Loading\":false", borrowJson);

            var capReply = host.Handle(new JobDeckRequest("route-capability", System.Text.Json.JsonSerializer.SerializeToElement(new
            {
                capability = "vision.ground",
                context = "deck"
            })));
            Assert.True(capReply.Ok);

            var catalogReply = host.Handle(new JobDeckRequest("capability-catalog", System.Text.Json.JsonSerializer.SerializeToElement(new { })));
            Assert.True(catalogReply.Ok);
            string catalogJson = System.Text.Json.JsonSerializer.Serialize(catalogReply.Result);
            Assert.Contains("vision.track", catalogJson);
            Assert.Contains("action.bounded-click", catalogJson);
            Assert.Contains("nav.propose", catalogJson);
            Assert.Contains("learn.distill", catalogJson);
            Assert.Contains("data.borrow", catalogJson);

            // Track an entity through the registry-backed router
            var hub = new ProjectMaelstrom.Data.MaelstromDataHub();
            var router = new ProjectMaelstrom.Routing.MaelstromCapabilityRouter(hub);
            var trackOutcome = await router.DispatchAsync(new ProjectMaelstrom.Routing.CapabilityRequest(
                "vision.track",
                "world",
                "lost-soul",
                TrackBounds: new System.Drawing.RectangleF(0.25f, 0.35f, 0.08f, 0.12f)));
            Assert.True(trackOutcome.Executed);
            Assert.StartsWith("tracked:lost-soul-", trackOutcome.Reason);
        }
        finally
        {
            if (Directory.Exists(tempRoot)) Directory.Delete(tempRoot, true);
        }
    }

    [Fact]
    public async Task OnboardingRegistry_ImportsFlexibleRoutesAnchorsAndCapabilities()
    {
        var onboarding = new ProjectMaelstrom.Onboarding.OnboardingRegistry();

        // 1. Auto-detects JSON with flexible aliases and CSV/newline waypoint formats
        var jsonBundle = onboarding.ImportRoute(
            "[{\"posX\":12.5,\"posY\":34.0,\"area\":\"Commons\",\"name\":\"Bartleby\"},[50,60]]",
            defaultZone: "WizardCity");
        Assert.Equal(2, jsonBundle.Nodes.Count);
        Assert.Equal("Commons/Bartleby", jsonBundle.CandidateNodeNames[0]);
        Assert.Equal("WizardCity/wp-2", jsonBundle.CandidateNodeNames[1]);

        var csvBundle = onboarding.ImportRoute("10.5, 20.5, 0, Fountain\n30, 40", defaultZone: "Town");
        Assert.Equal(2, csvBundle.Nodes.Count);
        Assert.Equal("Town/Fountain", csvBundle.CandidateNodeNames[0]);

        // 2. Register fixed-resolution anchor -> distilled Tier 2 patch
        using var registry = new ContextAnchorRegistry();
        using var refFrame = new System.Drawing.Bitmap(800, 600);
        using (var g = System.Drawing.Graphics.FromImage(refFrame))
        {
            g.Clear(System.Drawing.Color.FromArgb(15, 20, 30));
            g.FillRectangle(System.Drawing.Brushes.Gold, 380, 440, 40, 20);
            g.FillEllipse(System.Drawing.Brushes.Crimson, 392, 444, 16, 12);
        }
        var norm = ProjectMaelstrom.Onboarding.OnboardingRegistry.AddAnchor(
            "bazaar", "buy-button", new System.Drawing.Size(800, 600), new System.Drawing.Point(400, 450), registry, refFrame);
        Assert.Equal(0.5f, norm.X, 2);
        Assert.Equal(0.75f, norm.Y, 2);
        Assert.True(registry.TryGetDistilledTemplate("bazaar", "buy-button", out _));

        // 3. Register a capability behind DataHub freshness gate
        using var hub = new ProjectMaelstrom.Data.MaelstromDataHub(new ProjectMaelstrom.Vision.MaelstromVisionEngine(anchors: registry));
        var router = new ProjectMaelstrom.Routing.MaelstromCapabilityRouter(hub);
        ProjectMaelstrom.Onboarding.OnboardingRegistry.AddCapability(
            router.Registry,
            new ProjectMaelstrom.Onboarding.CapabilityRegistration(
                Name: "custom.bazaar.buy",
                Group: "Custom",
                RequiresFreshBorrow: true,
                Description: "Onboarded bazaar buy check.",
                SyncHandler: (req, borrow) => new ProjectMaelstrom.Routing.CapabilityOutcome(true, req.Capability, "bazaar-ready", borrow)));

        var blocked = await router.DispatchAsync(new ProjectMaelstrom.Routing.CapabilityRequest("custom.bazaar.buy"));
        Assert.False(blocked.Executed);
        Assert.Equal("stale-or-loading-borrow", blocked.Reason);

        hub.PublishLoadingTransition(false, DateTime.UtcNow.Ticks);
        var allowed = await router.DispatchAsync(new ProjectMaelstrom.Routing.CapabilityRequest("custom.bazaar.buy"));
        Assert.True(allowed.Executed);
        Assert.Equal("bazaar-ready", allowed.Reason);

        // 4. Built-in onboard.route and onboard.templates capabilities work end-to-end
        var onboarded = await router.DispatchAsync(new ProjectMaelstrom.Routing.CapabilityRequest(
            "onboard.route", Context: "Krokotopia", RouteInput: "1, 2, 0, Oasis\n3, 4"));
        Assert.True(onboarded.Executed);
        Assert.Equal("onboarded:2-nodes", onboarded.Reason);

        var tplDir = Path.Combine(Path.GetTempPath(), "maelstrom-onboard-tpl-" + Guid.NewGuid().ToString("N"));
        Directory.CreateDirectory(tplDir);
        try
        {
            using var btn = new System.Drawing.Bitmap(24, 12);
            using (var g = System.Drawing.Graphics.FromImage(btn))
            {
                g.Clear(System.Drawing.Color.Navy);
                g.FillRectangle(System.Drawing.Brushes.Gold, 4, 3, 16, 6);
            }
            btn.Save(Path.Combine(tplDir, "confirm.png"), System.Drawing.Imaging.ImageFormat.Png);

            using var screen = new System.Drawing.Bitmap(200, 120);
            using (var g = System.Drawing.Graphics.FromImage(screen))
            {
                g.Clear(System.Drawing.Color.Black);
                g.DrawImage(btn, new System.Drawing.Rectangle(120, 70, 24, 12));
            }

            var tplOutcome = await router.DispatchAsync(new ProjectMaelstrom.Routing.CapabilityRequest(
                "onboard.templates", Context: "dialog", Frame: screen, AssetDirectory: tplDir));
            Assert.True(tplOutcome.Executed);
            Assert.Equal("onboarded:1-templates", tplOutcome.Reason);
            Assert.True(registry.TryGet("dialog", "confirm", out _));
        }
        finally
        {
            if (Directory.Exists(tplDir)) Directory.Delete(tplDir, true);
        }

        // Verify TryFindTemplateBgra safely returns false on invalid/undersized input
        Assert.False(MaelstromRustBridge.TryFindTemplateBgra([], 2, 2, [], 2, 2, 0.85, out _));
    }

    [Fact]
    public async Task OnboardingRegistry_SaveAndLoadPack_PersistsAnchorsTemplatesAndRoutes()
    {
        var packDir = Path.Combine(Path.GetTempPath(), "maelstrom-pack-" + Guid.NewGuid().ToString("N"));
        try
        {
            using var anchors = new ContextAnchorRegistry();
            using var frame = new System.Drawing.Bitmap(200, 120);
            using (var g = System.Drawing.Graphics.FromImage(frame))
            {
                g.Clear(System.Drawing.Color.Black);
                g.FillRectangle(System.Drawing.Brushes.Crimson, 10, 10, 50, 20);
                g.FillRectangle(System.Drawing.Brushes.Gold, 100, 60, 24, 12);
            }

            var engine = new ProjectMaelstrom.Vision.MaelstromVisionEngine(anchors: anchors);
            double hpRatio = engine.EstimateGaugeFillRatio(
                frame,
                new System.Drawing.RectangleF(10f / 200f, 10f / 120f, 100f / 200f, 20f / 120f),
                c => c.R > 150 && c.G < 80,
                label: "health-bar",
                context: "generic-rpg");
            Assert.InRange(hpRatio, 0.45, 0.55);

            ProjectMaelstrom.Onboarding.OnboardingRegistry.AddAnchor(
                "generic-rpg", "attack", new System.Drawing.Size(200, 120), new System.Drawing.Point(112, 66), anchors, frame);

            var route = new ProjectMaelstrom.Onboarding.OnboardingRegistry().ImportRoute("10, 20, 0, Boss", defaultZone: "Dungeon");
            var saved = ProjectMaelstrom.Onboarding.OnboardingRegistry.SavePack(packDir, "generic-rpg", anchors, routes: [route]);
            Assert.Single(saved.Anchors);
            Assert.Single(saved.Routes);

            using var restoredAnchors = new ContextAnchorRegistry();
            var loaded = ProjectMaelstrom.Onboarding.OnboardingRegistry.LoadPack(packDir, restoredAnchors);
            Assert.NotNull(loaded);
            Assert.True(restoredAnchors.TryGet("generic-rpg", "attack", out _));
            Assert.True(restoredAnchors.TryGetDistilledTemplate("generic-rpg", "attack", out _));

            // Also verify onboard.save-pack / onboard.load-pack via MaelstromCapabilityRouter
            using var hub = new ProjectMaelstrom.Data.MaelstromDataHub(new ProjectMaelstrom.Vision.MaelstromVisionEngine(anchors: anchors));
            var router = new ProjectMaelstrom.Routing.MaelstromCapabilityRouter(hub);
            var saveCap = await router.DispatchAsync(new ProjectMaelstrom.Routing.CapabilityRequest(
                "onboard.save-pack", Context: "generic-rpg", AssetDirectory: packDir));
            Assert.True(saveCap.Executed);

            using var hub2 = new ProjectMaelstrom.Data.MaelstromDataHub();
            var router2 = new ProjectMaelstrom.Routing.MaelstromCapabilityRouter(hub2);
            var loadCap = await router2.DispatchAsync(new ProjectMaelstrom.Routing.CapabilityRequest(
                "onboard.load-pack", Context: "generic-rpg", AssetDirectory: packDir));
            Assert.True(loadCap.Executed);
            Assert.True(hub2.Vision.Anchors.TryGet("generic-rpg", "attack", out _));
        }
        finally
        {
            if (Directory.Exists(packDir)) Directory.Delete(packDir, true);
        }
    }

    [Fact]
    public async Task CapabilityRouter_RejectsTransitionEpochChangedAfterBorrow()
    {
        using var registry = new ProjectMaelstrom.Utilities.ContextAnchorRegistry();
        using var hub = new ProjectMaelstrom.Data.MaelstromDataHub(new ProjectMaelstrom.Vision.MaelstromVisionEngine(anchors: registry));
        var router = new ProjectMaelstrom.Routing.MaelstromCapabilityRouter(hub);
        ProjectMaelstrom.Onboarding.OnboardingRegistry.AddCapability(
            router.Registry,
            new ProjectMaelstrom.Onboarding.CapabilityRegistration(
                Name: "custom.epoch.guard", Group: "Custom", RequiresFreshBorrow: true,
                Description: "Epoch guard check.",
                SyncHandler: (req, borrow) => new ProjectMaelstrom.Routing.CapabilityOutcome(true, req.Capability, "ready", borrow)));
        var expected = hub.Borrow().TransitionEpoch;
        hub.PublishLoadingTransition(true, DateTime.UtcNow.Ticks);
        hub.PublishLoadingTransition(false, DateTime.UtcNow.Ticks);
        Assert.NotEqual(expected, hub.Borrow().TransitionEpoch);
        var result = await router.DispatchAsync(new ProjectMaelstrom.Routing.CapabilityRequest(
            "custom.epoch.guard", ExpectedTransitionEpoch: expected));
        Assert.False(result.Executed);
        Assert.Equal("transition-epoch-changed", result.Reason);
    }

    [Fact]
    public async Task DataHub_DoesNotGroundOnUnknownVisionFallback()
    {
        using var registry = new ProjectMaelstrom.Utilities.ContextAnchorRegistry();
        using var hub = new ProjectMaelstrom.Data.MaelstromDataHub(new ProjectMaelstrom.Vision.MaelstromVisionEngine(anchors: registry));
        var ticks = DateTime.UtcNow.Ticks;
        var tree = new W101UiTreeResult(
            1, "unknown-probe", W101UiTreeOperation.Version, string.Empty,
            new WizwalkerTarget(1, 1, ticks, "WizardGraphicalClient", string.Empty, string.Empty),
            "observed", "ok", false, new(), ticks, ticks, 0, true, true, 1, 1, 0, new());
        var probe = await hub.Vision.ProbeWhereAmIAsync(tree, frame: null, token: default);
        Assert.NotNull(probe);
        Assert.Equal("unknown", probe!.Location);
        Assert.False(hub.Borrow().Grounded);
    }

    [Fact]
    public async Task JobDeckHost_CapabilityDtoCarriesGeometryAndRefusesUnrepresentablePredicates()
    {
        static string TinyPng()
        {
            using var bitmap = new System.Drawing.Bitmap(16, 16);
            using var stream = new MemoryStream();
            bitmap.Save(stream, System.Drawing.Imaging.ImageFormat.Png);
            return Convert.ToBase64String(stream.ToArray());
        }

        var tempRoot = Path.Combine(Path.GetTempPath(), "maelstrom-capability-dto-" + Guid.NewGuid().ToString("N"));
        Directory.CreateDirectory(tempRoot);
        try
        {
            await using var scheduler = new OperationScheduler(tempRoot, Path.Combine(tempRoot, "locks"));
            await using var host = new JobDeckHost(tempRoot, scheduler);
            var ticks = DateTime.UtcNow.Ticks;
            host.IngestUiTreeObservation(new W101UiTreeResult(
                1, "r1", W101UiTreeOperation.Version, string.Empty,
                new WizwalkerTarget(1, 1, ticks, "WizardGraphicalClient", string.Empty, string.Empty),
                "observed", "ok", false, new() { ["nativeIdle"] = true }, ticks, ticks, 0, true, true, 1, 1, 0,
                new() { ["nativeIdle"] = true }, InteractionTitle: "Commons", StableInteractionTitle: "Commons"));

            var trackReply = host.Handle(new JobDeckRequest("route-capability", System.Text.Json.JsonSerializer.SerializeToElement(new
            {
                capability = "vision.track",
                context = "world",
                label = "lost-soul",
                trackBounds = new { x = 0.25, y = 0.35, width = 0.08, height = 0.12 }
            })));
            Assert.True(trackReply.Ok);
            var track = Assert.IsType<ProjectMaelstrom.Routing.CapabilityOutcome>(trackReply.Result);
            Assert.True(track.Executed);
            Assert.StartsWith("tracked:lost-soul-", track.Reason);

            var anchorReply = host.Handle(new JobDeckRequest("route-capability", System.Text.Json.JsonSerializer.SerializeToElement(new
            {
                capability = "onboard.anchor",
                context = "deck",
                label = "buy-button",
                referenceResolution = new { width = 800, height = 600 },
                referencePoint = new { x = 400, y = 450 }
            })));
            Assert.True(anchorReply.Ok);
            var anchor = Assert.IsType<ProjectMaelstrom.Routing.CapabilityOutcome>(anchorReply.Result);
            Assert.True(anchor.Executed);
            Assert.Equal("onboarded-anchor", anchor.Reason);

            var png = TinyPng();
            var navReply = host.Handle(new JobDeckRequest("route-capability", System.Text.Json.JsonSerializer.SerializeToElement(new
            {
                capability = "nav.propose",
                context = "deck",
                goal = "Fountain",
                candidateNodes = new[] { "Town/Fountain" },
                framePngBase64 = png
            })));
            Assert.True(navReply.Ok);
            var nav = Assert.IsType<ProjectMaelstrom.Routing.CapabilityOutcome>(navReply.Result);
            Assert.False(nav.Executed);
            Assert.Equal("vlm-disabled-or-epoch-invalidated", nav.Reason);

            var actionReply = host.Handle(new JobDeckRequest("route-capability", System.Text.Json.JsonSerializer.SerializeToElement(new
            {
                capability = "action.bounded-click",
                context = "deck",
                label = "PLAY",
                framePngBase64 = png,
                templatePngBase64 = png
            })));
            Assert.True(actionReply.Ok);
            var action = Assert.IsType<ProjectMaelstrom.Routing.CapabilityOutcome>(actionReply.Result);
            Assert.False(action.Executed);
            Assert.Equal("missing-action-dependencies", action.Reason);
        }
        finally
        {
            if (Directory.Exists(tempRoot)) Directory.Delete(tempRoot, true);
        }
    }
}
