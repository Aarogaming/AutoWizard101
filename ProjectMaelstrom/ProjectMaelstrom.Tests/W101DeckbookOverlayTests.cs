using System.Drawing;
using ProjectMaelstrom.Utilities;
using Xunit;

namespace ProjectMaelstrom.Tests;

public sealed class W101DeckbookOverlayTests
{
    [Theory]
    [InlineData(false, false, false, "target-changed", 0)]
    [InlineData(true, true, false, "foreground-verified", 0)]
    [InlineData(true, false, true, "foreground-requested", 1)]
    [InlineData(true, false, false, "foreground-refused", 1)]
    public void ExplicitFocusOnlyRequestsTheExactCurrentTarget(bool current, bool focused, bool accepted, string expected, int requests)
    {
        var target = new GameWindow(77, 1, 12, "WizardGraphicalClient", "Fixture");
        var calls = 0;
        var result = GameWindows.RequestAttachedForeground(target, window => current && window == target,
            () => focused ? target.Handle : (nint)99,
            handle => { calls++; Assert.Equal(target.Handle, handle); return accepted; });
        Assert.Equal(expected, result);
        Assert.Equal(requests, calls);
    }

    [Fact]
    public async Task ConnectionReadsTheExistingHostAndRejectsUnboundControls()
    {
        var root = Path.Combine(Path.GetTempPath(), "deckbook-" + Guid.NewGuid().ToString("N"));
        try
        {
            await using var scheduler = new OperationScheduler(root, Path.Combine(root, "locks"));
            await using var host = new JobDeckHost(root, scheduler);
            var client = new W101DeckbookConnection(root);
            var before = await client.ReadAsync(CancellationToken.None);
            Assert.Null(before.Target);
            Assert.False(before.AuthoringReady);
            Assert.Equal(host.Deck.State.Revision, before.State.Revision);
            Assert.NotEmpty(before.Catalog);
            foreach (var action in new[] { "play", "pause", "stop" })
                await Assert.ThrowsAsync<InvalidOperationException>(() =>
                    client.SendAsync(new(1, 1, "639309153237917251"), action, before.State.Revision, CancellationToken.None));
            var after = await client.ReadAsync(CancellationToken.None);
            Assert.Equal(before.State.Status, after.State.Status);
            Assert.Equal(0, scheduler.Pending);
        }
        finally { Directory.Delete(root, true); }
    }

    [Fact]
    public async Task WorkshopNeedsCurrentFocusAndAReleasedScheduler()
    {
        var root = Path.Combine(Path.GetTempPath(), "deckbook-" + Guid.NewGuid().ToString("N"));
        try
        {
            await using var scheduler = new OperationScheduler(root, Path.Combine(root, "locks"));
            var window = new GameWindow(101, 10, 639309153237917251, "WizardGraphicalClient", "Fixture");
            var focused = true;
            await using var host = new JobDeckHost(root, scheduler, () => (window, Volatile.Read(ref focused)));
            var client = new W101DeckbookConnection(root);
            var ready = await client.ReadAsync(CancellationToken.None);
            var target = Assert.IsType<W101DeckbookTarget>(ready.Target);
            Assert.True(ready.AuthoringReady);
            Assert.NotNull(ready.RoutineFacts);
            Assert.True(W101DeckbookOverlay.GrimoireBookWindow.CanOpenWorkshop(ready, target, true));
            Assert.False(W101DeckbookOverlay.GrimoireBookWindow.CanOpenWorkshop(ready, target, false));
            Assert.False(W101DeckbookOverlay.GrimoireBookWindow.CanOpenWorkshop(ready, target with { Handle = 202 }, true));

            Volatile.Write(ref focused, false);
            Assert.False((await client.ReadAsync(CancellationToken.None)).AuthoringReady);
            Volatile.Write(ref focused, true);

            var release = new TaskCompletionSource(TaskCreationOptions.RunContinuationsAsynchronously);
            var blocker = scheduler.Submit(new(Guid.NewGuid().ToString("N"), "fixture", "1", 15, false, "offline",
                new Dictionary<string, string>()), async (_, token) =>
                {
                    await release.Task.WaitAsync(token);
                    return OperationOutcome.Completed("Fixture released.");
                });
            try { Assert.False((await client.ReadAsync(CancellationToken.None)).AuthoringReady); }
            finally { release.TrySetResult(); }
            Assert.Equal(OperationState.Completed, (await blocker.Completion).State);
        }
        finally { Directory.Delete(root, true); }
    }

