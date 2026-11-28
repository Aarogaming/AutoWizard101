using System.Text.Json;
using ProjectMaelstrom.Data;
using ProjectMaelstrom.Utilities;

namespace ProjectMaelstrom.Tests;

public sealed class ScheduledFactRefreshTests
{
    [Theory]
    [InlineData("desktop", "document.changes", "document-reader", "Save", "finish")]
    [InlineData("audio-editor", "clip.samples", "waveform-reader", "Export", "finish")]
    [InlineData("desktop", "document.changes", "document-reader", "Save", "pause")]
    [InlineData("audio-editor", "clip.samples", "waveform-reader", "Export", "stop")]
    public async Task OrdinaryStartWaitsForItsAdapter(string game, string fact, string producer, string intent, string control)
    {
        var root = Directory.CreateTempSubdirectory().FullName;
        try
        {
            using var hub = new MaelstromDataHub();
            await using var scheduler = new OperationScheduler(root, Path.Combine(root, "locks"));
            var now = DateTime.UtcNow;
            var target = game + "-target";
            void Observe(DateTime at) => hub.PublishFacts(new(game, target, at, new() { [fact] = JsonSerializer.SerializeToElement(2) }, producer));
            Observe(now.AddSeconds(-5));
            var requested = new TaskCompletionSource<CancellationToken>(TaskCreationOptions.RunContinuationsAsynchronously);
            var reply = new TaskCompletionSource(TaskCreationOptions.RunContinuationsAsynchronously);
            var published = new TaskCompletionSource(TaskCreationOptions.RunContinuationsAsynchronously);
            int calls = 0;
            var providers = new Dictionary<(string, string), Func<string, string[], CancellationToken, Task>>
            {
                [(game, producer)] = async (subject, keys, token) =>
                {
                    Assert.Equal(target, subject);
                    Assert.Equal(fact, Assert.Single(keys));
                    Interlocked.Increment(ref calls);
                    requested.SetResult(token);
                    await reply.Task;
                    Observe(now);
                    published.SetResult();
                }
            };
            var card = new JobCardSpec(Guid.NewGuid().ToString("N"), "work", intent, true, DataRequests: [fact]);
            var alternative = card with { Id = Guid.NewGuid().ToString("N"), Title = "Inspect", Priority = 99, DataRequests = [] };
            var audio = game == "audio-editor";
            short[] samples = [120, -240];
            var artifact = Path.Combine(root, audio ? "clip.pcm" : "document.txt");
            var routine = new JobRoutine(new("work", intent, "Tools", "replay", "*", "Offline", true, false, [], "Synthetic"),
                _ => { }, (chosen, _) => new(new(Guid.NewGuid().ToString("N"), "app.work", "1", 5, false, target, new Dictionary<string, string>()),
                (_, _) =>
                {
                    Assert.Equal(card.Id, chosen.Id);
                    if (audio)
                    {
                        using var writer = new BinaryWriter(File.Create(artifact));
                        foreach (short sample in samples) writer.Write(sample);
                    }
                    else File.WriteAllText(artifact, "Edited document");
                    return Task.FromResult(OperationOutcome.Completed(chosen.Title, artifact));
                }), Facts: [new(fact, "number", "count", producer, true, intent)]);
            await using var deck = new JobDeckService(root, scheduler, [routine], new("Tools", game, [alternative, card]), () => hub.Borrow().LatestFacts, () => now, new(hub, providers, () => now));
            Assert.False(deck.Preview().Single(e => e.CardId == card.Id).Ready);
            Assert.Equal(0, calls);
            deck.Start(Guid.NewGuid().ToString("N"), continuous: control != "finish");
            var token = await requested.Task.WaitAsync(TimeSpan.FromSeconds(5));
            Assert.Empty(deck.State.Progress);
            if (control == "pause") deck.Pause();
            if (control == "stop") deck.Stop();
            Assert.Equal(control != "finish", token.IsCancellationRequested);
            reply.SetResult();
            await published.Task.WaitAsync(TimeSpan.FromSeconds(5));
            deck.RefreshEligibility();
            await deck.DrainAsync().WaitAsync(TimeSpan.FromSeconds(5));
            Assert.Equal(1, calls);
            if (control == "finish")
            {
                if (audio) Assert.Equal(new byte[] { 120, 0, 16, 255 }, File.ReadAllBytes(artifact));
                else Assert.Equal("Edited document", File.ReadAllText(artifact));
                Assert.Equal(1, deck.State.Progress[card.Id].Completed);
            }
            else
            {
                Assert.False(File.Exists(artifact));
                Assert.Empty(deck.State.Progress);
                Assert.Equal("Paused", deck.State.Status);
            }
        }
        finally { Directory.Delete(root, true); }
    }
}
