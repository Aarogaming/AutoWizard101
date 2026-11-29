using ProjectMaelstrom.Utilities;

namespace ProjectMaelstrom.Tests;

public sealed class W101PetDanceCardTests
{
    private static readonly JobCardSpec Card = new("6b158867070944b2a001b4611b0df23d", "w101.pet.dance", "Dance", AttemptLimit: 1,
        Settings: new() { ["level"] = "1", ["maxEnergy"] = "8", ["snacks"] = "none" });

    [Fact]
    public void AdmissionRequiresSeparateSessionPermissionAndBoundedCard()
    {
        Assert.NotNull(W101PetDanceCard.Block(Card, false));
        Assert.NotNull(W101PetDanceCard.Block(Card with { Settings = null }, true));
        Assert.NotNull(W101PetDanceCard.Block(Card with { Runs = 2 }, true));
        Assert.NotNull(W101PetDanceCard.Block(Card with { AttemptLimit = 2 }, true));
        Assert.NotNull(W101PetDanceCard.Block(Card with { Settings = new() { ["level"] = "2", ["maxEnergy"] = "8" } }, true));
        Assert.Null(W101PetDanceCard.Block(Card, true));
    }

    [Theory]
    [InlineData(8, 8, 8, 0, null)]
    [InlineData(7, 8, 8, 0, "entry-energy-insufficient")]
    [InlineData(100, 9, 8, 0, "entry-energy-over-cap")]
    [InlineData(100, 0, 8, 0, "entry-energy-reading-invalid")]
    [InlineData(100, 8, 0, 0, "entry-energy-cap-required")]
    [InlineData(100, 8, 8, 5001, "entry-energy-reading-unavailable-or-stale")]
    [InlineData(100, 8, 8, -1, "entry-energy-reading-unavailable-or-stale")]
    public void EnergyGateRejectsUnsafeOrStaleEntry(int current, int cost, int cap, int ageMs, string? expected)
    {
        const long now = 100 * TimeSpan.TicksPerSecond;
        var candidate = new W101DanceEnergyCandidate(current, cost, now - ageMs * TimeSpan.TicksPerMillisecond);
        Assert.Equal(expected, W101PetDanceCard.EnergyBlock(candidate, cap, now));
        Assert.NotNull(W101PetDanceCard.EnergyBlock(null, 8, now));
    }

    [Fact]
    public async Task OwnedSchedulerFactoryCannotStartCountdownWithoutLease()
    {
        const string target = "pid-1234-start-5678";
        var options = new PetDanceVisitOptions(target, new(1282, 760), "visit", PetDanceArena.WizardCity, true);
        var created = false;
        var job = PetDanceScheduledVisit.PrepareOwned(options, new Dictionary<string, string>(), (_, _) =>
        {
            created = true;
            throw new InvalidOperationException();
        });

        var unowned = new OperationContext(job.Request, "unused", null);
        var failure = await Assert.ThrowsAsync<InvalidOperationException>(() => job.Execute(unowned, default));
        Assert.Contains("matching shared owner", failure.Message);
        Assert.False(created);
    }

    [Fact]
    public async Task DisconnectedNativeHostExposesDanceButCannotPrepareIt()
    {
        var root = Path.Combine(Path.GetTempPath(), "maelstrom-dance-host-test-" + Guid.NewGuid().ToString("N"));
        try
        {
            await using var scheduler = new OperationScheduler(root, Path.Combine(root, "locks"));
            await using var host = new JobDeckHost(root, scheduler);
            var card = Assert.Single(host.Deck.Catalog, routine => routine.Id == Card.RoutineId);
            Assert.True(card.Available);
            Assert.Contains(card.Options, option => option.Name == "maxEnergy" && option.Default == "0");
            host.Deck.Replace(host.Deck.State.Deck with { Cards = [Card with { InDeck = true }] }, host.Deck.State.Revision);
            var facts = new JobFacts("wizard101", "synthetic-target", DateTime.UtcNow, [], "test");
            var blocked = Assert.Single(host.Deck.Preview(facts));
            Assert.False(blocked.Ready);
            Assert.Contains("explicitly enable", blocked.Reason);
            Assert.Equal(0, scheduler.Pending);
        }
        finally
        {
            if (Directory.Exists(root)) Directory.Delete(root, true);
        }
    }
}
