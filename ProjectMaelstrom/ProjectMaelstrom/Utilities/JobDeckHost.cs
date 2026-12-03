using System.IO.Pipes;
using System.Text.Json;
using Maelstrom.DeckApi;

namespace ProjectMaelstrom.Utilities;

internal sealed record JobDeckRequest(string Command, JsonElement Arguments, string? RequestId = null);
internal sealed record JobDeckReply(bool Ok, object? Result = null, string? Error = null, int SchemaVersion = 1);
internal sealed record JobRoutineValidation(bool Valid, bool Confirmed, string[] Errors,
    string? RoutineId = null, int? NodeCount = null, string Authority = "native-routine-graphs-v1", bool LiveQualified = false);

/// <summary>Current-user-only API beside the existing application scheduler.
/// No fabricated telemetry, caller-supplied live facts, generic input or shell execution.</summary>
internal sealed class JobDeckHost : IAsyncDisposable
{
    private readonly string _dataRoot;
    internal string DataRoot => _dataRoot;
    private readonly OperationScheduler _scheduler;
    private readonly Func<(GameWindow? Window, bool Ready)> _deckbookWindow;
    private readonly Func<IReadOnlyList<GameWindow>> _listWindows;
    private readonly Func<GameWindow, WizwalkerTarget> _resolveTarget;
    private readonly Func<WizwalkerTarget, W101WholeGameBindings>? _buildWholeGameBindings;
    private readonly object _gate = new();
    private readonly CancellationTokenSource _stop = new();
    private CancellationTokenSource? _scheduleStop;
    private Task _schedule = Task.CompletedTask;
    private string? _scheduleError;
    private readonly Task _server;
    private readonly Task _refreshLoop;
    private readonly DeckObservationRefresh _refresh = new();
    private readonly MaelstromHostLifecycle _lifecycle;
    private readonly DesktopInputRuntime? _liveInputRuntime;
    private GameAdapterManifest? _activeManifest;
    private JobFacts? _facts;
    private JobFacts? _dataServiceFacts;
    private MaelstromRustBridge? _dataServiceBridge;
    private MaelstromUnifiedHost.MaelstromDataSubscriber? _dataSubscriber;
    private W101UiTreeResult? _questReading;
    private CardTreeSnapshot? _cachedTree;
    private JsonElement? _cachedNodes;
    private WizwalkerSession? _session;
    private WizwalkerLaunch? _launch;
    private bool _questEnabled;
    private bool _travelEnabled;
    private bool _danceEnabled;
    private bool _combatEnabled;
    private bool _watchCombat;
    private DateTime _nextCombatRead;
    private object? _lastAdvisory;
    private bool _fairgroundsEnabled;
    private bool _resourcesEnabled;
    private bool _idleCheckEnabled;
    private OperationTicket? _observer;
    private Task _observation = Task.CompletedTask;
    private (string RequestId, bool Continuous, long Revision)? _pendingStart;
    private bool _draining;
    private long _observationGeneration;
    private DateTime? _learningUntil;
    private string? _learningRun;
    private bool Learning => _learningUntil > DateTime.UtcNow;
    internal JobDeckService Deck { get; }
    private readonly bool _offlinePack;
    private readonly GameAdapterRegistry _adapters = new();
    internal GameAdapterRegistry Adapters => _adapters;
    internal ProjectMaelstrom.Routing.MaelstromCapabilityRegistry AdapterCapabilities => _capabilityRouter.Registry;
    internal JobDeckHost(string dataRoot, OperationScheduler scheduler, Func<(GameWindow? Window, bool Ready)>? deckbookWindow = null,
        DesktopInputRuntime? liveInputRuntime = null,
        Func<ProjectMaelstrom.Data.MaelstromDataHub, ProjectMaelstrom.Data.CardFactRefresh>? adapterRefresh = null,
        FileWorkspaceAdapter? fileAdapter = null,
        string? gamesDirectory = null,
        Func<IReadOnlyList<GameWindow>>? listWindows = null,
        Func<GameWindow, WizwalkerTarget>? resolveTarget = null,
        Func<WizwalkerTarget, W101WholeGameBindings>? buildWholeGameBindings = null)
    {
        _dataRoot = Path.GetFullPath(dataRoot); _scheduler = scheduler;
        _deckbookWindow = deckbookWindow ?? CurrentDeckbookWindow;
        _listWindows = listWindows ?? GameWindows.List;
        _resolveTarget = resolveTarget ?? WizwalkerTarget.FromWindow;
        _buildWholeGameBindings = buildWholeGameBindings;
        _liveInputRuntime = liveInputRuntime;
        try
        {
            if (fileAdapter is null) _dataServiceBridge = new MaelstromRustBridge();
            if (_dataServiceBridge?.IsCreated == true)
            {
                _dataSubscriber = new MaelstromUnifiedHost.MaelstromDataSubscriber(
                    _dataServiceBridge, "wizard101", "w101-client", () => DateTime.UtcNow);
                _dataSubscriber.Subscribe(f =>
                {
                    Volatile.Write(ref _dataServiceFacts, f with { Source = "offline-rust-runtime" });
                    if (_session != null) Deck?.RefreshEligibility();
                });
                _dataServiceBridge.TickAndIsClean(DateTimeOffset.UtcNow.ToUnixTimeMilliseconds());
                _dataSubscriber.PollAndNotify();
            }
        }
        catch (DllNotFoundException) { }
        catch (EntryPointNotFoundException) { }
        _offlinePack = fileAdapter != null;
        if (!_offlinePack) _adapters.Discover(gamesDirectory);
        _dataHub = new ProjectMaelstrom.Data.MaelstromDataHub(bridge: _dataServiceBridge, subscriber: _dataSubscriber, seedDefaultW101Packs: !_offlinePack);
        _capabilityRouter = new ProjectMaelstrom.Routing.MaelstromCapabilityRouter(_dataHub);
        var routines = W101WholeGameHostAdapter.CreateExtendedRoutines(
            resolveBindings: BuildConnectedWholeGameBindings,
            actionsEnabled: () => _session is not null && _launch is not null && _questEnabled,
            quest: PrepareQuest, travel: PrepareTravel,
            dance: PrepareDance, danceBlock: (card, _) => W101PetDanceCard.Block(card, _danceEnabled && _session != null && _launch != null),
            battle: PrepareBattle, battleBlock: (card, facts) => BattleBlock(card, facts),
            fairgrounds: PrepareFairgrounds, fairgroundsBlock: (card, facts) => FairgroundsBlock(card, facts),
            potions: PreparePotions, potionsBlock: (card, facts) => PotionsBlock(card, facts),
            // Farming has no adapter: no telemetry producer exists yet to verify a farming
            // routine's result (JobFactCatalog has no zone/kill/loot fact), so it stays
            // "Preparation only" rather than report fabricated success.
            inventory: PrepareInventory, inventoryBlock: (card, facts) => InventoryBlock(card, facts),
            inspectCurrentWizard: () => _session?.Target, inspectionEvidence: () => Volatile.Read(ref _questReading),
            autopilotBlock: (_, _) => WholeGameBlock("Whole-game autopilot", _questEnabled),
            dailyCircuitBlock: (_, _) => WholeGameBlock("Daily circuit", _questEnabled),
            fishingBlock: (_, _) => WholeGameBlock("Acoustic fishing", _questEnabled),
            silverChestBlock: (_, _) => WholeGameBlock("Silver chest solver", _questEnabled),
            petGameBlock: (_, _) => WholeGameBlock("Pet game", _danceEnabled),
            unifiedFairgroundsBlock: (_, _) => WholeGameBlock("Unified fairgrounds", _fairgroundsEnabled),
            includePetGames: false);
        var w101Lifecycle = new W101LifecycleAdapter(
            planningHandProbe: _ => Volatile.Read(ref _questReading)?.CombatContext?.PlanningVisible == true);
        _lifecycle = new MaelstromHostLifecycle([w101Lifecycle]);
        _lifecycle.SubscribeCard(W101LifecycleAdapter.CombatCoachSubscription);
        var refresh = adapterRefresh?.Invoke(_dataHub) ?? _capabilityRouter.Registry.CreateCardRefresh(_dataHub, () => DateTime.UtcNow);
        var initial = fileAdapter == null ? JobDeckRoutines.Initial(routines) :
            fileAdapter.Start(_dataHub, AdapterCapabilities, out routines);
        Deck = new(_dataRoot, scheduler, routines, initial,
            () => _dataHub.Borrow().LatestFacts is { } observed && refresh.Supports(observed.GameId)
                ? observed
                : Volatile.Read(ref _facts) ?? (_session != null ? Volatile.Read(ref _dataServiceFacts) : null),
            factRefresh: refresh);
        // Construct synchronously so a duplicate host fails visibly before being advertised.
        var pipe = NewPipe(); _server = ServeAsync(pipe);
        _refreshLoop = RefreshAsync();
    }
    private async Task RefreshAsync()
    {
        try
        {
            using var timer = new PeriodicTimer(TimeSpan.FromSeconds(1));
            while (await timer.WaitForNextTickAsync(_stop.Token).ConfigureAwait(false))
            {
                lock (_gate)
                {
                    _lifecycle.Tick();
                    var state = Deck.State;
                    if (_watchCombat && _session != null && _launch != null && _observer == null &&
                        state.ActiveOperation == null && _scheduler.Pending == 0 && !_draining &&
                        !state.RecoveryRequired && DateTime.UtcNow >= _nextCombatRead)
                    {
                        _nextCombatRead = DateTime.UtcNow.AddSeconds(6);
                        try { Observe(); }
                        catch (Exception ex) when (ex is InvalidOperationException or IOException or InvalidDataException)
                        { _lastAdvisory = new { state = "waiting-for-reader", reason = ex.Message }; }
                        continue;
                    }
                    var plan = CardScanDemand.Build(state, Learning, Deck.Facts, resourcesEnabled: _resourcesEnabled, poseEnabled: _travelEnabled, combatEnabled: _combatEnabled);
                    var interested = plan.Ui;
                    var refreshDeadline = Learning ? _learningUntil :
                        state.StartedUtc.HasValue ? state.DeadlineUtc ?? DateTime.MaxValue : (DateTime?)null;
                    if (!_refresh.Admit(Learning ? _learningRun : state.LastRunRequest, DateTime.UtcNow,
                        refreshDeadline, Deck.Facts?.ObservedUtc,
                        Learning || state.Status == "Waiting", interested && _session != null && _launch != null,
                        _observer != null || state.ActiveOperation != null || _scheduler.Pending > 0,
                        _draining || _stop.IsCancellationRequested || state.RecoveryRequired)) continue;
                    try { Observe(plan.Quest, plan.Resources, plan); }
                    catch (Exception error) when (error is InvalidOperationException or IOException or InvalidDataException)
                    { Volatile.Write(ref _facts, null); }
                }
            }
        }
        catch (OperationCanceledException) when (_stop.IsCancellationRequested) { }
    }
    private NamedPipeServerStream NewPipe() => new(JobDeckWire.PipeName(_dataRoot), PipeDirection.InOut, 1,
        PipeTransmissionMode.Byte, PipeOptions.Asynchronous | PipeOptions.CurrentUserOnly);
    internal JobDeckReply Handle(JobDeckRequest request)
    {
        try
        {
            if (request.Command == "actuate")
                return new(true, Actuate(request.Arguments));
            if (request.Command == "account-schedule")
                return new(true, RunAccountSchedule(request.Arguments));

            lock (_gate)
            {
                if ((_stop.IsCancellationRequested || _draining) && request.Command is not ("state" or "catalog" or "snapshot" or "preview" or "validate-routine" or "capabilities" or "deckbook" or "combat-readiness" or "data-service" or "adapter-list" or "adapter-inspect" or "system-introspect" or "account-schedule-status"))
                    throw new InvalidOperationException("The deck owner is draining work. New actions are blocked.");
                var args = request.Arguments;
                if (_watchCombat && request.Command is not ("connect" or "disconnect" or "pause" or "stop" or "state" or "snapshot" or "data-service" or "coach-status" or "windows" or "catalog" or "combat-readiness" or "observe" or "history" or "capabilities" or "adapter-list" or "adapter-inspect" or "system-introspect" or "account-schedule-status"))
                    throw new InvalidOperationException("The combat watch connection is read-only.");
                if (_offlinePack && request.Command is not ("catalog" or "state" or "step" or "step-card" or "start" or "stop" or "pause" or "preview" or "history" or "deal" or "replace"))
                    throw new InvalidOperationException("This host serves an offline file workspace.");
                object? result = request.Command switch
                {
                    "catalog" => Deck.Catalog,
                    "combat-readiness" => CombatReadiness(),
                    "coach-status" => new { watching = _watchCombat, castingEnabled = _combatEnabled, lastObservation = _lastAdvisory },
                    "data-service" => QueryDataService(),
                    "tree-snapshot" => ReadSharedTreeSnapshot(),
                    "facts" => new { schemaVersion = 1, facts = W101BackgroundFacts.Snapshot(), note = "Read-only candidate facts from the owned reader. Unknown means absent or expired; no fact here authorizes an action." },
                    "capabilities" => new { schemaVersion = 1, facts = JobFactCatalog.All, routineFacts = Deck.FactDefinitions.ToDictionary(p => p.Key, p => p.Value.Where(f => !JobFactCatalog.All.Any(shared => shared.Id == f.Id)).ToArray()), aliases = JobAliasRegister.Snapshot(null, DateTime.UtcNow), routines = Deck.Catalog, liveQualified = false, note = "Catalog availability is not session readiness or permission." },
                    "validate-routine" => ValidateRoutine(args),
                    "scan-profile" => ConfigureScan(args),
                    "state" => new { state = Deck.State, eligibility = Deck.Preview(), observerOperation = _observer?.Request.Id, pendingStart = _pendingStart?.RequestId },
                    "deckbook" => ReadDeckbook(),
                    "deckbook-command" => RunDeckbookCommand(request),
                    "idle-check" => IdleCheck(args),
                    "request-focus" => RequestAttachedForeground(args),
                    "potions-observation" => ReadPotionsObservation(),
                    "snapshot" => new { scan = CardScanDemand.Build(Deck.State, Learning, Deck.Facts, resourcesEnabled: _resourcesEnabled, poseEnabled: _travelEnabled, combatEnabled: _combatEnabled), resourcesEnabled = _resourcesEnabled, resourceCandidates = Volatile.Read(ref _questReading)?.ResourceCandidate, learningUntil = _learningUntil, connected = _session != null, facts = Deck.Facts, aliases = JobAliasRegister.Snapshot(Deck.Facts, DateTime.UtcNow), questIntent = CurrentIntent(), freshnessSeconds = 2, refresh = new { attempts = _refresh.Attempts, reason = _refresh.Reason, maximumAttempts = 30, cooldownSeconds = 5 },
                        unavailable = JobFactCatalog.All.Where(f => Deck.Facts?.Values.ContainsKey(f.Id) != true).Select(f => f.Id).ToArray(),
                        note = "Absent readings are unknown. No vitals are inferred from defaults." },
                    "replace" => Deck.Replace(args.GetProperty("deck").Deserialize<JobDeckDocument>(JobDeckRules.Json)!, args.GetProperty("revision").GetInt64()),
                    "deal" => Deal(args),
                    "admit-prototype" => AdmitPrototype(args),
                    "preview" => new { simulation = true, eligibility = Deck.Preview(args.TryGetProperty("facts", out var supplied) && supplied.ValueKind != JsonValueKind.Null
                        ? supplied.Deserialize<JobFacts>(JobDeckRules.Json) : null), note = "Preview does not dispatch or update live observations." },
                    "step-card" when _offlinePack => StepCard(request.RequestId, args),
                    "step" => Start(request.RequestId ?? "", false),
                    "start" => Start(request.RequestId ?? "", true),
                    "pause" or "stop" => Stop(),
                    "reset" => Deck.Reset(args.GetProperty("revision").GetInt64()),
                    "windows" => GameWindows.DescribeAll(_listWindows, WinAPI.GetForegroundWindow),
                    "connect" => Connect(args),
                    "disconnect" => Disconnect(),
                    "observe" => Observe(),
                    "actuate" => Actuate(args),
                    "borrow" => _dataHub.Borrow(),
                    "capability-catalog" => _capabilityRouter.Registry.List(),
                    "route-capability" => RouteCapabilityFromDeck(args),
                    "poll-stream" => PollSubscribedObservations(),
                    "lifecycle" => _lifecycle.Tick(),
                    "lifecycle-pick" => new
                    {
                        selected = _lifecycle.SelectPickerTarget(
                            args.GetProperty("handle").GetInt64(),
                            args.GetProperty("processId").GetInt32()),
                        snapshot = _lifecycle.Tick(),
                    },
                    "record-session" => ConfigureSessionRecorder(args),
                    "record-decision" => RecordDecisionFromDeck(args),
                    "import-manifest" => ImportManifestFromDeck(args),
                    "qualification-preflight" => RunQualificationPreflight(args),
                    "account-schedule-status" => W101WholeGameHostAdapter.ReadAccountScheduleStatus(
                        _dataRoot,
                        args.ValueKind == JsonValueKind.Object ? args.GetRawText() : null,
                        running: !_schedule.IsCompleted,
                        lastError: _scheduleError),
                    "adapter-list" => _adapters.ListSummaries(),
                    "adapter-inspect" => _adapters.Inspect(
                        args.ValueKind == JsonValueKind.Object && args.TryGetProperty("gameId", out var gid) && gid.ValueKind == JsonValueKind.String
                            ? gid.GetString()
                            : null),
                    "adapter-select" => SelectAdapterForHost(
                        args.GetProperty("gameId").GetString() ?? throw new ArgumentException("gameId is required.")),
                    "adapter-pin-roi" => _adapters.PinRoi(
                        OptionalString(args, "gameId"),
                        args.GetProperty("roiKey").GetString() ?? throw new ArgumentException("roiKey is required."),
                        new System.Drawing.RectangleF(
                            args.GetProperty("x").GetSingle(),
                            args.GetProperty("y").GetSingle(),
                            args.GetProperty("width").GetSingle(),
                            args.GetProperty("height").GetSingle())),
                    "adapter-pin-sensor" => _adapters.PinSensor(
                        OptionalString(args, "gameId"),
                        args.GetProperty("factId").GetString() ?? throw new ArgumentException("factId is required."),
                        args.GetProperty("kind").GetString() ?? throw new ArgumentException("kind is required."),
                        args.GetProperty("roiKey").GetString() ?? throw new ArgumentException("roiKey is required."),
                        OptionalString(args, "orientation") ?? "horizontal",
                        args.TryGetProperty("minConfidence", out var mcEl) && mcEl.ValueKind == JsonValueKind.Number ? mcEl.GetDouble() : null),
                    "adapter-pin-action" => _adapters.PinAction(
                        OptionalString(args, "gameId"),
                        args.GetProperty("action").GetString() ?? throw new ArgumentException("action is required."),
                        args.GetProperty("inputKind").GetString() ?? throw new ArgumentException("inputKind is required."),
                        args.GetProperty("inputToken").GetString() ?? throw new ArgumentException("inputToken is required."),
                        OptionalString(args, "provenance") ?? "EmpiricalLiveObservation",
                        args.TryGetProperty("verified", out var vEl) && vEl.ValueKind == JsonValueKind.True,
                        args.TryGetProperty("dependentCards", out var dcEl) && dcEl.ValueKind == JsonValueKind.Array
                            ? dcEl.EnumerateArray().Select(e => e.GetString()).Where(s => !string.IsNullOrWhiteSpace(s)).Cast<string>().ToArray()
                            : null),
                    "adapter-promote-action" => _adapters.PromoteAction(
                        OptionalString(args, "gameId"),
                        args.GetProperty("action").GetString() ?? throw new ArgumentException("action is required.")),
                    "adapter-test-sensor" => _adapters.TestSensorFromImage(
                        OptionalString(args, "gameId"),
                        args.GetProperty("imagePath").GetString() ?? throw new ArgumentException("imagePath is required."),
                        _dataHub),
                    "system-introspect" => IntrospectSystem(),
                    _ => throw new ArgumentException("Unknown deck command.")
                };
                return new(true, result);
            }
        }
        catch (Exception ex) when (ex is not OutOfMemoryException) { return new(false, Error: ex.Message); }
    }

