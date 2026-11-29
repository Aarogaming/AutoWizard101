using System.Text.Json;
using System.Text.Json.Serialization;

namespace ProjectMaelstrom.Utilities;

internal sealed record JobCondition(string Fact, string Operator, JsonElement Value);
internal sealed record JobFilter(string Fact, string[] Include, string[] Exclude);
internal sealed record JobCardSpec(string Id, string RoutineId, string Title, bool InDeck = false,
    int Priority = 50, int Runs = 1, int AttemptLimit = 3, int CooldownSeconds = 5,
    Dictionary<string, string>? Settings = null, JobCondition[]? Conditions = null, JobFilter[]? Filters = null, string[]? DataRequests = null,
    [property: JsonIgnore(Condition = JsonIgnoreCondition.WhenWritingNull)] string? ArtworkId = null,
    bool AutoPlay = false, bool RecycleOnResolve = false,
    [property: JsonIgnore(Condition = JsonIgnoreCondition.WhenWritingNull)] string? AfterCard = null,
    [property: JsonIgnore(Condition = JsonIgnoreCondition.WhenWritingNull)] string? SubDeckId = null);
internal sealed record JobDeckDocument(string Name, string GameId, JobCardSpec[] Cards,
    int AttemptLimit = 50, int DurationSeconds = 600, int SchemaVersion = 1);
internal sealed record JobFacts(string GameId, string TargetId, DateTime ObservedUtc,
    Dictionary<string, JsonElement> Values, string Source, W101WizardSubject? WizardSubject = null,
    [property: JsonIgnore(Condition = JsonIgnoreCondition.WhenWritingNull)] CardTreeSnapshot? TreeSnapshot = null);
internal sealed record JobCardProgress(int Attempts = 0, int Completed = 0, DateTime? LastAttemptUtc = null,
    string Status = "Waiting", string? OperationId = null, string? Reason = null, int? TotalResolved = null)
{
    internal int ResolutionCount => TotalResolved ?? Completed;
}
internal sealed record JobDeckState(JobDeckDocument Deck, long Revision, string Status,
    Dictionary<string, JobCardProgress> Progress, string? ActiveCard = null, string? ActiveOperation = null,
    DateTime? StartedUtc = null, string? LastRunRequest = null, string? Error = null, string[]? RunRequests = null,
    bool RecoveryRequired = false, string? PendingRunRequest = null)
{
    internal DateTime? DeadlineUtc => Deck.DurationSeconds > 0 ? StartedUtc?.AddSeconds(Deck.DurationSeconds) : null;
}
internal sealed record JobOption(string Name, string Label, string Kind, bool Required = false, string? Default = null);
internal sealed record JobRoutineInfo(string Id, string Title, string Collection, string Icon, string GameId,
    string Qualification, bool Available, bool WritesGame, JobOption[] Options, string Description);
internal sealed record JobEligibility(string CardId, bool Ready, string Reason);
internal sealed record PreparedDeckJob(OperationRequest Request,
    Func<OperationContext, CancellationToken, Task<OperationOutcome>> Execute);
internal sealed record JobRoutine(JobRoutineInfo Info, Action<JobCardSpec> Validate,
    Func<JobCardSpec, JobFacts?, PreparedDeckJob> Prepare, Func<JobCardSpec, JobFacts?, string?>? Eligibility = null,
    IReadOnlyList<JobFactDefinition>? Facts = null, Func<JobFacts?>? WindowEvidence = null,
    Func<JobCardSpec, bool>? ReadOnlyMode = null)
{
    internal bool WritesGame(JobCardSpec card) => Info.WritesGame && ReadOnlyMode?.Invoke(card) != true;
}

