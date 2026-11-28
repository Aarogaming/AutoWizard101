using ProjectMaelstrom.Utilities;

namespace ProjectMaelstrom.Tests;

public sealed class W101CombatInputTests : IDisposable
{
    private readonly string _root = Path.Combine(Path.GetTempPath(), "combat-input-" + Guid.NewGuid().ToString("N"));
    private static readonly Size Geometry = new(1280, 720);
    private readonly WizwalkerTarget _target = new(123, 42, 100, "WizardGraphicalClient",
        Path.Combine(Path.GetTempPath(), "inert-WizardGraphicalClient.exe"), new string('a', 64));
    private static W101CombatDispatch Proposal(string id = "p1") => new(id, W101CombatTurnOperation.SelectCard,
        "snapshot1", "geometry1", new("card-slot", "card-instance", W101CombatControlRole.Card, new(.25f, .5f, .25f, .2f), true));
    private OperationContext Context(GameInputLease? lease) => new(new("test", W101CombatTurnOperation.Id, "v1", 60,
        true, W101QuestStep.TargetBinding(_target), new Dictionary<string, string>()), _root, lease);
    private OperationContext VisitContext(GameInputLease lease)
    {
        var context = Context(lease);
        return context with
        {
            Request = context.Request with
            {
                Operation = W101LiveBattleVisit.Id,
                Target = ModuleOwnedInput.TargetId(_target.Window)
            }
        };
    }

    [Theory]
    [InlineData(W101LiveBattleVisit.Id, W101CombatTurnOperation.SelectCard)]
    [InlineData(W101BattleRescue.Id, W101CombatTurnOperation.SelectCard)]
    [InlineData(W101BattleRescue.Id, W101CombatTurnOperation.SelectTarget)]
    [InlineData(W101BattleRescue.Id, W101CombatTurnOperation.Pass)]
    public async Task ForegroundBattleActionUsesMatchingOperationAndCurrentLease(string operation, string action)
    {
        using var lease = GameInputLease.Acquire(operation, _root);
        using var scope = GameInputLease.EnterScope(lease);
        var visit = VisitContext(lease);
        var owner = visit with { Request = visit.Request with { Operation = operation } };
        var proposal = Proposal();
        var role = action switch
        {
            W101CombatTurnOperation.SelectTarget => W101CombatControlRole.Enemy,
            W101CombatTurnOperation.Pass => W101CombatControlRole.Pass,
            _ => W101CombatControlRole.Card
        };
        proposal = proposal with { ActionId = action, Control = proposal.Control with { Role = role, Alive = true } };
        var foregroundClicks = 0;
        var input = Input((_, _, _) => throw new InvalidOperationException("Unexpected addressed click."),
            foreground: (_, discard, ready, _) =>
            {
                foregroundClicks++;
                Assert.False(discard);
                Assert.True(ready());
                return Task.FromResult(new PetDanceMenuReceipt(true, true, "accepted", true));
            });

        var receipt = await input.DispatchAsync(proposal, owner, () => true, default);

        Assert.True(receipt.Accepted && receipt.InputReleased);
        Assert.Equal(1, foregroundClicks);
        Assert.False((await input.DispatchAsync(proposal, owner, () => true, default)).Accepted);
        Assert.Equal(1, foregroundClicks);
    }

    [Theory]
    [InlineData(W101BattleRescue.Id, W101LiveBattleVisit.Id)]
    [InlineData(W101LiveBattleVisit.Id, W101BattleRescue.Id)]
    [InlineData(W101BattleRescue.Id, "arbitrary-owner")]
    [InlineData("arbitrary-owner", "arbitrary-owner")]
    public async Task AnotherOwnerCannotBorrowAForegroundBattleClick(string operation, string leaseOwner)
    {
        using var lease = GameInputLease.Acquire(leaseOwner, _root);
        using var scope = GameInputLease.EnterScope(lease);
        var visit = VisitContext(lease);
        var owner = visit with { Request = visit.Request with { Operation = operation } };
        int calls = 0;
        var input = Input((_, _, _) => { calls++; return true; }, foreground: (_, _, _, _) =>
        {
            calls++;
            return Task.FromResult(new PetDanceMenuReceipt(true, true, "accepted", true));
        });

        var receipt = await input.DispatchAsync(Proposal(), owner, () => true, default);

        Assert.False(receipt.Accepted);
        Assert.True(receipt.InputReleased);
        Assert.Equal(0, calls);
    }

