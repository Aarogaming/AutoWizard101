using System.Runtime.CompilerServices;
using System.Text.Json;
using ProjectMaelstrom.Data;
using ProjectMaelstrom.Routing;
using ProjectMaelstrom.Utilities;
using Xunit;

namespace ProjectMaelstrom.Tests;

public sealed class GameAdapterRegistryTests
{
    private static string FindGamesDirectory([CallerFilePath] string callerFile = "")
    {
        foreach (string? start in new[] { Path.GetDirectoryName(callerFile), Directory.GetCurrentDirectory(), AppContext.BaseDirectory })
        {
            var dir = string.IsNullOrWhiteSpace(start) ? null : new DirectoryInfo(start);
            while (dir is not null)
            {
                string games = Path.Combine(dir.FullName, "games");
                if (Directory.Exists(games))
                    return games;
                dir = dir.Parent;
            }
        }
        throw new DirectoryNotFoundException("Could not locate games/ directory.");
    }

    [Fact]
    public void DiscoversAdaptersAndAttachesMinecraftToHost()
    {
        var registry = new GameAdapterRegistry();
        int count = registry.Discover(FindGamesDirectory());
        Assert.True(count >= 2);
        Assert.Contains(registry.ListSummaries(), s => s.GameId == "minecraft" && s.RoiCount >= 2);
        Assert.Contains(registry.ListSummaries(), s => s.GameId == "w101" && s.RoiCount >= 4);

        using var hub = new MaelstromDataHub(seedDefaultW101Packs: false);
        var capRegistry = new MaelstromCapabilityRegistry();
        var selected = registry.Select("minecraft", hub, capRegistry);
        Assert.True(selected.Active);
        Assert.Equal("minecraft", registry.ActiveGameId);
        Assert.Contains("skeleton-sensors", capRegistry.FactReaderNames("minecraft"));
        Assert.Contains(capRegistry.List(), c => c.Name == "minecraft.resolve-action");
    }

    [Fact]
    public async Task SelectForwardsFrameSourceAndLeafExecutorToActiveRoutines()
    {
        string tempRoot = Path.Combine(Path.GetTempPath(), "maelstrom-leaf-" + Guid.NewGuid().ToString("N"));
        string tempGames = Path.Combine(tempRoot, "games");
        string mcDir = Path.Combine(tempGames, "minecraft");
        Directory.CreateDirectory(mcDir);
        try
        {
            foreach (var file in Directory.GetFiles(Path.Combine(FindGamesDirectory(), "minecraft")))
                File.Copy(file, Path.Combine(mcDir, Path.GetFileName(file)));

            var registry = new GameAdapterRegistry();
            Assert.Equal(1, registry.Discover(tempGames));

            using var hub = new MaelstromDataHub(seedDefaultW101Packs: false);
            var capRegistry = new MaelstromCapabilityRegistry();
            byte[] syntheticBgra = new byte[200 * 100 * 4];
            for (int i = 0; i < syntheticBgra.Length; i += 4)
            {
                syntheticBgra[i] = 10;     // B
                syntheticBgra[i + 1] = 10; // G
                syntheticBgra[i + 2] = 225;// R
                syntheticBgra[i + 3] = 255;// A
            }

            int executedLeaves = 0;
            registry.Select(
                "minecraft",
                hub,
                capRegistry,
                frameSource: () => (syntheticBgra, 200, 100),
                leafExecutor: (entry, _, _) =>
                {
                    Interlocked.Increment(ref executedLeaves);
                    return Task.FromResult(entry.CostUnits);
                });

            var refresh = capRegistry.CreateCardRefresh(hub, () => DateTime.UtcNow);
            var card = new JobCardSpec(
                Id: "card-eat",
                RoutineId: "deck.survival_eat",
                Title: "Eat",
                DataRequests: ["vital.health_ratio"]);
            var defs = new[]
            {
                new JobFactDefinition(
                    Id: "vital.health_ratio",
                    Kind: "number",
                    Unit: "ratio",
                    Producer: "skeleton-sensors",
                    ProducerAvailable: true,
                    Description: "Minecraft health ratio")
            };
            var plan = refresh.Plan(card, "minecraft", "live-frame-test", defs);
            Assert.True(plan.Needed);
            Assert.True(await plan.ReadAsync(CancellationToken.None));
            Assert.True(hub.Borrow().LatestFacts!.Values.ContainsKey("vital.health_ratio"));

            var routines = registry.BuildRoutinesForActive();
            var eatRoutine = Assert.Single(routines, r => r.Info.Id == "deck.survival_eat");
            Assert.True(eatRoutine.Info.WritesGame);

            await using var scheduler = new OperationScheduler(tempRoot);
            var job = eatRoutine.Prepare(card, null);
            var receipt = await scheduler.Submit(job.Request, job.Execute).Completion;
            Assert.Equal(OperationState.Completed, receipt.State);
            Assert.True(executedLeaves > 0);
        }
        finally
        {
            if (Directory.Exists(tempRoot))
                Directory.Delete(tempRoot, true);
        }
    }

