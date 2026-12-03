using System.Diagnostics;
using ProjectMaelstrom.Data;
using ProjectMaelstrom.Routing;
using ProjectMaelstrom.Utilities;
using Xunit;

namespace ProjectMaelstrom.Tests;

public sealed class Phase2DataHubAndScheduleTests
{
    [Fact]
    public async Task IsolatedDataHubSubscriber_DoesNotStallPublisher_AndTracksDropsAndFreshness()
    {
        using var hub = new MaelstromDataHub(seedDefaultW101Packs: false);
        long ticks = DateTime.UtcNow.Ticks;

        using var slowSub = hub.SubscribeTopicsIsolated(
            DataTopic.Context,
            async (_, ct) => await Task.Delay(25, ct).ConfigureAwait(false),
            capacity: 2,
            maxFreshnessMs: 15.0);

        var sw = Stopwatch.StartNew();
        for (int i = 0; i < 12; i++)
        {
            hub.PublishLoadingTransition(i % 2 == 0, ticks + i);
        }
        sw.Stop();

        // Publisher must return fast without waiting on 12 * 25ms = 300ms of slow OCR/recording work.
        Assert.True(sw.Elapsed.TotalMilliseconds < 100.0, $"Publish took {sw.Elapsed.TotalMilliseconds:F2} ms");

        await slowSub.DrainAsync(TimeSpan.FromSeconds(2));
        Assert.Equal(12, slowSub.EnqueuedCount);
        Assert.True(slowSub.DroppedCount > 0, "Expected DropOldest drops on bounded capacity=2");
        Assert.True(slowSub.MaxQueueAgeMs > 0.0);
        Assert.True(slowSub.StaleRejectedCount > 0, "Expected stale events beyond 15ms freshness limit to be rejected");
    }

    [Fact]
    public async Task CancellingTheAccountScheduleCancelsItsSubmittedOperation()
    {
        string dir = Path.Combine(Path.GetTempPath(), "maelstrom-phase2-cancel-" + Guid.NewGuid().ToString("N"));
        Directory.CreateDirectory(dir);
        try
        {
            await using var scheduler = new OperationScheduler(dir);
            using var stop = new CancellationTokenSource();
            var running = new TaskCompletionSource(TaskCreationOptions.RunContinuationsAsynchronously);
            var request = new OperationRequest(Guid.NewGuid().ToString("N"), "test.wait", "1", 30, WritesGame: false, "t", new Dictionary<string, string>());
            var job = new PreparedDeckJob(request, async (_, token) =>
            {
                running.SetResult();
                await Task.Delay(Timeout.Infinite, token);
                return OperationOutcome.Completed("unreachable");
            });

            var pending = W101AccountScheduleRunner.RunCancellableAsync(scheduler, job, stop.Token);
            await running.Task.WaitAsync(TimeSpan.FromSeconds(10));
            stop.Cancel();

            Assert.Equal(OperationState.Cancelled, (await pending.WaitAsync(TimeSpan.FromSeconds(10))).State);
        }
        finally
        {
            if (Directory.Exists(dir)) Directory.Delete(dir, true);
        }
    }

    [Fact]
    public async Task AccountScheduleRunner_SplitsLastAttempted_LastVerifiedCollection_AndNextEligible()
    {
        string dir = Path.Combine(Path.GetTempPath(), "maelstrom-phase2-sched-" + Guid.NewGuid().ToString("N"));
        Directory.CreateDirectory(dir);
        try
        {
            using var hub = new MaelstromDataHub(seedDefaultW101Packs: false);
            var router = new MaelstromCapabilityRouter(hub);
            var target = new WizwalkerTarget(101, 202, 303, "WizardGraphicalClient", "C:\\W101\\WizardGraphicalClient.exe", new string('a', 64));

            long nowTicks = DateTime.UtcNow.Ticks;
            int isCurrentCalls = 0;
            var bindings = new W101WholeGameBindings(
                Target: target,
                IsCurrent: _ => Interlocked.Increment(ref isCurrentCalls) == 1, // passes Prepare, fails cleanly inside Execute
                Activity: () => 0u,
                Ready: (_, _) => true,
                Hub: hub,
                Router: router,
                SendKeyPulse: (_, _, _, _) => Task.FromResult(new RoutineReceipt("id", "k", 0, true, true)),
                ClickControl: (_, _, _, _) => Task.FromResult(new RoutineReceipt("id", "c", 0, true, true)),
                MoveTowardWaypoint: (_, wp, zone, _, _) => Task.FromResult(new W101WaypointStepResult(true, false, false, true, new W101NavigationPose(zone, wp.X, wp.Y, wp.Z, 0, 0, false))),
                Clock: () => 1000.0,
                UtcTicks: () => nowTicks,
                Delay: (_, _) => Task.CompletedTask);

            await using var scheduler = new OperationScheduler(dir);
            string cpPath = Path.Combine(dir, "schedule.json");

            // 1. Failed sweep: LastAttemptedUtcTicks updates, but LastVerifiedCollectionUtcTicks & NextEligibleUtcTicks stay 0!
            var failedState = await W101AccountScheduleRunner.RunScheduleAsync(
                scheduler,
                bindings,
                enableActions: true,
                dailyCircuitRequestJson: "{\"wizards\":[]}",
                checkpointPath: cpPath,
                scheduleOptions: new W101AccountScheduleOptions(DailyCircuitIntervalMinutes: 60, MaxScheduleCycles: 1, EnableDailyCircuit: true, EnableQuestAutopilot: false));

            Assert.Equal(nowTicks, failedState.LastAttemptedUtcTicks);
            Assert.Equal(0, failedState.LastVerifiedCollectionUtcTicks);
            Assert.Equal(0, failedState.NextEligibleUtcTicks);
            Assert.Equal(0, failedState.DailyCircuitSweepsCompleted);
            Assert.True(W101AccountScheduleRunner.IsDailyCircuitDue(nowTicks + TimeSpan.TicksPerMinute, failedState, 60));

            // 2. Directly verify Completed state check advances NextEligibleUtcTicks and freezes window.
            long completedTicks = nowTicks + TimeSpan.TicksPerMinute * 5;
            long nextEligible = completedTicks + TimeSpan.FromMinutes(60).Ticks;
            var completedState = failedState with
            {
                LastDailyCircuitUtcTicks = completedTicks,
                LastVerifiedCollectionUtcTicks = completedTicks,
                NextEligibleUtcTicks = nextEligible,
                DailyCircuitSweepsCompleted = 1,
            };
            Assert.False(W101AccountScheduleRunner.IsDailyCircuitDue(completedTicks + TimeSpan.TicksPerMinute * 10, completedState, 60));
            Assert.True(W101AccountScheduleRunner.IsDailyCircuitDue(nextEligible, completedState, 60));
        }
        finally
        {
            if (Directory.Exists(dir)) Directory.Delete(dir, true);
        }
    }
}