    private (GameWindow?, bool) CurrentDeckbookWindow()
    {
        var window = _session?.Target.Window;
        return (window, window is not null && GameWindows.IsCurrent(window) && W101ControlScope.TargetHasFocus(window));
    }

    private W101DeckbookState ReadDeckbook()
    {
        var (window, ready) = _deckbookWindow();
        var state = Deck.State;
        // Advisory UI state only. Opening the editor reserves no input or host permission.
        var authoringReady = window is not null && ready && _pendingStart is null && _observer is null &&
            _scheduler.Pending == 0 && !Deck.IsBusy && state.PendingRunRequest is null && state.ActiveOperation is null &&
            state.Status is "Stopped" or "Paused" or "Finished" or "Deferred" or "NoPlayableCards" or "BudgetReached";
        var factsByRoutine = Deck.Routines.Where(pair => pair.Value.Facts is { Count: > 0 })
            .ToDictionary(pair => pair.Key, pair => pair.Value.Facts!.ToArray(), StringComparer.Ordinal);
        return new(window is not null ? W101DeckbookTarget.From(window) : null,
            state, Deck.Preview(), Deck.Catalog, Deck.Facts, authoringReady, factsByRoutine);
    }

    private object RunDeckbookCommand(JobDeckRequest request)
    {
        var args = request.Arguments;
        var (window, ready) = _deckbookWindow();
        var expected = args.GetProperty("target").Deserialize<W101DeckbookTarget>(JobDeckRules.Json);
        if (!ready || window is null || expected?.Matches(window) != true)
            throw new InvalidOperationException("The Deckbook's selected Wizard101 window must still be in focus.");

