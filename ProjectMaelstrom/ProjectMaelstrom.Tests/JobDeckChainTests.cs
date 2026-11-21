using System.Text.Json;
using ProjectMaelstrom.Utilities;

namespace ProjectMaelstrom.Tests;

/// <summary>Synthetic travel → interact → conversation chain over the real deck and one real
/// scheduler. No client, window or input dispatcher exists here: each card only edits a fake
/// world, and the "observer" is a test method that snapshots that world into a cached frame
/// exactly as the host's refresh loop does. The chain is gated by observed facts, never by a
/// card's own receipt.</summary>
public sealed class JobDeckChainTests : IDisposable
{
    private const string Game = "test-game";
    private const string Destination = "pavilion";

    private sealed class World
    {
        public volatile bool Prompt, Dialogue;
        // Ticks at which a qualified observer starts reporting verified arrival. MaxValue = never.
        public long ArrivalVisibleTicks = long.MaxValue;
    }

    private sealed record Admission(string Card, bool PromptOpen, bool DialogueOpen, bool ArrivalShown);

    private readonly string _root = Path.Combine(Path.GetTempPath(), "maelstrom-chain-test-" + Guid.NewGuid().ToString("N"));
    private readonly World _world = new();
    private readonly List<Admission> _admissions = [];
    private readonly object _gate = new();
    private long _ticks = new DateTime(2026, 11, 20, 12, 0, 0, DateTimeKind.Utc).Ticks;
    private JobFacts? _facts;
    private int _running, _maxRunning;
    private JobCardSpec _travel = null!, _interact = null!, _talk = null!;

    public JobDeckChainTests() => Directory.CreateDirectory(_root);
    public void Dispose() { if (Directory.Exists(_root)) Directory.Delete(_root, true); }

    private OperationScheduler Scheduler() => new(_root, Path.Combine(_root, "locks"));
    private DateTime ManualClock() => new(Interlocked.Read(ref _ticks), DateTimeKind.Utc);
    private void Tick(double seconds) => Interlocked.Add(ref _ticks, TimeSpan.FromSeconds(seconds).Ticks);
    private static string Id() => Guid.NewGuid().ToString("N");

    private JobFacts Snapshot(DateTime observed)
    {
        var values = new Dictionary<string, JsonElement>
        {
            ["interactionPrompt"] = JsonSerializer.SerializeToElement(_world.Prompt),
            ["dialogue"] = JsonSerializer.SerializeToElement(_world.Dialogue)
        };
        // A qualified observer reports a verified destination ID; otherwise the key is absent.
        if (observed.Ticks >= Interlocked.Read(ref _world.ArrivalVisibleTicks))
            values["navigation.arrived"] = JsonSerializer.SerializeToElement(Destination);
        return new(Game, "test-target", observed, values, "synthetic-observer");
    }

    /// <summary>One fresh frame taken now on the manual clock, as a refresh tick would cache it.</summary>
    private void Frame() => Volatile.Write(ref _facts, Snapshot(ManualClock()));

    private JobRoutine Sim(string id, Func<World, CancellationToken, Task<OperationOutcome>> run) => new(
        new(id, id, "Synthetic", "replay", "*", "Synthetic chain fixture", true, true, [], "Write-capable synthetic card; sends no input."),
        _ => { },
        (_, _) => new(new(Id(), "deck." + id, "1", 10, true, "test-target", new Dictionary<string, string>()), async (_, token) =>
        {
            var running = Interlocked.Increment(ref _running);
            int seen;
            do { seen = _maxRunning; } while (running > seen && Interlocked.CompareExchange(ref _maxRunning, running, seen) != seen);
            try
            {
                lock (_gate) _admissions.Add(new(id, _world.Prompt, _world.Dialogue,
                    DateTime.UtcNow.Ticks >= Interlocked.Read(ref _world.ArrivalVisibleTicks)));
                return await run(_world, token);
            }
            finally { Interlocked.Decrement(ref _running); }
        }));

    private static Task<OperationOutcome> Done(string message) => Task.FromResult(OperationOutcome.Completed(message));

