using ProjectMaelstrom.Data;
using ProjectMaelstrom.Routing;
using ProjectMaelstrom.Utilities;
using Xunit;

namespace ProjectMaelstrom.Tests;

public sealed class W101Step1And2Tests
{
    private static string FindRepoRoot() => TestRepository.Root;

    [Fact]
    public void JobDeckRoutines_RegistersNewWholeGameAndSideCards_WhilePreservingNullDefaults()
    {
        var defaults = JobDeckRoutines.Create().ToDictionary(r => r.Info.Id);
        Assert.Contains("w101.autopilot", defaults.Keys);
        Assert.Contains("w101.daily-circuit", defaults.Keys);
        Assert.Contains("w101.fishing", defaults.Keys);
        Assert.Contains("w101.silver-chest", defaults.Keys);
        Assert.Contains("w101.fairgrounds.unified", defaults.Keys);
        Assert.False(defaults["w101.autopilot"].Info.Available);
        Assert.False(defaults["w101.character-switch"].Info.Available);
        Assert.Throws<InvalidOperationException>(() =>
            defaults["w101.character-switch"].Prepare(JobDeckRoutines.NewCard(defaults["w101.character-switch"].Info), null));

        var connected = JobDeckRoutines.Create(
            autopilot: (c, _) => new(new(c.Id, "w101.autopilot", "1", 60, false, "test", new Dictionary<string, string>()),
                (_, _) => Task.FromResult(new OperationOutcome(OperationState.Completed, "ok", []))),
            petGame: (c, _) => new(new(c.Id, c.RoutineId, "1", 60, false, "test", new Dictionary<string, string>()),
                (_, _) => Task.FromResult(new OperationOutcome(OperationState.Completed, "ok", [])))).ToDictionary(r => r.Info.Id);
        Assert.True(connected["w101.autopilot"].Info.Available);
        Assert.True(connected["w101.pet.maze"].Info.Available);
    }

    [Fact]
    public void LiveFrameObservers_LoadsCalibAndHudCalib_AndInspectsAllDomains()
    {
        string repoRoot = FindRepoRoot();
        var readerCalib = W101LiveFrameObservers.LoadReaderCalib(repoRoot, "w101");
        Assert.NotNull(readerCalib);
        Assert.Equal("archived-wizwalker-actor-body", readerCalib!.LayoutId);

        var hud = W101LiveFrameObservers.LoadHudCalibration(repoRoot, "w101");
        Assert.True(hud.CharacterSlots.Count >= 6);

        const int W = 320, H = 180;
        var bgra = new byte[W * H * 4];
        for (int y = (int)(hud.FishingEnergyOrb.Top * H); y < (int)(hud.FishingEnergyOrb.Bottom * H); y++)
        {
            for (int x = (int)(hud.FishingEnergyOrb.Left * W); x < (int)(hud.FishingEnergyOrb.Right * W); x++)
            {
                int idx = (y * W + x) * 4;
                bgra[idx + 0] = 90;
                bgra[idx + 1] = 200;
                bgra[idx + 2] = 40;
                bgra[idx + 3] = 255;
            }
        }

        for (int y = (int)(hud.FishingLureSlot0.Top * H); y < (int)(hud.FishingLureSlot0.Bottom * H); y++)
        {
            for (int x = (int)(hud.FishingLureSlot0.Left * W); x < (int)(hud.FishingLureSlot0.Right * W); x++)
            {
                int idx = (y * W + x) * 4;
                bgra[idx + 0] = 40;
                bgra[idx + 1] = 190;
                bgra[idx + 2] = 220;
                bgra[idx + 3] = 255;
            }
        }

        var fishSnap = W101LiveFrameObservers.InspectFishingBgra(
            bgra, W, H, "fish-test-1", DateTime.UtcNow.Ticks, calib: hud);
        Assert.True(fishSnap.CurrentEnergy >= 50);
        Assert.True(fishSnap.LureArmed);

        var chestSnap = W101LiveFrameObservers.InspectSilverChestBgra(
            bgra, W, H, "chest-test-1", DateTime.UtcNow.Ticks, "CatchAKey", 0, hud);
        Assert.Equal("CatchAKey", chestSnap.PuzzleType);
        Assert.NotNull(chestSnap.FallingItemsJson);

        var petSnap = W101LiveFrameObservers.InspectPetGameBgra(
            bgra, W, H, "GobblerDrop", 25, "pet-test-1", DateTime.UtcNow.Ticks, hud);
        Assert.Equal("GobblerDrop", petSnap.Game);

        var diegoSnap = W101LiveFrameObservers.InspectFairgroundsBgra(
            bgra, W, H, "DuelingDiego", "fg-test-1", DateTime.UtcNow.Ticks, hud);
        Assert.Equal("DuelingDiego", diegoSnap.Game);

        var deckSnap = W101LiveFrameObservers.InspectDeckUiBgra(
            bgra, W, H, "deck-test-1", DateTime.UtcNow.Ticks, hud);
        Assert.Equal(7, deckSnap.ArchmasteryPipButtons?.Count);
    }

