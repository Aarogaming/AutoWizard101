namespace ProjectMaelstrom.Utilities;

/// <summary>Runs a Fairgrounds minigame through the shared routine graph runner (no hand-written cycle):
/// <c>fairgrounds-round-entry</c> reaches an active board from any screen, the game's player plays the round,
/// <c>fairgrounds-after-round</c> claims rewards back to the PLAY! page, and <c>fairgrounds-finish</c> closes
/// everything and verifies native Idle. Every path ends at a set point: PLAY! (next round) or verified Idle.
/// User guidance: when the owner steps in, the run pauses; after the wrapper's quiet-focus countdown a fresh
/// runner on the same graph picks up from whatever screen the owner left. Escape, a stop request, recovery
/// holds or an unplaceable screen never resume.</summary>
internal static class W101FairgroundsRoutineHost
{
    internal const string ReportName = "fairgrounds-routine.json";
    internal const int MaximumGuidedResumes = 20;
    internal static readonly string[] Graphs = ["fairgrounds-round-entry", "fairgrounds-after-round", "fairgrounds-finish"];

    /// <summary>Generic cycle scene for a wrapper reading of the current game.</summary>
    internal static string SceneOf(ModuleVisualRecognition seen, W101FairgroundsGame game)
    {
        var selector = seen.Scene is W101FairgroundsSelector.Scene or "NativeIdle" &&
            seen.VisualFacts.Contains(W101FairgroundsSelector.VisibleFact);
        if (selector) return "Selector";
        if (seen.Scene is "OutsideCandidate" or "NativeIdle" && seen.VisualFacts.Contains(W101MenuRecognition.FairgroundsPromptFact))
            return "Sigil";
        if (seen.Scene == game.Instructions || seen.Scene == game.Scores) return "PlayPage";
        if (seen.Scene == game.Board) return "Board";
        if (seen.Scene == game.Rewards) return "Rewards";
        return seen.Scene == "Loading" ? "Loading" : "Unknown";
    }

    /// <summary>Concrete control for a graph action on this game (null for non-click actions).</summary>
    internal static ModuleAction? ActionFor(string actionId, W101FairgroundsGame game) => actionId switch
    {
        "fairgrounds.open" => W101FairgroundsVisit.Open,
        "fairgrounds.select-tile" => game.Select,
        "fairgrounds.play" => game.Play,
        "fairgrounds.continue" => game.ContinueRewards,
        "fairgrounds.close" => game.Close,
        "fairgrounds.close-selector" => W101FairgroundsVisit.Close,
        _ => null
    };