        return args.GetProperty("action").GetString() switch
        {
            "play" => Start(request.RequestId ?? "", true, args.GetProperty("revision").GetInt64()),
            "pause" => Pause(),
            "stop" => Stop(),
            "deal" => Deal(args),
            _ => throw new ArgumentException("Unknown Deckbook control.")
        };
    }
    private object IdleCheck(JsonElement args)
    {
        if (!_idleCheckEnabled || _session is not { } session || _launch is not { } launch)
            throw new InvalidOperationException("Connect Wizard101 with the bounded Idle-check opt-in.");
        var target = args.GetProperty("target").Deserialize<W101DeckbookTarget>(JobDeckRules.Json);
        var (window, ready) = CurrentDeckbookWindow();
        if (window is null || target?.Matches(window) != true || !ready)
            throw new InvalidOperationException("The exact connected Wizard101 window must be in front.");
        if (_observer is not null || _scheduler.Pending != 0 || Deck.IsBusy ||
            Deck.State.Status is "Running" or "Waiting" or "Observing" or "Pausing" or "Stopping")
            throw new InvalidOperationException("Wait for the running deck or observer to finish.");
        var mode = args.GetProperty("mode").GetString();
        if (mode is not ("idle" or "round-trip"))
            throw new ArgumentException("Select an Idle-only check or a bounded Idle round-trip.");
        var job = W101IdleCycleOperation.Prepare(session, launch, true, mode: mode, recordSafeHarborObservation: true);
        var ticket = _scheduler.Submit(job.Request, job.Execute);
        _observer = ticket;
        _observation = DrainIdleCheckAsync(ticket);
        return new { operationId = ticket.Request.Id, mode };
    }

    private object RequestAttachedForeground(JsonElement args)
    {
        var target = args.GetProperty("target").Deserialize<W101DeckbookTarget>(JobDeckRules.Json);
        if (_session?.Target.Window is not { } window || target?.Matches(window) != true)
            throw new InvalidOperationException("Choose this deck's connected Wizard101 window first.");
        return new { status = GameWindows.RequestAttachedForeground(window) };
    }

    private async Task DrainIdleCheckAsync(OperationTicket ticket)
    {
        try { await ticket.Completion.ConfigureAwait(false); }
        finally { lock (_gate) if (ReferenceEquals(_observer, ticket)) _observer = null; }
    }

    private object ReadPotionsObservation()
    {
        W101PotionsObservation? reading = null;
        if (_resourcesEnabled && _session is { } session && _questReading is { } observed && session.Target.IsCurrent())
            reading = W101PotionsEvidence.ReadObservation(observed, session.Target, observed.RunId, DateTime.UtcNow.Ticks);
        return new { current = reading is not null, freshVitals = reading is null ? null : new
            { reading.Health, reading.Mana, reading.Flask.Charge, reading.Flask.Capacity, reading.Flask.Usable, reading.StatesObservedUtcTicks },
            activeOverworldQualified = false, reason = "A positive same-build active-overworld observation is required before using a potion." };
    }

    /// <summary>Structural validation only, using the same reader as replay. This
    /// cannot connect a game, select trusted actions, submit work or qualify input.</summary>
    private static JobRoutineValidation ValidateRoutine(JsonElement arguments)
    {
        if (arguments.ValueKind != JsonValueKind.Object || !arguments.TryGetProperty("graph", out var graph) ||
            graph.ValueKind != JsonValueKind.Object)
            return new(false, true, ["Provide a routine graph object."]);
        try
        {
            var routine = RoutineGraphs.Read(graph.GetRawText());
            return new(true, true, [], routine.Id, routine.Nodes.Length);
        }
        catch (Exception error) when (error is InvalidDataException or JsonException or ArgumentException)
        {
            return new(false, true, [error.Message.Length > 700 ? error.Message[..700] : error.Message]);
        }
    }
    private W101QuestIntent CurrentIntent() => W101QuestIntent.Parse(Volatile.Read(ref _questReading)?.StableQuestContext?.ObjectiveText);
    private JobDeckState StepCard(string? requestId, JsonElement args)
    {
        if (!Guid.TryParseExact(requestId, "N", out var id))
            throw new ArgumentException("A 32-digit invocation ID is required.");
        var cardId = args.GetProperty("cardId").GetString();
        if (cardId == null || !Deck.State.Deck.Cards.Any(c => c.Id == cardId && c.InDeck))
            throw new ArgumentException("The requested card is not in this deck.");
        return Deck.Start(id.ToString("N"), false, args.GetProperty("revision").GetInt64(), cardId);
    }

    private object Start(string requestId, bool continuous, long? expectedRevision = null)
    {
        if (!Guid.TryParseExact(requestId, "N", out var id)) throw new ArgumentException("A request ID (32 hex digits) is required.");
        requestId = id.ToString("N");
        var state = Deck.State;
        if ((state.RunRequests ?? []).Contains(requestId, StringComparer.OrdinalIgnoreCase)) return state;
        if (_pendingStart is { } pending && pending.RequestId == requestId) return new { status = "Observing", operationId = _observer?.Request.Id };
        if (_observer != null || state.ActiveOperation != null) throw new InvalidOperationException("An operation is already active.");
        // Only a new start lifts an operator pause or stop; a replayed request ID changes nothing.
        _lifecycle.SetExplicitStop(false);
        _lifecycle.SetExplicitPause(false);
        var factsStale = Deck.Facts is not { } facts || DateTime.UtcNow - facts.ObservedUtc > TimeSpan.FromSeconds(2);
        if (_session != null && state.Deck.Cards.Any(c => c.InDeck &&
            UsesStartObservation(c, _questEnabled, _fairgroundsEnabled, factsStale) &&
            state.Progress.GetValueOrDefault(c.Id, new()).Completed < c.Runs &&
            state.Progress.GetValueOrDefault(c.Id, new()).Attempts < c.AttemptLimit))
        {
            var reserved = Deck.ReserveStart(requestId, expectedRevision);
            if (reserved.PendingRunRequest != requestId) return reserved;
            _pendingStart = (requestId, continuous, reserved.Revision);
            try
            {
                var demand = CardScanDemand.Build(state, Learning, Deck.Facts, resourcesEnabled: _resourcesEnabled,
                    poseEnabled: _travelEnabled, combatEnabled: _combatEnabled);
                return Observe(includeQuest: true, includeResources: true, plan: demand);
            }
            catch { _pendingStart = null; Deck.Stop(); throw; }
        }
        return Deck.Start(requestId, continuous, expectedRevision);
    }

    internal static bool UsesStartObservation(JobCardSpec card, bool questEnabled, bool fairgroundsEnabled, bool factsStale) =>
        card.RoutineId switch
        {
            "w101.questing" => questEnabled && factsStale,
            "w101.minigame.potion-motion" => fairgroundsEnabled && JobDeckRoutines.PotionMotionMode(card) == "full-game",
            _ => fairgroundsEnabled && JobDeckRoutines.FairgroundsGame(card) is not null
        };
    private object Stop()
    {
        _lifecycle.SetExplicitStop(true);
        _scheduleStop?.Cancel();
        _watchCombat = false;
        _learningUntil = null; _learningRun = null;
        _observationGeneration++; _pendingStart = null; _observer?.Cancel();
        return new { state = Deck.Stop(), observerOperation = _observer?.Request.Id, cleanupPending = _observer != null };
    }

    private object Pause()
    {
        _lifecycle.SetExplicitPause(true);
        _scheduleStop?.Cancel();
        _watchCombat = false;
        _learningUntil = null; _learningRun = null;
        // A reserved start must not advance once the operator has paused.
        _observationGeneration++; _pendingStart = null; _observer?.Cancel();
        return new { state = Deck.Pause(), observerOperation = _observer?.Request.Id, cleanupPending = _observer != null };
    }
    private JobDeckState Deal(JsonElement args)
    {
        var state = Deck.State;
        var card = args.GetProperty("card").Deserialize<JobCardSpec>(JobDeckRules.Json) ?? throw new InvalidDataException("Provide a configured card.");
        var cards = state.Deck.Cards.Where(c => c.Id != card.Id).Append(card).ToArray();
        return Deck.Replace(state.Deck with { Cards = cards }, args.GetProperty("revision").GetInt64());
    }
    private object AdmitPrototype(JsonElement args)
    {
        var document = args.GetProperty("prototype").Deserialize<CardPrototypeDocument>(JobDeckRules.Json)
            ?? throw new InvalidDataException("Provide a prototype document.");
        var attemptId = args.GetProperty("attemptId").GetString()
            ?? throw new InvalidDataException("Provide an attempt ID.");
        var routines = Deck.Routines;
        var decision = CardPrototype.AdmitToDeck(_dataRoot, document, attemptId, routines);
        if (!decision.Admitted || decision.Card is null)
            throw new InvalidOperationException("Prototype cannot be admitted: " + decision.Reason);
        var state = Deck.State;
        var cards = state.Deck.Cards.Where(c => c.Id != decision.Card.Id).Append(decision.Card).ToArray();
        var updated = Deck.Replace(state.Deck with { Cards = cards }, args.GetProperty("revision").GetInt64());
        return new { admitted = true, reason = decision.Reason, card = decision.Card, state = updated };
    }
    private object Connect(JsonElement args)
    {
        if (_observer is not null || !_schedule.IsCompleted || Deck.State.ActiveOperation != null || Deck.State.Status is "Running" or "Waiting")
            throw new InvalidOperationException("Stop active work before changing the selected game.");
        bool OptIn(string name) => args.TryGetProperty(name, out var value) && value.GetBoolean();
        var observation = OptIn("enableClientObservation");
        if (observation != OptIn("enableUiTree"))
            throw new InvalidOperationException("The optional reader requires both client-observation and UI-tree opt-ins.");
        var (quest, resources, travel, dance, combat, fairgrounds) = (OptIn("enableQuestActions"), OptIn("enableResourceObservation"),
            OptIn("enableTravelActions"), OptIn("enableDanceActions"), OptIn("enableCombatActions"), OptIn("enableFairgroundsActions"));
        var idleCheck = OptIn("enableIdleCheck");
        var watch = OptIn("enableCombatObservation");
        if (watch && (!observation || quest || travel || dance || combat || fairgrounds || idleCheck))
            throw new InvalidOperationException("The passive coach requires UI observation and a read-only connection.");
        if (!observation && (quest || resources || travel || dance || combat || fairgrounds || idleCheck))
            throw new InvalidOperationException("The selected actions require the optional reader. Clear them for a visual-only connection.");
        var window = _listWindows().SingleOrDefault(w => w.Handle.ToInt64() == args.GetProperty("handle").GetInt64() &&
            w.ProcessId == args.GetProperty("processId").GetInt32() && w.StartedUtcTicks == args.GetProperty("startedUtcTicks").GetInt64())
            ?? throw new InvalidOperationException("The selected window identity changed.");
        var target = _resolveTarget(window);
        WizwalkerLaunch? launch = null;
        if (observation)
        {
            var workspace = Path.GetFullPath(args.GetProperty("workspace").GetString()!);
            launch = WizwalkerLaunch.FromWorkspace(workspace) with { Worker = Path.Combine(workspace, "tools", "w101_ui_tree.py") };
        }
        _observationGeneration++; _pendingStart = null;
        _session = new(target, observation); _launch = launch;
        _watchCombat = watch; _lastAdvisory = null; _nextCombatRead = DateTime.MinValue;
        _idleCheckEnabled = idleCheck;
        (_questEnabled, _resourcesEnabled, _travelEnabled, _danceEnabled, _combatEnabled, _fairgroundsEnabled) = (quest, resources, travel, dance, combat, fairgrounds);
        Volatile.Write(ref _facts, null); Volatile.Write(ref _questReading, null);
        return new { connected = true, target = W101QuestStep.TargetBinding(target), observationStarted = false,
            clientObservationEnabled = observation, questActionsEnabled = _questEnabled, travelActionsEnabled = _travelEnabled,
            resourceObservationEnabled = _resourcesEnabled, danceActionsEnabled = _danceEnabled,
            combatActionsEnabled = _combatEnabled, combatObservationEnabled = _watchCombat, fairgroundsActionsEnabled = _fairgroundsEnabled };
    }
    private object Disconnect()
    {
        if (_observer is not null || !_schedule.IsCompleted || Deck.State.ActiveOperation is not null) throw new InvalidOperationException("Stop and wait for cleanup before disconnecting.");
        _watchCombat = false; _lastAdvisory = null;
        _idleCheckEnabled = false;
        _observationGeneration++; _pendingStart = null;
        Deck.Stop(); _learningUntil = null; _learningRun = null; _session = null; _launch = null; _questEnabled = false; _travelEnabled = false; _resourcesEnabled = false; _danceEnabled = false; _combatEnabled = false; _fairgroundsEnabled = false; Volatile.Write(ref _facts, null); Volatile.Write(ref _questReading, null);
        return new { connected = false, note = "No client hook is retained between operations." };
    }
    private object ConfigureScan(JsonElement args)
    {
        var learning = args.GetProperty("learning").GetBoolean();
        if (learning && _session is null) throw new InvalidOperationException("Connect an opted-in observer first.");
        _learningUntil = learning ? DateTime.UtcNow.AddSeconds(60) : null;
        _learningRun = learning ? Guid.NewGuid().ToString("N") : null;
        return new { learning, until = _learningUntil, maximumSeconds = 60 };
    }
    private object Actuate(JsonElement args)
    {
        var simulation = args.TryGetProperty("simulation", out var simProp) && simProp.GetBoolean();
        var target = args.TryGetProperty("target", out var targetProp) ? targetProp.GetString() : null;