    [Theory]
    [InlineData(W101CombatTurnOperation.DiscardCard, true, 0)]
    [InlineData(W101CombatTurnOperation.Flee, true, 0)]
    [InlineData(W101CombatTurnOperation.EnchantCard, true, 0)]
    [InlineData(W101CombatTurnOperation.ApplyEnchant, true, 0)]
    [InlineData(W101CombatTurnOperation.SelectCard, false, 0)]
    [InlineData(W101CombatTurnOperation.SelectCard, true, 1)]
    public async Task RescueSendsOnlyAdmittedForegroundActionsAndNeverFallsBack(string action, bool hasForeground, int expectedAttempts)
    {
        using var lease = GameInputLease.Acquire(W101BattleRescue.Id, _root);
        using var scope = GameInputLease.EnterScope(lease);
        var visit = VisitContext(lease);
        var owner = visit with { Request = visit.Request with { Operation = W101BattleRescue.Id } };
        var proposal = Proposal() with { ActionId = action };
        if (action == W101CombatTurnOperation.Flee) proposal = proposal with { Control = proposal.Control with { Role = W101CombatControlRole.Flee } };
        int attempts = 0, addressed = 0;
        var input = Input((_, _, _) => { addressed++; return true; }, foreground: hasForeground ? (_, _, _, _) =>
        {
            attempts++;
            return Task.FromResult(new PetDanceMenuReceipt(false, true, "no-press", false));
        } : null);

        var receipt = await input.DispatchAsync(proposal, owner, () => true, default);

        Assert.False(receipt.Accepted);
        Assert.True(receipt.InputReleased);
        Assert.Equal(expectedAttempts, attempts);
        Assert.Equal(0, addressed);
    }

    private W101CombatInput Input(Func<WizwalkerTarget, Point, bool, bool> send,
        Func<WizwalkerTarget, bool>? current = null, Func<WizwalkerTarget, Size>? geometry = null,
        Func<int, CancellationToken, Task>? delay = null, W101CombatForegroundClick? foreground = null) => new(_target, "geometry1", Geometry,
        new(current ?? (_ => true), geometry ?? (_ => Geometry), send, () => 1000,
            delay ?? ((_, token) => token.IsCancellationRequested ? Task.FromCanceled(token) : Task.CompletedTask)), foreground);

    [Theory]
    [InlineData(0, 0, 1, 1, 1280, 720, 640, 360)]
    [InlineData(0, 0, .1f, .1f, 100, 100, 5, 5)]
    [InlineData(.9f, .9f, .1f, .1f, 100, 100, 94, 94)]
    [InlineData(0, 0, 1, 1, 1, 1, 0, 0)]
    [InlineData(.99999f, .99999f, .00001f, .00001f, 32768, 32768, 32767, 32767)]
    public void NormalizedBoundsMapToClientRasterWithoutDesktopOffsets(float x, float y, float width, float height,
        int clientWidth, int clientHeight, int expectedX, int expectedY)
    {
        Assert.True(W101CombatInput.TryMapCenter(new(x, y, width, height), new(clientWidth, clientHeight), out var point));
        Assert.Equal(new Point(expectedX, expectedY), point);
        var packed = (long)W101CombatInput.PackClientPoint(point);
        Assert.Equal(point.X, (int)(packed & 0xffff));
        Assert.Equal(point.Y, (int)((packed >> 16) & 0xffff));
    }

    [Theory]
    [InlineData(float.NaN, 0, .1f, .1f, 1280, 720)]
    [InlineData(0, float.PositiveInfinity, .1f, .1f, 1280, 720)]
    [InlineData(0, 0, float.PositiveInfinity, .1f, 1280, 720)]
    [InlineData(-.1f, 0, .1f, .1f, 1280, 720)]
    [InlineData(0, 0, 0, .1f, 1280, 720)]
    [InlineData(0, 0, .1f, -.1f, 1280, 720)]
    [InlineData(.9f, .9f, .2f, .2f, 1280, 720)]
    [InlineData(1, 0, float.Epsilon, .1f, 1280, 720)]
    [InlineData(0, 1, .1f, float.Epsilon, 1280, 720)]
    [InlineData(0, 0, .1f, .1f, 0, 720)]
    [InlineData(0, 0, .1f, .1f, 1280, 32769)]
    public void InvalidOrUnrepresentableGeometryNeverMaps(float x, float y, float width, float height, int cw, int ch) =>
        Assert.False(W101CombatInput.TryMapCenter(new(x, y, width, height), new(cw, ch), out _));