    [Fact]
    public void ReturningFocusRestoresVisibilityButDoesNotClearManualStop()
    {
        var signals = new W101RoutineControl();
        Assert.True(W101DeckbookOverlay.ShouldShow(true, false, 101, 101));
        Assert.False(W101DeckbookOverlay.ShouldShow(true, false, 101, 202));
        Assert.True(W101DeckbookOverlay.ShouldShow(true, false, 101, 101));
        signals.Stop();
        Assert.False(W101DeckbookOverlay.ShouldShow(true, false, 101, 202));
        Assert.True(W101DeckbookOverlay.ShouldShow(true, false, 101, 101));
        Assert.True(signals.Stopped);
    }

    [Fact]
    public async Task ControlsReachTheSameRunningHostAcrossFocusChanges()
    {
        static string Id() => Guid.NewGuid().ToString("N");
        var root = Path.Combine(Path.GetTempPath(), "deckbook-" + Id());
        try
        {
            await using var scheduler = new OperationScheduler(root, Path.Combine(root, "locks"));
            var window = new GameWindow(101, 10, 639309153237917251, "WizardGraphicalClient", "Fixture");
            var focused = true;
            await using var host = new JobDeckHost(root, scheduler, () => (window, Volatile.Read(ref focused)));
            var connection = new W101DeckbookConnection(root);
            var frame = await connection.ReadAsync(CancellationToken.None);
            var target = Assert.IsType<W101DeckbookTarget>(frame.Target);
            var graph = Path.Combine(root, "routine.json");
            File.WriteAllText(graph, System.Text.Json.JsonSerializer.Serialize(
                RoutineGraphs.BuiltIn("dodge-movement-draft"), RoutineGraphs.Json));
            var source = Path.Combine(AppContext.BaseDirectory, "TestData", "Routines", "dodge");
            var card = new JobCardSpec(Id(), "review.routine", "Offline fixture", true, Settings: new()
            {
                ["graphFile"] = graph,
                ["sessionFile"] = Path.Combine(source, "session.json")
            });
            var restored = host.Deck.Replace(frame.State.Deck with { Cards = [card] }, frame.State.Revision);

            async Task RunWhileQueued(bool stop)
            {
                var release = new TaskCompletionSource(TaskCreationOptions.RunContinuationsAsynchronously);
                var blocker = scheduler.Submit(new(Id(), "fixture", "1", 15, false, "offline", new Dictionary<string, string>()),
                    async (_, token) =>
                    {
                        await release.Task.WaitAsync(token);
                        return OperationOutcome.Completed("Fixture released.");
                    });
                try
                {
                    await connection.SendAsync(target, "play", restored.Revision, CancellationToken.None);
                    var started = await connection.ReadAsync(CancellationToken.None);
                    Assert.NotNull(started.State.ActiveOperation);
                    Volatile.Write(ref focused, false);
                    await Assert.ThrowsAsync<InvalidOperationException>(() =>
                        connection.SendAsync(target, "pause", restored.Revision, CancellationToken.None));
                    Volatile.Write(ref focused, true);
                    var returned = await connection.ReadAsync(CancellationToken.None);
                    Assert.Equal(started.State.ActiveOperation, returned.State.ActiveOperation);
                    await connection.SendAsync(target, stop ? "stop" : "pause", restored.Revision, CancellationToken.None);
                    var status = (await connection.ReadAsync(CancellationToken.None)).State.Status;
                    if (stop) Assert.Contains(status, new[] { "Stopping", "Paused" });
                    else Assert.Equal("Pausing", status);
                }
                finally { release.TrySetResult(); }
                await blocker.Completion;
                await host.Deck.DrainAsync();
                var finished = await connection.ReadAsync(CancellationToken.None);
                Assert.Equal("Paused", finished.State.Status);
                Assert.Equal(stop ? 0 : 1, finished.State.Progress[card.Id].Completed);
            }

            await RunWhileQueued(stop: false);
            restored = host.Deck.Reset(restored.Revision);
            await RunWhileQueued(stop: true);
        }
        finally { Directory.Delete(root, true); }
    }

