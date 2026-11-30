using System.Drawing;
using System.Runtime.CompilerServices;
using ProjectMaelstrom.Data;
using ProjectMaelstrom.Routing;
using ProjectMaelstrom.Utilities;
using Xunit;

namespace ProjectMaelstrom.Tests;

public sealed class GameAdapterSkeletonTests
{
    private static string FindRepoRoot([CallerFilePath] string callerFile = "")
    {
        foreach (string? start in new[] { Path.GetDirectoryName(callerFile), Directory.GetCurrentDirectory(), AppContext.BaseDirectory })
        {
            var dir = string.IsNullOrWhiteSpace(start) ? null : new DirectoryInfo(start);
            while (dir is not null)
            {
                if (Directory.Exists(Path.Combine(dir.FullName, "games")))
                    return dir.FullName;
                dir = dir.Parent;
            }
        }
        throw new DirectoryNotFoundException("Could not locate repo root containing games/.");
    }

    [Fact]
    public void LoadsMinecraftAndW101ManifestsAndCalibFromDisk()
    {
        string repo = FindRepoRoot();
        var mc = GameAdapterSkeleton.LoadFromDirectory(Path.Combine(repo, "games", "minecraft"));
        Assert.Equal("minecraft", mc.GameId);
        Assert.True(mc.Rois.ContainsKey("hud.hearts"));
        Assert.True(mc.Rois.ContainsKey("hud.actionbar"));
        Assert.True(mc.Sensors.ContainsKey("vital.health_ratio"));
        Assert.NotNull(mc.Manifest.ResolveVerifiedBinding("MoveForward"));
        Assert.NotNull(mc.Manifest.ResolveVerifiedBinding("Interact"));
        Assert.Null(mc.Manifest.ResolveVerifiedBinding("Sprint")); // Candidate slot, not yet promoted
        Assert.True(mc.Decks.ContainsKey("deck.harvest_and_store"));

        var w101 = GameAdapterSkeleton.LoadFromDirectory(Path.Combine(repo, "games", "w101"));
        Assert.Equal("w101", w101.GameId);
        Assert.True(w101.Rois.ContainsKey("hud.health"));
        Assert.True(w101.Rois.ContainsKey("fishing.energyOrb"));
    }

    [Fact]
    public async Task PinToSkeletonPersistsRoiSensorActionAndExecutesWithZeroHardcodedCode()
    {
        string repo = FindRepoRoot();
        string tempDir = Path.Combine(Path.GetTempPath(), "maelstrom-skel-" + Guid.NewGuid().ToString("N"));
        string gameDir = Path.Combine(tempDir, "minecraft");
        Directory.CreateDirectory(gameDir);
        try
        {
            foreach (var file in Directory.GetFiles(Path.Combine(repo, "games", "minecraft")))
                File.Copy(file, Path.Combine(gameDir, Path.GetFileName(file)));

            var skeleton = GameAdapterSkeleton.LoadFromDirectory(gameDir);
            skeleton.PinRoi("hud.hunger", new RectangleF(0.54f, 0.85f, 0.17f, 0.03f));
            skeleton.PinSensor("vital.hunger_ratio", "bar_gauge", "hud.hunger", orientation: "horizontal");
            skeleton.PinAction("Jump", "key", "SPACE", provenance: "EmpiricalLiveObservation", verified: true, "deck.approach");
            skeleton.Save();

            var reloaded = GameAdapterSkeleton.LoadFromDirectory(gameDir);
            Assert.True(reloaded.Rois.ContainsKey("hud.hunger"));
            Assert.True(reloaded.Sensors.ContainsKey("vital.hunger_ratio"));
            Assert.Equal("SPACE", reloaded.Manifest.ResolveVerifiedBinding("Jump")!.InputToken);

            // Synthetic 200x100 BGRA frame: fill 70% of hud.hearts (x in [58..92), y in [85..88))
            const int W = 200, H = 100;
            var bgra = new byte[W * H * 4];
            var hearts = reloaded.RoiSpecs["hud.hearts"].ResolvePixelRect(W, H);
            int x0 = hearts.Left, x1 = hearts.Right;
            int y0 = hearts.Top, y1 = hearts.Bottom;
            int filledUntil = x0 + (int)((x1 - x0) * 0.70);
            for (int y = y0; y < y1; y++)
            {
                for (int x = x0; x < filledUntil; x++)
                {
                    int idx = (y * W + x) * 4;
                    bgra[idx + 2] = 225;
                    bgra[idx + 3] = 255;
                }
            }

            using var hub = new MaelstromDataHub(seedDefaultW101Packs: false);
            var router = new MaelstromCapabilityRouter(hub);
            reloaded.AttachToHost(hub, router.Registry, frameSource: () => (bgra, W, H));

            var refresh = router.Registry.CreateCardRefresh(hub, () => DateTime.UtcNow);
            var borrow = reloaded.EvaluateFrame(
                bgra, W, H, hub, "mc-window",
                ocrReader: (id, _, _, _, _) => id == "hud.prompt_text" ? "Open Chest" : null);

            Assert.InRange(borrow.LatestFacts!.Values["vital.health_ratio"].GetDouble(), 0.65, 0.75);
            Assert.Equal("Open Chest", borrow.LatestFacts.Values["hud.prompt_text"].GetString());

            var outcome = await router.DispatchAsync(new CapabilityRequest("minecraft.resolve-action", Label: "Jump"));
            Assert.True(outcome.Executed);

            // Run the declarative decks.json starter deck through OperationScheduler
            var executedTokens = new List<string>();
            await using var scheduler = new OperationScheduler(tempDir);
            var job = SubDeckOperation.Prepare(
                "deck.harvest_and_store",
                reloaded.Decks,
                (entry, _, _) =>
                {
                    var binding = reloaded.Manifest.ResolveVerifiedBinding(entry.LeafActionId!)
                        ?? throw new InvalidOperationException("Unverified binding");
                    executedTokens.Add(binding.InputToken);
                    return Task.FromResult(entry.CostUnits);
                },
                Path.Combine(tempDir, "cp.json"),
                target: reloaded.GameId);

            var receipt = await scheduler.Submit(job.Request, job.Execute).Completion;
            Assert.Equal(OperationState.Completed, receipt.State);
            Assert.Equal(["W", "MOUSE_RIGHT"], executedTokens);
        }
        finally
        {
            if (Directory.Exists(tempDir))
                Directory.Delete(tempDir, true);
        }
    }