    [Fact]
    public void CombatPlanning_AcceptsExtendedUtilityCardTypes()
    {
        var player = new CombatantState("Me", "Fire", 3000, 3000, NormalPips: 3, PowerPips: 2,
            IsClient: true, BattleSlot: 4, GearDamageBonus: 0.5, ResistPercent: 0.2,
            ActiveBlades: [], ActiveShields: [], ActiveTraps: [], ActiveWeaknesses: []);
        var enemy = new CombatantState("Mob", "Ice", 400, 1000, NormalPips: 1, PowerPips: 0,
            IsClient: false, BattleSlot: 0,
            ActiveBlades: [], ActiveShields: [], ActiveTraps: [], ActiveWeaknesses: []);

        var auraCard = new CombatCardState("Amplify", "Star", "Aura", 0, BuffPercent: 15.0, HandIndex: 0);
        var controls = new W101CombatControl[]
        {
            new("loc-p0", "p0", W101CombatControlRole.Self, new RectangleF(0.1f, 0.1f, 0.1f, 0.1f), true, true),
            new("loc-e0", "e0", W101CombatControlRole.Enemy, new RectangleF(0.2f, 0.1f, 0.1f, 0.1f), true, true),
            new("loc-c0", "c0", W101CombatControlRole.Card, new RectangleF(0.3f, 0.8f, 0.1f, 0.1f), true, null),
            new("loc-pass", "pass", W101CombatControlRole.Pass, new RectangleF(0.5f, 0.8f, 0.1f, 0.1f), true, null),
        };
        var target = new WizwalkerTarget(123, 101, 234, "WizardGraphicalClient", "unused", "digest");
        var snap = new W101CombatSnapshot("snap-util-1", target, "enc-1", 1, "geo-1", DateTime.UtcNow.Ticks,
            W101CombatPhase.Planning, controls, CleanupConfirmed: true, PlayerSubjectId: "p0");
        var facts = new W101CombatPlanningFacts(
            "snap-util-1",
            new("p0", player),
            [new("e0", enemy)],
            [new("c0", auraCard, W101CombatControlRole.Self)],
            UseDefaultW101Pack: true);

        var plan = W101CombatPlanning.Plan(snap, facts);
        Assert.NotNull(plan);
        Assert.Equal(W101CombatPlanKind.Card, plan!.Kind);
        Assert.Equal("c0", plan.ControlSubjectId);
        Assert.Equal("p0", plan.TargetSubjectId);
    }

    [Fact]
    public async Task QualificationHarness_PreflightChecksCalibAndEmitsAllFiveGates()
    {
        string repoRoot = FindRepoRoot();
        var report = W101LiveQualificationHarness.RunPreflight(repoRoot, target: null, probeLoopbackAvailable: () => true);
        Assert.Equal(5, report.Gates.Count);
        Assert.Contains(report.Checks, c => c.Name == "calib.json" && c.Ok);
        Assert.Contains(report.Checks, c => c.Name == "hud-calib.json" && c.Ok);

        using var hub = new MaelstromDataHub();
        var router = new MaelstromCapabilityRouter(hub);
        string dir = Path.Combine(Path.GetTempPath(), "maelstrom-step12-" + Guid.NewGuid().ToString("N"));
        Directory.CreateDirectory(dir);
        try
        {
            await using var scheduler = new OperationScheduler(dir);
            var res = await W101WholeGameHostAdapter.ExecuteWholeGameCommandAsync(
                "qualify-preflight", scheduler, null, repoRoot);
            Assert.IsType<W101QualificationPreflightReport>(res);
        }
        finally
        {
            if (Directory.Exists(dir)) Directory.Delete(dir, true);
        }
    }

