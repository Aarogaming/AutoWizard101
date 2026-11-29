using ProjectMaelstrom.Utilities;
using Xunit;

namespace ProjectMaelstrom.Tests;

public sealed class W101LifecycleAdapterTests
{
    private static readonly string ValidBuildHash = new('a', 64);

    [Fact]
    public void W101LifecycleAdapter_MatchesWizardGraphicalClient_ChecksBuild_AndActivatesCombatCoachOnPlanningHand()
    {
        var windows = new List<GameWindow>
        {
            new(12345, 45312, 639314904274092250, "WizardGraphicalClient", "Wizard101"),
            new(99999, 11111, 639314904274000000, "notepad", "notes.txt"),
        };
        bool planningOpen = false;
        string buildHash = ValidBuildHash;

        var adapter = new W101LifecycleAdapter(
            windowSource: () => windows,
            buildHashResolver: _ => buildHash,
            planningHandProbe: _ => planningOpen,
            supportedBuildHashes: [ValidBuildHash]);

        var host = new MaelstromHostLifecycle([adapter]);
        host.SubscribeCard(new CardFactSubscription("w101.quest-tracker", ["quest.objective"], CombatCoachOnly: false));
        host.SubscribeCard(W101LifecycleAdapter.CombatCoachSubscription);

        // Idle: only always-on card subscription active
        var s1 = host.Tick();
        Assert.Equal(HostLifecycleStatus.AttachedReadOnly, s1.Status);
        Assert.Equal("w101", s1.ActiveClient!.GameId);
        Assert.Equal(["w101.quest-tracker"], host.GetActiveSubscriptions().Select(s => s.SubscriberId).ToArray());

        // Planning hand opens -> combat coach subscription activates + visual-frame cadence
        planningOpen = true;
        var s2 = host.Tick();
        Assert.Equal(HostLifecycleStatus.PlanningHandActive, s2.Status);
        Assert.Equal(ObservationCadenceMode.PlanningHandVisualFrame, s2.CadenceMode);
        Assert.Equal(
            ["w101.combat-coach", "w101.quest-tracker"],
            host.GetActiveSubscriptions().Select(s => s.SubscriberId).ToArray());

        // Client patches to unsupported build -> immediately retires session
        buildHash = new string('b', 64);
        var s3 = host.Tick();
        Assert.Equal(HostLifecycleStatus.WaitingForClient, s3.Status);
        Assert.Null(s3.ActiveClient);
    }

    [Fact]
    public void RequestHelpWithRefresh_RefreshesOnlyStaleOrMissingFacts_AndKeepsAdviceReadOnly()
    {
        var windows = new List<GameWindow>
        {
            new(12345, 45312, 639314904274092250, "WizardGraphicalClient", "Wizard101"),
        };
        var adapter = new W101LifecycleAdapter(
            windowSource: () => windows,
            buildHashResolver: _ => ValidBuildHash,
            planningHandProbe: _ => true,
            supportedBuildHashes: [ValidBuildHash]);

        var host = new MaelstromHostLifecycle([adapter]);
        host.SubscribeCard(W101LifecycleAdapter.CombatCoachSubscription);

        var t0 = new DateTimeOffset(2026, 11, 28, 22, 30, 0, TimeSpan.Zero);
        var snap = host.Tick(t0);
        string sid = snap.ActiveClient!.SessionId;

        // Publish 2 facts: wizard.identity (fresh 10s), combat.duel (fresh 1s -> stale at t0+3s)
        Assert.True(host.PublishFact("wizard.identity", "memory", sid, t0, 10.0, "{\"name\":\"Luke\"}"));
        Assert.True(host.PublishFact("combat.duel", "ui-tree", sid, t0, 1.0, "{\"round\":1}"));

        IReadOnlyList<string>? requestedRefreshIds = null;
        var tHelp = t0.AddSeconds(3);
        bool ok = host.RequestHelpWithRefresh(
            "w101.combat-coach",
            actionRequested: false,
            refreshMissingOrStale: (missing, session) =>
            {
                requestedRefreshIds = missing;
                return missing.Select(id => new PublishedSessionFact(
                    id, "refreshed", session.SessionId, tHelp, 5.0, "{\"fresh\":true}")).ToArray();
            },
            nowUtc: tHelp,
            out var resolved,
            out _);

        Assert.True(ok);
        Assert.NotNull(requestedRefreshIds);
        Assert.DoesNotContain("wizard.identity", requestedRefreshIds!);
        Assert.Contains("combat.duel", requestedRefreshIds!);
        Assert.Contains("combat.hand", requestedRefreshIds!);
        Assert.Equal(5, resolved.Count);
        Assert.False(host.Tick(tHelp).InputLeaseHeld);
    }

    [Fact]
    public void DisposableWindowLifecycleAdapter_SupportsStartDiscoverAttachLoseReattach()
    {
        var windows = new List<GameWindow>();
        var disposable = new DisposableWindowLifecycleAdapter("notepad-test", "notepad", () => windows);
        var host = new MaelstromHostLifecycle([disposable]);

        Assert.Equal(HostLifecycleStatus.WaitingForClient, host.Tick().Status);

        windows.Add(new(501, 7001, 1000, "notepad", "Untitled - Notepad"));
        var attached = host.Tick();
        Assert.Equal(HostLifecycleStatus.AttachedReadOnly, attached.Status);
        Assert.Equal(7001, attached.ActiveClient!.ProcessId);

        windows.Clear();
        Assert.Equal(HostLifecycleStatus.WaitingForClient, host.Tick().Status);

        windows.Add(new(502, 7002, 2000, "notepad", "Untitled - Notepad"));
        var reattached = host.Tick();
        Assert.Equal(HostLifecycleStatus.AttachedReadOnly, reattached.Status);
        Assert.Equal(7002, reattached.ActiveClient!.ProcessId);
        Assert.Equal(2, reattached.SessionGeneration);
    }
}