        if (string.IsNullOrWhiteSpace(target))
        {
            if (_session != null)
            {
                target = W101QuestStep.TargetBinding(_session.Target);
            }
            else if (simulation)
            {
                target = "pid-123-start-456";
            }
            else
            {
                throw new InvalidOperationException("Connect W101 or provide an admitted target ID.");
            }
        }

        var hasSteering = args.TryGetProperty("steering", out var steeringProp) && steeringProp.ValueKind == JsonValueKind.Object;
        var hasKinematic = args.TryGetProperty("kinematic", out var kinematicProp) && kinematicProp.ValueKind == JsonValueKind.Object;

        if (!hasSteering && !hasKinematic)
        {
            throw new ArgumentException("Provide either 'steering' or 'kinematic' intent parameters.");
        }

        SteeringCommandSummary? steering = hasSteering
            ? steeringProp.Deserialize<SteeringCommandSummary>(JobDeckRules.Json)
            : null;
        KinematicPlanSummary? kinematic = hasKinematic
            ? kinematicProp.Deserialize<KinematicPlanSummary>(JobDeckRules.Json)
            : null;

        if (simulation)
        {
            var actuator = DesktopInputActuator.CreateSimulation(out var recordedEvents);
            var req = new OperationRequest(Guid.NewGuid().ToString("N"), "simulation.actuate", "v1", 60, true, target, new Dictionary<string, string>());
            var opContext = new OperationContext(req, _dataRoot, null);

            RoutineReceipt receipt;
            if (steering != null)
            {
                receipt = Task.Run(() => actuator.DispatchSteeringAsync(steering, opContext, target, () => true, default)).GetAwaiter().GetResult();
            }
            else
            {
                receipt = Task.Run(() => actuator.DispatchKinematicClickAsync(kinematic!, opContext, target, () => true, default)).GetAwaiter().GetResult();
            }

            return new
            {
                accepted = receipt.Accepted,
                released = receipt.InputReleased,
                proposalId = receipt.ProposalId,
                actionId = receipt.ActionId,
                timeMs = receipt.TimeMs,
                simulation = true,
                dispatchedEvents = recordedEvents.Select(e => new { type = e.Type, target = e.Target, up = e.Up }).ToArray()
            };
        }
        else
        {
            lock (_gate)
            {
                if (_stop.IsCancellationRequested || _draining)
                    throw new InvalidOperationException("The deck owner is draining work. New actions are blocked.");
                if (_watchCombat)
                    throw new InvalidOperationException("The combat watch connection is read-only.");
                if (_lifecycle.ExplicitlyHalted)
                    throw new InvalidOperationException("The deck is explicitly paused or stopped; start it again before live actuation.");
                if (_session == null || (!_travelEnabled && !_questEnabled))
                    throw new InvalidOperationException("Connect W101 and enable travel/quest actions before live actuation.");
            }

            var proposal = new MaelstromActuationProposal(
                SchemaVersion: MaelstromActionContract.SupportedSchemaVersion,
                ProposalId: Guid.NewGuid().ToString("N"),
                ActionId: steering is not null ? "game.actuate.steering" : "game.actuate.click",
                TargetSubjectId: target,
                Confidence: 1.0,
                RequiresOutcomeBinding: true,
                ExpectedScenes: ["NativeIdle", "UiTree"],
                Rationale: "Submitted via JobDeckHost.Actuate through OperationScheduler.");

            // Submit strictly outside lock (_gate) so Stop(), Pause(), ServeAsync(), and DisposeAsync()
            // never block on a queued scheduler operation.
            bool inputReleased = true;
            var receipt = Task.Run(() => SchedulerActuationSeam.SubmitProposalAsync(
                _scheduler,
                proposal,
                target,
                writesGame: true,
                dispatch: async (prop, ctx, ct) =>
                {
                    if (_liveInputRuntime is null)
                    {
                        return new OperationOutcome(
                            OperationState.Failed,
                            "Live input transport is not bound on this host; use a verified routine card or bind DesktopInputRuntime explicitly.",
                            []);
                    }
                    var actuator = new DesktopInputActuator(_liveInputRuntime);
                    RoutineReceipt r = steering != null
                        ? await actuator.DispatchSteeringAsync(steering, ctx, target, () => Volatile.Read(ref _session) != null && !_lifecycle.ExplicitlyHalted && !ct.IsCancellationRequested, ct).ConfigureAwait(false)
                        : await actuator.DispatchKinematicClickAsync(kinematic!, ctx, target, () => Volatile.Read(ref _session) != null && !_lifecycle.ExplicitlyHalted && !ct.IsCancellationRequested, ct).ConfigureAwait(false);
                    inputReleased = r.InputReleased;
                    return new OperationOutcome(
                        r.Accepted ? OperationState.Completed : OperationState.Failed,
                        r.Accepted ? $"Dispatched {prop.ActionId}" : $"Rejected {prop.ActionId}",
                        []);
                },
                timeoutSeconds: 30,
                cancellationToken: _stop.Token)).GetAwaiter().GetResult();

            bool accepted = receipt.State == OperationState.Completed;
            return new
            {
                accepted,
                released = inputReleased,
                proposalId = proposal.ProposalId,
                actionId = proposal.ActionId,
                operationId = receipt.Request.Id,
                state = receipt.State.ToString(),
                message = receipt.Message,
                timeMs = DateTime.UtcNow.Ticks / 10000.0,
                simulation = false
            };
        }
    }

    private object ConfigureSessionRecorder(JsonElement args)
    {
        string? path = args.TryGetProperty("path", out var pEl) && pEl.ValueKind == JsonValueKind.String
            ? pEl.GetString()
            : null;
        if (string.IsNullOrWhiteSpace(path))
        {
            _dataHub.AttachSessionRecorder(null);
            return new { recording = false, path = (string?)null };
        }
        var recorder = new MaelstromSessionRecorder(path);
        _dataHub.AttachSessionRecorder(recorder);
        return new { recording = true, path = recorder.FilePath };
    }

    private object RecordDecisionFromDeck(JsonElement args)
    {
        var dto = args.Deserialize<MaelstromDecisionRecordDto>(JobDeckRules.Json)
            ?? throw new ArgumentException("Valid decision record payload is required.");
        bool recorded = _dataHub.RecordDecision(dto);
        return new { recorded, decisionId = dto.DecisionId };
    }

    private object ImportManifestFromDeck(JsonElement args)
    {
        string json = args.TryGetProperty("json", out var jEl) && jEl.ValueKind == JsonValueKind.String
            ? jEl.GetString()!
            : File.ReadAllText(Path.GetFullPath(args.GetProperty("path").GetString()!));
        _activeManifest = ProjectMaelstrom.Onboarding.OnboardingRegistry.ImportAdapterManifest(json);
        return new
        {
            gameId = _activeManifest.GameId,
            inheritsSkills = _activeManifest.InheritsSkills,
            bindingCount = _activeManifest.Bindings.Count,
            dataKeys = _activeManifest.ProvidesData.Keys.ToArray(),
        };
    }

    private AdapterSummary SelectAdapterForHost(string gameId)
    {
        var summary = _adapters.Select(gameId, _dataHub, _capabilityRouter.Registry);
        Deck.RegisterRoutines(_adapters.BuildRoutinesForActive());
        return summary;
    }

    private static string? OptionalString(JsonElement args, string property) =>
        args.ValueKind == JsonValueKind.Object &&
        args.TryGetProperty(property, out var value) &&
        value.ValueKind == JsonValueKind.String
            ? value.GetString()
            : null;

    private object IntrospectSystem()
    {
        string? workspace = ToolIntegrationService.FindWorkspace(Environment.CurrentDirectory)
            ?? ToolIntegrationService.FindWorkspace(AppContext.BaseDirectory)
            ?? (_adapters.GamesDirectory is { } g ? Path.GetDirectoryName(g) : null);
        string[] tools = Array.Empty<string>();
        if (!string.IsNullOrWhiteSpace(workspace))
        {
            string toolsDir = Path.Combine(workspace, "tools");
            if (Directory.Exists(toolsDir))
            {
                tools = Directory.EnumerateFiles(toolsDir, "*.py", SearchOption.TopDirectoryOnly)
                    .Select(Path.GetFileName)
                    .Where(n => n is not null)
                    .Cast<string>()
                    .Order(StringComparer.OrdinalIgnoreCase)
                    .ToArray();
            }
        }

        return new
        {
            schemaVersion = 1,
            workspaceRoot = workspace,
            dataRoot = _dataRoot,
            gamesDirectory = _adapters.GamesDirectory,
            activeAdapter = _adapters.ActiveGameId,
            adapters = _adapters.ListSummaries(),
            adapterErrors = _adapters.DiscoveryErrors,
            capabilities = _capabilityRouter.Registry.List(),
            factCatalog = JobFactCatalog.All.Select(f => new { id = f.Id, kind = f.Kind, producer = f.Producer }).ToArray(),
            cliModes = new[] { "--deck-host", "--deck-tray", "--replay-routine", "--help" },
            tools,
        };
    }