    private JobDeckService Deck(OperationScheduler scheduler, Func<DateTime> clock, bool gateOnArrival = false,
        int talkRuns = 2, Action<World>? travel = null, Func<World, CancellationToken, Task<OperationOutcome>>? interact = null,
        Action<World>? talk = null)
    {
        static JobCondition Is(string fact, object value) => new(fact, "eq", JsonSerializer.SerializeToElement(value));
        var routines = new[]
        {
            Sim("sim.travel", (w, _) =>
            {
                if (travel is null) { w.Prompt = true; Interlocked.Exchange(ref w.ArrivalVisibleTicks, 0); }
                else travel(w);
                return Done("Synthetic travel finished.");
            }),
            Sim("sim.interact", interact ?? ((w, _) => { w.Prompt = false; w.Dialogue = true; return Done("Synthetic interaction finished."); })),
            Sim("sim.conversation", (w, _) => { (talk ?? (x => x.Dialogue = false))(w); return Done("Synthetic conversation finished."); })
        };
        JobCondition[] interactConditions = gateOnArrival
            ? [Is("interactionPrompt", true), Is("navigation.arrived", Destination)]
            : [Is("interactionPrompt", true)];
        _travel = new(Id(), "sim.travel", "Travel", true, Priority: 10, Runs: 1, CooldownSeconds: 1);
        _interact = new(Id(), "sim.interact", "Interact", true, Priority: 20, Runs: 1, CooldownSeconds: 1, Conditions: interactConditions);
        _talk = new(Id(), "sim.conversation", "Conversation", true, Priority: 30, Runs: talkRuns, CooldownSeconds: 1,
            Conditions: [Is("dialogue", true)]);
        return new(_root, scheduler, routines, new("Chain deck", Game, [_travel, _interact, _talk]),
            () => Volatile.Read(ref _facts), clock);
    }

    private static async Task Idle(JobDeckService deck)
    {
        using var timeout = new CancellationTokenSource(10000);
        while (deck.State.ActiveCard != null) await Task.Delay(10, timeout.Token);
    }

    private static async Task Until(Func<bool> condition, string what, int milliseconds = 20000)
    {
        using var timeout = new CancellationTokenSource(milliseconds);
        try { while (!condition()) await Task.Delay(20, timeout.Token); }
        catch (OperationCanceledException) { throw new Xunit.Sdk.XunitException("Timed out waiting for " + what + "."); }
    }

    private string[] Order() { lock (_gate) return _admissions.Select(a => a.Card).ToArray(); }
    private Admission[] Misfires()
    {
        lock (_gate)
            return _admissions.Where(a => a.Card == "sim.interact" && !a.PromptOpen || a.Card == "sim.conversation" && !a.DialogueOpen).ToArray();
    }
    private string Reason(JobDeckService deck, JobCardSpec card) => deck.Preview().Single(e => e.CardId == card.Id).Reason;

    // ---- Reproduction: a cached frame observed before a game action must not admit the next write.

    [Fact]
    public async Task CachedFrameFromBeforeTravelCannotAdmitInteractAtTheDestination()
    {
        await using var scheduler = Scheduler();
        await using var deck = Deck(scheduler, ManualClock, travel: w => w.Prompt = false);
        _world.Prompt = true;            // standing at an old NPC when the deck starts
        Frame();                         // F0: prompt shown
        deck.Start(Id(), false); await Idle(deck);
        Assert.Equal(["sim.travel"], Order());   // Travel moved the wizard away: no prompt at the destination now.

        Tick(1.1);                       // F0 is still "fresh" (< 2 s) but predates the move; no new frame yet
        deck.Start(Id(), false); await Idle(deck);

        Assert.Empty(Misfires());        // Interact must not fire on the pre-travel prompt.
        Assert.Equal(["sim.travel"], Order());
        Assert.Contains("after the previous game action", Reason(deck, _interact));

        Tick(0.1); Frame();              // F1: observed after the release; prompt really gone
        deck.Start(Id(), false); await Idle(deck);
        Assert.Equal(["sim.travel"], Order());
        Assert.Contains("Condition unmet", Reason(deck, _interact));
    }

