using ProjectMaelstrom.Utilities;

namespace ProjectMaelstrom.Data;

/// <summary>Resolve a selected card's observation dependencies against a single target.
/// Adapter providers publish their observations to the hub before returning.</summary>
internal sealed class CardFactRefresh(MaelstromDataHub hub,
    IReadOnlyDictionary<(string Game, string Producer), Func<string, string[], CancellationToken, Task>> providers,
    Func<DateTime> now)
{
    internal async Task<JobDeckState> ResumeAsync(JobDeckService deck, string cardId, string targetId,
        IReadOnlyList<JobFactDefinition> definitions, CancellationToken token)
    {
        var state = deck.State;
        var card = state.Deck.Cards.Single(c => c.Id == cardId && c.InDeck);
        var game = state.Deck.GameId;
        var request = Guid.NewGuid().ToString("N");
        var reserved = deck.ReserveStart(request, state.Revision);
        if (reserved.PendingRunRequest != request) return reserved;
        try
        {
            var original = hub.Borrow();
            var dependencies = (card.Conditions ?? []).Select(c => c.Fact)
                .Concat((card.Filters ?? []).Select(f => f.Fact)).Concat(card.DataRequests ?? [])
                .Select(id => JobFactCatalog.Find(id, definitions) ?? throw new InvalidDataException($"Unknown fact {id}."))
                .DistinctBy(d => d.Id).ToArray();
            bool Current(DataBorrow view, JobFactDefinition definition) =>
                !view.Loading && view.TransitionEpoch == original.TransitionEpoch &&
                view.LatestFactsEpoch == original.TransitionEpoch && view.LatestFacts is { } facts &&
                facts.GameId == game && facts.TargetId == targetId && facts.ObservedUtc <= now() &&
                now() - facts.ObservedUtc <= TimeSpan.FromSeconds(Math.Min(2, definition.FreshnessSeconds)) &&
                facts.Values.TryGetValue(definition.Id, out var value) && JobFactCatalog.ValueMatches(definition.Id, value, definitions);
            foreach (var group in dependencies.Where(d => !Current(original, d)).GroupBy(d => d.Producer))
            {
                token.ThrowIfCancellationRequested();
                if (original.Loading || !providers.TryGetValue((game, group.Key), out var refresh)) break;
                await refresh(targetId, group.Select(d => d.Id).ToArray(), token).ConfigureAwait(false);
            }
            token.ThrowIfCancellationRequested();
            var latest = hub.Borrow();
            if (dependencies.All(d => Current(latest, d)) && !latest.Loading && latest.TransitionEpoch == original.TransitionEpoch)
                return deck.CompleteReservedStart(request, reserved.Revision, false, cardId, targetId);
        }
        finally { deck.ReleaseObservationRequest(request); }
        return deck.State;
    }
}
