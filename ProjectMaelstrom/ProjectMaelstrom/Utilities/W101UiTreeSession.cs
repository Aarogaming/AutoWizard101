using System.Diagnostics;
using System.Text;
using System.Text.Json;
using System.Text.Json.Nodes;

namespace ProjectMaelstrom.Utilities;

/// <summary>How a UI-tree session ended: why, whether the worker restored the hook, and how many reads it served.
/// HookRestored is false whenever the worker exited without saying so.</summary>
internal sealed record W101UiTreeSessionClosed(string Reason, bool HookRestored, int Reads);

/// <summary>Client for tools/w101_ui_session.py: one Python worker and one attached client for many UI-tree
/// reads, instead of a new process, attach, hook install and restore per read (about 2.1 s each in saved runs).
/// Reviewed 2026-11-27 (docs/W101_UI_SESSION_REVIEW_20261127.md): the real worker starts only when its digest
/// equals <see cref="ReviewedSha256"/>; allowUnreviewed runs fake workers only. Not wired into any live
/// operation yet; a supervised live run measures it first.
/// Each read result says sessionHookHeld=true and cleanupConfirmed=false while the session lives; only
/// <see cref="CloseAsync"/> reports whether the hook was restored. Callers that need a confirmed cleanup per
/// read must keep using <see cref="W101UiTreeOperation"/>.</summary>
internal sealed class W101UiTreeSession : IAsyncDisposable
{
    internal const string WorkerFileName = "w101_ui_session.py";
    internal const string SessionVersion = "w101-ui-session-v1";
    /// <summary>Digest of the worker as written; a test fails if the file changes without updating it.</summary>
    internal const string CandidateSha256 = "63697ce42f454aa4fb83e1f9a07613911df586746e382e21e7fe982fa0d5c70c";
    /// <summary>The reviewed digest (docs/W101_UI_SESSION_REVIEW_20261127.md, owner-delegated review). A changed
    /// worker no longer matches and is refused until it is reviewed and re-pinned.</summary>
    internal static readonly string? ReviewedSha256 = "63697ce42f454aa4fb83e1f9a07613911df586746e382e21e7fe982fa0d5c70c";
    internal const int MaximumIdleSeconds = 120;
    private static readonly TimeSpan ReadyTimeout = TimeSpan.FromSeconds(30);
    private static readonly TimeSpan CloseTimeout = TimeSpan.FromSeconds(8);

    private readonly Process _process;
    private readonly StreamWriter _input;
    private readonly StreamReader _output;
    private W101UiTreeSessionClosed? _closed;

    private W101UiTreeSession(Process process)
    {
        _process = process;
        _input = new StreamWriter(process.StandardInput.BaseStream, new UTF8Encoding(false)) { AutoFlush = true, NewLine = "\n" };
        _output = process.StandardOutput;
    }

    internal W101UiTreeSessionClosed? Closed => _closed;

    /// <summary>Starts a worker and opens a session whose reads must match <paramref name="template"/>
    /// (a w101-ui-tree-v1 request: same target, source digest and context flags).</summary>
    internal static async Task<W101UiTreeSession> StartAsync(string python, string worker, string directory, JsonObject template,
        int idleSeconds, bool allowUnreviewed, CancellationToken token)
    {
        // allowUnreviewed exists for fake workers in tests only: it never runs the real worker file.
        if (allowUnreviewed && Path.GetFileName(worker).Equals(WorkerFileName, StringComparison.OrdinalIgnoreCase))
            throw new InvalidOperationException("The real session worker always requires the reviewed digest.");
        if (!allowUnreviewed && (ReviewedSha256 is null ||
            !GameExperiments.Digest(worker).Equals(ReviewedSha256, StringComparison.OrdinalIgnoreCase)))
            throw new InvalidOperationException("The UI-tree session worker does not match its reviewed digest. Use W101UiTreeOperation for live reads.");
        if (idleSeconds is < 1 or > MaximumIdleSeconds) throw new ArgumentOutOfRangeException(nameof(idleSeconds));
        Directory.CreateDirectory(directory);
        var info = new ProcessStartInfo(python)
        {
            UseShellExecute = false,
            CreateNoWindow = true,
            RedirectStandardInput = true,
            RedirectStandardOutput = true,
            RedirectStandardError = true,
            StandardOutputEncoding = Encoding.UTF8,
        };
        foreach (var argument in new[] { "-I", "-B", worker, "--directory", directory }) info.ArgumentList.Add(argument);
        var process = Process.Start(info) ?? throw new InvalidOperationException("The session worker did not start.");
        _ = process.StandardError.ReadToEndAsync(token);
        var session = new W101UiTreeSession(process);
        try
        {
            await session.SendAsync(new JsonObject
            {
                ["op"] = "open",
                ["sessionVersion"] = SessionVersion,
                ["idleSeconds"] = idleSeconds,
                ["request"] = template.DeepClone(),
            }).ConfigureAwait(false);
            using var ready = CancellationTokenSource.CreateLinkedTokenSource(token);
            ready.CancelAfter(ReadyTimeout);
            var first = await session.ReceiveAsync(ready.Token).ConfigureAwait(false);
            if (first?["op"]?.GetValue<string>() != "ready")
                throw new InvalidOperationException("The session worker did not become ready.");
            return session;
        }
        catch
        {
            await session.DisposeAsync().ConfigureAwait(false);
            throw;
        }
    }

