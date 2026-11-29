using System.Text.Json;
using ProjectMaelstrom.Data;
using ProjectMaelstrom.Utilities;

namespace ProjectMaelstrom.Tests;

public sealed class MultiProviderRefreshTests
{
    [Theory]
    [InlineData(false, false)]
    [InlineData(true, false)]
    [InlineData(false, true)]
    public async Task SaveWaitsForBothReaders(bool pause, bool expireFirstReply)
    {
        var root = Directory.CreateTempSubdirectory().FullName;
        try
        {
            using var hub = new MaelstromDataHub(seedDefaultW101Packs: false);
            await using var scheduler = new OperationScheduler(root, Path.Combine(root, "locks"));
            var now = DateTime.UtcNow;
            hub.PublishFacts(new("desktop", "draft", now.AddSeconds(-8), new(), "snapshot"));
            var save = new JobCardSpec(Guid.NewGuid().ToString("N"), "work", "Save", true,
                DataRequests: ["document.changes", "disk.space"]);
            var other = save with { Id = Guid.NewGuid().ToString("N"), Title = "Inspect", Priority = 99, DataRequests = [] };
            var output = Path.Combine(root, "saved.txt");
            var runs = 0;
            var routine = new JobRoutine(new("work", "Work", "Tools", "offline", "*", "Offline", true, false, [], "Replay"),
                _ => { }, (chosen, facts) => new(new(Guid.NewGuid().ToString("N"), "app.save", "1", 5, false, "draft", new Dictionary<string, string>()),
                (_, _) =>
                {
                    Assert.Equal(save.Id, chosen.Id);
                    Assert.Equal(pause ? 2 : 1, facts!.Values["document.changes"].GetInt32());
                    Assert.Equal(pause ? 2 : 1, facts.Values["disk.space"].GetInt32());
                    Interlocked.Increment(ref runs);
                    File.AppendAllText(output, "saved");
                    return Task.FromResult(OperationOutcome.Completed("Saved", output));
                }), Facts: [new("document.changes", "number", "count", "document", true, "Save"),
                    new("disk.space", "number", "count", "disk", true, "Save")]);
            var registry = new ProjectMaelstrom.Routing.MaelstromCapabilityRegistry();
            var refresh = registry.CreateCardRefresh(hub, () => now);
            var requests = System.Threading.Channels.Channel.CreateUnbounded<(string Key, Action Reply, Task Published)>();
            foreach (var name in new[] { "document", "disk" })
            {
                var calls = 0;
                registry.RegisterFactReader("desktop", name, async (target, keys, _) =>
                {
                    var generation = Interlocked.Increment(ref calls);
                    var key = Assert.Single(keys);
                    var release = new TaskCompletionSource(TaskCreationOptions.RunContinuationsAsynchronously);
                    var published = new TaskCompletionSource(TaskCreationOptions.RunContinuationsAsynchronously);
                    await requests.Writer.WriteAsync((key, () => release.SetResult(), published.Task));
                    await release.Task;
                    hub.PublishFacts(new("desktop", target, now, new() { [key] = JsonSerializer.SerializeToElement(generation) }, name));
                    published.SetResult();
                });
            }
            await using var deck = new JobDeckService(root, scheduler, [routine], new("Tools", "desktop", [other, save]),
                () => hub.Borrow().LatestFacts, () => now, refresh);
            using var timeout = new CancellationTokenSource(TimeSpan.FromSeconds(10));
            async Task<(Action Reply, Task Published)> Start()
            {
                deck.Start(Guid.NewGuid().ToString("N"), continuous: false);
                var first = await requests.Reader.ReadAsync(timeout.Token);
                var second = await requests.Reader.ReadAsync(timeout.Token);
                Assert.Equal("document.changes", first.Key);
                Assert.Equal("disk.space", second.Key);
                second.Reply();
                await second.Published.WaitAsync(timeout.Token);
                Assert.Empty(deck.State.Progress);
                Assert.False(File.Exists(output));
                return (first.Reply, first.Published);
            }
            var pending = await Start();
            if (pause)
            {
                deck.Pause();
                await deck.DrainAsync().WaitAsync(timeout.Token);
                var old = pending;
                pending = await Start();
                old.Reply();
                await old.Published.WaitAsync(timeout.Token);
                Assert.Empty(deck.State.Progress);
                Assert.False(File.Exists(output));
            }
            if (expireFirstReply) now = now.AddSeconds(8);
            pending.Reply();
            await deck.DrainAsync().WaitAsync(timeout.Token);
            if (expireFirstReply)
            {
                Assert.Empty(deck.State.Progress);
                Assert.Empty(OperationScheduler.History(root));
                Assert.False(File.Exists(output));
                return;
            }
            Assert.Equal("saved", File.ReadAllText(output));
            Assert.Equal(1, runs);
            Assert.Equal(1, Assert.Single(deck.State.Progress).Value.Completed);
            Assert.Single(OperationScheduler.History(root));
        }
        finally { Directory.Delete(root, true); }
    }
}
