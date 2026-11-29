using ProjectMaelstrom.Utilities;
using Xunit;

namespace ProjectMaelstrom.Tests;

public sealed class MinecraftStarterSkeletonTests
{
    [Fact]
    public async Task SecondEnvironmentProof_MinecraftStarterSkeletonExecutesWithZeroW101Code()
    {
        string dir = Path.Combine(Path.GetTempPath(), "maelstrom-mc-" + Guid.NewGuid().ToString("N"));
        Directory.CreateDirectory(dir);
        try
        {
            // 1. Adapter manifest inherits core skills (no movement re-learning)
            bool atChest = false;
            bool chestOpened = false;
            var mc = new GameAdapterManifest(
                "minecraft",
                ["skill.locomotion.wasd3d", "skill.hud.bar_gauges", "skill.hud.ocr_prompts"],
                new Dictionary<string, Func<string>>
                {
                    ["hud.prompt_text"] = () => atChest ? "Open Chest" : string.Empty,
                });
            mc.ProposeBinding("MoveForward", "key", "W", "mc-seed", "deck.approach", "deck.loot_chest");
            mc.PromoteBinding("MoveForward");
            mc.ProposeBinding("Interact", "mouse", "MOUSE_RIGHT", "mc-seed", "deck.loot_chest");
            mc.PromoteBinding("Interact");

            // 2. Generic BGRA bar gauge reads synthetic Minecraft hearts (70% full)
            const int W = 100, H = 20;
            var bgra = new byte[W * H * 4];
            for (int y = 0; y < H; y++)
            {
                for (int x = 0; x < 70; x++)
                {
                    int idx = (y * W + x) * 4;
                    bgra[idx + 2] = 225;
                    bgra[idx + 3] = 255;
                }
            }
            double healthRatio = MaelstromDesktopSensors.ReadBarGaugeHorizontal(
                bgra, W, H, new RectangleF(0f, 0f, 1f, 1f), (b, g, r) => r >= 180 && g <= 60);
            Assert.InRange(healthRatio, 0.68, 0.72);

            // 3. Stacked SubDeck Approach -> Interact runs through OperationScheduler + SchedulerActuationSeam
            var catalog = new Dictionary<string, SubDeckDefinition>(StringComparer.Ordinal)
            {
                ["deck.approach"] = new("deck.approach", "Approach",
                [
                    new("m1", "Walk", LeafActionId: "MoveForward", CostUnits: 2),
                ]),
                ["deck.loot_chest"] = new("deck.loot_chest", "Loot Chest",
                [
                    new("l1", "Approach", SubDeckId: "deck.approach", CostUnits: 0),
                    new("l2", "Open", LeafActionId: "Interact", CostUnits: 1),
                ]),
            };

            await using var scheduler = new OperationScheduler(dir);
            var job = SubDeckOperation.Prepare(
                "deck.loot_chest",
                catalog,
                (entry, _, _) =>
                {
                    var binding = mc.ResolveVerifiedBinding(entry.LeafActionId!)
                        ?? throw new InvalidOperationException("Unverified binding");
                    if (binding.InputToken == "W") atChest = true;
                    if (binding.InputToken == "MOUSE_RIGHT" && mc.ProvidesData["hud.prompt_text"]() == "Open Chest")
                        chestOpened = true;
                    return Task.FromResult(entry.CostUnits);
                },
                Path.Combine(dir, "mc-cp.json"),
                target: mc.GameId);

            var receipt = await scheduler.Submit(job.Request, job.Execute).Completion;
            Assert.Equal(OperationState.Completed, receipt.State);
            Assert.True(chestOpened);
        }
        finally
        {
            if (Directory.Exists(dir)) Directory.Delete(dir, true);
        }
    }

    [Fact]
    public void OperationalHardening_DynamicJournalRoute_Sanitizer_Rotation_And_Watchdog()
    {
        // Dynamic journal selection (not hardcoded Commons/Unicorn Way)
        var route = MaelstromOperationalHardening.SelectRouteFromJournal(
            "Defeat Any Fire Elf and Collect Arrows in Firecat Alley. (0 of 3)",
            "Wizard City");
        Assert.True(route.HasActiveObjective);
        Assert.Equal("Firecat Alley", route.SelectedZone);
        Assert.Equal("w101.autopilot", route.RecommendedCardId);

        var emptyRoute = MaelstromOperationalHardening.SelectRouteFromJournal(null, "Krokotopia");
        Assert.False(emptyRoute.HasActiveObjective);
        Assert.Equal("w101.inspect-current-wizard", emptyRoute.RecommendedCardId);

        // Report sanitizer strips user paths and tokens
        string dirty = @"Run at C:\Users\alice\AppData\Local\Maelstrom with ghp_1234567890abcdefghij1234";
        string clean = MaelstromOperationalHardening.SanitizeReportText(dirty);
        Assert.DoesNotContain("alice", clean);
        Assert.DoesNotContain("ghp_", clean);
        Assert.Contains("<USER_HOME>", clean);
        Assert.Contains("[REDACTED_TOKEN]", clean);

        // Log rotation rotates above threshold
        string dir = Path.Combine(Path.GetTempPath(), "maelstrom-log-" + Guid.NewGuid().ToString("N"));
        Directory.CreateDirectory(dir);
        try
        {
            string logPath = Path.Combine(dir, "bot_log.txt");
            string bigLine = new string('A', 700);
            MaelstromOperationalHardening.AppendLogWithRotation(logPath, bigLine, maxBytes: 1024, maxArchives: 2);
            MaelstromOperationalHardening.AppendLogWithRotation(logPath, bigLine, maxBytes: 1024, maxArchives: 2);
            MaelstromOperationalHardening.AppendLogWithRotation(logPath, "fresh", maxBytes: 1024, maxArchives: 2);
            Assert.True(File.Exists(logPath + ".1"));
        }
        finally
        {
            if (Directory.Exists(dir)) Directory.Delete(dir, true);
        }

        // Frozen frame watchdog flags identical buffers
        var watchdog = new FrozenFrameWatchdog(maxIdenticalFrames: 3);
        byte[] frame1 = [1, 2, 3, 4, 5, 6, 7, 8];
        byte[] frame2 = [9, 8, 7, 6, 5, 4, 3, 2];
        Assert.False(watchdog.ObserveFrame(frame1));
        Assert.False(watchdog.ObserveFrame(frame1));
        Assert.True(watchdog.ObserveFrame(frame1)); // 3rd identical -> frozen
        Assert.False(watchdog.ObserveFrame(frame2)); // new frame resets
    }
}