/// <summary>Data-only cards are configuration, never executable code or permission.
/// Missing facts defer; unsupported routines remain visible without dispatch.</summary>
internal static class JobDeckRules
{
    internal static readonly JsonSerializerOptions Json = new(JsonSerializerDefaults.Web)
    {
        WriteIndented = true, UnmappedMemberHandling = JsonUnmappedMemberHandling.Disallow,
        MaxDepth = 24
    };
    internal static T Copy<T>(T value) => JsonSerializer.Deserialize<T>(JsonSerializer.SerializeToUtf8Bytes(value, Json), Json)!;
    internal static void Validate(JobDeckDocument deck, IReadOnlyDictionary<string, JobRoutine> registry)
    {
        if (deck.SchemaVersion != 1 || string.IsNullOrWhiteSpace(deck.Name) || deck.Name.Length > 100 ||
            string.IsNullOrWhiteSpace(deck.GameId) || deck.GameId.Length > 64 || deck.Cards is null || deck.Cards.Length > 64 ||
            deck.AttemptLimit is < 0 or > 100000 || deck.DurationSeconds is < 0 or > 86400 ||
            JsonSerializer.SerializeToUtf8Bytes(deck, Json).Length > 65536)
            throw new InvalidDataException("A deck needs a name, game, up to 64 cards and a valid run budget (up to 24 hours, or 0 for continuous).");
        var ids = new HashSet<string>(StringComparer.Ordinal);
        foreach (var card in deck.Cards)
        {
            if (card is null || !Guid.TryParseExact(card.Id, "N", out _) || !ids.Add(card.Id) ||
                string.IsNullOrWhiteSpace(card.Title) || card.Title.Length > 100 ||
                card.Priority is < 0 or > 999 || card.Runs is < 1 or > 100 ||
                card.AttemptLimit < card.Runs || card.AttemptLimit > 100 || card.CooldownSeconds is < 1 or > 3600 ||
                !registry.TryGetValue(card.RoutineId, out var routine) ||
                routine.Info.GameId != "*" && routine.Info.GameId != deck.GameId)
                throw new InvalidDataException("Invalid card, routine, game, copies or attempt limit.");
            if (card.ArtworkId is { } art && !W101CardArtwork.IsArtworkId(art))
                throw new InvalidDataException("Use a local card artwork ID.");
            var settings = card.Settings ?? [];
            if ((card.DataRequests?.Length ?? 0) > 32 || (card.DataRequests ?? []).Any(id => JobFactCatalog.Find(id, routine.Facts) is null))
                throw new InvalidDataException("Data requests must name up to 32 registered facts.");
            if (settings.Count > 16 || settings.Any(p => p.Value is null || p.Value.Length > 4096 || !routine.Info.Options.Any(o => o.Name == p.Key)))
                throw new InvalidDataException("Use only the routine's documented settings.");
            foreach (var option in routine.Info.Options.Where(o => o.Required && card.InDeck))
                if (string.IsNullOrWhiteSpace(settings.GetValueOrDefault(option.Name)))
                    throw new InvalidDataException($"{card.Title}: {option.Label} is required.");
            foreach (var option in routine.Info.Options.Where(o => o.Kind.StartsWith("choice:", StringComparison.Ordinal)))
                if (settings.TryGetValue(option.Name, out var choice) && !option.Kind[7..].Split(',').Contains(choice))
                    throw new InvalidDataException($"{card.Title}: choose one of {option.Kind[7..]} for {option.Label}.");
            if ((card.Conditions?.Length ?? 0) > 16 || (card.Filters?.Length ?? 0) > 8)
                throw new InvalidDataException("Too many card conditions or filters.");
            foreach (var condition in card.Conditions ?? [])
            {
                CheckFact(condition.Fact);
                JobFactCatalog.ValidateCondition(condition, routine.Facts);
                if (condition.Operator is not ("eq" or "gte" or "lte") ||
                    condition.Value.ValueKind is not (JsonValueKind.String or JsonValueKind.Number or JsonValueKind.True or JsonValueKind.False) ||
                    condition.Value.GetRawText().Length > 512 ||
                    condition.Operator != "eq" && !FiniteNumber(condition.Value, out _))
                    throw new InvalidDataException("Use eq, gte or lte with a finite scalar value.");
            }
            foreach (var filter in card.Filters ?? [])
            {
                CheckFact(filter.Fact);
                JobFactCatalog.ValidateFilter(filter, routine.Facts);
                if (filter.Include is null || filter.Exclude is null || filter.Include.Length + filter.Exclude.Length > 64 ||
                    filter.Include.Concat(filter.Exclude).Any(v => string.IsNullOrWhiteSpace(v) || v.Length > 256))
                    throw new InvalidDataException("Filters need bounded exact values.");
            }
            if (card.InDeck) routine.Validate(card);
        }
        var cards = deck.Cards.ToDictionary(c => c.Id, StringComparer.Ordinal);
        foreach (var card in deck.Cards.Where(c => c.AfterCard is not null))
        {
            var visited = new HashSet<string>(StringComparer.Ordinal) { card.Id };
            var current = card;
            while (current.AfterCard is { } predecessor)
            {
                if (!visited.Add(predecessor) || !cards.TryGetValue(predecessor, out var parent))
                    throw new InvalidDataException("Card completion triggers require an existing card and cannot form a cycle.");
                current = parent;
            }
        }
    }
    private static void CheckFact(string fact)
    {
        if (string.IsNullOrWhiteSpace(fact) || fact.Length > 80 || fact.Any(c => !char.IsAsciiLetterOrDigit(c) && c is not ('.' or '-' or '_')))
            throw new InvalidDataException("Use a registered-style fact name, such as energy or quest.type.");
    }
    private static bool FiniteNumber(JsonElement value, out double number)
    {
        number = 0;
        return value.ValueKind == JsonValueKind.Number && value.TryGetDouble(out number) && double.IsFinite(number);
    }
    /// <summary>Why this card cannot run on these facts, or null. <paramref name="observedAfter"/> is the instant the
    /// previous write-capable card finished: a write is admitted only on a frame observed strictly after it, because a
    /// cached frame can still show the world as it was before that card acted. A newer timestamp lifts that wait and
    /// nothing more; it is not evidence that any transition happened, so every condition must still hold.</summary>
    internal static string? FactBlock(JobCardSpec card, string game, JobFacts? facts, DateTime now, bool needsTarget,
        IReadOnlyList<JobFactDefinition>? definitions = null, DateTime? observedAfter = null)
    {
        if (!needsTarget && (card.Conditions?.Length ?? 0) == 0 && (card.Filters?.Length ?? 0) == 0) return null;
        if (facts is null || facts.GameId != game || string.IsNullOrWhiteSpace(facts.TargetId) ||
            now - facts.ObservedUtc > TimeSpan.FromSeconds(2) || facts.ObservedUtc > now || facts.Values is null)
            return "Waiting for fresh observations of the selected game.";
        if (needsTarget && observedAfter is { } floor && facts.ObservedUtc <= floor)
            return "Waiting for a fresh observation taken after the previous game action.";
        foreach (var condition in card.Conditions ?? [])
        {
            if (game == "wizard101" && JobFactCatalog.Find(condition.Fact, definitions)?.Id is "gold.current" or "wizard.level" &&
                (!W101WizardFacts.ValidSubject(facts.WizardSubject) || facts.WizardSubject!.ObservedUtcTicks > now.Ticks ||
                    now.Ticks - facts.WizardSubject.ObservedUtcTicks > TimeSpan.FromSeconds(2).Ticks))
                return "Waiting for current wizard identity.";
            if (!facts.Values.TryGetValue(JobFactCatalog.Find(condition.Fact, definitions)?.Id ?? condition.Fact, out var value) || !JobFactCatalog.ValueMatches(condition.Fact, value, definitions)) return $"Unknown: {condition.Fact}.";
            var matched = condition.Operator == "eq" ? value.ValueKind == condition.Value.ValueKind &&
                (value.ValueKind == JsonValueKind.Number ? FiniteNumber(value, out var a) && FiniteNumber(condition.Value, out var b) && a == b : value.ToString() == condition.Value.ToString()) :
                FiniteNumber(value, out var n) && FiniteNumber(condition.Value, out var limit) && (condition.Operator == "gte" ? n >= limit : n <= limit);
            if (!matched) return $"Condition unmet: {condition.Fact} {condition.Operator} {condition.Value}.";
        }
        foreach (var filter in card.Filters ?? [])
        {
            if (filter.Include.Length + filter.Exclude.Length == 0) continue;
            if (!facts.Values.TryGetValue(JobFactCatalog.Find(filter.Fact, definitions)?.Id ?? filter.Fact, out var value) || value.ValueKind != JsonValueKind.String)
                return $"Unknown filter value: {filter.Fact}.";
            var text = value.GetString()!;
            if (filter.Exclude.Contains(text, StringComparer.OrdinalIgnoreCase) ||
                filter.Include.Length > 0 && !filter.Include.Contains(text, StringComparer.OrdinalIgnoreCase))
                return $"Outside selected scope: {filter.Fact}.";
        }
        return null;
    }
}

