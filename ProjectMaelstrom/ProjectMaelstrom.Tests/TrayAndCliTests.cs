using System.Text.Json;
using Maelstrom.DeckApi;
using ProjectMaelstrom.Data;
using ProjectMaelstrom.Routing;
using ProjectMaelstrom.Utilities;
using Xunit;

namespace ProjectMaelstrom.Tests;

public sealed class TrayAndCliTests
{
    [Fact]
    public async Task TrayController_PollsLifecycle_TogglesRecording_AndStopsHost()
    {
        string tempRoot = Path.Combine(Path.GetTempPath(), "maelstrom-tray-" + Guid.NewGuid().ToString("N"));
        Directory.CreateDirectory(tempRoot);
        try
        {
            await using var scheduler = new OperationScheduler(tempRoot, Path.Combine(tempRoot, "locks"));
            await using var host = new JobDeckHost(tempRoot, scheduler);
            var tray = new MaelstromTrayController(host, Path.Combine(tempRoot, "recordings"));

            var initial = tray.GetMenuState();
            Assert.False(initial.IsRecording);
            Assert.Contains("Maelstrom:", initial.StatusLabel, StringComparison.Ordinal);
            Assert.True(initial.TooltipText.Length <= 63);

            string? recPath = tray.ToggleRecording(new DateTimeOffset(2026, 11, 29, 9, 0, 0, TimeSpan.Zero));
            Assert.NotNull(recPath);
            Assert.True(tray.IsRecording);
            Assert.Null(tray.ToggleRecording());
            Assert.False(tray.IsRecording);

            tray.StopHostWork();
            var stopped = tray.GetMenuState();
            Assert.True(stopped.IsPausedOrStopped);
            Assert.Equal("Maelstrom: Stopped", stopped.StatusLabel);
        }
        finally
        {
            if (Directory.Exists(tempRoot))
                Directory.Delete(tempRoot, true);
        }
    }

    [Fact]
    public async Task Cli_HelpAndPreflight_WorkWithoutRequiringOutputFile()
    {
        string quickHelp = MaelstromCli.FormatQuickHelp();
        Assert.Contains("--deck-tray", quickHelp, StringComparison.Ordinal);
        Assert.Contains("--cli lifecycle", quickHelp, StringComparison.Ordinal);
        Assert.Contains("--cli record-start", quickHelp, StringComparison.Ordinal);

        using var err = new StringWriter();
        int helpExit = await MaelstromCli.RunAsync(["--cli", "help"], err);
        Assert.Equal(0, helpExit);

        var parsed = MaelstromCli.Parse(["--cli", "lifecycle"], Path.GetTempPath());
        Assert.Equal("lifecycle", parsed.Command);
        Assert.Equal(string.Empty, parsed.Output);

        var recParsed = MaelstromCli.Parse(["--cli", "record-start", "--record-path", Path.Combine(Path.GetTempPath(), "r.jsonl")], Path.GetTempPath());
        Assert.Equal("record-start", recParsed.Command);
        Assert.EndsWith("r.jsonl", recParsed.RecordPath!, StringComparison.OrdinalIgnoreCase);

        int preflightExit = await MaelstromCli.RunAsync(["--cli", "preflight"], err);
        Assert.True(preflightExit is 0 or 2);

        // Softcoded MAELSTROM_DATA_ROOT resolution when --data-root is omitted
        string? prevEnv = Environment.GetEnvironmentVariable("MAELSTROM_DATA_ROOT");
        string customRoot = Path.Combine(Path.GetTempPath(), "maelstrom-env-root-" + Guid.NewGuid().ToString("N"));
        try
        {
            Environment.SetEnvironmentVariable("MAELSTROM_DATA_ROOT", customRoot);
            int helpEnvExit = await MaelstromCli.RunAsync(["--cli", "help"], err);
            Assert.Equal(0, helpEnvExit);
        }
        finally
        {
            Environment.SetEnvironmentVariable("MAELSTROM_DATA_ROOT", prevEnv);
        }
    }

