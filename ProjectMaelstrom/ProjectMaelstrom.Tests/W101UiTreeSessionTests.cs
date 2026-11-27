using System.Diagnostics;
using System.Text.Json.Nodes;
using ProjectMaelstrom.Utilities;
using Xunit;
using Xunit.Abstractions;

namespace ProjectMaelstrom.Tests;

/// <summary>Session client against the real session loop with a fake client (tools/fixtures/w101_ui_session_fake.py).
/// Never attaches to a game client. Needs Python: MAELSTROM_TEST_PYTHON or python.exe on PATH.</summary>
public sealed class W101UiTreeSessionTests(ITestOutputHelper output)
{
    private static string? Python() => Environment.GetEnvironmentVariable("MAELSTROM_TEST_PYTHON") ??
        (Environment.GetEnvironmentVariable("PATH") ?? "").Split(Path.PathSeparator)
            .Select(directory => Path.Combine(directory, "python.exe")).FirstOrDefault(File.Exists);

    private static string FakeWorker => TestRepository.Combine("tools", "fixtures", "w101_ui_session_fake.py");

    private static JsonObject Request(char run) => new()
    {
        ["schemaVersion"] = 1,
        ["runId"] = new string(run, 32),
        ["operation"] = W101UiTreeOperation.Version,
        ["enabled"] = true,
        ["networkAllowed"] = false,
        ["uiTreeEnabled"] = true,
        ["durationSeconds"] = 1,
        ["stopAfterTwoTrees"] = true,
        ["sourceRoot"] = "unused",
        ["sourceSha256"] = new string('b', 64),
        ["timeoutSeconds"] = 8,
        ["target"] = new JsonObject
        {
            ["handle"] = 42,
            ["processId"] = 123,
            ["startedUtcTicks"] = 1,
            ["processName"] = "WizardGraphicalClient",
            ["imagePath"] = "unused",
            ["imageSha256"] = new string('c', 64),
        },
    };

    private static string Folder() => Directory.CreateTempSubdirectory("ui-session-").FullName;

    [Fact]
    public void TheCandidatePinMatchesTheWorkerFile()
    {
        var worker = TestRepository.Combine("tools", W101UiTreeSession.WorkerFileName);
        Assert.Equal(W101UiTreeSession.CandidateSha256, GameExperiments.Digest(worker));
        Assert.Equal(W101UiTreeSession.CandidateSha256, W101UiTreeSession.ReviewedSha256);
    }

    [Fact]
    public async Task TheRealWorkerNeedsItsReviewedDigestAndNeverRunsUnreviewed()
    {
        var worker = TestRepository.Combine("tools", W101UiTreeSession.WorkerFileName);
        // The review bypass is for fakes only: naming the real worker with it is refused before any process starts.
        await Assert.ThrowsAsync<InvalidOperationException>(() => W101UiTreeSession.StartAsync(
            "python-not-run.exe", worker, Folder(), Request('a'), 30, allowUnreviewed: true, CancellationToken.None));
        // A changed copy of the worker no longer matches the reviewed digest.
        var changed = Path.Combine(Folder(), W101UiTreeSession.WorkerFileName);
        File.WriteAllText(changed, File.ReadAllText(worker) + "\n# edited\n");
        await Assert.ThrowsAsync<InvalidOperationException>(() => W101UiTreeSession.StartAsync(
            "python-not-run.exe", changed, Folder(), Request('a'), 30, allowUnreviewed: false, CancellationToken.None));
        // The reviewed file passes the review check (the start itself fails on the missing interpreter).
        await Assert.ThrowsAnyAsync<System.ComponentModel.Win32Exception>(() => W101UiTreeSession.StartAsync(
            "python-not-run.exe", worker, Folder(), Request('a'), 30, allowUnreviewed: false, CancellationToken.None));
    }

    [Fact]
    public async Task OneWorkerServesManyReadsAndReportsTheHookHonestly()
    {
        if (Python() is not { } python) return;
        await using var session = await W101UiTreeSession.StartAsync(python, FakeWorker, Folder(), Request('a'), 30,
            allowUnreviewed: true, CancellationToken.None);
        var times = new List<double>();
        foreach (var run in "ade")
        {
            var watch = Stopwatch.StartNew();
            var result = await session.ObserveAsync(Request(run), null, CancellationToken.None);
            times.Add(watch.Elapsed.TotalMilliseconds);
            Assert.Equal("observed", result["status"]?.GetValue<string>());
            Assert.True(result["sessionHookHeld"]?.GetValue<bool>());
            Assert.False(result["cleanupConfirmed"]?.GetValue<bool>());
            Assert.False(result["hookRestored"]?.GetValue<bool>());
        }
        var closed = await session.CloseAsync(CancellationToken.None);
        Assert.Equal(new W101UiTreeSessionClosed("closed", true, 3), closed);
        output.WriteLine($"fake-client reads: {string.Join(", ", times.Select(t => $"{t:F0} ms"))}");
    }

    [Fact]
    public async Task AMismatchedReadIsRefusedAndTheSessionStaysUsable()
    {
        if (Python() is not { } python) return;
        await using var session = await W101UiTreeSession.StartAsync(python, FakeWorker, Folder(), Request('a'), 30,
            allowUnreviewed: true, CancellationToken.None);
        var other = Request('d');
        other["target"]!["processId"] = 999;
        var refused = await Assert.ThrowsAsync<InvalidOperationException>(() => session.ObserveAsync(other, null, CancellationToken.None));
        Assert.Contains("request-does-not-match-session", refused.Message);
        Assert.Equal("observed", (await session.ObserveAsync(Request('e'), null, CancellationToken.None))["status"]?.GetValue<string>());
        Assert.True((await session.CloseAsync(CancellationToken.None)).HookRestored);
    }

    [Fact]
    public async Task DisposingWithoutCloseStillEndsTheWorker()
    {
        if (Python() is not { } python) return;
        var session = await W101UiTreeSession.StartAsync(python, FakeWorker, Folder(), Request('a'), 30,
            allowUnreviewed: true, CancellationToken.None);
        await session.ObserveAsync(Request('a'), null, CancellationToken.None);
        await session.DisposeAsync();
        Assert.True(session.Closed?.HookRestored);
    }

    [Fact]
    public async Task UnconfirmedCloseBlocksSessionReuse()
    {
        if (Python() is not { } python) return;
        var session = await W101UiTreeSession.StartAsync(python, FakeWorker, Folder(), Request('a'), 30,
            allowUnreviewed: true, CancellationToken.None);
        Assert.Equal("observed", (await session.ObserveAsync(Request('a'), null, CancellationToken.None))["status"]?.GetValue<string>());

        using var canceled = new CancellationTokenSource();
        canceled.Cancel();
        var closed = await session.CloseAsync(canceled.Token);
        Assert.Equal("no-close-confirmation", closed.Reason);
        Assert.False(closed.HookRestored);
        Assert.False(session.Closed!.HookRestored);

        var reuse = await Assert.ThrowsAsync<InvalidOperationException>(
            () => session.ObserveAsync(Request('b'), null, CancellationToken.None));
        Assert.Contains("no-close-confirmation", reuse.Message);
        await session.DisposeAsync();
    }
}
