using ProjectMaelstrom.Utilities;

namespace ProjectMaelstrom.Data;

/// <summary>Resolve a selected card's observation dependencies against a single target.
/// Adapter providers publish their observations to the hub before returning.</summary>
internal sealed class CardFactRefresh(MaelstromDataHub hub,
    IReadOnlyDictionary<(string Game, string Producer), Func<string, string[], CancellationToken, Task>> providers,
    Func<DateTime> now)
{
    internal bool Supports(string game) => providers.Keys.Any(key => key.Game == game);

    internal sealed record RefreshPlan(bool Needed, Func<CancellationToken, Task<bool>> ReadAsync, Func<bool> Current);

    internal RefreshPlan Plan(JobCardSpec card, string game, string targetId, IReadOnlyList<JobFactDefinition>? definitions)
    {
        var original = hub.Borrow();
        var dependencies = (card.Conditions ?? []).Select(c => c.Fact)
            .Concat((card.Filters ?? []).Select(f => f.Fact)).Concat(card.DataRequests ?? [])
            .Select(id => JobFactCatalog.Find(id, definitions) ?? throw new InvalidDataException($"Unknown fact {id}."))
            .DistinctBy(d => d.Id).ToArray();
        var bindings = dependencies.Select(d => d.Producer).Distinct().ToDictionary(
            name => name, name => providers.GetValueOrDefault((game, name)));
        bool BindingsCurrent() => bindings.All(pair =>
            ReferenceEquals(pair.Value, providers.GetValueOrDefault((game, pair.Key))));
        bool Current(DataBorrow view, JobFactDefinition d) =>
            view.FactsBindingCurrent?.Invoke() != false &&
            !view.Loading && view.TransitionEpoch == original.TransitionEpoch &&
            view.LatestFactsEpoch == original.TransitionEpoch && view.LatestFacts is { } facts &&
            facts.GameId == game && facts.TargetId == targetId && facts.ObservedUtc <= now() &&
            now() - facts.ObservedUtc <= TimeSpan.FromSeconds(Math.Min(2, d.FreshnessSeconds)) &&
            facts.Values.TryGetValue(d.Id, out var value) && JobFactCatalog.ValueMatches(d.Id, value, definitions);
        bool AllCurrent()
        {
            var view = hub.Borrow();
            return BindingsCurrent() && dependencies.All(d => Current(view, d));
        }
        var groups = dependencies.Where(d => !Current(original, d)).GroupBy(d => d.Producer).ToArray();
        async Task<bool> ReadAsync(CancellationToken token)
        {
            if (groups.Length > 0 && bindings.Count > 1)
            {
                if (original.Loading || !BindingsCurrent() || bindings.ContainsValue(null)) return false;
                token.ThrowIfCancellationRequested();
                // Take a complete sample. A partial reply must never replace its sibling in LatestFacts.
                async Task<JobFacts?> ReadGroup(IGrouping<string, JobFactDefinition> group)
                {
                    JobFacts? reply = null;
                    var previous = hub.StageProviderFacts.Value;
                    hub.StageProviderFacts.Value = facts => Volatile.Write(ref reply, facts);
                    try
                    {
                        await bindings[group.Key]!(targetId, group.Select(d => d.Id).ToArray(), token)
                            .WaitAsync(token).ConfigureAwait(false);
                        var sample = Volatile.Read(ref reply);
                        if (sample == null || sample.GameId != game || sample.TargetId != targetId ||
                            sample.WizardSubject != original.LatestFacts?.WizardSubject || sample.ObservedUtc > now() ||
                            group.Any(d => now() - sample.ObservedUtc > TimeSpan.FromSeconds(Math.Min(2, d.FreshnessSeconds)) ||
                                !sample.Values.TryGetValue(d.Id, out var value) || !JobFactCatalog.ValueMatches(d.Id, value, definitions)))
                            return null;
                        return sample with { Values = group.ToDictionary(d => d.Id, d => sample.Values[d.Id].Clone()) };
                    }
                    finally { hub.StageProviderFacts.Value = previous; }
                }
                var replies = await Task.WhenAll(dependencies.GroupBy(d => d.Producer).Select(ReadGroup)).ConfigureAwait(false);
                token.ThrowIfCancellationRequested();
                if (replies.Any(r => r == null)) return false;
                var samples = replies.OfType<JobFacts>().ToArray();
                var combined = new JobFacts(game, targetId, samples.Min(r => r.ObservedUtc),
                    samples.SelectMany(r => r.Values).ToDictionary(), string.Join("+", bindings.Keys), samples[0].WizardSubject);
                var priorBinding = hub.PublishingBinding.Value;
                try
                {
                    hub.PublishingBinding.Value = () => !token.IsCancellationRequested && BindingsCurrent();
                    hub.AcceptFacts(combined, original);
                }
                finally { hub.PublishingBinding.Value = priorBinding; }
                return ReferenceEquals(hub.Borrow().LatestFacts, combined) && AllCurrent();
            }
            foreach (var group in groups)
            {
                token.ThrowIfCancellationRequested();
                var view = hub.Borrow();
                if (view.Loading || view.TransitionEpoch != original.TransitionEpoch ||
                    !BindingsCurrent() || bindings[group.Key] is not { } refresh) return false;
                var previous = hub.PublishingBinding.Value;
                var producer = group.Key;
                hub.PublishingBinding.Value = () => !token.IsCancellationRequested &&
                    ReferenceEquals(refresh, providers.GetValueOrDefault((game, producer)));
                try { await refresh(targetId, group.Select(d => d.Id).ToArray(), token).WaitAsync(token).ConfigureAwait(false); }
                finally { hub.PublishingBinding.Value = previous; }
            }
            token.ThrowIfCancellationRequested();
            return AllCurrent();
        }
        return new(groups.Length > 0, ReadAsync, AllCurrent);
    }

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
            var plan = Plan(card, game, targetId, definitions);
            if (await plan.ReadAsync(token).ConfigureAwait(false))
                return deck.CompleteReservedStart(request, reserved.Revision, false, cardId, targetId);
        }
        finally { deck.ReleaseObservationRequest(request); }
        return deck.State;
    }
}
