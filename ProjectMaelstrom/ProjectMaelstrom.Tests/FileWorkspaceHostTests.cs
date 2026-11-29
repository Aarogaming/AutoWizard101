using System.Text.Json;
using Maelstrom.DeckApi;
using ProjectMaelstrom.Onboarding;
using ProjectMaelstrom.Routing;
using ProjectMaelstrom.Utilities;

namespace ProjectMaelstrom.Tests;

public sealed class FileWorkspaceHostTests
{
    [Theory]
    [InlineData(2, "document", "Unsupported pack schema version")]
    [InlineData(1, "camera", "Missing fact readers")]
    [InlineData(1, "disk", "must declare this adapter")]
    public void DesktopPackRequiresSupportedVersionAndAvailableReaders(int version, string provider, string reason)
    {
        var root = Directory.CreateTempSubdirectory();
        try
        {
            var manifest = new { schemaVersion = version, gameId = "desktop", savedUtcTicks = 1,
                routes = Array.Empty<object>(), anchors = new[] { new { context = "test", label = "save" } }, capabilityNames = Array.Empty<string>(),
                factReaders = new[] { "disk", provider } };
            File.WriteAllText(Path.Combine(root.FullName, "pack.json"), JsonSerializer.Serialize(manifest));
            using var hub = new ProjectMaelstrom.Data.MaelstromDataHub(seedDefaultW101Packs: false);
            var adapter = new FileWorkspaceAdapter(root.FullName, "desktop", root.FullName);
            var registry = new MaelstromCapabilityRegistry();
            var error = Assert.Throws<InvalidDataException>(() => adapter.Start(hub, registry, out _));
            Assert.Empty(registry.FactReaderNames("desktop"));
            Assert.False(hub.Vision.Anchors.TryGet("test", "save", out _));
            Assert.Contains(reason, error.Message);
            Assert.False(File.Exists(Path.Combine(root.FullName, "saved.txt")));
        }
        finally { root.Delete(true); }
    }

    [Theory]
    [InlineData("desktop", "document", "draft.txt", "saved.txt")]
    [InlineData("audio-editor", "waveform", "clip.pcm", "exported.pcm")]
    public async Task ExistingOutputCannotProveANewInvocation(string game, string producer, string source, string output)
    {
        var root = Directory.CreateTempSubdirectory();
        try
        {
            using var anchors = new ContextAnchorRegistry();
            var pack = Path.Combine(root.FullName, "pack");
            var declarations = new MaelstromCapabilityRegistry();
            foreach (var reader in new[] { "disk", producer })
                declarations.RegisterFactReader(game, reader, (_, _, _) => throw new InvalidOperationException());
            OnboardingRegistry.SavePack(pack, game, anchors, declarations);
            byte[] oldOutput = [0, 1, 2, 3];
            await File.WriteAllBytesAsync(Path.Combine(root.FullName, source), [4, 5]);
            await File.WriteAllBytesAsync(Path.Combine(root.FullName, output), oldOutput);
            await using var scheduler = new OperationScheduler(root.FullName, Path.Combine(root.FullName, "locks"));
            await using var host = new JobDeckHost(root.FullName, scheduler, fileAdapter: new(root.FullName, game, pack));
            var initial = host.Deck.State;
            var card = initial.Deck.Cards.Single();
            var request = new JobDeckRequest("step-card", JsonSerializer.SerializeToElement(new { cardId = card.Id, revision = initial.Revision }), Guid.NewGuid().ToString("N"));
            var reply = await JobDeckWire.CallAsync(root.FullName, JsonSerializer.SerializeToUtf8Bytes(request, JobDeckRules.Json));
            Assert.True(reply.GetProperty("ok").GetBoolean());
            await host.Deck.DrainAsync().WaitAsync(TimeSpan.FromSeconds(10));
            Assert.Empty(OperationScheduler.History(root.FullName));
            Assert.Equal(oldOutput, await File.ReadAllBytesAsync(Path.Combine(root.FullName, output)));
        }
        finally { root.Delete(true); }
    }

    [Theory]
    [InlineData("desktop", "document", "draft.txt", "saved.txt")]
    [InlineData("audio-editor", "waveform", "clip.pcm", "exported.pcm")]
    public async Task FreshHostLoadsPackAndRunsOneCard(string game, string producer, string source, string output)
    {
        var root = Directory.CreateTempSubdirectory();
        try
        {
            using var anchors = new ContextAnchorRegistry();
            var pack = Path.Combine(root.FullName, "pack");
            var declarations = new MaelstromCapabilityRegistry();
            foreach (var reader in new[] { "disk", producer })
                declarations.RegisterFactReader(game, reader, (_, _, _) => throw new InvalidOperationException("Authoring callback ran."));
            OnboardingRegistry.SavePack(pack, game, anchors, declarations);
            byte[] expected = game == "desktop" ? "Edited draft\r\n"u8.ToArray() : [0, 128, 255, 127];
            await File.WriteAllBytesAsync(Path.Combine(root.FullName, source), expected);
            await using var scheduler = new OperationScheduler(root.FullName, Path.Combine(root.FullName, "locks"));
            await using var host = new JobDeckHost(root.FullName, scheduler, fileAdapter: new(root.FullName, game, pack));
            var initial = host.Deck.State;
            var chosen = initial.Deck.Cards.Single();
            var other = chosen with { Id = Guid.NewGuid().ToString("N") };
            host.Deck.Replace(initial.Deck with { Cards = [other, chosen] }, initial.Revision);
            var runId = Guid.NewGuid().ToString("N");
            var request = JsonSerializer.SerializeToUtf8Bytes(new JobDeckRequest("step-card", JsonSerializer.SerializeToElement(new { cardId = chosen.Id, revision = host.Deck.State.Revision }),
                runId), JobDeckRules.Json);
            for (int replay = 0; replay < 2; replay++)
            {
                var reply = await JobDeckWire.CallAsync(root.FullName, request);
                Assert.True(reply.GetProperty("ok").GetBoolean(), reply.GetProperty("error").ToString());
                await host.Deck.DrainAsync().WaitAsync(TimeSpan.FromSeconds(10));
            }
            Assert.Equal(expected, await File.ReadAllBytesAsync(Path.Combine(root.FullName, output)));
            var receipt = Assert.Single(OperationScheduler.History(root.FullName));
            Assert.Equal(OperationState.Completed, receipt.State);
            Assert.Equal(game + ".write", receipt.Request.Operation);
            var admissionPath = Path.Combine(root.FullName, "operations", receipt.Request.Id, "job-card.json");
            using var admission = JsonDocument.Parse(await File.ReadAllTextAsync(admissionPath));
            Assert.Equal(chosen.Id, admission.RootElement.GetProperty("card").GetProperty("Id").GetString());
            Assert.Equal(runId, admission.RootElement.GetProperty("runRequestId").GetString());
            Assert.Equal(receipt.Request.Id, admission.RootElement.GetProperty("operationId").GetString());
        }
        finally { root.Delete(true); }
    }
}
