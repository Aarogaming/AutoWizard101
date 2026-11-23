using System.Text.Json;
using Maelstrom.DeckApi;

namespace ProjectMaelstrom.Utilities;

internal sealed record W101DeckbookTarget(long Handle, int ProcessId, string StartedUtcTicks)
{
    internal static W101DeckbookTarget From(GameWindow window) =>
        new(window.Handle.ToInt64(), window.ProcessId,
            window.StartedUtcTicks.ToString(System.Globalization.CultureInfo.InvariantCulture));

    internal bool Matches(GameWindow window) => window.ProcessName == "WizardGraphicalClient" && this == From(window);
}

internal sealed record W101DeckbookState(W101DeckbookTarget? Target, JobDeckState State,
    JobEligibility[] Eligibility, JobRoutineInfo[] Catalog, JobFacts? Facts,
    bool AuthoringReady = false, Dictionary<string, JobFactDefinition[]>? RoutineFacts = null);

/// <summary>Deckbook is a client of the existing local owner. These messages
/// cannot start a host, connect a game, or change the owner's permissions.</summary>
internal sealed class W101DeckbookConnection(string dataRoot)
{
    internal string DataRoot { get; } = Path.GetFullPath(dataRoot);

    internal async Task<W101DeckbookState> ReadAsync(CancellationToken token) =>
        (await CallAsync(new("deckbook", JsonSerializer.SerializeToElement(new { })), token).ConfigureAwait(false))
        .Deserialize<W101DeckbookState>(JobDeckRules.Json) ?? throw new InvalidDataException("Missing Deckbook state.");

    internal Task SendAsync(W101DeckbookTarget target, string action, long revision, CancellationToken token,
        JobCardSpec? card = null) => CallAsync(new("deckbook-command",
            JsonSerializer.SerializeToElement(new { target, action, revision, card }, JobDeckRules.Json),
            action == "play" ? Guid.NewGuid().ToString("N") : null), token);

    private async Task<JsonElement> CallAsync(JobDeckRequest request, CancellationToken token)
    {
        var reply = await JobDeckWire.CallAsync(DataRoot, JsonSerializer.SerializeToUtf8Bytes(request, JobDeckRules.Json),
            token).ConfigureAwait(false);
        if (reply.GetProperty("ok").GetBoolean()) return reply.GetProperty("result");
        throw new InvalidOperationException(reply.GetProperty("error").GetString() ?? "The deck host rejected the request.");
    }
}