    [Fact]
    public async Task JobDeckHostHandlesAdapterAndSystemIntrospectCommands()
    {
        string tempRoot = Path.Combine(Path.GetTempPath(), "maelstrom-reg-" + Guid.NewGuid().ToString("N"));
        Directory.CreateDirectory(tempRoot);
        try
        {
            await using var scheduler = new OperationScheduler(tempRoot);
            await using var host = new JobDeckHost(tempRoot, scheduler, gamesDirectory: FindGamesDirectory());

            var listReply = host.Handle(new JobDeckRequest("adapter-list", JsonSerializer.SerializeToElement(new { })));
            Assert.True(listReply.Ok);
            string listJson = JsonSerializer.Serialize(listReply.Result);
            Assert.Contains("minecraft", listJson);
            Assert.Contains("w101", listJson);

            var selectReply = host.Handle(new JobDeckRequest("adapter-select", JsonSerializer.SerializeToElement(new { gameId = "minecraft" })));
            Assert.True(selectReply.Ok);
            Assert.Contains(host.Deck.Catalog, r => r.Id == "deck.harvest_and_store" && r.Available);
            Assert.Contains(host.Deck.Catalog, r => r.Id == "deck.survival_eat" && r.Available);

            var inspectReply = host.Handle(new JobDeckRequest("adapter-inspect", JsonSerializer.SerializeToElement(new { })));
            Assert.True(inspectReply.Ok);
            string inspectJson = JsonSerializer.Serialize(inspectReply.Result);
            Assert.Contains("hud.hearts", inspectJson);

            var introspectReply = host.Handle(new JobDeckRequest("system-introspect", JsonSerializer.SerializeToElement(new { })));
            Assert.True(introspectReply.Ok);
            string introspectJson = JsonSerializer.Serialize(introspectReply.Result);
            Assert.Contains("--deck-host", introspectJson);
            Assert.Contains("adapter_manifest.py", introspectJson);
            Assert.Contains("minecraft", introspectJson);
        }
        finally
        {
            if (Directory.Exists(tempRoot))
                Directory.Delete(tempRoot, true);
        }
    }