    [Fact]
    public async Task WholeGameHostAdapter_RequiresActiveLeaseAndReportsFailedKeyRelease()
    {
        var target = new WizwalkerTarget(0x4100, 4100, 100, "WizardGraphicalClient", "unused", "digest");
        string dir = Path.Combine(Path.GetTempPath(), "maelstrom-wg-lease-" + Guid.NewGuid().ToString("N"));
        Directory.CreateDirectory(dir);
        try
        {
            // 1. Without a valid GameInputLease (observe request), both key pulse and click refuse fail-closed.
            var observeReq = new OperationRequest(Guid.NewGuid().ToString("N"), "test.observe", "1", 30, WritesGame: false, "t", new Dictionary<string, string>());
            var observeCtx = new OperationContext(observeReq, dir, Input: null);
            int sendCalls = 0;
            var refusedKey = await W101WholeGameHostAdapter.SendKeyPulseAsync(
                observeCtx, target, "W", () => 10.0, () => true, CancellationToken.None,
                sendKey: (_, _, _) => { sendCalls++; return true; },
                delay: (_, _) => Task.CompletedTask);
            Assert.False(refusedKey.Accepted);
            Assert.True(refusedKey.InputReleased);
            Assert.Equal(0, sendCalls);

            var refusedClick = await W101WholeGameHostAdapter.ClickNormalizedAsync(
                observeCtx, target, new RectangleF(0.1f, 0.1f, 0.1f, 0.1f), () => 10.0, () => true, CancellationToken.None);
            Assert.False(refusedClick.Accepted);
            Assert.True(refusedClick.InputReleased);

            // 2. Under a real scheduler GameInputLease, a failed key-up MUST return InputReleased=false.
            await using var scheduler = new OperationScheduler(dir, Path.Combine(dir, "locks"));
            var writeReq = new OperationRequest(Guid.NewGuid().ToString("N"), "test.write", "1", 30, WritesGame: true, "t", new Dictionary<string, string>());
            RoutineReceipt? keyUpFailReceipt = null;
            RoutineReceipt? keyUpOkReceipt = null;
            var ticket = scheduler.Submit(writeReq, async (ctx, ct) =>
            {
                keyUpFailReceipt = await W101WholeGameHostAdapter.SendKeyPulseAsync(
                    ctx, target, "W", () => 20.0, () => true, ct,
                    sendKey: (_, _, isRelease) => !isRelease, // key-down succeeds, key-up fails!
                    delay: (_, _) => Task.CompletedTask);
                keyUpOkReceipt = await W101WholeGameHostAdapter.SendKeyPulseAsync(
                    ctx, target, "W", () => 30.0, () => true, ct,
                    sendKey: (_, _, _) => true,
                    delay: (_, _) => Task.CompletedTask);
                return new OperationOutcome(OperationState.Completed, "done", []);
            });
            var outcome = await ticket.Completion;
            Assert.Equal(OperationState.Completed, outcome.State);
            Assert.NotNull(keyUpFailReceipt);
            Assert.True(keyUpFailReceipt!.Accepted);
            Assert.False(keyUpFailReceipt.InputReleased);
            Assert.NotNull(keyUpOkReceipt);
            Assert.True(keyUpOkReceipt!.Accepted);
            Assert.True(keyUpOkReceipt.InputReleased);
        }
        finally
        {
            if (Directory.Exists(dir)) Directory.Delete(dir, true);
        }
    }

    [Fact]
    public async Task JobDeckHost_WiresExtendedRoutinesAndAccountScheduleFailClosed()
    {
        string dir = Path.Combine(Path.GetTempPath(), "maelstrom-wg-host-" + Guid.NewGuid().ToString("N"));
        Directory.CreateDirectory(dir);
        try
        {
            await using var scheduler = new OperationScheduler(dir, Path.Combine(dir, "locks"));
            await using var host = new JobDeckHost(dir, scheduler);

            // 1. Extended whole-game routines are wired on the real host and blocked when disconnected.
            var catalog = host.Deck.Catalog.ToDictionary(r => r.Id, StringComparer.Ordinal);
            Assert.True(catalog["w101.autopilot"].Available);
            Assert.True(catalog["w101.daily-circuit"].Available);
            Assert.True(catalog["w101.fishing"].Available);
            Assert.True(catalog["w101.silver-chest"].Available);
            Assert.True(catalog["w101.fairgrounds.unified"].Available);

            var autopilotCard = JobDeckRoutines.NewCard(catalog["w101.autopilot"]);
            var autopilotBlock = host.Deck.Routines["w101.autopilot"].Eligibility?.Invoke(autopilotCard, null);
            Assert.NotNull(autopilotBlock);
            Assert.Contains("Connect Wizard101", autopilotBlock, StringComparison.OrdinalIgnoreCase);

            // 2. Read-only account-schedule-status works disconnected and dispatches zero work.
            var statusReply = await Maelstrom.DeckApi.JobDeckWire.CallAsync(
                dir,
                System.Text.Json.JsonSerializer.SerializeToUtf8Bytes(
                    new JobDeckRequest("account-schedule-status", System.Text.Json.JsonSerializer.SerializeToElement(new { }, JobDeckRules.Json)),
                    JobDeckRules.Json));
            Assert.True(statusReply.GetProperty("ok").GetBoolean(), statusReply.GetProperty("error").ToString());
            var statusResult = statusReply.GetProperty("result");
            Assert.False(statusResult.GetProperty("checkpointExists").GetBoolean());
            Assert.True(statusResult.GetProperty("isDailyCircuitDue").GetBoolean());
            Assert.Empty(OperationScheduler.History(dir));

            // 3. Mutating account-schedule command fails closed when disconnected.
            var runReply = await Maelstrom.DeckApi.JobDeckWire.CallAsync(
                dir,
                System.Text.Json.JsonSerializer.SerializeToUtf8Bytes(
                    new JobDeckRequest("account-schedule", System.Text.Json.JsonSerializer.SerializeToElement(new { enableActions = true }, JobDeckRules.Json)),
                    JobDeckRules.Json));
            Assert.False(runReply.GetProperty("ok").GetBoolean());
            Assert.Contains("Connect Wizard101", runReply.GetProperty("error").GetString() ?? "", StringComparison.OrdinalIgnoreCase);
            Assert.Empty(OperationScheduler.History(dir));
        }
        finally
        {
            if (Directory.Exists(dir)) Directory.Delete(dir, true);
        }
    }
}