    [Theory]
    [InlineData(-1, 0)]
    [InlineData(0, -1)]
    [InlineData(32768, 0)]
    public void MessagePackingRejectsWrappedCoordinates(int x, int y) =>
        Assert.Throws<ArgumentOutOfRangeException>(() => W101CombatInput.PackClientPoint(new(x, y)));

    [Theory]
    [InlineData("no-lease")]
    [InlineData("no-scope")]
    [InlineData("read-only")]
    [InlineData("delegated")]
    [InlineData("wrong-target")]
    [InlineData("wrong-window")]
    [InlineData("resized")]
    [InlineData("geometry-throws")]
    [InlineData("not-ready")]
    [InlineData("cancelled")]
    [InlineData("wrong-geometry-id")]
    [InlineData("arbitrary-action")]
    [InlineData("wrong-role")]
    [InlineData("disabled-control")]
    [InlineData("invalid-bounds")]
    [InlineData("dead-target")]
    [InlineData("unknown-life")]
    public async Task InvalidAuthorityOrControlSendsNoMessages(string fault)
    {
        using var lease = GameInputLease.Acquire("test", _root);
        using var scope = fault == "no-scope" ? null : GameInputLease.EnterScope(lease);
        using var cancellation = new CancellationTokenSource();
        var context = Context(fault == "no-lease" ? null : lease);
        if (fault == "read-only") context = context with { Request = context.Request with { WritesGame = false } };
        if (fault == "delegated") context = context with { Request = context.Request with { DelegatedInput = true } };
        if (fault == "wrong-target") context = context with { Request = context.Request with { Target = "other" } };
        if (fault == "cancelled") cancellation.Cancel();
        var proposal = Proposal();
        if (fault == "wrong-geometry-id") proposal = proposal with { GeometryId = "other" };
        if (fault == "arbitrary-action") proposal = proposal with { ActionId = "click-anything" };
        if (fault == "wrong-role") proposal = proposal with { Control = proposal.Control with { Role = W101CombatControlRole.Pass } };
        if (fault == "disabled-control") proposal = proposal with { Control = proposal.Control with { Enabled = false } };
        if (fault == "invalid-bounds") proposal = proposal with { Control = proposal.Control with { Bounds = new(-1, 0, 1, 1) } };
        if (fault is "dead-target" or "unknown-life") proposal = proposal with
        {
            ActionId = W101CombatTurnOperation.SelectTarget,
            Control = proposal.Control with { Role = W101CombatControlRole.Enemy, Alive = fault == "dead-target" ? false : null }
        };
        var calls = 0;
        var input = Input((_, _, _) => { calls++; return true; }, _ => fault != "wrong-window",
            _ => fault == "geometry-throws" ? throw new IOException() : fault == "resized" ? new Size(1920, 1080) : Geometry);
        var result = await input.DispatchAsync(proposal, context, () => fault != "not-ready", cancellation.Token);
        Assert.False(result.Accepted); Assert.True(result.InputReleased);
        Assert.Equal(0, calls); Assert.False(lease.RecoveryRequired);
    }

    [Theory]
    [InlineData("success")]
    [InlineData("down-timeout")]
    [InlineData("down-throws")]
    [InlineData("cancel-in-send")]
    [InlineData("cancel-in-hold")]
    [InlineData("takeover")]
    [InlineData("resize-during-hold")]
    [InlineData("delay-throws")]
    public async Task EveryAttemptedDownGetsAnUpDespiteCancellationOrReadinessLoss(string mode)
    {
        using var lease = GameInputLease.Acquire("test", _root);
        using var scope = GameInputLease.EnterScope(lease);
        using var cancellation = new CancellationTokenSource();
        var messages = new List<bool>(); var ready = true; var size = Geometry;
        bool Send(WizwalkerTarget target, Point point, bool release)
        {
            Assert.Equal(_target, target); Assert.Equal(new Point(480, 432), point);
            messages.Add(release);
            if (!release && mode == "cancel-in-send") cancellation.Cancel();
            if (!release && mode == "down-throws") throw new IOException();
            return release || mode != "down-timeout";
        }
        Task Delay(int milliseconds, CancellationToken token)
        {
            Assert.Equal(40, milliseconds);
            if (mode == "takeover") ready = false;
            if (mode == "resize-during-hold") size = new(1920, 1080);
            if (mode == "cancel-in-hold") cancellation.Cancel();
            if (mode == "delay-throws") throw new IOException();
            token.ThrowIfCancellationRequested(); return Task.CompletedTask;
        }
        var result = await Input(Send, geometry: _ => size, delay: Delay).DispatchAsync(Proposal(), Context(lease), () => ready, cancellation.Token);
        Assert.Equal(new[] { false, true }, messages);
        Assert.True(result.InputReleased); Assert.Equal(mode == "success", result.Accepted);
        Assert.False(lease.RecoveryRequired);
    }