    [Fact]
    public async Task CachedFrameFromBeforeConversationCannotAdmitAnotherConversationCopy()
    {
        await using var scheduler = Scheduler();
        await using var deck = Deck(scheduler, ManualClock);
        Frame();                                                   // F0: nothing visible yet
        deck.Start(Id(), false); await Idle(deck);                 // Travel (arrives, prompt appears)
        Tick(0.2); Frame();                                        // F1: prompt shown, after travel's release
        deck.Start(Id(), false); await Idle(deck);                 // Interact (opens dialogue)
        Tick(0.2); Frame();                                        // F2: dialogue shown
        deck.Start(Id(), false); await Idle(deck);                 // Conversation copy 1 (closes dialogue)
        Assert.Equal(["sim.travel", "sim.interact", "sim.conversation"], Order());

        Tick(1.1);                                                 // F2 is < 2 s old and still shows dialogue
        deck.Start(Id(), false); await Idle(deck);
        Assert.Empty(Misfires());                                  // a second Space must not go into a closed dialogue
        Assert.Equal(3, Order().Length);
        Assert.Contains("after the previous game action", Reason(deck, _talk));

        Tick(0.1); Frame();                                        // F3: fresh, dialogue closed
        deck.Start(Id(), false); await Idle(deck);
        Assert.Equal(3, Order().Length);
        Assert.Contains("Condition unmet", Reason(deck, _talk));

        // A genuinely new dialogue seen in a fresh frame still admits the second copy: the barrier delays, it does not forbid.
        _world.Dialogue = true; Tick(0.1); Frame();
        deck.Start(Id(), false); await Idle(deck);
        Assert.Equal(["sim.travel", "sim.interact", "sim.conversation", "sim.conversation"], Order());
        Assert.Equal(2, deck.State.Progress[_talk.Id].Completed);
    }

    // ---- A newer timestamp is not proof of a transition.

    [Fact]
    public async Task FreshFrameShowingAnUnchangedPromptDoesNotProveTheTransition()
    {
        await using var scheduler = Scheduler();
        // The interaction's dispatch was accepted and released, but the game did not react: the adapter overclaims.
        await using var deck = Deck(scheduler, ManualClock, interact: (_, _) => Done("Synthetic interaction dispatched; game did not react."));
        Frame();
        deck.Start(Id(), false); await Idle(deck);                 // Travel
        Tick(0.2); Frame();
        deck.Start(Id(), false); await Idle(deck);                 // Interact "completes", world unchanged
        Tick(0.2); Frame();                                        // fresh frame, observed after release: prompt unchanged, no dialogue
        Assert.True(Snapshot(ManualClock()).Values["interactionPrompt"].GetBoolean());

        deck.Start(Id(), false); await Idle(deck);
        Assert.Equal(["sim.travel", "sim.interact"], Order());     // the chain did not advance
        var talk = deck.Preview().Single(e => e.CardId == _talk.Id);
        Assert.False(talk.Ready);
        Assert.Contains("Condition unmet", talk.Reason);
        Assert.Equal("All copies completed.", Reason(deck, _interact));   // and Interact was not repeated
        Assert.False(deck.State.Progress.ContainsKey(_talk.Id));

        _world.Dialogue = true; Tick(0.2); Frame();                // evidence arrives later
        deck.Start(Id(), false); await Idle(deck);
        Assert.Equal(["sim.travel", "sim.interact", "sim.conversation"], Order());
    }

    // ---- Verified arrival drives the chain, automatically, through one scheduler.

    [Fact]
    public async Task VerifiedArrivalAdvancesTheChainAutomaticallyThroughOneScheduler()
    {
        await using var scheduler = Scheduler();
        await using var deck = Deck(scheduler, () => DateTime.UtcNow, gateOnArrival: true, talkRuns: 1,
            // Travel finishes first; a qualified observer verifies arrival 700 ms later.
            travel: w => { w.Prompt = true; Interlocked.Exchange(ref w.ArrivalVisibleTicks, DateTime.UtcNow.AddMilliseconds(700).Ticks); });
        using var observer = new CancellationTokenSource();
        var frames = Task.Run(async () =>
        {
            while (!observer.IsCancellationRequested) { Volatile.Write(ref _facts, Snapshot(DateTime.UtcNow)); await Task.Delay(50); }
        });
        try
        {
            await Until(() => Volatile.Read(ref _facts) is not null, "the first observation");
            deck.Start(Id(), true);                                // one start; no further manual steps
            await Until(() => deck.State.Status == "Finished", "the chain to finish");
        }
        finally { observer.Cancel(); await frames; }

        Assert.Equal(["sim.travel", "sim.interact", "sim.conversation"], Order());
        Assert.Empty(Misfires());
        lock (_gate) Assert.True(_admissions.Single(a => a.Card == "sim.interact").ArrivalShown);   // never before verified arrival
        Assert.Equal(1, _maxRunning);                              // one scheduler, one card at a time
        var history = OperationScheduler.History(_root);
        Assert.Equal(3, history.Length);
        Assert.All(history, receipt => Assert.Equal(OperationState.Completed, receipt.State));
        Assert.All(new[] { _travel, _interact, _talk }, card => Assert.Equal(1, deck.State.Progress[card.Id].Completed));
    }