    private object RunQualificationPreflight(JsonElement args)
    {
        string repoRoot = args.TryGetProperty("repoRoot", out var rEl) && rEl.ValueKind == JsonValueKind.String
            ? Path.GetFullPath(rEl.GetString()!)
            : ToolIntegrationService.FindWorkspace(Environment.CurrentDirectory)
              ?? ToolIntegrationService.FindWorkspace(AppContext.BaseDirectory)
              ?? AppContext.BaseDirectory;
        return W101LiveQualificationHarness.RunPreflight(repoRoot, _session?.Target);
    }

    /// <summary>
    /// Fail-closed readiness gate for whole-game routines registered on <see cref="JobDeckHost"/>.
    /// Requires a connected W101 window session and an explicit domain opt-in flag.
    /// </summary>
    private string? WholeGameBlock(string routineName, bool domainOptIn)
    {
        if (_session is null || _launch is null)
            return $"Connect Wizard101 first before running {routineName}.";
        if (!domainOptIn)
            return $"Explicitly enable {routineName} actions before running.";
        return null;
    }

    private W101WholeGameBindings BuildConnectedWholeGameBindings()
    {
        var session = _session ?? throw new InvalidOperationException("Connect Wizard101 before running whole-game routines.");
        if (_buildWholeGameBindings is not null)
            return _buildWholeGameBindings(session.Target);
        string? repoRoot = ToolIntegrationService.FindWorkspace(Environment.CurrentDirectory)
            ?? ToolIntegrationService.FindWorkspace(AppContext.BaseDirectory);
        return W101WholeGameHostAdapter.BuildLiveBindings(
            session.Target,
            _dataHub,
            _capabilityRouter,
            repoRoot: repoRoot);
    }

    /// <summary>
    /// Starts <see cref="W101AccountScheduleRunner"/> in the background after validating connection,
    /// idle state, and explicit actuation opt-in (E-004). It returns at once so that this
    /// single-request server can still receive stop and pause, which cancel the schedule.
    /// </summary>
    private object RunAccountSchedule(JsonElement args)
    {
        string? payloadJson = args.ValueKind == JsonValueKind.Object ? args.GetRawText() : null;

        lock (_gate)
        {
            if (_stop.IsCancellationRequested || _draining)
                throw new InvalidOperationException("The deck owner is draining work. New actions are blocked.");
            if (_watchCombat)
                throw new InvalidOperationException("The combat watch connection is read-only.");
            if (_offlinePack)
                throw new InvalidOperationException("This host serves an offline file workspace.");
            if (_session is null || _launch is null)
                throw new InvalidOperationException("Connect Wizard101 before running the account schedule.");
            if (IsBusy)
                throw new InvalidOperationException("An operation is already active.");

            var bindings = BuildConnectedWholeGameBindings();
            bool requestedActions = args.ValueKind == JsonValueKind.Object &&
                args.TryGetProperty("enableActions", out var ea) &&
                ea.ValueKind == JsonValueKind.True;
            bool effectiveEnableActions = requestedActions && _questEnabled;
            // A pause or stop cancels a running schedule; it must also keep a new live one out.
            if (effectiveEnableActions && _lifecycle.ExplicitlyHalted)
                throw new InvalidOperationException("An operator pause or stop is in force. Start the deck to lift it before a live account schedule.");

            _scheduleStop?.Dispose();
            _scheduleStop = CancellationTokenSource.CreateLinkedTokenSource(_stop.Token);
            var token = _scheduleStop.Token;
            _scheduleError = null;
            _schedule = Task.Run(async () =>
            {
                try
                {
                    await W101WholeGameHostAdapter.ExecuteWholeGameCommandAsync(
                        "account-schedule",
                        _scheduler,
                        bindings,
                        _dataRoot,
                        enableActions: effectiveEnableActions,
                        payloadJson: payloadJson,
                        token: token).ConfigureAwait(false);
                    if (token.IsCancellationRequested)
                        _scheduleError = "cancelled";
                }
                catch (OperationCanceledException) { _scheduleError = "cancelled"; }
                catch (Exception ex) { _scheduleError = ex.Message; }
            });
            return new { command = "account-schedule", started = true, enableActions = effectiveEnableActions };
        }
    }
    private object ReadSharedTreeSnapshot()
    {
        var facts = Volatile.Read(ref _facts);
        var reference = facts?.TreeSnapshot;
        if (reference != _cachedTree)
        {
            _cachedTree = reference;
            _cachedNodes = reference?.ReadNodes(_dataRoot);
        }
        return new { reference, targetId = facts?.TargetId, observedUtc = facts?.ObservedUtc, nodes = _cachedNodes };
    }

    private object Observe(bool includeQuest = true, bool includeResources = true, CardScanPlan? plan = null)
    {
        if (_session is null || _launch is null) throw new InvalidOperationException("Connect an exact W101 window with observation opt-ins first.");
        if (_observer is not null || Deck.State.ActiveOperation is not null) throw new InvalidOperationException("An operation is already active.");
        Volatile.Write(ref _facts, null); Volatile.Write(ref _questReading, null);
        var ticket = W101UiTreeOperation.Submit(_scheduler, _session, _launch, true, 2, includeQuestContext: includeQuest,
            includeCombatContext: (_combatEnabled && (plan?.Combat ?? true)) || _watchCombat, includePoseContext: _travelEnabled && (plan?.Pose ?? false),
            includeResourceContext: includeResources && (_resourcesEnabled || _watchCombat), capturePlanningFrame: _watchCombat);
        _observer = ticket;
        var state = Deck.State;
        var deadline = _pendingStart != null || state.Status is "Running" or "Waiting" ? state.DeadlineUtc : null;
        _observation = CollectObservationAsync(ticket, deadline, _observationGeneration);
        return new { operationId = ticket.Request.Id, status = "Queued", completed = false };
    }
    private async Task CollectObservationAsync(OperationTicket ticket, DateTime? deadline, long generation)
    {
        var published = false;
        try
        {
            if (deadline is { } end)
            {
                using var timer = new CancellationTokenSource();
                var delay = Task.Delay(TimeSpan.FromMilliseconds(Math.Max(0, (end - DateTime.UtcNow).TotalMilliseconds)), timer.Token);
                if (await Task.WhenAny(ticket.Completion, delay).ConfigureAwait(false) != ticket.Completion) ticket.Cancel();
                timer.Cancel();
            }
            var receipt = await ticket.Completion.ConfigureAwait(false);
            if (receipt.State != OperationState.Completed) return;
            var path = Path.Combine(_dataRoot, "operations", receipt.Request.Id, "ui-result.json");
            var reading = JsonSerializer.Deserialize<W101UiTreeResult>(GameExperiments.BoundedBytes(path, W101UiTreeOperation.MaximumResultBytes), WizwalkerOperation.Json);
            lock (_gate)
            {
                if (reading != null && DeckObservationRefresh.CanPublish(generation, _observationGeneration,
                    DateTime.UtcNow, deadline, _draining || _stop.IsCancellationRequested)) published = UpdateFacts(reading, new CardTreeSnapshot(receipt.Request.Id, reading.StatesObservedUtcTicks)) is not null;
            }
            WizwalkerTarget? watchTarget;
            lock (_gate) watchTarget = published && generation == _observationGeneration && _watchCombat ? _session?.Target : null;
            if (watchTarget != null && reading != null)
            {
                var report = await W101AdvisoryWatch.ReviewAsync(watchTarget, reading, Path.GetDirectoryName(path)!, _stop.Token).ConfigureAwait(false);
                lock (_gate)
                    if (generation == _observationGeneration && _watchCombat) _lastAdvisory = report;
            }
        }
        catch (Exception ex) when (ex is IOException or JsonException or InvalidDataException)
        { lock (_gate) { if (generation == _observationGeneration) Volatile.Write(ref _facts, null); } }
        finally
        {
            lock (_gate)
            {
                _observer = null;
                var next = _pendingStart; _pendingStart = null;
                if (next is { } start && Deck.State.Revision == start.Revision && Deck.Facts is { } facts && DateTime.UtcNow - facts.ObservedUtc <= TimeSpan.FromSeconds(2))
                {
                    try { Deck.CompleteReservedStart(start.RequestId, start.Revision, start.Continuous); }
                    catch (Exception) { Deck.Stop(); }
                }
                else if (next is not null) Deck.Stop();
                else if (published) Deck.RefreshEligibility();
            }
        }
    }
    private JobFacts? UpdateFacts(W101UiTreeResult reading, CardTreeSnapshot? snapshot = null)
    {
        if (_session is null || !ObservationReady(_session.Target, reading, DateTime.UtcNow.Ticks))
        { Volatile.Write(ref _facts, null); Volatile.Write(ref _questReading, null); return null; }
        var facts = new Dictionary<string, JsonElement>();
        foreach (var (name, value) in reading.StableStates)
            if (value.HasValue && reading.States.GetValueOrDefault(name) == value) facts[name] = JsonSerializer.SerializeToElement(value.Value);
        W101ResourceFacts.Add(facts, reading.Resources, reading.StatesObservedUtcTicks);
        W101WizardSubject? subject = W101WizardFacts.AddObserved(facts, reading, DateTime.UtcNow.Ticks);
        if (reading.WizardReference is { } reference && W101WizardFacts.Add(facts, reading, reading.WizardSubject, reference, DateTime.UtcNow.Ticks))
            subject = reading.WizardSubject;
        StreamUiTreeToDataService(reading, facts);
        var result = new JobFacts("wizard101", W101QuestStep.TargetBinding(_session.Target), new DateTime(reading.StatesObservedUtcTicks, DateTimeKind.Utc), facts, "reviewed-w101-ui-tree", subject, snapshot);
        _dataHub.PublishFacts(result);
        Volatile.Write(ref _questReading, reading); Volatile.Write(ref _facts, result);
        if (_session != null) Deck.RefreshEligibility();
        return result;
    }

    internal JobFacts? IngestUiTreeObservation(W101UiTreeResult reading, string targetId = "w101-test-target")
    {
        ArgumentNullException.ThrowIfNull(reading);
        var facts = new Dictionary<string, JsonElement>();
        foreach (var (name, value) in reading.StableStates)
            if (value.HasValue && reading.States.GetValueOrDefault(name) == value) facts[name] = JsonSerializer.SerializeToElement(value.Value);
        W101ResourceFacts.Add(facts, reading.Resources, reading.StatesObservedUtcTicks);
        StreamUiTreeToDataService(reading, facts);
        var result = new JobFacts("wizard101", targetId, new DateTime(reading.StatesObservedUtcTicks, DateTimeKind.Utc), facts, "reviewed-w101-ui-tree");
        _dataHub.PublishFacts(result);
        Volatile.Write(ref _questReading, reading);
        Volatile.Write(ref _facts, result);
        return result;
    }

    private readonly ProjectMaelstrom.Data.MaelstromDataHub _dataHub;
    private readonly ProjectMaelstrom.Routing.MaelstromCapabilityRouter _capabilityRouter;