    [Fact]
    public async Task PressGateIsRecheckedAfterProposalPreparation()
    {
        using var lease = GameInputLease.Acquire("test", _root);
        using var scope = GameInputLease.EnterScope(lease);
        var gates = 0; var sent = 0;
        var input = Input((_, _, _) => { sent++; return true; });
        Assert.False((await input.DispatchAsync(Proposal(), Context(lease), () => ++gates == 1, default)).Accepted);
        Assert.Equal(2, gates); Assert.Equal(0, sent);
        Assert.False((await input.DispatchAsync(Proposal(), Context(lease), () => true, default)).Accepted);
        Assert.Equal(0, sent);
    }

    [Theory]
    [InlineData("timeout")]
    [InlineData("exception")]
    [InlineData("replaced-target")]
    [InlineData("notice-failure")]
    public async Task UnknownReleaseBlocksGameplayEvenWhenWarningCannotBeWritten(string mode)
    {
        using (var lease = GameInputLease.AcquireForTesting("test", _root, writeWarning:
            mode == "notice-failure" ? (_, _) => throw new IOException("offline write failure") : null))
        {
            using var scope = GameInputLease.EnterScope(lease);
            var current = true; var messages = new List<bool>();
            bool Send(WizwalkerTarget target, Point point, bool release)
            {
                messages.Add(release);
                if (!release && mode == "replaced-target") current = false;
                if (release && mode == "exception") throw new IOException();
                return !release;
            }
            var input = Input(Send, _ => current);
            var receipt = await input.DispatchAsync(Proposal(), Context(lease), () => true, default);
            Assert.False(receipt.Accepted); Assert.False(receipt.InputReleased);
            Assert.True(lease.RecoveryRequired); Assert.False(lease.CanDispatch);
            Assert.Equal(mode == "replaced-target" ? new[] { false } : new[] { false, true }, messages);
            Assert.False((await input.DispatchAsync(Proposal("another"), Context(lease), () => true, default)).Accepted);
        }
        Assert.Throws<InvalidOperationException>(() => GameInputLease.Acquire("retry", _root));
    }

    [Fact]
    public async Task ConcurrentAndReplayedProposalsCannotAddPresses()
    {
        using var lease = GameInputLease.Acquire("test", _root);
        using var scope = GameInputLease.EnterScope(lease);
        var held = new TaskCompletionSource(TaskCreationOptions.RunContinuationsAsynchronously);
        var calls = new List<bool>();
        var input = Input((_, _, release) => { calls.Add(release); return true; }, delay: (_, _) => held.Task);
        var first = input.DispatchAsync(Proposal(), Context(lease), () => true, default);
        Assert.False((await input.DispatchAsync(Proposal("second"), Context(lease), () => true, default)).Accepted);
        Assert.Equal(new[] { false }, calls);
        held.SetResult(); Assert.True((await first).Accepted);
        Assert.False((await input.DispatchAsync(Proposal(), Context(lease), () => true, default)).Accepted);
        Assert.Equal(new[] { false, true }, calls);
    }

    [Theory]
    [InlineData(0, W101CombatTurnOperation.SelectCard)]
    [InlineData(3, W101CombatTurnOperation.Pass)]
    [InlineData(1, W101CombatTurnOperation.SelectTarget)]
    [InlineData(2, W101CombatTurnOperation.SelectTarget)]
    public async Task OnlyRegisteredControlRolesProduceMatchingReceipts(int roleValue, string action)
    {
        using var lease = GameInputLease.Acquire("test", _root);
        using var scope = GameInputLease.EnterScope(lease);
        var p = Proposal() with { ActionId = action, Control = Proposal().Control with { Role = (W101CombatControlRole)roleValue, Alive = true } };
        var receipt = await Input((_, _, _) => true).DispatchAsync(p, Context(lease), () => true, default);
        Assert.Equal(new RoutineReceipt("p1", action, 1000, true, true), receipt);
    }