    [Fact]
    public async Task ArrivalStaysUnavailableUntilAQualifiedObserverSuppliesIt()
    {
        var arrival = JobFactCatalog.Find("navigation.arrived");
        Assert.NotNull(arrival);
        Assert.False(arrival!.ProducerAvailable);
        Assert.Equal("unavailable", arrival.Producer);
        Assert.Equal("string", arrival.Kind);
        // A card cannot declare its own producer for a standard fact.
        Assert.Throws<InvalidDataException>(() => JobFactCatalog.Freeze(
            [new JobFactDefinition("navigation.arrived", "string", "", "synthetic", true, "Self-declared producer.")]));

        await using var scheduler = Scheduler();
        await using var deck = Deck(scheduler, ManualClock, gateOnArrival: true);
        _world.Prompt = true; Frame();                             // a prompt and fresh frames, but no arrival value
        Assert.Contains("Unknown: navigation.arrived", Reason(deck, _interact));
        Assert.Equal(["sim.travel"], deck.Preview().Where(e => e.Ready).Select(e => deck.State.Deck.Cards.Single(c => c.Id == e.CardId).RoutineId).ToArray());

        Interlocked.Exchange(ref _world.ArrivalVisibleTicks, 0); Tick(0.1); Frame();   // the observer now verifies arrival
        Assert.Equal("Ready", Reason(deck, _interact));
    }

    // ---- Stop and takeover are preserved: a chain never resumes itself.

    [Fact]
    public async Task TakeoverInterruptionHaltsTheChainWithoutAutomaticResume()
    {
        await using var scheduler = Scheduler();
        await using var deck = Deck(scheduler, () => DateTime.UtcNow, gateOnArrival: true, talkRuns: 1,
            interact: (w, _) =>
            {
                w.Prompt = false; w.Dialogue = true;               // the world moved on, but the user took over
                return Task.FromResult(new OperationOutcome(OperationState.Interrupted, "User takeover during interaction.", []));
            });
        using var observer = new CancellationTokenSource();
        var frames = Task.Run(async () =>
        {
            while (!observer.IsCancellationRequested) { Volatile.Write(ref _facts, Snapshot(DateTime.UtcNow)); await Task.Delay(50); }
        });
        try
        {
            await Until(() => Volatile.Read(ref _facts) is not null, "the first observation");
            deck.Start(Id(), true);
            await Until(() => deck.State.Status == "Paused", "the interrupted chain to pause");
            await Task.Delay(2600);                                // two or more pump ticks with valid dialogue facts
        }
        finally { observer.Cancel(); await frames; }

        Assert.Equal(["sim.travel", "sim.interact"], Order());
        Assert.Equal("Paused", deck.State.Status);
        Assert.False(deck.State.Progress.ContainsKey(_talk.Id));
        Assert.Equal(0, deck.State.Progress[_interact.Id].Completed);
    }

    [Fact]
    public async Task StopCancelsTheActiveCardAndNothingFurtherIsAdmitted()
    {
        await using var scheduler = Scheduler();
        var entered = new TaskCompletionSource(TaskCreationOptions.RunContinuationsAsynchronously);
        var release = new TaskCompletionSource(TaskCreationOptions.RunContinuationsAsynchronously);
        await using var deck = Deck(scheduler, () => DateTime.UtcNow, gateOnArrival: true, talkRuns: 1,
            interact: async (_, token) =>
            {
                entered.SetResult();
                await release.Task.WaitAsync(token);               // cancelled by Stop
                return OperationOutcome.Completed("Unreachable after Stop.");
            });
        using var observer = new CancellationTokenSource();
        var frames = Task.Run(async () =>
        {
            while (!observer.IsCancellationRequested) { Volatile.Write(ref _facts, Snapshot(DateTime.UtcNow)); await Task.Delay(50); }
        });
        try
        {
            await Until(() => Volatile.Read(ref _facts) is not null, "the first observation");
            deck.Start(Id(), true);
            await entered.Task.WaitAsync(TimeSpan.FromSeconds(15));
            deck.Stop();
            await Until(() => deck.State.ActiveCard is null && deck.State.Status == "Paused", "Stop to drain the active card");
            _world.Prompt = false; _world.Dialogue = true;         // dialogue facts that would admit Conversation
            await Task.Delay(2600);
        }
        finally { observer.Cancel(); await frames; release.TrySetResult(); }

        Assert.Equal(["sim.travel", "sim.interact"], Order());
        Assert.False(deck.State.Progress.ContainsKey(_talk.Id));
        Assert.Equal(0, deck.State.Progress[_interact.Id].Completed);
        Assert.Equal(1, _maxRunning);
    }
}
