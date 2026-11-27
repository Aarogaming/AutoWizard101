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
/// UNREVIEWED: the worker is pinned as a candidate only. Starting it against a real client is refused until
/// <see cref="ReviewedSha256"/> holds the owner-reviewed digest; tests use a fake worker with
/// allowUnreviewed. Not wired into any live operation yet.
/// Each read result says sessionHookHeld=true and cleanupConfirmed=false while the session lives; only
/// <see cref="CloseAsync"/> reports whether the hook was restored. Callers that need a confirmed cleanup per
/// read must keep using <see cref="W101UiTreeOperation"/>.</summary>
internal sealed class W101UiTreeSession : IAsyncDisposable
{
    internal const string WorkerFileName = "w101_ui_session.py";
    internal const string SessionVersion = "w101-ui-session-v1";
    /// <summary>Digest of the worker as written; a test fails if the file changes without updating it.</summary>
    internal const string CandidateSha256 = "95158ffb1ae6cb0b20cb94cf09b98a80dfcc05f582214260c2b1c891f354f9bf";
    /// <summary>Set to the reviewed digest after owner review; until then only fake workers may run.</summary>
    internal static readonly string? ReviewedSha256 = null;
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
        if (!allowUnreviewed && (ReviewedSha256 is null ||
            !GameExperiments.Digest(worker).Equals(ReviewedSha256, StringComparison.OrdinalIgnoreCase)))
            throw new InvalidOperationException("The UI-tree session worker has not been reviewed. Use W101UiTreeOperation for live reads.");
        if (idleSeconds is < 1 or > 600) throw new ArgumentOutOfRangeException(nameof(idleSeconds));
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
        await SendAsync(new JsonObject { ["op"] = "observe", ["request"] = request.DeepClone() }).ConfigureAwait(false);
        while (true)
        {
            var message = await ReceiveAsync(token).ConfigureAwait(false)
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