    [Fact]
    public async Task JobDeckHostHandlesPinPromoteAndTestSensorOnTempAdapter()
    {
        string tempRoot = Path.Combine(Path.GetTempPath(), "maelstrom-pin-" + Guid.NewGuid().ToString("N"));
        string tempGames = Path.Combine(tempRoot, "games");
        string mcDir = Path.Combine(tempGames, "minecraft");
        Directory.CreateDirectory(mcDir);
        try
        {
            foreach (var file in Directory.GetFiles(Path.Combine(FindGamesDirectory(), "minecraft")))
                File.Copy(file, Path.Combine(mcDir, Path.GetFileName(file)));

            await using var scheduler = new OperationScheduler(tempRoot);
            await using var host = new JobDeckHost(tempRoot, scheduler, gamesDirectory: tempGames);

            var pinRoi = host.Handle(new JobDeckRequest("adapter-pin-roi", JsonSerializer.SerializeToElement(new
            {
                gameId = "minecraft",
                roiKey = "hud.hunger",
                x = 0.54f,
                y = 0.85f,
                width = 0.17f,
                height = 0.03f
            })));
            Assert.True(pinRoi.Ok);

            var pinSensor = host.Handle(new JobDeckRequest("adapter-pin-sensor", JsonSerializer.SerializeToElement(new
            {
                gameId = "minecraft",
                factId = "vital.hunger_ratio",
                kind = "bar_gauge",
                roiKey = "hud.hunger"
            })));
            Assert.True(pinSensor.Ok);

            var pinAction = host.Handle(new JobDeckRequest("adapter-pin-action", JsonSerializer.SerializeToElement(new
            {
                gameId = "minecraft",
                action = "Jump",
                inputKind = "key",
                inputToken = "SPACE",
                verified = false
            })));
            Assert.True(pinAction.Ok);

            var promote = host.Handle(new JobDeckRequest("adapter-promote-action", JsonSerializer.SerializeToElement(new
            {
                gameId = "minecraft",
                action = "Jump"
            })));
            Assert.True(promote.Ok);

            string imgPath = Path.Combine(tempRoot, "frame.png");
            using (var bmp = new System.Drawing.Bitmap(200, 100))
            {
                using var g = System.Drawing.Graphics.FromImage(bmp);
                g.Clear(System.Drawing.Color.Black);
                using var red = new System.Drawing.SolidBrush(System.Drawing.Color.FromArgb(255, 225, 10, 10));
                // Fill 100% of hud.hearts (x in 58..92, y in 85..88)
                g.FillRectangle(red, 58, 85, 34, 4);
                bmp.Save(imgPath, System.Drawing.Imaging.ImageFormat.Png);
            }

            var testSensor = host.Handle(new JobDeckRequest("adapter-test-sensor", JsonSerializer.SerializeToElement(new
            {
                gameId = "minecraft",
                imagePath = imgPath
            })));
            Assert.True(testSensor.Ok);
            string sensorJson = JsonSerializer.Serialize(testSensor.Result);
            Assert.Contains("vital.health_ratio", sensorJson);
        }
        finally
        {
            if (Directory.Exists(tempRoot))
                Directory.Delete(tempRoot, true);
        }
    }

    [Fact]
    public void AdapterSkeletonFormSmokeRunsStandalonePinAndSensorTest()
    {
        string tempRoot = Path.Combine(Path.GetTempPath(), "maelstrom-ui-skel-" + Guid.NewGuid().ToString("N"));
        string tempGames = Path.Combine(tempRoot, "games");
        string mcDir = Path.Combine(tempGames, "minecraft");
        Directory.CreateDirectory(mcDir);
        try
        {
            foreach (var file in Directory.GetFiles(Path.Combine(FindGamesDirectory(), "minecraft")))
                File.Copy(file, Path.Combine(mcDir, Path.GetFileName(file)));

            string imgPath = Path.Combine(tempRoot, "frame.png");
            using (var bmp = new System.Drawing.Bitmap(200, 100))
            {
                using var g = System.Drawing.Graphics.FromImage(bmp);
                g.Clear(System.Drawing.Color.Black);
                using var red = new System.Drawing.SolidBrush(System.Drawing.Color.FromArgb(255, 225, 10, 10));
                g.FillRectangle(red, 58, 85, 34, 4);
                bmp.Save(imgPath, System.Drawing.Imaging.ImageFormat.Png);
            }

            Exception? uiError = null;
            var thread = new Thread(() =>
            {
                try
                {
                    using var form = new AdapterSkeletonForm(gamesDirectory: tempGames);
                    Assert.Equal("minecraft", form.SelectedGameId);
                    form.LoadFrameFromFile(imgPath);
                    Assert.True(form.TestSensorsOnLoadedFrame());
                }
                catch (Exception ex)
                {
                    uiError = ex;
                }
            });
            thread.SetApartmentState(ApartmentState.STA);
            thread.Start();
            thread.Join(TimeSpan.FromSeconds(15));
            Assert.Null(uiError);
        }
        finally
        {
            if (Directory.Exists(tempRoot))
                Directory.Delete(tempRoot, true);
        }
    }
}