    [Fact]
    public void AnchoredRoisAdaptAcrossMinecraftGuiScalesW101AspectRatiosAndDodge()
    {
        string repo = FindRepoRoot();
        var mc = GameAdapterSkeleton.LoadFromDirectory(Path.Combine(repo, "games", "minecraft"));
        var heartsSpec = mc.RoiSpecs["hud.hearts"];
        Assert.True(heartsSpec.IsAnchored);

        // Minecraft GUI scale: 854x480 -> scale 2; 1280x720 -> scale 3; 1920x1080 -> scale 4
        var r480 = heartsSpec.ResolvePixelRect(854, 480);
        Assert.Equal(81 * 2, r480.Width);
        Assert.Equal(9 * 2, r480.Height);

        var r720 = heartsSpec.ResolvePixelRect(1280, 720);
        Assert.Equal(81 * 3, r720.Width);
        Assert.Equal(9 * 3, r720.Height);

        var r1080 = heartsSpec.ResolvePixelRect(1920, 1080);
        Assert.Equal(81 * 4, r1080.Width);
        Assert.Equal(9 * 4, r1080.Height);

        // W101 height-ratio corner anchor stays proportional to height across 16:9 and 3:2
        var w101Corner = new MaelstromRoiSpec(default, "top-right", Dx: -300, Dy: 150, Dw: 260, Dh: 120, ScaleMode: "height-ratio", ReferenceWidth: 1920, ReferenceHeight: 1080);
        var w101_1080 = w101Corner.ResolvePixelRect(1920, 1080);
        var w101_2256 = w101Corner.ResolvePixelRect(2256, 1504);
        Assert.Equal(260, w101_1080.Width);
        Assert.InRange(w101_2256.Width, 360, 365); // 260 * (1504/1080) ~= 362

        // DodgeTheCreeps fit-aspect scales uniformly by min(w/refW, h/refH)
        var dodgeArena = new MaelstromRoiSpec(default, "center", Dx: -200, Dy: -150, Dw: 400, Dh: 300, ScaleMode: "fit-aspect", ReferenceWidth: 480, ReferenceHeight: 720);
        var dodgeScaled = dodgeArena.ResolvePixelRect(960, 1440);
        Assert.Equal(800, dodgeScaled.Width);
        Assert.Equal(600, dodgeScaled.Height);

        Assert.Equal("3d-action", mc.Archetype);
        Assert.Equal("0.1.0", mc.EngineCompat);
        Assert.Equal(ReversibilityTier.Reversible, mc.DefaultReversibility);
        Assert.Contains("delete", mc.KeepOutSemantics);
    }

    [Fact]
    public void ChromaInvariantBarGaugeSurvivesDimmingAndTemplateMatchEvaluates()
    {
        Assert.True(MaelstromDesktopSensors.IsRedChromaInvariant(15, 20, 96));
        Assert.False(MaelstromDesktopSensors.IsRedChromaInvariant(120, 120, 120));

        string tempDir = Path.Combine(Path.GetTempPath(), $"maelstrom_w12_{Guid.NewGuid():N}");
        Directory.CreateDirectory(tempDir);
        try
        {
            File.WriteAllText(Path.Combine(tempDir, "manifest.json"), """
                {
                  "schema_version": 1,
                  "game_id": "testgame",
                  "pack_revision": "0.1.0"
                }
                """);
            File.WriteAllText(Path.Combine(tempDir, "hud-calib.json"), "{}");
            var skel = GameAdapterSkeleton.LoadFromDirectory(tempDir);
            skel.PinRoi("hud.chest", new System.Drawing.RectangleF(0.1f, 0.1f, 0.2f, 0.2f));
            skel.PinSensor("hud.chest_present", "template_match", "hud.chest", minConfidence: 0.85);

            byte[] bgra = new byte[64 * 64 * 4];
            using var hub = new MaelstromDataHub(seedDefaultW101Packs: false);
            var borrow = skel.EvaluateFrame(
                bgra, 64, 64, hub, "test",
                templateReader: (id, _, _, _, _, _) => id == "hud.chest_present" ? 0.92 : 0.0);
            Assert.True(borrow.LatestFacts!.Values["hud.chest_present"].GetBoolean());
            Assert.InRange(borrow.LatestFacts.Values["hud.chest_present.confidence"].GetDouble(), 0.91, 0.93);
        }
        finally
        {
            if (Directory.Exists(tempDir))
                Directory.Delete(tempDir, true);
        }
    }
}