    internal static async Task<OperationOutcome> RunOwnedAsync(OperationContext owner, Size geometry,
        W101FairgroundsVisitRuntime runtime, W101FairgroundsGame game, int rounds, CancellationToken token,
        Func<OperationContext, CancellationToken, Task<W101PotionSnapshot?>>? readPotionStock = null, bool boardCaptureOnly = false)
    {
        var binding = new RoutineBinding(owner.Request.Target, $"capture-{geometry.Width}x{geometry.Height}", "fairgrounds-routine." + owner.Request.Id);
        var report = Path.Combine(owner.Directory, ReportName);
        var events = new List<object>();
        var graphs = Graphs.ToDictionary(name => name, RoutineGraphs.BuiltIn, StringComparer.Ordinal);
        var trusted = graphs.Values.SelectMany(graph => graph.Nodes).SelectMany(node => node.Edges)
            .Select(edge => edge.ActionId).ToHashSet(StringComparer.Ordinal);
        var played = 0;
        var roundsVerified = 0;
        var boardsCaptured = 0;
        var returnedFromRounds = 0;
        var guided = 0;
        var idleVerified = false;
        var finished = false;
        bool? lastOutcome = null;
        string? playFailure = null;
        W101PotionSnapshot? before = null, afterStock = null;
        var baselineAttempted = false;
        var guidedAtBaseline = 0;
        TimeSpan? pausedAtBaseline = null;
        string reason = "not-started";
        var lastTime = -1.0;
        string? surveyedScene = null;
        string? uiScene = null;
        var uiSceneAt = double.NegativeInfinity;
        var unknownStreak = 0;

        bool Ready() => !token.IsCancellationRequested && owner.Input is { CanDispatch: true } &&
            ReferenceEquals(owner.Input, GameInputLease.Current) && owner.Input.RecoveryRequired != true && runtime.Ready();

        async Task<W101PotionSnapshot?> ObserveStockAsync()
        {
            if (readPotionStock is null || !Ready()) return null;
            W101PotionSnapshot? stock;
            try { stock = await readPotionStock(owner, token).ConfigureAwait(false); }
            catch (IOException) when (Ready()) { return null; }
            if (stock is null || !Ready() || $"pid-{stock.Target.ProcessId}-start-{stock.Target.StartedUtcTicks}" != owner.Request.Target ||
                stock.VisitId is not null && stock.VisitId != owner.Request.Id) return null;
            return stock with { VisitId = owner.Request.Id };
        }

        async Task<ModuleVisualRecognition?> ObserveAsync(string stage)
        {
            try
            {
                var seen = await runtime.Observe(owner, binding, stage, token).ConfigureAwait(false);
                var checkedMs = runtime.Clock();
                var fresh = ModuleRecognition.AsObservation(seen, binding, geometry, checkedMs, Ready(), true, Ready()).Observation.Fresh;
                return fresh && Ready() ? seen : null;
            }
            catch (Exception error) when (error is IOException or InvalidOperationException) { return null; }
        }

        // Runs one graph from whatever screen is current until it completes (true) or must end (false).
        // An owner intervention pauses it; after the quiet-focus countdown a fresh runner on the same graph
        // resumes from the screen the owner left ("user guiding").
        async Task<(bool Done, ModuleVisualRecognition? Last)> RunGraphAsync(string name)
        {
            var graph = graphs[name];
            var runner = new RoutineRunner(graph, binding, trusted);
            ModuleVisualRecognition? last = null;
            var syntheticIdle = false;
            for (var step = 0; step < 400 && !token.IsCancellationRequested; step++)
            {
                if (!Ready())
                {
                    if (guided >= MaximumGuidedResumes || owner.Input?.RecoveryRequired == true || runtime.Resume is not { } resume ||
                        !await resume($"{name}-guided-{guided + 1}", token).ConfigureAwait(false) || !Ready())
                    {
                        reason = $"{name}-control-ended";
                        return (false, last);
                    }
                    guided++;
                    events.Add(new { kind = "user-guided-resume", graph = name, guided });
                    runner = new RoutineRunner(graph, binding, trusted);   // pick up from the current screen
                    continue;
                }
                var seen = syntheticIdle ? last : await ObserveAsync($"{name}-{step}").ConfigureAwait(false);
                var time = Math.Max(runtime.Clock(), lastTime + 0.001);
                lastTime = time;
                var pixelScene = syntheticIdle ? "IdleVerified" : seen is null ? "Unknown" : SceneOf(seen, game);
                syntheticIdle = false;
                if (seen is not null) last = seen;
                unknownStreak = pixelScene is "Unknown" or "Loading" ? unknownStreak + 1 : 0;
                // Background awareness: the client UI tree is the screen authority. Read it (read-only, scoped hook,
                // bounded) whenever pixels report a new screen or cannot place the screen for three looks.
                var wantSurvey = pixelScene != "IdleVerified" && runtime.SurveyUiTree is not null &&
                    (pixelScene is not ("Unknown" or "Loading") && pixelScene != surveyedScene ||
                     unknownStreak >= 3 && runtime.Clock() - uiSceneAt > 1500);
                if (wantSurvey)
                {
                    surveyedScene = pixelScene;
                    unknownStreak = 0;
                    var ui = await runtime.SurveyUiTree!(owner, $"{name}-{pixelScene}", token).ConfigureAwait(false);
                    uiScene = ui?.Scene;
                    uiSceneAt = runtime.Clock();
                    events.Add(new { kind = "ui-survey", graph = name, pixelScene, uiScene, ui?.Reason, buttons = ui?.Buttons });
                    continue;   // the survey took time: re-read the frame
                }
                // Combine: backend wins when fresh; pixels fill in when the backend has no answer; disagreement holds.
                var uiFresh = uiScene is not null and not "Unknown" && runtime.Clock() - uiSceneAt <= 4000;
                var scene = !uiFresh ? pixelScene
                    : pixelScene == uiScene || pixelScene is "Unknown" or "Loading" ? uiScene!
                    : pixelScene == "IdleVerified" ? pixelScene
                    : "Unknown";
                if (uiFresh && scene == "Unknown") { surveyedScene = null; }   // disagreement: re-survey on the next look
                if (readPotionStock is not null && !baselineAttempted && played == 0 &&
                    name == "fairgrounds-round-entry" && scene == "Sigil")
                {
                    baselineAttempted = true;
                    before = await ObserveStockAsync().ConfigureAwait(false);
                    guidedAtBaseline = guided;
                    pausedAtBaseline = owner.FocusBudget?.PausedDuration;
                    continue;   // the optional stock read takes time; recheck the scene before any action
                }
                // Controls are verified by the wrapper's template/OCR readers on this exact frame.
                var nodeEdge = graph.Nodes.SelectMany(node => node.Edges).FirstOrDefault(edge => edge.Scene == scene);
                var control = nodeEdge is null ? null : ActionFor(nodeEdge.ActionId, game);
                var controlVerified = seen is not null && (control is null || seen.Controls.Any(c => c.ControlId == control.ControlId));
                // Readiness can change while the frame is read: go through the pause/resume path instead of letting
                // the runner record a permanent ownership loss.
                if (!Ready()) continue;
                var decision = runner.Observe(new RoutineObservation(time, scene, binding, Fresh: seen is not null || scene == "IdleVerified" || uiFresh,
                    TargetReady: true, ContextVerified: true, InputOwned: true, ControlVerified: controlVerified));
                events.Add(new { kind = "observation", graph = name, step, scene, pixelScene, uiScene, decision.NodeId, decision.Reason, decision.ActionId });
                if (decision.Completed) return (true, last);
                if (decision.Stopped)
                {
                    reason = $"{name}-{decision.Reason}";
                    return (false, last);
                }
                if (!decision.IsProposal)
                {
                    await (runtime.DelayTransition?.Invoke(300, token) ?? Task.Delay(300, token)).ConfigureAwait(false);
                    continue;
                }
                RoutineReceipt receipt;
                if (decision.ActionId == "wizard101.native-idle")
                {
                    var idle = await runtime.EnsureIdle(owner, token).ConfigureAwait(false);
                    idleVerified = idle.State == OperationState.Completed;
                    receipt = new(decision.ProposalId!, decision.ActionId, Math.Max(runtime.Clock(), lastTime + 0.001), idleVerified, true);
                    syntheticIdle = idleVerified;
                }
                else
                {
                    var action = ActionFor(decision.ActionId!, game)!;
                    var evidence = seen!;
                    receipt = await runtime.Dispatch(owner, new ModuleDecision("fairgrounds-routine", decision.NodeId,
                        decision.Reason, decision.ProposalId, action.ActionId, action), evidence, Ready, token).ConfigureAwait(false);
                    receipt = receipt with { ActionId = decision.ActionId! };
                    if (!receipt.InputReleased) owner.Input?.RequireRecovery("Fairgrounds routine input release was not verified.");
                }
                lastTime = Math.Max(lastTime, receipt.TimeMs);
                uiScene = null;   // an action changes the screen: the backend reading is no longer current
                runner.RecordReceipt(receipt);
                events.Add(new { kind = "receipt", graph = name, receipt.ActionId, receipt.Accepted, receipt.InputReleased });
                if (runner.Status.Stopped)
                {
                    reason = $"{name}-{runner.Status.Reason}";
                    return (false, last);
                }
            }
            reason = $"{name}-step-budget";
            return (false, last);
        }

        try
        {
            var player = runtime.BoardCapture;
            if (rounds > 0 && (player?.Game != game || player.Record is null || !boardCaptureOnly && player.Outcome is null))
                playFailure = "round-player-or-verifier-unavailable";
            while (played < rounds && playFailure is null)
            {
                var (entered, board) = await RunGraphAsync("fairgrounds-round-entry").ConfigureAwait(false);
                if (!entered) { playFailure = reason; break; }
                // The board is up: the game's own player plays the round (it never opens or closes the game).
                played++;
                var after = board?.Frame.CapturedMs ?? runtime.Clock();
                var evidenceDirectory = rounds == 1 ? "." : $"round-{played:D2}";
                var roundOwner = rounds == 1 ? owner : owner with { Directory = Path.Combine(owner.Directory, evidenceDirectory) };
                events.Add(new { kind = "round-start", round = played, evidenceDirectory });
                int? frames = null;
                lastOutcome = null;
                try
                {
                    Directory.CreateDirectory(roundOwner.Directory);
                    frames = await player!.Record!(roundOwner, after, token).ConfigureAwait(false);
                    if (frames > 0) boardsCaptured++;
                    if (boardCaptureOnly)
                    {
                        if (frames <= 0) playFailure = "board-capture-empty";
                    }
                    else
                    {
                        lastOutcome = player.Outcome!();
                        if (game == W101FairgroundsGame.PotionMotion && frames <= 0) lastOutcome = false;
                        if (lastOutcome == true) roundsVerified++;
                        else playFailure = "round-outcome-unverified";
                    }
                }
                catch (Exception error) when (error is IOException or UnauthorizedAccessException)
                {
                    playFailure = "round-evidence-io-failed";
                }
                finally
                {
                    events.Add(new
                    {
                        kind = "round-end",
                        round = played,
                        frames,
                        outcomeVerified = lastOutcome,
                        natural = game == W101FairgroundsGame.SorceryStones ? null : lastOutcome,
                        evidenceDirectory
                    });
                }
                if (playFailure is not null) break;
                var (back, _) = await RunGraphAsync("fairgrounds-after-round").ConfigureAwait(false);
                if (!back) { playFailure = reason; break; }
                returnedFromRounds++;
            }
            // Always end at a set point: close everything and verify native Idle.
            if (!token.IsCancellationRequested && Ready())
            {
                (finished, _) = await RunGraphAsync("fairgrounds-finish").ConfigureAwait(false);
                if (finished)
                {
                    reason = playFailure ?? "rounds-complete-idle-verified";
                    if (idleVerified && rounds > 0 && played > 0) afterStock = await ObserveStockAsync().ConfigureAwait(false);
                }
            }
        }
        catch (OperationCanceledException) when (token.IsCancellationRequested) { reason = "cancelled"; }
        finally
        {
            // Without a wizard ID the comparison relies on uninterrupted ownership of this visit.
            var continuous = guidedAtBaseline == guided && pausedAtBaseline == owner.FocusBudget?.PausedDuration;
            var delta = continuous || before?.WizardId is not null ? W101ConjurationRefill.ExactUsableDelta(before, afterStock) : null;
            GameExperiments.WriteAtomic(report, new
            {
                schema_version = 2,
                visitId = owner.Request.Id,
                traceId = owner.Request.TraceId,
                target = owner.Request.Target,
                game = game.Id,
                rounds,
                played,
                boardCaptureOnly,
                boardsCaptured,
                roundsVerified,
                returnedFromRounds,
                guided,
                idleVerified,
                finished,
                lastOutcome,
                playFailure,
                reason,
                potionStock = readPotionStock is null ? null : new { before = StockEvidence(before), after = StockEvidence(afterStock), usableDelta = delta },
                graphs = Graphs,
                events
            });
        }
        var state = owner.Input?.RecoveryRequired == true ? OperationState.CleanupFailed :
            token.IsCancellationRequested ? OperationState.Cancelled :
            finished && idleVerified && playFailure is null && returnedFromRounds == rounds ? OperationState.Completed :
            idleVerified ? OperationState.Failed : OperationState.Interrupted;
        var message = (boardCaptureOnly ? $"{game.Name}: captured {boardsCaptured} of {rounds} requested boards. " :
            $"{game.Name}: verified {roundsVerified} of {rounds} requested round outcome(s). ") +
            (idleVerified ? "Native Idle verified." : "Idle unverified.") +
            (state == OperationState.Completed ? "" : $" ({playFailure ?? reason})");
        return new(state, message, [report]);
    }

    private static object? StockEvidence(W101PotionSnapshot? stock) => stock is null ? null : new
    {
        stock.Usable,
        stock.Capacity,
        stock.Exact,
        stock.Source,
        stock.ObservedUtcTicks,
        stock.WizardId,
        stock.ImageSha256
    };
}
