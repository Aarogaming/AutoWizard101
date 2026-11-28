using System.Text.Json;
using ProjectMaelstrom.Data;
using ProjectMaelstrom.Utilities;

namespace ProjectMaelstrom.Tests;

public sealed class DesktopSaveRefreshTests
{
    [Theory]
    [InlineData("document-A", 0, 2, true)]
    [InlineData("document-B", 0, 2, false)]
    [InlineData("document-A", 4, 2, false)]
    [InlineData("document-A", 0, 0, false)]
    public async Task RefreshResumesOnlyTheRequestedSave(string replyTarget, int age, int changes, bool expected)
    {
        var root = Directory.CreateTempSubdirectory().FullName;
        try
        {
            using var hub = new MaelstromDataHub();
            await using var scheduler = new OperationScheduler(root, Path.Combine(root, "locks"));
            var now = DateTime.UtcNow;
            const string key = "document.changes";
            var definition = new JobFactDefinition(key, "number", "count", "document-reader", true, "Unsaved changes");
            JobFacts Snapshot(string target, int seconds, int count) => new("desktop", target, now.AddSeconds(-seconds),
                new() { [key] = JsonSerializer.SerializeToElement(count) }, "document-reader");
            hub.PublishFacts(Snapshot("document-A", 5, 1));
            var save = new JobCardSpec(Guid.NewGuid().ToString("N"), "document", "Save", true,
                Conditions: [new(key, "gte", JsonSerializer.SerializeToElement(1))]);
            var inspect = new JobCardSpec(Guid.NewGuid().ToString("N"), "document", "Inspect", true, Priority: 1);
            var path = Path.Combine(root, "saved.txt");
            var routine = new JobRoutine(new("document", "Document", "Desktop", "inspect", "*", "Offline", true, false, [], "Replay"),
                _ => { }, (card, facts) => new(new(Guid.NewGuid().ToString("N"), "document.save", "1", 5, false, "document-A", new Dictionary<string,string>()),
                (_, _) =>
                {
                    Assert.Equal(save.Id, card.Id);
                    Assert.Equal("document-A", facts!.TargetId);
                    File.WriteAllText(path, "edited draft");
                    return Task.FromResult(OperationOutcome.Completed("Saved", path));
                }), Facts: [definition]);
            await using var deck = new JobDeckService(root, scheduler, [routine], new("Documents", "desktop", [inspect, save]),
                () => hub.Borrow().LatestFacts, () => now);
            var reply = new TaskCompletionSource(TaskCreationOptions.RunContinuationsAsynchronously);
            var calls = 0;
            var providers = new Dictionary<(string, string), Func<string, string[], CancellationToken, Task>>
            {
                [("desktop", "document-reader")] = async (target, keys, token) =>
                {
                    calls++;
                    Assert.Equal("document-A", target);
                    Assert.Equal(key, Assert.Single(keys));
                    await reply.Task.WaitAsync(token);
                    hub.PublishFacts(Snapshot(replyTarget, age, changes));
                }
            };
            var completion = new CardFactRefresh(hub, providers, () => now).ResumeAsync(deck, save.Id, "document-A", [definition], default);
            Assert.False(completion.IsCompleted);
            Assert.Empty(deck.State.Progress);
            reply.SetResult();
            await completion;
            await deck.DrainAsync();
            Assert.Equal(1, calls);
            Assert.Equal(expected, File.Exists(path));
            Assert.Equal(expected ? 1 : 0, OperationScheduler.History(root).Count());
            if (expected) Assert.Equal("edited draft", File.ReadAllText(path));
        }
        finally { Directory.Delete(root, true); }
    }
}