    [Fact]
    public void DockBoundsCalculatesBottomRightCoordinates()
    {
        var client = new Rectangle(0, 0, 1920, 1080);
        var bounds = W101DeckbookOverlay.DockBounds(client, 96);

        // At 96 DPI: scale = 1.0, size = 52, margin = 16
        // right - size - margin = 1920 - 52 - 16 = 1852
        // bottom - size - margin - 32 = 1080 - 52 - 16 - 32 = 980
        Assert.Equal(52, bounds.Width);
        Assert.Equal(52, bounds.Height);
        Assert.Equal(1852, bounds.X);
        Assert.Equal(980, bounds.Y);
    }

    [Fact]
    public void DockBoundsScalesWithHighDpi()
    {
        var client = new Rectangle(0, 0, 3840, 2160);
        var bounds = W101DeckbookOverlay.DockBounds(client, 192); // 200% scale

        // At 192 DPI: scale = 2.0, size = 104, margin = 32
        // right - size - margin = 3840 - 104 - 32 = 3704
        // bottom - size - margin - 64 = 2160 - 104 - 32 - 64 = 1960
        Assert.Equal(104, bounds.Width);
        Assert.Equal(104, bounds.Height);
        Assert.Equal(3704, bounds.X);
        Assert.Equal(1960, bounds.Y);
    }

    [Fact]
    public void DockBoundsReturnsEmptyOnInvalidClient()
    {
        Assert.Equal(Rectangle.Empty, W101DeckbookOverlay.DockBounds(Rectangle.Empty, 96));
        Assert.Equal(Rectangle.Empty, W101DeckbookOverlay.DockBounds(new Rectangle(0, 0, -10, 500), 96));
    }

    [Fact]
    public void BookBoundsCentersWithinClientRect()
    {
        var client = new Rectangle(100, 100, 1920, 1080);
        var bounds = W101DeckbookOverlay.BookBounds(client, 96);

        // At 96 DPI: width = min(1920 - 32, 940) = 940
        // height = min(1080 - 32, 600) = 600
        // x = 100 + (1920 - 940) / 2 = 100 + 490 = 590
        // y = 100 + (1080 - 600) / 2 = 100 + 240 = 340
        Assert.Equal(940, bounds.Width);
        Assert.Equal(600, bounds.Height);
        Assert.Equal(590, bounds.X);
        Assert.Equal(340, bounds.Y);
    }

    [Fact]
    public void BookBoundsConstrainsOnSmallerResolution()
    {
        var client = new Rectangle(0, 0, 800, 500);
        var bounds = W101DeckbookOverlay.BookBounds(client, 96);

        // width = min(800 - 32, 940) = 768
        // height = min(500 - 32, 600) = 468
        // x = (800 - 768) / 2 = 16
        // y = (500 - 468) / 2 = 16
        Assert.Equal(768, bounds.Width);
        Assert.Equal(468, bounds.Height);
        Assert.Equal(16, bounds.X);
        Assert.Equal(16, bounds.Y);
    }