/// <summary>One bounded deck above OperationScheduler. It does not own or send input.
/// Saving/editing never starts work. Deferred cards consume no attempts or copies.
/// Restarts preserve counters and interrupt runs; they never resume gameplay.</summary>
internal sealed class JobDeckService : IAsyncDisposable
{
    private readonly object _gate = new();
    private readonly OperationScheduler _scheduler;
    private readonly Dictionary<string, JobRoutine> _registry;
    private readonly Func<JobFacts?> _observe;
    private readonly Func<DateTime> _now;
    private readonly string _path;
    private readonly FileStream _lease;
    private JobDeckState _state;
    private OperationTicket? _active;
    private readonly ProjectMaelstrom.Data.CardFactRefresh? _factRefresh;
    private CancellationTokenSource? _reading;
    private Task _completion = Task.CompletedTask;
    private readonly CancellationTokenSource _lifetime = new();
    private readonly Task _loop;
    private bool _continuous;
    private bool _closed;
    private bool _storageFailed;
    // Instant the latest write-capable card finished, whatever its outcome. In memory only: a restart interrupts runs
    // and never resumes them, so the first write after a restart is gated by ordinary freshness.
    private DateTime? _writeReleasedUtc;
    internal JobDeckService(string dataRoot, OperationScheduler scheduler, IEnumerable<JobRoutine> registry,
        JobDeckDocument initial, Func<JobFacts?>? observe = null, Func<DateTime>? now = null,
        ProjectMaelstrom.Data.CardFactRefresh? factRefresh = null)
    {
        _factRefresh = factRefresh;
        _scheduler = scheduler; _registry = registry.Select(r => r with { Facts = JobFactCatalog.Freeze(r.Facts) }).ToDictionary(r => r.Info.Id, StringComparer.Ordinal);
        _observe = observe ?? (() => null); _now = now ?? (() => DateTime.UtcNow);
        var folder = Path.Combine(dataRoot, "job-decks"); Directory.CreateDirectory(folder);
        _path = Path.Combine(folder, "active.json");
        _lease = new FileStream(Path.Combine(folder, "owner.lock"), FileMode.OpenOrCreate, FileAccess.ReadWrite, FileShare.None);
        try
        {
        _state = File.Exists(_path) ? JsonSerializer.Deserialize<JobDeckState>(GameExperiments.BoundedBytes(_path, 262144), JobDeckRules.Json)
            ?? throw new InvalidDataException("Deck file is empty.") : new(initial, 0, "Stopped", []);
        JobDeckRules.Validate(_state.Deck, _registry);
        if (_state.Progress is null || _state.Progress.Count > 128 || _state.Progress.Any(p => !Guid.TryParseExact(p.Key, "N", out _) || p.Value.Attempts < 0 || p.Value.Completed < 0 || p.Value.Completed > p.Value.Attempts))
            throw new InvalidDataException("Invalid saved deck progress.");
        if ((_state.RunRequests?.Length ?? 0) > 1024 || (_state.RunRequests ?? []).Any(id => !Guid.TryParseExact(id, "N", out _)))
            throw new InvalidDataException("Invalid saved request history.");
        _storageFailed = _state.RecoveryRequired || _state.Status is "StorageError" or "OutcomeUnknown";
        if (_state.Status is "Running" or "Waiting" or "Observing" || _state.ActiveOperation is not null || _state.PendingRunRequest != null)
        {
            if (_state.ActiveCard is { } card) _state.Progress[card] = _state.Progress.GetValueOrDefault(card, new()) with { Status = "Interrupted", Reason = "Application stopped; inspect the operation receipt before resetting this card." };
            Save(_state with { Status = "Interrupted", ActiveCard = null, ActiveOperation = null, PendingRunRequest = null });
        }
        _loop = Task.Run(PumpAsync);
        }
        catch { _lease.Dispose(); _lifetime.Dispose(); throw; }
    }
    internal JobRoutineInfo[] Catalog { get { lock (_gate) return _registry.Values.Select(r => r.Info).ToArray(); } }
    internal IReadOnlyDictionary<string, JobRoutine> Routines => _registry;