    /// <summary>One read. Returns the worker's result object; throws when the read was refused or the session ended.</summary>
    internal async Task<JsonObject> ObserveAsync(JsonObject request, Action<JsonNode>? onEvent, CancellationToken token)
    {
        if (_closed is not null) throw new InvalidOperationException($"The session has ended ({_closed.Reason}).");
        var runId = request["runId"]?.GetValue<string>() ?? throw new ArgumentException("A read needs a runId.", nameof(request));
        // A read never waits longer than its own window plus its setup budget and a margin.
        var budget = (request["durationSeconds"]?.GetValue<int>() ?? 60) + (request["timeoutSeconds"]?.GetValue<int>() ?? 30) + 15;
        using var deadline = CancellationTokenSource.CreateLinkedTokenSource(token);
        deadline.CancelAfter(TimeSpan.FromSeconds(Math.Clamp(budget, 1, 120)));
        await SendAsync(new JsonObject { ["op"] = "observe", ["request"] = request.DeepClone() }).ConfigureAwait(false);
        while (true)
        {
            var message = await ReceiveAsync(deadline.Token).ConfigureAwait(false)
                ?? throw new InvalidOperationException("The session worker exited during a read.");
            switch (message["op"]?.GetValue<string>())
            {
                case "event" when message["runId"]?.GetValue<string>() == runId:
                    if (message["value"] is { } value) onEvent?.Invoke(value);
                    break;
                case "result" when message["runId"]?.GetValue<string>() == runId:
                    return message["result"] as JsonObject ?? throw new InvalidDataException("The session result is malformed.");
                case "error":
                    throw new InvalidOperationException($"The session refused the read: {message["code"]?.GetValue<string>()}.");
                case "closed":
                    _closed = ClosedFrom(message);
                    throw new InvalidOperationException($"The session ended during a read ({_closed.Reason}).");
                default:
                    throw new InvalidDataException("The session worker sent an unexpected message.");
            }
        }
    }

    /// <summary>Ends the session; the worker restores the hook and reports whether it did.</summary>
    internal async Task<W101UiTreeSessionClosed> CloseAsync(CancellationToken token)
    {
        if (_closed is not null) return _closed;
        using var timeout = CancellationTokenSource.CreateLinkedTokenSource(token);
        timeout.CancelAfter(CloseTimeout);
        try
        {
            await SendAsync(new JsonObject { ["op"] = "close" }).ConfigureAwait(false);
            while (await ReceiveAsync(timeout.Token).ConfigureAwait(false) is { } message)
                if (message["op"]?.GetValue<string>() == "closed")
                    return _closed = ClosedFrom(message);
        }
        catch (Exception error) when (error is IOException or OperationCanceledException or ObjectDisposedException) { }
        return _closed = new("no-close-confirmation", false, 0);
    }

    public async ValueTask DisposeAsync()
    {
        if (_closed is null && !_process.HasExited) await CloseAsync(CancellationToken.None).ConfigureAwait(false);
        try { _input.Dispose(); } catch (IOException) { }
        if (!_process.WaitForExit((int)CloseTimeout.TotalMilliseconds)) _process.Kill(entireProcessTree: true);
        _process.Dispose();
    }

    private Task SendAsync(JsonObject message) => _input.WriteLineAsync(message.ToJsonString());

    private async Task<JsonObject?> ReceiveAsync(CancellationToken token)
    {
        var line = await _output.ReadLineAsync(token).ConfigureAwait(false);
        if (line is null) return null;
        if (line.Length > 1 << 20) throw new InvalidDataException("A session message exceeds its budget.");
        return JsonNode.Parse(line) as JsonObject ?? throw new InvalidDataException("A session message is not an object.");
    }

    private static W101UiTreeSessionClosed ClosedFrom(JsonObject message) => new(
        message["reason"]?.GetValue<string>() ?? "unknown",
        message["hookRestored"]?.GetValue<bool>() == true,
        message["reads"]?.GetValue<int>() ?? 0);
}