    [Fact]
    public void SpellbookMountsTheSharedHandWithDealtCardsAndRetainsTheCollection()
    {
        var catalog = JobDeckRoutines.Create().Select(routine => routine.Info).ToArray();
        JobCardSpec Card(string id, bool dealt, int priority) => JobDeckRoutines.NewCard(catalog.Single(routine => routine.Id == id)) with
        {
            InDeck = dealt,
            Priority = priority
        };
        var cards = new[] { Card("w101.goal.beastmoon", true, 30), Card("w101.goal.amber", true, 10),
            Card("w101.goal.boss-cheat", true, 20), Card("w101.goal.spellements", true, 40), Card("w101.goal.gear", false, 1) };
        var target = new W101DeckbookTarget(1, 2, "3");
        var data = new W101DeckbookState(target, new(new("Goals", "wizard101", cards), 0, "Stopped", []),
            [], catalog, null, true);
        Assert.Equal([cards[1].Id, cards[2].Id, cards[0].Id, cards[3].Id], W101DeckbookOverlay.GrimoireBookWindow.HandCards(data).Select(card => card.Id));

        Exception? failure = null;
        var render = new Thread(() =>
        {
            try
            {
                using var book = new W101DeckbookOverlay.GrimoireBookWindow(new(Path.GetTempPath()), target, () => true, CancellationToken.None);
                book.Display(data);
                book.ShowHand();
                static IEnumerable<Control> Descendants(Control parent) => parent.Controls.Cast<Control>()
                    .SelectMany(child => new[] { child }.Concat(Descendants(child)));
                Assert.Single(Descendants(book).OfType<MaelstromSelectionHand>(), hand => hand.AccessibleName == "Dealt hand");
                Assert.Equal(cards.Length, Descendants(book).OfType<JobCardView>().Count());
                Assert.Contains(Descendants(book).OfType<Button>(), button => button.AccessibleName == "Next hand" && button.Enabled);
                book.ShowDeck();
                using var surface = new Panel { Size = book.ClientSize, BackColor = book.BackColor, ForeColor = book.ForeColor };
                foreach (Control child in book.Controls.Cast<Control>().ToArray()) surface.Controls.Add(child);
                foreach (Control control in new[] { surface }.Cast<Control>().Concat(Descendants(surface)))
                {
                    control.CreateControl();
                    control.PerformLayout();
                }
                var dealt = Assert.Single(Descendants(surface).OfType<FlowLayoutPanel>(), panel => panel.AccessibleName == "Dealt cards");
                var available = Assert.Single(Descendants(surface).OfType<MaelstromSelectionHand>(), hand => hand.AccessibleName == "Available cards");
                Assert.True(dealt.Visible && available.Visible);
                Assert.Equal(4, dealt.Controls.Count);
                Assert.True(available.Width > dealt.Width);
                Assert.Contains(Descendants(surface).OfType<Button>(), button => button.AccessibleName == "Next collection cards" && button.Enabled);
                Assert.Contains(Descendants(surface).OfType<Button>(), button => button.AccessibleName == "Close Spellbook" &&
                    button.Visible && button.Parent!.ClientRectangle.Contains(button.Bounds));
                using var bitmap = new Bitmap(surface.Width, surface.Height);
                surface.DrawToBitmap(bitmap, surface.ClientRectangle);
                var preview = Environment.GetEnvironmentVariable("MAELSTROM_SPELLBOOK_PREVIEW");
                if (!string.IsNullOrWhiteSpace(preview)) bitmap.Save(preview);
                Assert.True(bitmap.GetPixel(18, 125).R < 80);
                Assert.Contains(Enumerable.Range(bitmap.Width - 60, 55), x => Enumerable.Range(0, 44).Any(y =>
                {
                    var pixel = bitmap.GetPixel(x, y);
                    return pixel.R > 50 && pixel.G < 45 && pixel.B < 45;
                }));
                Assert.Contains(Enumerable.Range(80, 400), y => Enumerable.Range(25, 515).Any(x =>
                {
                    var pixel = bitmap.GetPixel(x, y);
                    return pixel.R > 185 && pixel.B > 140 && pixel.G < 90;
                }));
            }
            catch (Exception error) { failure = error; }
        })
        { IsBackground = true };
        render.SetApartmentState(ApartmentState.STA);
        render.Start();
        Assert.True(render.Join(TimeSpan.FromSeconds(10)));
        Assert.Null(failure);
    }