    [Theory]
    [InlineData("other-operation")]
    [InlineData("other-owner")]
    [InlineData("standalone-target")]
    [InlineData("addressed-only")]
    [InlineData("wrong-role")]
    [InlineData("disabled-card")]
    [InlineData("stale")]
    public async Task DiscardRejectsUnqualifiedAuthorityAndNeverUsesAddressedInput(string fault)
    {
        using var lease = GameInputLease.Acquire(fault == "other-owner" ? "test" : W101LiveBattleVisit.Id, _root);
        using var scope = GameInputLease.EnterScope(lease);
        var context = fault == "other-operation" ? Context(lease) : VisitContext(lease);
        if (fault == "standalone-target") context = context with { Request = context.Request with { Target = W101QuestStep.TargetBinding(_target) } };
        var proposal = Proposal() with { ActionId = W101CombatTurnOperation.DiscardCard };
        if (fault == "wrong-role") proposal = proposal with { Control = proposal.Control with { Role = W101CombatControlRole.Pass } };
        if (fault == "disabled-card") proposal = proposal with { Control = proposal.Control with { Enabled = false } };
        var calls = 0;
        W101CombatForegroundClick? foreground = fault == "addressed-only" ? null : (_, _, _, _) =>
        {
            calls++;
            return Task.FromResult(new PetDanceMenuReceipt(true, true, "fake", true));
        };
        var result = await Input((_, _, _) => { calls++; return true; }, foreground: foreground)
            .DispatchAsync(proposal, context, () => fault != "stale", default);
        Assert.False(result.Accepted);
        Assert.True(result.InputReleased);
        Assert.Equal(0, calls);
        Assert.False(lease.RecoveryRequired);
    }

    [Theory]
    [InlineData("success", true, true, false)]
    [InlineData("no-press", false, true, false)]
    [InlineData("unverified-release", false, false, true)]
    [InlineData("transport-exception", false, false, true)]
    public async Task DiscardTakesItsReceiptFromOneForegroundRightClick(string mode, bool accepted, bool released, bool recovery)
    {
        using var lease = GameInputLease.Acquire(W101LiveBattleVisit.Id, _root);
        using var scope = GameInputLease.EnterScope(lease);
        var foregroundCalls = 0;
        var addressedCalls = 0;
        Task<PetDanceMenuReceipt> Foreground(Point point, bool discard, Func<bool> ready, CancellationToken token)
        {
            foregroundCalls++;
            Assert.True(discard);
            Assert.True(ready());
            Assert.Equal(new Point(480, 432), point);
            Assert.False(token.IsCancellationRequested);
            if (mode == "transport-exception") throw new IOException();
            return Task.FromResult(new PetDanceMenuReceipt(accepted || mode == "unverified-release", released, mode, mode != "no-press"));
        }
        var proposal = Proposal() with { ActionId = W101CombatTurnOperation.DiscardCard };
        var input = Input((_, _, _) => { addressedCalls++; return true; }, foreground: Foreground);
        var result = await input.DispatchAsync(proposal, VisitContext(lease), () => true, default);
        Assert.Equal(new RoutineReceipt("p1", W101CombatTurnOperation.DiscardCard, 1000, accepted, released), result);
        Assert.False((await input.DispatchAsync(proposal, VisitContext(lease), () => true, default)).Accepted);
        Assert.Equal(1, foregroundCalls);
        Assert.Equal(0, addressedCalls);
        Assert.Equal(recovery, lease.RecoveryRequired);
    }

    [Fact]
    public async Task ForegroundDiscardReleasesAfterTakeoverWithoutParking()
    {
        using var lease = GameInputLease.Acquire(W101LiveBattleVisit.Id, _root);
        using var scope = GameInputLease.EnterScope(lease);
        var events = new List<string>();
        var ready = true;
        Task<PetDanceMenuReceipt> Foreground(Point point, bool discard, Func<bool> gate, CancellationToken token)
        {
            Assert.True(discard);
            return PetDanceMenuInput.DispatchSequenceAsync(() => events.Add("move"),
                () => { events.Add("right-down"); ready = false; }, () => events.Add("right-up"), gate, gate,
                40, (_, _) => Task.CompletedTask, token, () => events.Add("recovery"), () => events.Add("park"));
        }
        var result = await Input((_, _, _) => throw new InvalidOperationException("Unexpected addressed input."), foreground: Foreground)
            .DispatchAsync(Proposal() with { ActionId = W101CombatTurnOperation.DiscardCard }, VisitContext(lease), () => ready, default);
        Assert.Equal(new[] { "move", "right-down", "right-up" }, events);
        Assert.False(result.Accepted);
        Assert.True(result.InputReleased);
        Assert.False(lease.RecoveryRequired);
    }

    public void Dispose() { if (Directory.Exists(_root)) Directory.Delete(_root, true); }
}
