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
}