    [Fact]
    public async Task DeckBuilderAddsAndRemovesCopiesThroughTheExistingHost()
    {
        var root = Path.Combine(Path.GetTempPath(), "deckbook-copies-" + Guid.NewGuid().ToString("N"));
        try
        {
            await using var scheduler = new OperationScheduler(root, Path.Combine(root, "locks"));
            var window = new GameWindow(101, 10, 639309153237917251, "WizardGraphicalClient", "Fixture");
            await using var host = new JobDeckHost(root, scheduler, () => (window, true));
            var connection = new W101DeckbookConnection(root);
            var data = await connection.ReadAsync(CancellationToken.None);
            var template = Assert.Single(data.Catalog, info => info.Id == "w101.goal.custom");
            var draft = Assert.Single(data.State.Deck.Cards, card => card.RoutineId == template.Id);
            Assert.Equal(draft, W101DeckbookOverlay.GrimoireBookWindow.ChangeCopy(draft, template, add: true));
            var configured = draft with { Settings = new() { ["profileFile"] = "profile.json", ["parameter"] = "example" } };
            foreach (var (add, copies) in new[] { (true, 1), (true, 2), (false, 1), (false, 0) })
            {
                var next = Assert.IsType<JobCardSpec>(W101DeckbookOverlay.GrimoireBookWindow.ChangeCopy(configured, template, add));
                await connection.SendAsync(data.Target!, "deal", data.State.Revision, CancellationToken.None, next);
                data = await connection.ReadAsync(CancellationToken.None);
                configured = Assert.Single(data.State.Deck.Cards, card => card.Id == draft.Id);
                Assert.Equal(copies, configured.InDeck ? configured.Runs : 0);
                Assert.Equal("example", configured.Settings!["parameter"]);
                Assert.Equal(0, scheduler.Pending);
            }
        }
        finally { Directory.Delete(root, true); }
    }

    [Theory]
    [InlineData(true, false, 1001, 1001, true)]
    [InlineData(false, false, 1001, 1001, false)] // not current
    [InlineData(true, true, 1001, 1001, false)]   // minimized
    [InlineData(true, false, 0, 0, false)]        // zero handle
    [InlineData(true, false, 1001, 2002, false)]  // background
    public void ShouldShowGuardsAgainstUnfocusedOrMinimizedStates(bool current, bool minimized, long target, long foreground, bool expected)
    {
        var show = W101DeckbookOverlay.ShouldShow(current, minimized, (nint)target, (nint)foreground);
        Assert.Equal(expected, show);
    }

    [Fact]
    public void SafeHarborRoutineIsRegisteredInCatalog()
    {
        var routines = JobDeckRoutines.Create();
        var safeHarbor = Assert.Single(routines, r => r.Info.Id == "w101.safe-harbor");

        Assert.Equal("Safe Harbor", safeHarbor.Info.Title);
        Assert.Equal("Safety", safeHarbor.Info.Collection);
        Assert.Equal("shield", safeHarbor.Info.Icon);
        Assert.Equal("wizard101", safeHarbor.Info.GameId);
        Assert.Contains(safeHarbor.Info.Options, o => o.Name == "escapeMethod");
        Assert.Contains(safeHarbor.Info.Options, o => o.Name == "allowHomePort");
        Assert.Contains(safeHarbor.Info.Options, o => o.Name == "allowCommonsPort");
    }

}