    private const int MaximumCapabilityImageBytes = 8 << 20;

    private static JsonElement? CapabilityProperty(JsonElement args, string name) =>
        args.ValueKind == JsonValueKind.Object && args.TryGetProperty(name, out var value) &&
        value.ValueKind is not JsonValueKind.Null and not JsonValueKind.Undefined ? value : null;

    private static string? CapabilityString(JsonElement args, string name) =>
        CapabilityProperty(args, name) is { ValueKind: JsonValueKind.String } value ? value.GetString() : null;

    private static Bitmap? CapabilityBitmap(JsonElement args, string name)
    {
        if (CapabilityString(args, name) is not { } encoded) return null;
        var bytes = Convert.FromBase64String(encoded);
        if (bytes.Length == 0 || bytes.Length > MaximumCapabilityImageBytes)
            throw new ArgumentException($"{name} exceeds the capability image budget.");
        return new Bitmap(new MemoryStream(bytes));
    }

    private static PointF? CapabilityPoint(JsonElement element)
    {
        if (element.ValueKind == JsonValueKind.Array && element.GetArrayLength() >= 2 &&
            element[0].ValueKind == JsonValueKind.Number && element[1].ValueKind == JsonValueKind.Number)
            return new PointF(element[0].GetSingle(), element[1].GetSingle());
        if (element.ValueKind == JsonValueKind.Object &&
            element.TryGetProperty("x", out var x) && element.TryGetProperty("y", out var y) &&
            x.ValueKind == JsonValueKind.Number && y.ValueKind == JsonValueKind.Number)
            return new PointF(x.GetSingle(), y.GetSingle());
        return null;
    }

    private static RectangleF? CapabilityRectangle(JsonElement element)
    {
        if (element.ValueKind == JsonValueKind.Array && element.GetArrayLength() >= 4 &&
            element.GetArrayLength() <= 4 && element.EnumerateArray().All(part => part.ValueKind == JsonValueKind.Number))
            return new RectangleF(element[0].GetSingle(), element[1].GetSingle(), element[2].GetSingle(), element[3].GetSingle());
        if (element.ValueKind == JsonValueKind.Object &&
            element.TryGetProperty("x", out var x) && element.TryGetProperty("y", out var y) &&
            element.TryGetProperty("width", out var width) && element.TryGetProperty("height", out var height) &&
            x.ValueKind == JsonValueKind.Number && y.ValueKind == JsonValueKind.Number &&
            width.ValueKind == JsonValueKind.Number && height.ValueKind == JsonValueKind.Number)
            return new RectangleF(x.GetSingle(), y.GetSingle(), width.GetSingle(), height.GetSingle());
        return null;
    }

    private static Size? CapabilitySize(JsonElement element)
    {
        if (element.ValueKind == JsonValueKind.Array && element.GetArrayLength() == 2 &&
            element[0].ValueKind == JsonValueKind.Number && element[1].ValueKind == JsonValueKind.Number)
            return new Size(element[0].GetInt32(), element[1].GetInt32());
        if (element.ValueKind == JsonValueKind.Object &&
            element.TryGetProperty("width", out var width) && element.TryGetProperty("height", out var height) &&
            width.ValueKind == JsonValueKind.Number && height.ValueKind == JsonValueKind.Number)
            return new Size(width.GetInt32(), height.GetInt32());
        return null;
    }

    private static IReadOnlyList<string>? CapabilityStrings(JsonElement args, string name)
    {
        if (CapabilityProperty(args, name) is not { ValueKind: JsonValueKind.Array } array) return null;
        var values = array.EnumerateArray()
            .Where(item => item.ValueKind == JsonValueKind.String)
            .Select(item => item.GetString()!)
            .ToArray();
        return values.Length == 0 ? null : values;
    }

    private static IReadOnlyList<RectangleF>? CapabilityRectangles(JsonElement args, string name)
    {
        if (CapabilityProperty(args, name) is not { ValueKind: JsonValueKind.Array } array) return null;
        var rectangles = array.EnumerateArray().Select(CapabilityRectangle).Where(rect => rect is not null).Select(rect => rect!.Value).ToArray();
        return rectangles.Length == 0 ? null : rectangles;
    }

    private object RouteCapabilityFromDeck(JsonElement args)
    {
        string capability = args.GetProperty("capability").GetString() ?? throw new ArgumentException("Missing capability.");
        string context = CapabilityString(args, "context") ?? "deck";
        string? label = CapabilityString(args, "label");
        string? goal = CapabilityString(args, "goal");
        string? routeInput = CapabilityString(args, "routeInput");
        string routeFormat = CapabilityString(args, "routeFormat") ?? "auto";
        string? assetDirectory = CapabilityString(args, "assetDirectory");
        bool allowVlm = CapabilityProperty(args, "allowVlm") is { ValueKind: JsonValueKind.True };
        nint windowHwnd = CapabilityProperty(args, "windowHwnd") is { ValueKind: JsonValueKind.Number } hwnd ? (nint)hwnd.GetInt64() : 0;
        double confidence = CapabilityProperty(args, "confidence") is { ValueKind: JsonValueKind.Number } confidenceElement
            ? confidenceElement.GetDouble() : 0.90;
        long? expectedEpoch = CapabilityProperty(args, "expectedTransitionEpoch") is { ValueKind: JsonValueKind.Number } epoch
            ? epoch.GetInt64() : null;
        var distillPoint = CapabilityProperty(args, "distillPoint") is { } pointElement ? CapabilityPoint(pointElement) : null;
        var trackBounds = CapabilityProperty(args, "trackBounds") is { } boundsElement ? CapabilityRectangle(boundsElement) : null;
        var referenceResolution = CapabilityProperty(args, "referenceResolution") is { } sizeElement ? CapabilitySize(sizeElement) : null;
        var referencePointF = CapabilityProperty(args, "referencePoint") is { } refPointElement ? CapabilityPoint(refPointElement) : null;
        var referencePoint = referencePointF is { } refPoint ? (Point?)new Point((int)refPoint.X, (int)refPoint.Y) : null;
        var combatHandSlots = CapabilityRectangles(args, "combatHandSlots");
        Bitmap? frame = null;
        Bitmap? template = null;
        try
        {
            frame = CapabilityBitmap(args, "framePngBase64");
            template = CapabilityBitmap(args, "templatePngBase64");
            var req = new ProjectMaelstrom.Routing.CapabilityRequest(
                capability, context, label, windowHwnd, frame, template,
                CapabilityStrings(args, "candidateNodes"), goal, distillPoint, trackBounds, confidence,
                AllowVlm: allowVlm, RouteInput: routeInput, RouteFormat: routeFormat, AssetDirectory: assetDirectory,
                ReferenceResolution: referenceResolution, ReferencePoint: referencePoint,
                CombatHandSlots: combatHandSlots, ExpectedTransitionEpoch: expectedEpoch);
            return Task.Run(() => _capabilityRouter.DispatchAsync(req)).GetAwaiter().GetResult();
        }
        finally
        {
            frame?.Dispose();
            template?.Dispose();
        }
    }

    private W101ObservationSubscriber? _observationSubscriber;
    private string? _structuredLogPath;

    internal void AttachObservationStream(string operationDirectory, string? structuredLogPath = null)
    {
        _observationSubscriber = new W101ObservationSubscriber(operationDirectory);
        _structuredLogPath = string.IsNullOrWhiteSpace(structuredLogPath) ? null : Path.GetFullPath(structuredLogPath);
    }

    internal bool DiscoverAndAttachActiveStream(string? structuredLogPath = null, params string[] searchRoots)
    {
        var streams = W101ObservationSubscriber.DiscoverActiveStreams(searchRoots);
        if (streams.Count == 0) return false;
        AttachObservationStream(streams[0], structuredLogPath);
        return true;
    }

    internal IReadOnlyList<StructuredObservationEvent> PollSubscribedObservations(string targetId = "w101-subscribed-stream")
    {
        if (_observationSubscriber is null) return Array.Empty<StructuredObservationEvent>();
        return _observationSubscriber.PollStructured(this, _structuredLogPath, targetId);
    }

