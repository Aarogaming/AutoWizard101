using ProjectMaelstrom.Utilities;
using Xunit;

namespace ProjectMaelstrom.Tests;

public sealed class MaelstromHostLifecycleTests
{
    private sealed class FakeDisposableAdapter(string gameId) : ILifecycleGameAdapter
    {
        public string GameId { get; } = gameId;
        public HashSet<string> SupportedBuilds { get; } = ["build-v1"];
        public List<DiscoveredClientCandidate> Clients { get; } = [];
        public bool PlanningHandOpen { get; set; }

        public bool IsBuildSupported(string buildHash) => SupportedBuilds.Contains(buildHash);
        public IReadOnlyList<DiscoveredClientCandidate> DiscoverMatchingClients() => Clients.ToArray();
        public bool IsPlanningHandOpen(ClientSessionIdentity client) => PlanningHandOpen;
    }

    [Fact]
    public void Start_Discover_AttachReadOnly_LoseClient_Reattach_ZeroStaleFacts()
    {
        var adapter = new FakeDisposableAdapter("disposable-app");
        var host = new MaelstromHostLifecycle([adapter]);
        var t0 = new DateTimeOffset(2026, 11, 28, 22, 0, 0, TimeSpan.Zero);

        // 1. Start with zero clients -> WaitingForClient, zero input
        var s0 = host.Tick(t0);
        Assert.Equal(HostLifecycleStatus.WaitingForClient, s0.Status);
        Assert.Contains("Waiting", s0.StatusMessage, StringComparison.OrdinalIgnoreCase);
        Assert.False(s0.InputLeaseHeld);
        Assert.Null(s0.ActiveClient);

        // 2. Discover 1 matching client -> attach read-only without stealing focus
        adapter.Clients.Add(new("disposable-app", 101, 1001, 5000, "build-v1", "Disposable App", IsFocused: false));
        var s1 = host.Tick(t0.AddSeconds(1));
        Assert.Equal(HostLifecycleStatus.AttachedReadOnly, s1.Status);
        Assert.NotNull(s1.ActiveClient);
        Assert.False(s1.InputLeaseHeld);
        Assert.Equal(MaelstromHostLifecycle.DefaultIdleCadence, s1.PollInterval);

        string oldSessionId = s1.ActiveClient!.SessionId;
        Assert.True(host.PublishFact("player.hp", "memory-reader", oldSessionId, t0.AddSeconds(2), 5.0, "{\"hp\":100}"));
        Assert.Single(host.ReadFreshFacts(t0.AddSeconds(3)));

        // 3. Lose client -> immediately retire stale facts, remain running
        adapter.Clients.Clear();
        var s2 = host.Tick(t0.AddSeconds(4));
        Assert.Equal(HostLifecycleStatus.WaitingForClient, s2.Status);
        Assert.Null(s2.ActiveClient);
        Assert.Equal(0, s2.ActiveFactCount);
        Assert.Equal(1, s2.RetiredFactCount);
        Assert.Empty(host.ReadFreshFacts(t0.AddSeconds(4)));
        Assert.False(host.PublishFact("player.hp", "memory-reader", oldSessionId, t0.AddSeconds(4), 5.0, "{\"hp\":99}"));

        // 4. Reattach on new process -> new session generation, zero stale facts from previous session
        adapter.Clients.Add(new("disposable-app", 202, 1002, 6000, "build-v1", "Disposable App", IsFocused: true));
        var s3 = host.Tick(t0.AddSeconds(5));
        Assert.Equal(HostLifecycleStatus.AttachedReadOnly, s3.Status);
        Assert.Equal(2, s3.SessionGeneration);
        Assert.NotEqual(oldSessionId, s3.ActiveClient!.SessionId);
        Assert.Empty(host.ReadFreshFacts(t0.AddSeconds(5)));
    }

    [Fact]
    public void TwoMatchingClients_RequiresTargetPicker_AndDoesNotAutoAttach()
    {
        var adapter = new FakeDisposableAdapter("disposable-app");
        adapter.Clients.Add(new("disposable-app", 101, 1001, 5000, "build-v1", "Client A", IsFocused: true));
        adapter.Clients.Add(new("disposable-app", 102, 1002, 5001, "build-v1", "Client B", IsFocused: false));
        var host = new MaelstromHostLifecycle([adapter]);

        var snap = host.Tick();
        Assert.Equal(HostLifecycleStatus.TargetPickerRequired, snap.Status);
        Assert.Equal(2, snap.PickerCandidates.Count);
        Assert.Null(snap.ActiveClient);
        Assert.False(snap.InputLeaseHeld);

        Assert.True(host.SelectPickerTarget(102, 1002));
        var afterPick = host.Tick();
        Assert.Equal(HostLifecycleStatus.AttachedReadOnly, afterPick.Status);
        Assert.Equal(1002, afterPick.ActiveClient!.ProcessId);
        Assert.False(afterPick.InputLeaseHeld);
    }