    [Fact]
    public void HomeForm_TogglesAnalysisRecording_AndRefreshesLifecycle()
    {
        string tempDir = Path.Combine(Path.GetTempPath(), "maelstrom-home-rec-" + Guid.NewGuid().ToString("N"));
        Directory.CreateDirectory(tempDir);
        string recPath = Path.Combine(tempDir, "home.jsonl");
        try
        {
            using var form = new MaelstromHomeForm();
            var snap = form.RefreshLifecycleStatus();
            Assert.False(snap.InputLeaseHeld);

            Assert.False(form.IsAnalysisRecording);
            string? started = form.ToggleAnalysisRecording(recPath);
            Assert.Equal(recPath, started);
            Assert.True(form.IsAnalysisRecording);

            Assert.Null(form.ToggleAnalysisRecording());
            Assert.False(form.IsAnalysisRecording);
        }
        finally
        {
            if (Directory.Exists(tempDir))
                Directory.Delete(tempDir, true);
        }
    }

    [Fact]
    public void Cli_AccountSchedule_ParsesBoundedOptions_AndRejectsInvalidFlags()
    {
        string quickHelp = MaelstromCli.FormatQuickHelp();
        Assert.Contains("--cli account-schedule-status", quickHelp, StringComparison.Ordinal);
        Assert.Contains("--cli account-schedule ", quickHelp, StringComparison.Ordinal);

        string cp = Path.Combine(Path.GetTempPath(), "acct-sched-cp.json");
        var status = MaelstromCli.Parse(
            ["--cli", "account-schedule-status", "--checkpoint-path", cp],
            Path.GetTempPath());
        Assert.Equal("account-schedule-status", status.Command);
        Assert.Equal(string.Empty, status.Output);
        Assert.Equal(Path.GetFullPath(cp), status.CheckpointPath);

        var run = MaelstromCli.Parse(
            [
                "--cli", "account-schedule",
                "--checkpoint-path", cp,
                "--max-cycles", "4",
                "--interval-minutes", "120",
                "--disable-daily-circuit",
                "--enable-actions",
            ],
            Path.GetTempPath());
        Assert.Equal("account-schedule", run.Command);
        Assert.Equal(4, run.MaxScheduleCycles);
        Assert.Equal(120, run.DailyCircuitIntervalMinutes);
        Assert.False(run.EnableDailyCircuit);
        Assert.True(run.EnableQuestAutopilot);
        Assert.True(run.ScheduleEnableActions);

        // Fail-closed validation on out-of-range values and mismatched flags.
        Assert.Throws<ArgumentException>(() => MaelstromCli.Parse(["--cli", "account-schedule", "--max-cycles", "0"], Path.GetTempPath()));
        Assert.Throws<ArgumentException>(() => MaelstromCli.Parse(["--cli", "account-schedule", "--max-cycles", "17"], Path.GetTempPath()));
        Assert.Throws<ArgumentException>(() => MaelstromCli.Parse(["--cli", "account-schedule", "--interval-minutes", "0"], Path.GetTempPath()));
        Assert.Throws<ArgumentException>(() => MaelstromCli.Parse(["--cli", "account-schedule", "--interval-minutes", "1441"], Path.GetTempPath()));
        Assert.Throws<ArgumentException>(() => MaelstromCli.Parse(["--cli", "account-schedule-status", "--enable-actions"], Path.GetTempPath()));
        Assert.Throws<ArgumentException>(() => MaelstromCli.Parse(["--cli", "account-schedule-status", "--max-cycles", "2"], Path.GetTempPath()));
        Assert.Throws<ArgumentException>(() => MaelstromCli.Parse(["--cli", "account-schedule", "--enable-client-observation"], Path.GetTempPath()));
    }