    private void StreamUiTreeToDataService(W101UiTreeResult reading, Dictionary<string, JsonElement> facts)
    {
        W101QuestGuidanceFacts.AddContext(reading, facts);
        var distance = W101QuestGuidanceFacts.Publish(reading, facts);
        _dataHub.PublishLoadingTransition(reading.Loading == true, reading.StatesObservedUtcTicks > 0 ? reading.StatesObservedUtcTicks : reading.ObservedUtcTicks);
        _capabilityRouter.ObservationPump.IngestUiTree(reading, facts);
        if (_dataServiceBridge is not { IsCreated: true }) return;
        double nowMs = reading.StatesObservedUtcTicks / (double)TimeSpan.TicksPerMillisecond;
        string prompt = facts.GetValueOrDefault("ui.interactionTitle") is { ValueKind: JsonValueKind.String } title
            ? title.GetString()!
            : (reading.StableInteractionTitle ?? reading.InteractionTitle ?? string.Empty);
        bool woodenChest = prompt.Contains("Wooden Chest", StringComparison.OrdinalIgnoreCase);
        bool reagent = prompt.Contains("Reagent", StringComparison.OrdinalIgnoreCase);
        bool nativeIdle = reading.StableStates.GetValueOrDefault("nativeIdle") == true;
        bool inDialogue = reading.StableStates.GetValueOrDefault("dialogue") == true;
        bool inMenu = reading.StableStates.GetValueOrDefault("menu") == true;
        bool inCombat = reading.CombatContext?.DuelContinuityCandidate is not null;

        string snapJson = JsonSerializer.Serialize(new
        {
            timestamp_ms = nowMs,
            zone = facts.GetValueOrDefault("area") is { ValueKind: JsonValueKind.String } area ? area.GetString() : string.Empty,
            scene = inCombat ? "Combat" : nativeIdle ? "NativeIdle" : "UiTree",
            interaction_title = string.IsNullOrWhiteSpace(prompt) ? null : prompt,
            is_loading = reading.Loading == true,
            in_dialogue = inDialogue,
            in_menu = inMenu,
            in_combat = inCombat,
            native_idle = nativeIdle,
            visible_controls = reading.CombatContext?.Controls.Where(c => c.Visible == true && !string.IsNullOrWhiteSpace(c.Name))
                .Select(c => c.Name).Distinct(StringComparer.Ordinal).Take(128).ToArray() ?? [],
            passive_hook_kv = new Dictionary<string, string>(),
            reagent_observed = reagent,
            wooden_chest_observed = woodenChest,
            // The current reader has no explicit quest offer or turn-in signal.
            new_quest_available = false,
            turn_in_quest_ready = false,
            quest_guide_arrow_distance = distance,
            quest_guide_arrow_screen_rad = facts.GetValueOrDefault(W101QuestGuidanceFacts.ScreenAngle).ValueKind == JsonValueKind.Number
                ? (double?)facts[W101QuestGuidanceFacts.ScreenAngle].GetDouble() : null
        });
        _dataServiceBridge.IngestUiTree(snapJson);

        if (facts.TryGetValue("energy", out var eCurEl) && eCurEl.TryGetDouble(out var eCur))
        {
            double eMax = facts.TryGetValue("energy.max", out var eMaxEl) && eMaxEl.TryGetDouble(out var parsedMax) && parsedMax > 0 ? parsedMax : 100.0;
            _dataServiceBridge.NotifyW101TimerEvent(nowMs, "energy", eCur, eMax);
        }

        string triggersJson = _dataServiceBridge.PollTriggeredOutputs(drain: true);
        if (!string.IsNullOrWhiteSpace(triggersJson))
        {
            if (triggersJson.Contains("ReagentObserved", StringComparison.Ordinal))
                facts["world.reagent_observed"] = JsonSerializer.SerializeToElement(true);
            if (triggersJson.Contains("WoodenChestObserved", StringComparison.Ordinal))
                facts["world.wooden_chest_observed"] = JsonSerializer.SerializeToElement(true);
            if (triggersJson.Contains("NewQuestAvailable", StringComparison.Ordinal))
                facts["quest.new_available"] = JsonSerializer.SerializeToElement(true);
            if (triggersJson.Contains("TurnInQuestReady", StringComparison.Ordinal))
                facts["quest.turn_in_ready"] = JsonSerializer.SerializeToElement(true);
        }

        if (_dataServiceBridge.ReadHotTelemetry(out var hot))
        {
            facts["energy.regen_per_min"] = JsonSerializer.SerializeToElement(hot.EnergyRegenPerMin);
            facts["energy.eta_full_sec"] = JsonSerializer.SerializeToElement(hot.EnergyEtaFullSec);
            facts["teleport.home_ready"] = JsonSerializer.SerializeToElement(hot.HomeTeleportReady);
            facts["teleport.home_cooldown_sec"] = JsonSerializer.SerializeToElement(hot.HomeCooldownSec);
            facts["teleport.commons_ready"] = JsonSerializer.SerializeToElement(hot.CommonsTeleportReady);
            facts["teleport.commons_cooldown_sec"] = JsonSerializer.SerializeToElement(hot.CommonsCooldownSec);
            facts["sigil.remaining_sec"] = JsonSerializer.SerializeToElement(hot.SigilRemainingSec);
        }
        _dataSubscriber?.PollAndNotify();
    }
    /// <summary>Observation validity is independent of quest-action readiness.
    /// Idle/menu readings are useful telemetry, never permission to advance dialogue.</summary>
    internal static bool ObservationReady(WizwalkerTarget target, W101UiTreeResult reading, long now)
    {
        string[] names = ["interactionPrompt", "dialogue", "menu", "nativeIdle"];
        return reading.Target == target && reading.Operation == W101UiTreeOperation.Version && reading.SchemaVersion == 1 &&
            reading.SourceSha256 == WizwalkerOperation.SourceSha256 && reading.Status == "observed" &&
            reading.CleanupConfirmed && reading.HookRestored && reading.TreeSamples is >= 2 and <= 120 && reading.Loading == false &&
            reading.ObservedUtcTicks > 0 && reading.ObservedUtcTicks <= now && reading.StatesObservedUtcTicks > 0 &&
            reading.StatesObservedUtcTicks <= reading.ObservedUtcTicks && now - reading.StatesObservedUtcTicks <= TimeSpan.FromSeconds(2).Ticks &&
            reading.States is { Count: 4 } && reading.StableStates is { Count: 4 } &&
            names.All(name => reading.States.ContainsKey(name) && reading.StableStates.ContainsKey(name)) &&
            reading.StableStates.All(pair => pair.Value is null || reading.States[pair.Key] == pair.Value) &&
            W101UiTreeOperation.ValidQuestContext(reading, true, now);
    }
    private PreparedDeckJob PrepareDance(JobCardSpec card, JobFacts? facts)
    {
        if (_session is not { } session || _launch is not { } launch || !_danceEnabled)
            throw new InvalidOperationException("Connect Wizard101 and explicitly enable the Dance visit.");
        if (facts?.TargetId != W101QuestStep.TargetBinding(session.Target))
            throw new InvalidOperationException("Dance requires a fresh observation of the connected window.");
        return W101PetDanceCard.Prepare(session, launch, card);
    }
    private PreparedDeckJob PrepareTravel(JobCardSpec card, JobFacts? facts)
    {
        if (_session is null || _launch is null || !_travelEnabled) throw new InvalidOperationException("Connect W101 and enable Travel cards first.");
        return W101TravelCard.Prepare(_session, _launch, true, W101TravelCard.Options(card), () => Volatile.Read(ref _dataServiceFacts));
    }
    private PreparedDeckJob PrepareQuest(JobCardSpec card, JobFacts? facts)
    {
        if (_session is null || _launch is null || !_questEnabled) throw new InvalidOperationException("Connect W101 and separately enable selected-conversation actions first.");
        var selectionFile = card.Settings?.GetValueOrDefault("selectionFile");
        if (JobDeckRoutines.QuestMode(card) != "selected-conversation")
        {
            var reading = Volatile.Read(ref _questReading);
            if (reading is null || !W101QuestStep.EvidenceReady(_session.Target, reading, DateTime.UtcNow.Ticks) ||
                reading.StableStates.GetValueOrDefault("dialogue") != true || reading.StableQuestContext?.ObjectiveText is not { } objective ||
                reading.StableQuestContext.DialogueText is not { } dialogue)
                throw new InvalidOperationException("Quest auto-fill needs a fresh, open conversation for the currently qualified adapter.");
            var directory = Path.Combine(_dataRoot, "job-decks", "selections"); Directory.CreateDirectory(directory);
            var id = Guid.NewGuid().ToString("N"); selectionFile = Path.Combine(directory, id + ".json");
            GameExperiments.WriteAtomic(selectionFile, new W101QuestConversationSelection(id, objective, dialogue,
                MaxPages: int.Parse(card.Settings?.GetValueOrDefault("maxPages", "12") ?? "12", System.Globalization.CultureInfo.InvariantCulture)));
        }
        return W101QuestConversationOperation.Prepare(_session, _launch, selectionFile!, true, scope: reading =>
            JobDeckRules.FactBlock(card, "wizard101", UpdateFacts(reading), DateTime.UtcNow, true) is null,
            maximumPages: int.Parse(card.Settings?.GetValueOrDefault("maxPages", "12") ?? "12", System.Globalization.CultureInfo.InvariantCulture));
    }
    private W101CombatReadiness CombatReadiness()
    {
        var reading = Volatile.Read(ref _questReading);
        return W101CombatRuntime.Assess(_combatEnabled && _session is { } session && reading?.Target == session.Target
            ? reading : null, DateTime.UtcNow.Ticks);
    }

    private string? BattleBlock(JobCardSpec card, JobFacts? facts)
    {
        if (_session is null || _launch is null || !_combatEnabled)
            return "Connect Wizard101 and explicitly enable Combat actions.";
        if (facts?.TargetId != W101QuestStep.TargetBinding(_session.Target))
            return "Combat requires a fresh observation of the connected window.";
        if (W101BattleRescue.Selected(card))
            return !_resourcesEnabled ? "Enable resource observation to identify the wizard for rescue." :
                W101BattleRescue.Bind(_session.Target, Volatile.Read(ref _questReading), DateTime.UtcNow.Ticks) is null
                    ? "Rescue is waiting for the active duel and a matching local wizard." : null;
        var readiness = CombatReadiness();
        return readiness.Ready ? "Combat dispatch needs a qualified live turn adapter." :
            "Combat is waiting for verified evidence: " + string.Join(", ", readiness.Missing) + ".";
    }

    private PreparedDeckJob PrepareBattle(JobCardSpec card, JobFacts? facts)
    {
        if (BattleBlock(card, facts) is { } blocked) throw new InvalidOperationException(blocked);
        var encounter = W101BattleRescue.Bind(_session!.Target, Volatile.Read(ref _questReading), DateTime.UtcNow.Ticks)
            ?? throw new InvalidOperationException("Refresh the current duel and wizard before rescue.");
        return W101BattleRescue.Prepare(card, _session, _launch!, encounter, () => _dataHub.Borrow().CombatKnowledgePackJson);
    }

    private string? FairgroundsBlock(JobCardSpec card, JobFacts? facts)
    {
        if (_session is null || _launch is null || !_fairgroundsEnabled)
            return "Connect Wizard101 and explicitly enable Fairgrounds actions.";
        var game = JobDeckRoutines.FairgroundsGame(card);
        if (game == W101FairgroundsGame.PotionMotion && JobDeckRoutines.PotionMotionMode(card) is not ("full-game" or "refill-potions"))
            return "Select Full game or Refill Potions.";
        if (facts?.TargetId != W101QuestStep.TargetBinding(_session.Target))
            return "Fairgrounds visit requires a fresh observation of the connected window.";
        if (facts?.Values?.GetValueOrDefault("nativeIdle").ValueKind != JsonValueKind.True)
            return "Waiting for verified native Idle at the Fairgrounds sigil.";
        if (game == W101FairgroundsGame.Conjuration && card.Settings?.GetValueOrDefault("mode") == "full-game" &&
            (!File.Exists(card.Settings.GetValueOrDefault("matchProfile")) || !File.Exists(ConjurationMatcherPath(_launch))))
            return "Choose an existing matcher profile and build the native Conjuration matcher.";
        return null;
    }

    private static string ConjurationMatcherPath(WizwalkerLaunch launch)
    {
        var workspace = Directory.GetParent(Path.GetDirectoryName(launch.Worker)!)!.FullName;
        return Path.Combine(workspace, "target", "release", "maelstrom_reflex.dll");
    }

    private PreparedDeckJob PrepareFairgrounds(JobCardSpec card, JobFacts? facts)
    {
        if (FairgroundsBlock(card, facts) is { } reason) throw new InvalidOperationException(reason);
        var session = _session!;
        var launch = _launch!;
        var game = JobDeckRoutines.FairgroundsGame(card) ?? throw new InvalidOperationException("Unknown Fairgrounds routine.");
        if (game == W101FairgroundsGame.Conjuration)
        {
            var fullGame = card.Settings?.GetValueOrDefault("mode") == "full-game";
            int? stopLevel = int.TryParse(card.Settings?.GetValueOrDefault("stopLevel"), out var level) ? level : null;
            return W101FairgroundsRuntime.Prepare(session, launch, enabled: true, captureConjuration: true,
                matchProfile: fullGame ? Path.GetFullPath(card.Settings!["matchProfile"]) : null,
                matcherLibrary: fullGame ? ConjurationMatcherPath(launch) : null, playAll: fullGame, conjurationStopLevel: stopLevel);
        }
        if (game == W101FairgroundsGame.DuelingDiego)
            return W101FairgroundsRuntime.Prepare(session, launch, enabled: true, captureDuelingDiego: true);
        // Routine play: the shared routine graphs drive the cycle and call the game's player for each round.
        if (game is var routineGame && (routineGame == W101FairgroundsGame.SkullRiders || routineGame == W101FairgroundsGame.DoodleDoug) &&
            JobDeckRoutines.RoutinePlayMode(card) == "play")
            return W101FairgroundsRuntime.Prepare(session, launch, enabled: true, playGame: game,
                rounds: JobDeckRoutines.RoutinePlayRounds(card));
        if (game != W101FairgroundsGame.PotionMotion)
            return W101FairgroundsRuntime.Prepare(session, launch, enabled: true, inspectGame: game);
        return W101FairgroundsRuntime.Prepare(session, launch, enabled: true, capturePotionMotion: true, potionMotionPlayAll: true,
            potionMotionTimeoutSeconds: JobDeckRoutines.PotionMotionTimeout(card));
    }

