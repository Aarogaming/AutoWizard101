using System.Text.Json;
using Maelstrom.DeckApi;
using ProjectMaelstrom.Onboarding;
using ProjectMaelstrom.Routing;
using ProjectMaelstrom.Utilities;

namespace ProjectMaelstrom.Tests;

public sealed class FileWorkspaceHostTests
{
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
            var request = JsonSerializer.SerializeToUtf8Bytes(new JobDeckRequest("step", JsonSerializer.SerializeToElement(new { }),
                Guid.NewGuid().ToString("N")), JobDeckRules.Json);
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
        }
        finally { root.Delete(true); }
    }
}
