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
}