    private static double? GetDouble(JobFacts? facts, string name) =>
        facts?.Values.TryGetValue(name, out var value) == true && value.TryGetDouble(out var number) && double.IsFinite(number) ? number : null;

    private string? PotionsBlock(JobCardSpec card, JobFacts? facts)
    {
        if (_session is null || _launch is null) return "Connect Wizard101 first.";
        if (!_resourcesEnabled) return "Enable resource observation to read health and mana before using potions.";
        if (!W101PotionsPolicy.TryThreshold(card.Settings?.GetValueOrDefault("healthThreshold"), out var healthThreshold) ||
            !W101PotionsPolicy.TryThreshold(card.Settings?.GetValueOrDefault("manaThreshold"), out var manaThreshold))
            return "Health and mana thresholds must be 0-100.";
        if (facts?.TargetId != W101QuestStep.TargetBinding(_session.Target))
            return "Potions requires a fresh observation of the connected window.";
        var reading = Volatile.Read(ref _questReading);
        return W101PotionsPolicy.ShouldBlock(GetDouble(facts, "health.percent"), GetDouble(facts, "mana.percent"), GetDouble(facts, "potions"),
            healthThreshold, manaThreshold, reading?.Loading == true, reading?.StableStates.GetValueOrDefault("dialogue") == true,
            reading?.CombatContext is { PlanningVisible: true });
    }

    private PreparedDeckJob PreparePotions(JobCardSpec card, JobFacts? facts)
    {
        if (PotionsBlock(card, facts) is { } reason) throw new InvalidOperationException(reason);
        var session = _session!;
        var launch = _launch!;
        var target = W101QuestStep.TargetBinding(session.Target);
        var admitted = W101IdleCycleOperation.Prepare(session, launch, true).Request;
        var request = new OperationRequest(Guid.NewGuid().ToString("N"), "deck.w101.potions", "1", 30, true, target, admitted.Pins);
        return new(request, async (opContext, token) =>
        {
            token.ThrowIfCancellationRequested();
            var before = Volatile.Read(ref _facts);
            if (PotionsBlock(card, before) is { } blockedNow) return new OperationOutcome(OperationState.Failed, blockedNow, []);
            var beforeHealth = GetDouble(before, "health.percent");
            var beforeMana = GetDouble(before, "mana.percent");
            var beforePotions = GetDouble(before, "potions")!.Value;

            await using var observer = new WindowObserver(session.Target.Window);
            using var frame = await observer.ReadAsync().ConfigureAwait(false);
            if (frame is null) return new OperationOutcome(OperationState.Failed, "No window frame was captured. No click was dispatched.", []);
            if (W101PotionsButtonVision.Find(frame) is not { } located)
                return new OperationOutcome(OperationState.Failed, "The potion-flask control was not located on the HUD. No click was dispatched.", []);
            var normalized = new RectangleF(located.X / frame.Width, located.Y / frame.Height, located.Width / frame.Width, located.Height / frame.Height);

            var clientSize = GameWindows.ClientSize(session.Target.Window);
            var input = W101PotionsInput.ForAddressedWindow(session.Target, clientSize,
                () => DateTime.UtcNow.Ticks / (double)TimeSpan.TicksPerMillisecond);
            var click = await input.ClickAsync(normalized, opContext, () => _session == session, token).ConfigureAwait(false);
            if (!click.Accepted || !click.InputReleased)
                return new OperationOutcome(OperationState.Failed, "The potion click was not confirmed.", []);

            for (var attempt = 0; attempt < 3; attempt++)
            {
                await Task.Delay(300, token).ConfigureAwait(false);
                var after = await W101UiTreeOperation.ReadOwnedAsync(opContext, session.Target, launch, attempt, token,
                    includePoseContext: false, includeResourceContext: true).ConfigureAwait(false);
                if (!ObservationReady(session.Target, after, DateTime.UtcNow.Ticks)) continue;
                var afterFacts = new Dictionary<string, JsonElement>();
                W101ResourceFacts.Add(afterFacts, after.Resources, after.StatesObservedUtcTicks);
                var afterHealth = afterFacts.TryGetValue("health.percent", out var hp) && hp.TryGetDouble(out var hpv) ? hpv : (double?)null;
                var afterMana = afterFacts.TryGetValue("mana.percent", out var mp) && mp.TryGetDouble(out var mpv) ? mpv : (double?)null;
                var afterPotions = afterFacts.TryGetValue("potions", out var pv) && pv.TryGetDouble(out var pvv) ? pvv : (double?)null;
                if (afterHealth is >= 99.0 && afterMana is >= 99.0 && afterPotions is { } afterCount && afterCount <= beforePotions - .999)
                    return new OperationOutcome(OperationState.Completed,
                        $"Potion consumed: health {beforeHealth?.ToString("0.#") ?? "?"}->{afterHealth:0.#}%, " +
                        $"mana {beforeMana?.ToString("0.#") ?? "?"}->{afterMana:0.#}%, flasks {beforePotions:0.##}->{afterCount:0.##}.", []);
            }
            return new OperationOutcome(OperationState.Failed,
                "The potion click was sent, but health, mana and flask count did not verify afterward.", []);
        });
    }

    private string? InventoryBlock(JobCardSpec card, JobFacts? facts)
    {
        if (_session is null || _launch is null) return "Connect Wizard101 first.";
        return null;
    }

    private PreparedDeckJob PrepareInventory(JobCardSpec card, JobFacts? facts)
    {
        if (InventoryBlock(card, facts) is { } reason) throw new InvalidOperationException(reason);
        var target = W101QuestStep.TargetBinding(_session!.Target);
        var request = new OperationRequest(Guid.NewGuid().ToString("N"), "deck.w101.inventory", "1", 60, true,
            target, new Dictionary<string, string>());
        return new(request, async (_, token) =>
        {
            token.ThrowIfCancellationRequested();
            await Task.Yield();
            var current = Volatile.Read(ref _facts);
            if (current?.Values.TryGetValue("inventory.capacity", out var capacityValue) != true || !capacityValue.TryGetInt32(out var capacity) ||
                current.Values.TryGetValue("inventory.full", out var fullValue) != true || fullValue.ValueKind is not (JsonValueKind.True or JsonValueKind.False))
                return new OperationOutcome(OperationState.Failed, "No verified inventory telemetry is available. No sell/restock action was dispatched.", []);
            return new OperationOutcome(OperationState.Completed,
                $"Inventory telemetry verified: capacity {capacity}, full={fullValue.GetBoolean()}. No sell/restock action was dispatched by this card.", []);
        });
    }

    private async Task ServeAsync(NamedPipeServerStream pipe)
    {
        try
        {
            while (!_stop.IsCancellationRequested)
            {
                await pipe.WaitForConnectionAsync(_stop.Token).ConfigureAwait(false);
                using var timeout = CancellationTokenSource.CreateLinkedTokenSource(_stop.Token); timeout.CancelAfter(TimeSpan.FromSeconds(5));
                try
                {
                    var bytes = await JobDeckWire.ReadAsync(pipe, timeout.Token).ConfigureAwait(false);
                    var request = JsonSerializer.Deserialize<JobDeckRequest>(bytes, JobDeckRules.Json) ?? throw new InvalidDataException("Empty deck request.");
                    await JobDeckWire.WriteAsync(pipe, JsonSerializer.SerializeToUtf8Bytes(Handle(request), JobDeckRules.Json), timeout.Token).ConfigureAwait(false);
                }
                catch (Exception ex) when (ex is IOException or JsonException or InvalidDataException or OperationCanceledException) { }
                finally
                {
                    // Reuse one server instance. Disposing and recreating the pipe between
                    // requests leaves a binding gap that can fail a client's bounded Connect
                    // under parallel test load; DisconnectAsync keeps the listener alive.
                    try { if (pipe.IsConnected) pipe.Disconnect(); }
                    catch (IOException) { }
                    catch (ObjectDisposedException) { }
                }
            }
        }
        catch (OperationCanceledException) when (_stop.IsCancellationRequested) { }
        finally { pipe.Dispose(); }
    }
    private object QueryDataService()
    {
        var treeSnapshot = Volatile.Read(ref _facts)?.TreeSnapshot;
        if (_dataServiceBridge is { IsCreated: true } && _dataSubscriber is not null)
        {
            _dataServiceBridge.TickAndIsClean(DateTimeOffset.UtcNow.ToUnixTimeMilliseconds());
            _dataSubscriber.PollAndNotify();
            return new
            {
                connected = true,
                treeSnapshot,
                source = "offline-rust-runtime",
                liveFacts = Volatile.Read(ref _facts),
                sequence = _dataSubscriber.LastSequence,
                candidateBuildHash = _dataSubscriber.CandidateBuildHash,
                facts = Volatile.Read(ref _dataServiceFacts),
                snapshot = _dataServiceBridge.BroadcastSnapshot(),
                triggers = _dataServiceBridge.PollTriggeredOutputs()
            };
        }
        return new { connected = false, sequence = 0L, treeSnapshot };
    }

    public async ValueTask DisposeAsync()
    {
        _stop.Cancel();
        lock (_gate) { _observationGeneration++; _pendingStart = null; _observer?.Cancel(); }
        try { await _server.ConfigureAwait(false); await _refreshLoop.ConfigureAwait(false); await _observation.ConfigureAwait(false); await _schedule.ConfigureAwait(false); }
        finally
        {
            _capabilityRouter.Inspector.Dispose();
            _dataHub.Dispose();
            _dataSubscriber?.Dispose();
            _dataServiceBridge?.Dispose();
            try { await Deck.DisposeAsync().ConfigureAwait(false); } finally { _stop.Dispose(); }
        }
    }
    internal bool IsBusy { get { lock (_gate) return _observer != null || !_schedule.IsCompleted || Deck.IsBusy; } }
    internal async Task StopAndDrainAsync()
    {
        Task observation, deck;
        lock (_gate)
        {
            _draining = true; _observationGeneration++; _pendingStart = null; _observer?.Cancel(); _scheduleStop?.Cancel();
            try { Deck.Stop(); } catch (IOException) { } catch (UnauthorizedAccessException) { } catch (InvalidDataException) { }
            observation = Task.WhenAll(_observation, _schedule); deck = Deck.DrainAsync();
        }
        try { try { await observation.ConfigureAwait(false); } finally { await deck.ConfigureAwait(false); } }
        finally { lock (_gate) _draining = false; }
    }
}

internal static class ApplicationJobDeck
{
    private static JobDeckHost? _host;
    internal static JobDeckHost For(string dataRoot) => _host ??= new(dataRoot, ApplicationOperations.For(dataRoot));
    internal static async Task StopAsync() { if (_host is not null) { await _host.DisposeAsync(); _host = null; } }
}