    [Theory]
    [InlineData("stop")]
    [InlineData("pause")]
    public async Task Cli_AccountSchedule_ConnectsOverDeckPipe_ReportsRunning_AndCancelsOnHalt(string haltCommand)
    {
        string tempRoot = Path.Combine(Path.GetTempPath(), "maelstrom-cli-sched-" + Guid.NewGuid().ToString("N"));
        Directory.CreateDirectory(tempRoot);
        try
        {
            string fakeExe = Path.Combine(tempRoot, "WizardGraphicalClient.exe");
            File.WriteAllBytes(fakeExe, "synthetic-w101-client"u8.ToArray());
            string fakeExeDigest = GameExperiments.Digest(fakeExe);

            var syntheticWindow = new GameWindow((nint)0x4242, 4242, DateTime.UtcNow.Ticks, "WizardGraphicalClient", "Wizard101");
            var enteredSchedule = new TaskCompletionSource(TaskCreationOptions.RunContinuationsAsynchronously);
            var operationCancelled = new TaskCompletionSource(TaskCreationOptions.RunContinuationsAsynchronously);

            await using var scheduler = new OperationScheduler(tempRoot, Path.Combine(tempRoot, "locks"));
            await using var host = new JobDeckHost(
                tempRoot,
                scheduler,
                listWindows: () => [syntheticWindow],
                resolveTarget: w => new WizwalkerTarget(
                    w.Handle.ToInt64(),
                    w.ProcessId,
                    w.StartedUtcTicks,
                    w.ProcessName,
                    fakeExe,
                    fakeExeDigest),
                buildWholeGameBindings: target =>
                {
                    var hub = new MaelstromDataHub(seedDefaultW101Packs: false);
                    var router = new MaelstromCapabilityRouter(hub);
                    router.Registry.Register(
                        new("autopilot.evaluate-tick", "Autopilot", false, "Test synthetic blocking autopilot tick."),
                        async (_, borrow, _, ct) =>
                        {
                            enteredSchedule.TrySetResult();
                            try
                            {
                                await Task.Delay(Timeout.InfiniteTimeSpan, ct).ConfigureAwait(false);
                                return new CapabilityOutcome(true, "autopilot.evaluate-tick", "done", borrow, "{\"action\":\"IdleReady\"}");
                            }
                            catch (OperationCanceledException)
                            {
                                operationCancelled.TrySetResult();
                                throw;
                            }
                        });
                    return new W101WholeGameBindings(
                        Target: target,
                        IsCurrent: _ => true,
                        Activity: () => 0u,
                        Ready: (_, _) => true,
                        Hub: hub,
                        Router: router,
                        SendKeyPulse: (_, _, _, _) => Task.FromResult(new RoutineReceipt("id", "k", 0, false, true)),
                        ClickControl: (_, _, _, _) => Task.FromResult(new RoutineReceipt("id", "c", 0, false, true)),
                        MoveTowardWaypoint: (_, wp, zone, _, _) => Task.FromResult(new W101WaypointStepResult(true, false, false, true, new W101NavigationPose(zone, wp.X, wp.Y, wp.Z, 0, 0, false))),
                        Clock: () => 1000.0,
                        UtcTicks: () => DateTime.UtcNow.Ticks,
                        Delay: (_, ct) => Task.Delay(10, ct));
                });

            using var err = new StringWriter();

            // 1. Disconnected host: status succeeds (`running: false`), starting schedule fails closed (exit 2).
            string discStatusOut = Path.Combine(tempRoot, "disconnected-status.json");
            int discStatusExit = await MaelstromCli.RunAsync(
                ["--cli", "account-schedule-status", "--data-root", tempRoot, "--output", discStatusOut],
                err);
            Assert.Equal(0, discStatusExit);
            using (var doc = JsonDocument.Parse(await File.ReadAllTextAsync(discStatusOut)))
            {
                var reply = doc.RootElement.GetProperty("reply");
                Assert.True(reply.GetProperty("ok").GetBoolean());
                Assert.False(reply.GetProperty("result").GetProperty("running").GetBoolean());
            }

            string discStartOut = Path.Combine(tempRoot, "disconnected-start.json");
            int discStartExit = await MaelstromCli.RunAsync(
                ["--cli", "account-schedule", "--data-root", tempRoot, "--output", discStartOut],
                err);
            Assert.Equal(2, discStartExit);

            // 2. Connect synthetic window in observe-only mode (`enableQuestActions=false`):
            //    even if CLI passes `--enable-actions`, host clamps `enableActions=false` and fails closed.
            var observeConnectBytes = JsonSerializer.SerializeToUtf8Bytes(new
            {
                command = "connect",
                arguments = new
                {
                    handle = syntheticWindow.Handle.ToInt64(),
                    processId = syntheticWindow.ProcessId,
                    startedUtcTicks = syntheticWindow.StartedUtcTicks,
                    workspace = tempRoot,
                    enableClientObservation = true,
                    enableUiTree = true,
                },
            }, JobDeckRules.Json);
            var observeConnectReply = await JobDeckWire.CallAsync(tempRoot, observeConnectBytes);
            Assert.True(observeConnectReply.GetProperty("ok").GetBoolean(), observeConnectReply.ToString());

            string clampedStartOut = Path.Combine(tempRoot, "clamped-start.json");
            int clampedStartExit = await MaelstromCli.RunAsync(
                [
                    "--cli", "account-schedule",
                    "--data-root", tempRoot,
                    "--max-cycles", "1",
                    "--disable-daily-circuit",
                    "--enable-actions",
                    "--output", clampedStartOut,
                ],
                err);
            Assert.Equal(0, clampedStartExit);
            using (var doc = JsonDocument.Parse(await File.ReadAllTextAsync(clampedStartOut)))
            {
                var res = doc.RootElement.GetProperty("reply").GetProperty("result");
                Assert.True(res.GetProperty("started").GetBoolean());
                Assert.False(res.GetProperty("enableActions").GetBoolean());
            }

            // Wait for clamped background run to fail closed (`Autopilot actions are disabled`).
            string? clampedError = null;
            var clampDeadline = DateTime.UtcNow.AddSeconds(10);
            int clampPoll = 0;
            while (DateTime.UtcNow < clampDeadline)
            {
                string pollOut = Path.Combine(tempRoot, $"clamped-status-{clampPoll++}.json");
                Assert.Equal(0, await MaelstromCli.RunAsync(
                    ["--cli", "account-schedule-status", "--data-root", tempRoot, "--output", pollOut],
                    err));
                using var doc = JsonDocument.Parse(await File.ReadAllTextAsync(pollOut));
                var res = doc.RootElement.GetProperty("reply").GetProperty("result");
                if (!res.GetProperty("running").GetBoolean())
                {
                    clampedError = res.GetProperty("lastError").GetString();
                    break;
                }
                await Task.Delay(25);
            }
            Assert.Contains("disabled", clampedError ?? string.Empty, StringComparison.OrdinalIgnoreCase);

            // 3. Reconnect with explicit `enableQuestActions=true` and verify background execution + halt cancellation.
            var optInConnectBytes = JsonSerializer.SerializeToUtf8Bytes(new
            {
                command = "connect",
                arguments = new
                {
                    handle = syntheticWindow.Handle.ToInt64(),
                    processId = syntheticWindow.ProcessId,
                    startedUtcTicks = syntheticWindow.StartedUtcTicks,
                    workspace = tempRoot,
                    enableClientObservation = true,
                    enableUiTree = true,
                    enableQuestActions = true,
                },
            }, JobDeckRules.Json);
            var optInConnectReply = await JobDeckWire.CallAsync(tempRoot, optInConnectBytes);
            Assert.True(optInConnectReply.GetProperty("ok").GetBoolean(), optInConnectReply.ToString());

            string startOut = Path.Combine(tempRoot, "connected-start.json");
            int startExit = await MaelstromCli.RunAsync(
                [
                    "--cli", "account-schedule",
                    "--data-root", tempRoot,
                    "--max-cycles", "2",
                    "--disable-daily-circuit",
                    "--enable-actions",
                    "--output", startOut,
                ],
                err);
            Assert.Equal(0, startExit);
            using (var doc = JsonDocument.Parse(await File.ReadAllTextAsync(startOut)))
            {
                var res = doc.RootElement.GetProperty("reply").GetProperty("result");
                Assert.True(res.GetProperty("started").GetBoolean());
                Assert.True(res.GetProperty("enableActions").GetBoolean());
            }

            // Wait until the background schedule has entered its submitted scheduler operation.
            await enteredSchedule.Task.WaitAsync(TimeSpan.FromSeconds(10));

            // 4. Host stays responsive over JobDeckWire and reports running=true via CLI status.
            string runningStatusOut = Path.Combine(tempRoot, "running-status.json");
            int runningStatusExit = await MaelstromCli.RunAsync(
                ["--cli", "account-schedule-status", "--data-root", tempRoot, "--output", runningStatusOut],
                err);
            Assert.Equal(0, runningStatusExit);
            using (var doc = JsonDocument.Parse(await File.ReadAllTextAsync(runningStatusOut)))
            {
                var res = doc.RootElement.GetProperty("reply").GetProperty("result");
                Assert.True(res.GetProperty("running").GetBoolean());
            }

            // 5. Sending stop or pause over JobDeckWire cancels both the schedule and its submitted operation.
            var haltBytes = JsonSerializer.SerializeToUtf8Bytes(new { command = haltCommand, arguments = new { } }, JobDeckRules.Json);
            var haltReply = await JobDeckWire.CallAsync(tempRoot, haltBytes);
            Assert.True(haltReply.GetProperty("ok").GetBoolean(), haltReply.ToString());

            await operationCancelled.Task.WaitAsync(TimeSpan.FromSeconds(10));

            // Poll CLI status until background task settles to running=false and lastError="cancelled".
            string? finalError = null;
            bool finalRunning = true;
            var deadline = DateTime.UtcNow.AddSeconds(10);
            int pollIndex = 0;
            while (DateTime.UtcNow < deadline)
            {
                string pollOut = Path.Combine(tempRoot, $"after-halt-{pollIndex++}.json");
                int pollExit = await MaelstromCli.RunAsync(
                    ["--cli", "account-schedule-status", "--data-root", tempRoot, "--output", pollOut],
                    err);
                Assert.Equal(0, pollExit);
                using var doc = JsonDocument.Parse(await File.ReadAllTextAsync(pollOut));
                var res = doc.RootElement.GetProperty("reply").GetProperty("result");
                finalRunning = res.GetProperty("running").GetBoolean();
                finalError = res.GetProperty("lastError").ValueKind == JsonValueKind.String
                    ? res.GetProperty("lastError").GetString()
                    : null;
                if (!finalRunning)
                    break;
                await Task.Delay(50);
            }
            Assert.False(finalRunning);
            Assert.Equal("cancelled", finalError);

            // 6. The latch stays in force: another live schedule is refused until the deck is started.
            string haltedOut = Path.Combine(tempRoot, "halted-start.json");
            int haltedExit = await MaelstromCli.RunAsync(
                ["--cli", "account-schedule", "--enable-actions", "--data-root", tempRoot, "--output", haltedOut],
                err);
            Assert.Equal(2, haltedExit);
            Assert.Contains("pause or stop", await File.ReadAllTextAsync(haltedOut), StringComparison.Ordinal);
        }
        finally
        {
            if (Directory.Exists(tempRoot))
                Directory.Delete(tempRoot, true);
        }
    }
}