    internal void RegisterRoutines(IEnumerable<JobRoutine> routines)
    {
        ArgumentNullException.ThrowIfNull(routines);
        lock (_gate)
        {
            foreach (var r in routines)
                _registry[r.Info.Id] = r;
        }
    }
    /// <summary>Snapshots of trusted standard and extension vocabulary, scoped by routine.</summary>
    internal IReadOnlyDictionary<string, IReadOnlyList<JobFactDefinition>> FactDefinitions =>
        new System.Collections.ObjectModel.ReadOnlyDictionary<string, IReadOnlyList<JobFactDefinition>>(
            _registry.ToDictionary(p => p.Key,
                p => (IReadOnlyList<JobFactDefinition>)Array.AsReadOnly(JobFactCatalog.All.Concat(p.Value.Facts ?? []).ToArray()),
                StringComparer.Ordinal));
    internal JobFacts? Facts => _observe() is { } facts ? JobDeckRules.Copy(facts) : null;
    internal JobDeckState State { get { lock (_gate) return JobDeckRules.Copy(_state); } }
    internal bool IsBusy { get { lock (_gate) return _active != null || _reading != null; } }
    internal Task DrainAsync() { lock (_gate) return _completion; }
    internal void RefreshEligibility()
    {
        lock (_gate)
            if (_state.Status is "Waiting" or "Running") AdvanceContinuous();
    }
    internal JobEligibility[] Preview(JobFacts? simulation = null)
    {
        lock (_gate) return Evaluate(simulation ?? _observe()).ToArray();
    }
    private static JobFacts? AdmissionFacts(JobRoutine routine, JobCardSpec card, JobFacts? observed)
    {
        if (routine.WindowEvidence is null) return observed;
        var window = routine.WindowEvidence();
        // A visual routine owns its own scene checks. Window identity cannot satisfy game-fact conditions.
        if ((card.Conditions?.Length ?? 0) == 0 && (card.Filters?.Length ?? 0) == 0) return window;
        return window is not null && observed?.TargetId == window.TargetId ? observed : null;
    }
    private IEnumerable<JobEligibility> Evaluate(JobFacts? facts, bool scheduleRefresh = false, string? selected = null)
    {
        foreach (var card in _state.Deck.Cards.OrderBy(c => c.Priority))
        {
            if (selected != null && card.Id != selected) continue;
            var routine = _registry[card.RoutineId];
            var info = routine.Info;
            var evidence = card.InDeck && info.Available ? AdmissionFacts(routine, card, facts) : null;
            var progress = _state.Progress.GetValueOrDefault(card.Id, new());
            string? reason = !card.InDeck ? "In collection; not dealt." : !info.Available ? info.Qualification :
                progress.Completed >= card.Runs ? "All copies completed." : progress.Attempts >= card.AttemptLimit ? "Attempt limit reached." :
                card.AfterCard is { } predecessor && _state.Progress.GetValueOrDefault(predecessor, new()).ResolutionCount <= progress.ResolutionCount
                    ? "Waiting for the preceding card to complete." :
                progress.LastAttemptUtc is { } last && _now() - last < TimeSpan.FromSeconds(card.CooldownSeconds) ? "Cooling down." : null;
            if (reason == null && _factRefresh is { } refresh && refresh.Supports(_state.Deck.GameId))
            {
                var plan = refresh.Plan(card, _state.Deck.GameId, evidence?.TargetId ?? "", routine.Facts);
                if (plan.Needed)
                {
                    if (scheduleRefresh && evidence?.GameId == _state.Deck.GameId && !string.IsNullOrWhiteSpace(evidence.TargetId))
                    {
                        BeginRefresh(card.Id, evidence.TargetId, plan);
                        yield break;
                    }
                    reason = "Waiting for adapter observations.";
                }
            }
            reason ??= JobDeckRules.FactBlock(card, _state.Deck.GameId, evidence, _now(), routine.WritesGame(card), routine.Facts,
                    routine.WritesGame(card) ? _writeReleasedUtc : null) ?? routine.Eligibility?.Invoke(card, evidence);
            yield return new(card.Id, reason is null, reason ?? "Ready");
        }
    }
    internal JobDeckState Replace(JobDeckDocument document, long expectedRevision)
    {
        var frozen = JobDeckRules.Copy(document); JobDeckRules.Validate(frozen, _registry);
        lock (_gate)
        {
            CheckEditable(expectedRevision);
            // Editing is not a reset. Unchanged and changed card IDs retain consumed budgets.
            // Keep tombstones for removed cards: swapping cards must not refill the run budget.
            var progress = _state.Progress.ToDictionary();
            Save(_state with { Deck = frozen, Revision = _state.Revision + 1, Progress = progress, Status = "Stopped", Error = null });
            return State;
        }
    }
    internal JobDeckState Reset(long expectedRevision)
    {
        lock (_gate)
        {
            CheckEditable(expectedRevision);
            Save(_state with { Progress = [], Revision = _state.Revision + 1, StartedUtc = null, Status = "Stopped", Error = null });
            return State;
        }
    }
    private void CheckEditable(long revision)
    {
        ObjectDisposedException.ThrowIf(_closed, this);
        if (_reading != null || _storageFailed || _active != null || _continuous || _state.PendingRunRequest != null || revision != _state.Revision)
            throw new InvalidOperationException("Stop the deck and reload its current revision before editing or resetting.");
    }
    internal JobDeckState Start(string requestId, bool continuous, long? expectedRevision = null, string? cardId = null)
    {
        lock (_gate)
        {
            if ((_state.RunRequests ?? []).Contains(requestId, StringComparer.OrdinalIgnoreCase)) return State;
            var state = ReserveStart(requestId, expectedRevision);
            if (state.PendingRunRequest != requestId.ToLowerInvariant()) return state;
            return CompleteReservedStart(requestId, state.Revision, continuous, cardId);
        }
    }
    internal JobDeckState ReserveStart(string requestId, long? expectedRevision = null)
    {
        lock (_gate)
        {
            ObjectDisposedException.ThrowIf(_closed, this);
            if (!Guid.TryParseExact(requestId, "N", out _)) throw new ArgumentException("A new request ID (32 hex digits) is required.");
            requestId = Guid.ParseExact(requestId, "N").ToString("N");
            if ((_state.RunRequests ?? []).Contains(requestId, StringComparer.OrdinalIgnoreCase) || string.Equals(_state.LastRunRequest, requestId, StringComparison.OrdinalIgnoreCase)) return State;
            if (expectedRevision is { } revision && revision != _state.Revision)
                throw new InvalidOperationException("The deck changed. Review its current cards before starting.");
            if ((_state.RunRequests?.Length ?? 0) >= 1024) throw new InvalidOperationException("This deck session reached its request-history limit. Archive its saved state before creating a new session.");
            if (_reading != null || _storageFailed || _active != null || _continuous || _state.PendingRunRequest != null) throw new InvalidOperationException("The deck is busy or its storage needs attention.");
            if ((_state.Deck.AttemptLimit > 0 && _state.Progress.Values.Sum(p => p.Attempts) >= _state.Deck.AttemptLimit) ||
                (_state.DeadlineUtc is { } deadline && _now() >= deadline))
            { Save(_state with { Status = "BudgetReached" }); return State; }
            Save(_state with { Status = "Observing", PendingRunRequest = requestId, LastRunRequest = requestId,
                RunRequests = [.. _state.RunRequests ?? [], requestId], StartedUtc = _state.StartedUtc ?? _now(), Error = null });
            return State;
        }
    }
    internal JobDeckState CompleteReservedStart(string requestId, long revision, bool continuous, string? cardId = null, string? targetId = null)
    {
        lock (_gate)
        {
            if (_state.PendingRunRequest != requestId.ToLowerInvariant() || _state.Revision != revision || _storageFailed || _closed)
                throw new InvalidOperationException("This start request was cancelled or its deck changed.");
            Save(_state with { Status = "Running", PendingRunRequest = null }); _continuous = continuous;
            Advance(cardId, targetId); return State;
        }
    }
    private void Advance(string? cardId = null, string? targetId = null, Func<bool>? stillCurrent = null)
    {
        if (_reading != null || _active != null || _storageFailed || _closed) return;
        var deadline = _state.DeadlineUtc;
        if ((deadline is { } end && _now() >= end) ||
            (_state.Deck.AttemptLimit > 0 && _state.Progress.Values.Sum(p => p.Attempts) >= _state.Deck.AttemptLimit))
        { _continuous = false; Save(_state with { Status = "BudgetReached" }); return; }
        var facts = _observe();
        var next = Evaluate(facts, stillCurrent == null, cardId).FirstOrDefault(e => e.Ready &&
            (targetId == null || facts?.TargetId == targetId));
        if (_reading != null) return;
        if (next is null)
        {
            var remaining = _state.Deck.Cards.Where(c => c.InDeck).Any(c =>
                _registry[c.RoutineId].Info.Available && _state.Progress.GetValueOrDefault(c.Id, new()).Completed < c.Runs &&
                _state.Progress.GetValueOrDefault(c.Id, new()).Attempts < c.AttemptLimit);
            if (!remaining) _continuous = false;
            var unfinished = _state.Deck.Cards.Where(c => c.InDeck).Any(c => _state.Progress.GetValueOrDefault(c.Id, new()).Completed < c.Runs);
            var status = remaining && _continuous ? "Waiting" : remaining ? "Deferred" : unfinished ? "NoPlayableCards" : "Finished";
            if (_state.Status != status) Save(_state with { Status = status });
            return;
        }
        var card = _state.Deck.Cards.Single(c => c.Id == next.CardId);
        var routine = _registry[card.RoutineId];
        facts = AdmissionFacts(routine, card, facts);
        if (stillCurrent == null && _factRefresh?.Supports(_state.Deck.GameId) == true && facts != null)
            stillCurrent = _factRefresh.Plan(card, _state.Deck.GameId, facts.TargetId, routine.Facts).Current;
        var progress = _state.Progress.GetValueOrDefault(card.Id, new());
        try
        {
            // Reserve the attempt durably before preparing/admitting any work.
            if (!_state.Progress.ContainsKey(card.Id) && _state.Progress.Count >= 128)
                throw new InvalidOperationException("This run reached its card history limit. Start an explicit new run before adding more cards.");
            _state.Progress[card.Id] = progress with { Attempts = progress.Attempts + 1, LastAttemptUtc = _now(), Status = "Preparing" };
            Save(_state with { ActiveCard = card.Id });
            var prepared = routine.Prepare(JobDeckRules.Copy(card), facts);
            if (prepared.Request.WritesGame != routine.WritesGame(card)) throw new InvalidDataException("Adapter capability mismatch.");
            Save(_state with { ActiveOperation = prepared.Request.Id });
            var request = prepared.Request;
            if (deadline is { } limit && request.TimeoutSeconds > 0)
            {
                var secondsLeft = Math.Max(1, (int)Math.Ceiling((limit - _now()).TotalSeconds));
                request = request with { TimeoutSeconds = Math.Min(request.TimeoutSeconds, secondsLeft) };
            }
            var admittedRevision = _state.Revision;
            var runRequestId = _state.LastRunRequest;
            var admittedAt = _state.Progress[card.Id].LastAttemptUtc;
            var writeFloor = routine.WritesGame(card) ? _writeReleasedUtc : null;
            _active = _scheduler.Submit(request, async (context, token) =>
            {
                token.ThrowIfCancellationRequested();
                var admission = Path.Combine(context.Directory, "job-card.json");
                GameExperiments.WriteAtomic(admission, new { schemaVersion = 1, card, runRequestId, deckRevision = admittedRevision,
                    gameId = _state.Deck.GameId, sourceFacts = facts, operationId = context.Request.Id,
                    qualification = routine.Info.Qualification, requestedAtUtc = admittedAt });
                if (deadline is { } queuedLimit && _now() >= queuedLimit)
                    return new(OperationState.TimedOut, "The deck's absolute deadline elapsed while queued.", [admission]);
                var latest = AdmissionFacts(routine, card, _observe());
                var blocked = JobDeckRules.FactBlock(card, _state.Deck.GameId, latest, _now(), routine.WritesGame(card), routine.Facts,
                    writeFloor) ?? routine.Eligibility?.Invoke(card, latest);
                if (stillCurrent?.Invoke() == false || blocked != null || targetId != null && latest?.TargetId != targetId || routine.WritesGame(card) && (latest?.TargetId != facts?.TargetId ||
                    (latest?.WizardSubject is not null || facts?.WizardSubject is not null) &&
                    !W101WizardFacts.SameSubject(latest?.WizardSubject, facts?.WizardSubject)))
                    return new(OperationState.Failed, blocked ?? "Selected target changed while queued.", [admission]);
                var outcome = await prepared.Execute(context, token).ConfigureAwait(false);
                return outcome with { Artifacts = new[] { admission }.Concat(outcome.Artifacts).ToArray() };
            });
            var ticket = _active;
            _completion = Task.Run(() => FinishAsync(card, ticket));
            _state.Progress[card.Id] = _state.Progress[card.Id] with { Status = "Running", OperationId = prepared.Request.Id };
            Save(_state with { Status = "Running" });
        }
        catch (Exception ex)
        {
            _active?.Cancel(); _continuous = false;
            if (_state.Progress.ContainsKey(card.Id)) _state.Progress[card.Id] = _state.Progress[card.Id] with { Status = "Failed", Reason = ex.Message };
            if (!_storageFailed) Save(_state with { Status = "Paused", ActiveCard = _active is null ? null : card.Id, ActiveOperation = _active?.Request.Id, Error = ex.Message });
        }
    }
    private async Task FinishAsync(JobCardSpec card, OperationTicket ticket)
    {
        OperationReceipt receipt;
        try { receipt = await ticket.Completion.ConfigureAwait(false); }
        catch (Exception ex)
        {
            lock (_gate)
            {
                _active = null; _continuous = false; _storageFailed = true;
                if (ticket.Request.WritesGame) _writeReleasedUtc = _now();
                var message = "Operation receipt could not be confirmed. Inspect saved evidence before recovery: " + ex.Message;
                _state.Progress[card.Id] = _state.Progress[card.Id] with { Status = "Unknown", Reason = message };
                _state = _state with { Status = "OutcomeUnknown", ActiveCard = null, ActiveOperation = null, Error = message };
                try { Save(_state); } catch (IOException) { } catch (UnauthorizedAccessException) { }
            }
            return;
        }
        lock (_gate)
        {
            if (ticket.Request.WritesGame) _writeReleasedUtc = _now();
            var progress = _state.Progress[card.Id];
            bool resolved = receipt.State == OperationState.Completed;
            bool recycleToDeck = resolved && (card.RecycleOnResolve || card.AutoPlay) && progress.Attempts < card.AttemptLimit;
            _state.Progress[card.Id] = progress with
            {
                Status = recycleToDeck ? "Recycled" : receipt.State.ToString(),
                Reason = receipt.Message,
                TotalResolved = progress.ResolutionCount + (resolved ? 1 : 0),
                Completed = recycleToDeck ? 0 : progress.Completed + (resolved ? 1 : 0)
            };
            _active = null;
            if (!resolved) _continuous = false;
            var status = _storageFailed ? _state.Status : _continuous ? "Running" :
                receipt.State == OperationState.Completed && _state.Status is not ("Stopping" or "Pausing") ? "Stopped" : "Paused";
            _state = _state with { ActiveCard = null, ActiveOperation = null, Status = status };
            try { Save(_state); }
            catch (IOException) { /* Storage failure is retained in memory and blocks all subsequent dispatch. */ }
            catch (UnauthorizedAccessException) { }
        }
    }
    private void BeginRefresh(string cardId, string targetId, ProjectMaelstrom.Data.CardFactRefresh.RefreshPlan plan)
    {
        var reading = new CancellationTokenSource();
        Save(_state with { Status = "Observing" });
        _reading = reading;
        _completion = Task.Run(async () =>
        {
            using (reading)
            {
                bool fresh = false;
                string? error = null;
                try { fresh = await plan.ReadAsync(reading.Token).ConfigureAwait(false); }
                catch (OperationCanceledException) when (reading.IsCancellationRequested) { }
                catch (Exception ex) { error = ex.Message; }
                Task? dispatched = null;
                lock (_gate)
                {
                    if (_reading != reading || _closed) return;
                    _reading = null;
                    if (fresh && plan.Current())
                    {
                        Advance(cardId, targetId, plan.Current);
                        if (_active != null) dispatched = _completion;
                    }
                    else Save(_state with { Status = _continuous ? "Waiting" : "Deferred", Error = error });
                }
                if (dispatched != null) await dispatched.ConfigureAwait(false);
            }
        });
    }