    [Fact]
    public void RestartWhilePaused_PreservesPauseLatch_AndBlocksActionLease()
    {
        var adapter = new FakeDisposableAdapter("disposable-app");
        adapter.Clients.Add(new("disposable-app", 101, 1001, 5000, "build-v1", "Client A", IsFocused: true));
        var host = new MaelstromHostLifecycle([adapter]);

        host.Tick();
        host.SetExplicitPause(true);

        // Close and restart client while paused
        adapter.Clients.Clear();
        var lost = host.Tick();
        Assert.Equal(HostLifecycleStatus.Paused, lost.Status);
        Assert.True(lost.ExplicitPausePreserved);

        adapter.Clients.Add(new("disposable-app", 202, 2002, 7000, "build-v1", "Client A", IsFocused: true));
        var reattached = host.Tick();
        Assert.Equal(HostLifecycleStatus.Paused, reattached.Status);
        Assert.True(reattached.ExplicitPausePreserved);
        Assert.Equal(2002, reattached.ActiveClient!.ProcessId);

        // Advice stays read-only (allowed); action stays blocked while paused
        Assert.True(host.RequestHelp(actionRequested: false, out _));
        Assert.False(host.RequestHelp(actionRequested: true, out _));
        Assert.False(host.Tick().InputLeaseHeld);
    }

    [Fact]
    public void PlanningHandOpen_SwitchesToVisualFrameCadence_AndAdviceStaysReadOnly()
    {
        var adapter = new FakeDisposableAdapter("w101");
        adapter.Clients.Add(new("w101", 301, 3001, 8000, "build-v1", "Wizard101", IsFocused: true));
        var host = new MaelstromHostLifecycle([adapter]);

        var idleSnap = host.Tick();
        Assert.Equal(ObservationCadenceMode.WaitingIdle, idleSnap.CadenceMode);
        Assert.Equal(MaelstromHostLifecycle.DefaultIdleCadence, idleSnap.PollInterval);

        adapter.PlanningHandOpen = true;
        var handSnap = host.Tick();
        Assert.Equal(HostLifecycleStatus.PlanningHandActive, handSnap.Status);
        Assert.Equal(ObservationCadenceMode.PlanningHandVisualFrame, handSnap.CadenceMode);
        Assert.Equal(MaelstromHostLifecycle.DefaultPlanningHandCadence, handSnap.PollInterval);

        // Asking for advice does NOT acquire input lease
        Assert.True(host.RequestHelp(actionRequested: false, out _));
        Assert.False(host.Tick().InputLeaseHeld);

        // Explicit action request acquires lease, then releases cleanly
        Assert.True(host.RequestHelp(actionRequested: true, out _));
        Assert.True(host.Tick().InputLeaseHeld);
        host.ReleaseActionLease();
        Assert.False(host.Tick().InputLeaseHeld);
    }

    [Fact]
    public void SingleHostOwnershipMutex_PreventsSecondOwner_AndStartupUsesNonWtsCommand()
    {
        string testMutex = $@"Local\MaelstromTestHost_{Guid.NewGuid():N}";
        using var first = MaelstromSignInStartup.TryAcquireSingleHostOwnership(testMutex);
        Assert.NotNull(first);

        using var second = MaelstromSignInStartup.TryAcquireSingleHostOwnership(testMutex);
        Assert.Null(second);

        string shortcut = MaelstromSignInStartup.GetUserStartupShortcutPath(@"C:\Users\Test\AppData\Roaming\Microsoft\Windows\Start Menu\Programs\Startup");
        Assert.EndsWith("MaelstromDeckHost.lnk", shortcut, StringComparison.OrdinalIgnoreCase);

        string target = MaelstromSignInStartup.BuildStartupShortcutTarget(
            @"C:\Program Files\Maelstrom\ProjectMaelstrom.exe",
            @"C:\Users\Test\AppData\Local\Maelstrom",
            @"C:\Users\Test\AppData\Local\Maelstrom\stop-host");
        Assert.Contains("--deck-host", target, StringComparison.Ordinal);
        Assert.DoesNotContain("schtasks", target, StringComparison.OrdinalIgnoreCase);
    }
}
