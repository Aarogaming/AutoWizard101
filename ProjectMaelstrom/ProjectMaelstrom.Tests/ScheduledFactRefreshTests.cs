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
    [InlineData("desktop", "document.changes", "document-reader", "Save", "replace")]
    [InlineData("desktop", "document.changes", "document-reader", "Save", "rebind")]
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
                    if (calls == 2 && control is ("pause" or "stop"))
                    {
                        token.ThrowIfCancellationRequested();
                        Observe(now);
                        return;
                    }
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
            deck.Start(Guid.NewGuid().ToString("N"), continuous: control is "pause" or "stop" or "rebind");
            var token = await requested.Task.WaitAsync(TimeSpan.FromSeconds(5));
            Assert.Empty(deck.State.Progress);
            if (control == "pause") deck.Pause();
            if (control == "stop") deck.Stop();
            if (control == "replace")
                providers[(game, producer)] = (_, _, _) => throw new InvalidOperationException("Old request reached the replacement.");
            Assert.Equal(control is "pause" or "stop", token.IsCancellationRequested);
            var replacement = new TaskCompletionSource(TaskCreationOptions.RunContinuationsAsynchronously);
            if (control == "rebind") providers[(game, producer)] = async (_, _, _) =>
            {
                Interlocked.Increment(ref calls);
                await replacement.Task;
                Observe(now);
            };
            reply.SetResult();
            await published.Task.WaitAsync(TimeSpan.FromSeconds(5));
            if (control != "rebind") deck.RefreshEligibility();
            await deck.DrainAsync().WaitAsync(TimeSpan.FromSeconds(5));
            if (control == "rebind")
            {
                Assert.False(File.Exists(artifact));
                deck.RefreshEligibility();
                Assert.Empty(deck.State.Progress);
                replacement.SetResult();
                await deck.DrainAsync().WaitAsync(TimeSpan.FromSeconds(5));
                Assert.Equal(2, calls);
                Assert.Equal("Edited document", File.ReadAllText(artifact));
                return;
            }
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
                Assert.Equal(control == "replace" ? "Deferred" : "Paused", deck.State.Status);
                if (control is "pause" or "stop")
                {
                    deck.Start(Guid.NewGuid().ToString("N"), continuous: false);
                    await deck.DrainAsync().WaitAsync(TimeSpan.FromSeconds(5));
                    Assert.Equal(2, calls);
                    Assert.Equal(1, deck.State.Progress[card.Id].Completed);
                    Assert.True(File.Exists(artifact));
                }
            }
        }
        finally { Directory.Delete(root, true); }
    }
}