    private void CancelRefresh()
    {
        var reading = _reading;
        _reading = null;
        if (reading != null) _ = reading.CancelAsync();
    }

    internal void ReleaseObservationRequest(string requestId)
    {
        lock (_gate)
            if (_state.PendingRunRequest == requestId)
                Save(_state with { Status = "Deferred", PendingRunRequest = null });
    }

    internal JobDeckState Pause()
    {
        lock (_gate)
        {
            if (_state.Status == "Stopping" || _storageFailed) return State;
            CancelRefresh();
            _continuous = false;
            Save(_state with { Status = _active is null ? "Paused" : "Pausing", PendingRunRequest = null });
            return State;
        }
    }
    internal JobDeckState Stop()
    {
        lock (_gate)
        {
            CancelRefresh(); _continuous = false; _active?.Cancel();
            Save(_state with { Status = _storageFailed ? _state.Status : _active is null ? "Paused" : "Stopping", PendingRunRequest = null });
            return State;
        }
    }
    private void Save(JobDeckState state)
    {
        try
        {
            // Full messages remain in scheduler receipts; the deck is a bounded index.
            static string? Brief(string? text) => text?.Length > 700 ? text[..700] : text;
            state = state with { RecoveryRequired = _storageFailed || state.RecoveryRequired, Error = Brief(state.Error), Progress = state.Progress.ToDictionary(p => p.Key, p => p.Value with { Reason = Brief(p.Value.Reason) }) };
            if (JsonSerializer.SerializeToUtf8Bytes(state, JobDeckRules.Json).Length > 196608)
                throw new InvalidDataException("Deck state exceeds its persistence budget. Preserve reports and start a new deck session after review.");
            GameExperiments.WriteAtomic(_path, state); _state = state;
        }
        catch
        {
            _storageFailed = true; CancelRefresh(); _continuous = false; _active?.Cancel();
            _state = _state with { RecoveryRequired = true, Status = "StorageError", Error = "Deck state could not be saved. Dispatch is blocked; preserve operation receipts and repair storage before reopening." };
            throw;
        }
    }
    private async Task PumpAsync()
    {
        try
        {
            using var timer = new PeriodicTimer(TimeSpan.FromSeconds(1));
            while (await timer.WaitForNextTickAsync(_lifetime.Token).ConfigureAwait(false))
                lock (_gate)
                {
                    // A trusted deadline-free Full Game may finish its current visit.
                    // The deck deadline still blocks admission of another card.
                    if (_active is { Request.TimeoutSeconds: > 0 } active && _state.DeadlineUtc is { } deadline && _now() >= deadline)
                    { _continuous = false; active.Cancel(); }
                    if (_reading != null && _state.DeadlineUtc is { } limit && _now() >= limit)
                    {
                        CancelRefresh();
                        _continuous = false;
                        Save(_state with { Status = "BudgetReached" });
                    }
                    AdvanceContinuous();
                }
        }
        catch (OperationCanceledException) { }
    }
    private void AdvanceContinuous()
    {
        if (!_continuous) return;
        try { Advance(); }
        catch (Exception ex) { _continuous = false; _state = _state with { Status = "Paused", Error = ex.Message }; }
    }
    public async ValueTask DisposeAsync()
    {
        lock (_gate) { _closed = true; CancelRefresh(); _continuous = false; _active?.Cancel(); _lifetime.Cancel(); }
        try { await _loop.ConfigureAwait(false); await _completion.ConfigureAwait(false); }
        finally { _lease.Dispose(); _lifetime.Dispose(); }
    }
}



