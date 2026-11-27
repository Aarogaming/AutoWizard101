namespace ProjectMaelstrom.Utilities;

/// <summary>Transports belong to the current scheduler owner. Observation binds
/// actual image evidence, and dispatch must recheck ready before input down.</summary>
internal sealed record W101FairgroundsVisitRuntime(Func<bool> Ready, Func<double> Clock,
    Func<OperationContext, RoutineBinding, string, CancellationToken, Task<ModuleVisualRecognition>> Observe,
    Func<OperationContext, ModuleDecision, ModuleVisualRecognition, Func<bool>, CancellationToken, Task<RoutineReceipt>> Dispatch,
    Func<OperationContext, CancellationToken, Task<OperationOutcome>> EnsureIdle,
    Func<string, CancellationToken, Task<bool>>? Resume = null,
    Func<OperationContext, double, CancellationToken, Task<int>>? CaptureConjuration = null,
    Func<OperationContext, CancellationToken, Task<bool?>>? ReadLoading = null,
    W101QuickRefillRuntime? QuickRefill = null,
    W101FairgroundsBoardCapture? BoardCapture = null,
    Func<bool>? VerifyConjurationGameplay = null,
    Func<int, CancellationToken, Task>? DelayTransition = null,
    bool NaturalFinish = false,
    Func<bool>? VerifyDiegoJump = null,
    Func<OperationContext, string, CancellationToken, Task<W101FairgroundsUiScene?>>? SurveyUiTree = null);

internal sealed record W101QuickRefillRuntime(
    Func<OperationContext, CancellationToken, Task<W101PotionSnapshot?>> ReadPotions,
    Func<W101ConjurationMatch.LevelStop?> StopEvidence,
    int? RequestedStopLevel = null, bool RequireRefill = true);

internal enum FairgroundsGuidedPhase { None, Start, Finish }

internal sealed record W101FairgroundsBoardCapture(W101FairgroundsGame Game,
    Func<OperationContext, double, CancellationToken, Task<int>>? Record, Func<bool?>? Outcome = null,
    bool WaitForBoard = false, bool RecoveryOnly = false, FairgroundsGuidedPhase Guided = FairgroundsGuidedPhase.None,
    int Rounds = 1);

/// <summary>One owned fairgrounds entry and dismissal. The adapter must supply
/// a recognized close control before dismissal and verify Idle in a newer frame.</summary>
internal static class W101FairgroundsVisit
{
    private const int MaximumTransitionRetries = 24;

    private sealed record LoadingTransitionFailure(string Stage, int Retries, bool VisualLoadingObserved, bool BackendLoadingConfirmed);

    internal const string Id = "w101.fairgrounds.visit";
    internal const string CloseControl = "fairgrounds.selector.close";
    internal const string ConjurationControl = "fairgrounds.selector.conjuration";
    internal const string ConjurationPlayControl = "fairgrounds.conjuration.play";
    internal const string ConjurationCloseControl = "fairgrounds.conjuration.close";
    internal const string ConjurationRewardControl = "fairgrounds.conjuration.continue-rewards";
    internal static readonly ModuleAction Open = new("game.interact", "keyboard-pulse", "X", 40, "w101.interaction");
    internal static readonly ModuleAction Close = new("fairgrounds.close", "verified-control-click", null, 80, CloseControl);
    internal static readonly ModuleAction ResumeSorcery = new("fairgrounds.sorcery-stones.resume", "keyboard-pulse", "P", 40,
        "fairgrounds.sorcery-stones.pause-banner");
    internal static readonly ModuleAction SelectConjuration = new("fairgrounds.select-conjuration", "verified-control-click", null, 80, ConjurationControl);
    internal static readonly ModuleAction PlayConjuration = new("fairgrounds.play-conjuration", "verified-control-click", null, 80, ConjurationPlayControl);
    internal static readonly ModuleAction CloseConjuration = new("fairgrounds.close-conjuration", "verified-control-click", null, 80, ConjurationCloseControl);
    internal static readonly ModuleAction ContinueConjurationRewards = new("fairgrounds.continue-conjuration-rewards", "verified-control-click", null, 80,
        ConjurationRewardControl);
    internal static readonly ModuleAction SelectPotionMotion = W101FairgroundsGame.PotionMotion.Select;
    internal static readonly ModuleAction PlayPotionMotion = W101FairgroundsGame.PotionMotion.Play;
    internal static readonly ModuleAction ClosePotionMotion = W101FairgroundsGame.PotionMotion.Close;
    internal static readonly ModuleAction ContinuePotionMotionRewards = W101FairgroundsGame.PotionMotion.ContinueRewards;

    internal static (System.Drawing.PointF Play, System.Drawing.PointF Close, System.Drawing.PointF PlayAgain) SharedNormalizedLayout() =>
        MaelstromUnifiedHost.SharedFairgroundsButtonsNormalized();

    internal static MaelstromUnifiedHost.SensorVoteSummary VerifyChannelAgreement(bool? backendLoading, bool visualLoading) =>
        MaelstromUnifiedHost.VoteSensorChannels(
            backendLoading is null ? "Unknown" : backendLoading.Value ? "Loading" : "Idle",
            visualLoading ? "Loading" : "Idle");

    internal static PreparedDeckJob Prepare(WizwalkerTarget target, Size geometry, W101FairgroundsVisitRuntime runtime)
    {
        if (target.Handle == 0 || target.ProcessId <= 0 || target.StartedUtcTicks <= 0 || !ModuleRecognition.ValidGeometry(geometry))
            throw new ArgumentException("A fairgrounds visit requires a complete target and capture geometry.");
        var request = new OperationRequest(Guid.NewGuid().ToString("N"), Id, "selector-visit-v1", 65, true,
            "pid-" + target.ProcessId + "-start-" + target.StartedUtcTicks, new Dictionary<string, string>());
        return new(request, (owner, token) => RunOwnedAsync(owner, geometry, runtime, token));
    }

    internal static async Task<OperationOutcome> RunOwnedAsync(OperationContext owner, Size geometry,
        W101FairgroundsVisitRuntime runtime, CancellationToken token)
    {
        var binding = new RoutineBinding(owner.Request.Target, $"capture-{geometry.Width}x{geometry.Height}", Id + "." + owner.Request.Id);
        var frames = new List<object>();
        var receipts = new List<RoutineReceipt>();
        var selectorVerified = false;
        var selectorDismissed = false;
        var idleVerified = false;
        var disconnected = false;
        LoadingTransitionFailure? loadingTransitionFailure = null;
        var captureCount = 0;
        W101PotionSnapshot? beforePotions = null, afterPotions = null;
        string? refillStatus = null;
        var rewardsContinued = false;
        W101IdleFailsafeResult? idle = null;
        var report = Path.Combine(owner.Directory, "fairgrounds-visit.json");
        var game = runtime.BoardCapture?.Game;
        var guided = runtime.BoardCapture?.Guided ?? FairgroundsGuidedPhase.None;
        var recordBoard = runtime.BoardCapture?.Record ?? runtime.CaptureConjuration;
        var inspectInstructions = runtime.BoardCapture is { Record: null } && guided == FairgroundsGuidedPhase.None;
        var recoveryOnly = runtime.BoardCapture?.RecoveryOnly == true;
        var captureGame = recordBoard is not null || inspectInstructions || guided != FairgroundsGuidedPhase.None;
        var visitMode = runtime.QuickRefill is { } configuredRefill
            ? configuredRefill.RequireRefill ? "refill" : "target-level"
            : runtime.VerifyDiegoJump is not null ? "diego-jump-trial"
            : runtime.VerifyConjurationGameplay is not null || runtime.BoardCapture?.Outcome is not null ? "gameplay"
            : guided == FairgroundsGuidedPhase.Start ? "guided-start"
            : guided == FairgroundsGuidedPhase.Finish ? "guided-finish"
            : recoveryOnly ? "recovery-only"
            : inspectInstructions ? "instructions-capture"
            : captureGame ? "board-capture" : "selector-check";
        string? gameFailure = null;
        var gamePrefix = game?.Id ?? "conjuration";
        var instructionsScene = game?.Instructions ?? W101ConjurationInstructions.Scene;
        var boardScene = game?.Board ?? W101ConjurationInstructions.BoardScene;
        var scoresScene = game?.Scores ?? W101ConjurationInstructions.ScoresScene;
        var rewardsScene = game?.Rewards ?? W101ConjurationInstructions.RewardsScene;
        var selectGame = game?.Select ?? SelectConjuration;
        var playGame = game?.Play ?? PlayConjuration;
        var closeGame = game?.Close ?? CloseConjuration;
        var rewardsContinue = game?.ContinueRewards ?? ContinueConjurationRewards;
        bool boardVerified = false;
        bool instructionsVerified = false;
        bool playDispatched = false;
        var roundsPlayed = 0;

        bool Ready() => !token.IsCancellationRequested && loadingTransitionFailure is null && owner.Input is { CanDispatch: true } &&
            ReferenceEquals(owner.Input, GameInputLease.Current) && runtime.Ready();
        bool Usable(ModuleVisualRecognition frame) => Ready() && ModuleRecognition.AsObservation(frame, binding, geometry,
            runtime.Clock(), true, true, true).Observation.Fresh;
        static bool Selector(ModuleVisualRecognition frame) =>
            frame.Scene is W101FairgroundsSelector.Scene or "NativeIdle" && frame.VisualFacts.Contains(W101FairgroundsSelector.VisibleFact);
        static bool AtSigil(ModuleVisualRecognition frame) => frame.Scene is "OutsideCandidate" or "NativeIdle" &&
            frame.VisualFacts.Contains(W101MenuRecognition.FairgroundsPromptFact) && !Selector(frame);
        OperationOutcome Finish(string reason)
        {
            var sessionOutcome = disconnected ? "inactivity-disconnected" :
                loadingTransitionFailure is not null ? "loading-transition-unverified" : null;
            if (disconnected) reason = "Wizard101 showed an inactivity disconnect. Visit stopped for user review.";
            else if (loadingTransitionFailure is { } stalled)
                reason = $"Could not verify Wizard101 leaving loading during {stalled.Stage}. Visit stopped without another input.";
            var handoff = guided == FairgroundsGuidedPhase.Start && playDispatched && boardVerified;
            var state = owner.Input?.RecoveryRequired == true ? OperationState.CleanupFailed :
                token.IsCancellationRequested ? OperationState.Cancelled : !Ready() ? OperationState.Interrupted :
                (guided == FairgroundsGuidedPhase.Start ? handoff : idleVerified) ? OperationState.Completed : OperationState.Failed;
            bool? gameOutcome = visitMode == "gameplay"
                ? playDispatched && (runtime.VerifyConjurationGameplay?.Invoke() ?? runtime.BoardCapture?.Outcome?.Invoke()) == true
                : null;
            bool? diegoJumpVerified = runtime.VerifyDiegoJump is { } verifyJump ? playDispatched && verifyJump() : null;
            if (state == OperationState.Completed)
            {
                if (gameFailure is not null)
                {
                    state = OperationState.Failed;
                    reason = $"{gameFailure} Native Idle verified.";
                }
                else if (diegoJumpVerified is { } jumpVerified)
                {
                    if (!jumpVerified) state = OperationState.Failed;
                    reason = jumpVerified ? "Dueling Diego jump and landing verified. Native Idle verified." :
                        "Dueling Diego jump or landing unverified. Native Idle verified.";
                }
                else if (visitMode == "gameplay")
                {
                    if (gameOutcome != true) state = OperationState.Failed;
                    var outcome = gameOutcome == true ? "verified" : "unverified";
                    reason = game == W101FairgroundsGame.DuelingDiego && gameOutcome == true
                        ? "Dueling Diego reached a natural result. Native Idle verified."
                        : $"{game?.Name ?? W101FairgroundsGame.Conjuration.Name} gameplay outcome {outcome}. Native Idle verified.";
                }
                else if (inspectInstructions)
                {
                    if (!instructionsVerified) state = OperationState.Failed;
                    reason = instructionsVerified ? $"{game!.Name} instructions captured. Native Idle verified." :
                        $"{game!.Name} instructions were unverified. Native Idle verified.";
                }
                else if (visitMode == "board-capture")
                {
                    var captured = captureCount > 0 && (game is null || boardVerified);
                    if (!captured) state = OperationState.Failed;
                    var name = game?.Name ?? W101FairgroundsGame.Conjuration.Name;
                    reason = captured ? $"{name} board captured. Native Idle verified." :
                        $"No fresh {name} board was captured during this visit. Native Idle verified.";
                }
                else if (visitMode == "selector-check")
                {
                    reason = "Fairgrounds selector checked. Native Idle verified.";
                }
            }
            var potionMotionOutcome = game == W101FairgroundsGame.PotionMotion ? gameOutcome : null;
            bool idleRecoveryPending = !idleVerified && !handoff && receipts.Any(receipt => receipt.Accepted || !receipt.InputReleased);
            GameExperiments.WriteAtomic(report, new
            {
                selectorVerified, selectorDismissed, idleVerified, captureCount, boardVerified, instructionsVerified, game = game?.Id,
                visitMode, handoff, gameOutcome, potionMotionOutcome, diegoJumpVerified, sessionOutcome, loadingTransitionFailure,
                idleRecoveryPending, reason, frames, receipts, idle
            });
            var match = Path.Combine(owner.Directory, "conjuration-match.json");
            var artifacts = new List<string> { report };
            if (game is not null)
            {
                var burst = Path.Combine(owner.Directory, game.Id + "-board", game.Id + "-burst.json");
                if (File.Exists(burst)) artifacts.Add(burst);
            }
            else if (runtime.CaptureConjuration is not null && File.Exists(Path.Combine(owner.Directory, "conjuration-burst.json")))
                artifacts.Add(Path.Combine(owner.Directory, "conjuration-burst.json"));
            if (File.Exists(match)) artifacts.Add(match);
            var drag = Path.Combine(owner.Directory, W101PotionMotionTrial.ReportName);
            if (File.Exists(drag)) artifacts.Add(drag);
            var swap = Path.Combine(owner.Directory, W101SorceryStonesTrial.ReportName);
            if (File.Exists(swap)) artifacts.Add(swap);
            var jump = Path.Combine(owner.Directory, W101DuelingDiegoJump.ReportName);
            if (File.Exists(jump)) artifacts.Add(jump);
            var diegoRun = Path.Combine(owner.Directory, W101DuelingDiegoPlay.ReportName);
            if (File.Exists(diegoRun)) artifacts.Add(diegoRun);
            var diegoResult = Path.Combine(owner.Directory, W101DuelingDiegoPlay.ResultImage);
            if (File.Exists(diegoResult)) artifacts.Add(diegoResult);
            if (runtime.QuickRefill is { } refill)
            {
                var refillReport = Path.Combine(owner.Directory, W101ConjurationRefill.ReportName);
                var stop = refill.StopEvidence();
                GameExperiments.WriteAtomic(refillReport, new { status = refillStatus ?? "interrupted", stop,
                    requestedStopLevel = refill.RequestedStopLevel, before = beforePotions, after = afterPotions,
                    rewardsContinued, idleVerified });
                artifacts.Add(refillReport);
                bool verified = refill.RequireRefill
                    ? refillStatus is "refilled" or "already-full"
                    : refillStatus == "target-reached";
                if (state == OperationState.Completed && !verified)
                    state = OperationState.Failed;
            }
            return new(state, reason, artifacts.ToArray());
        }
        async Task<ModuleVisualRecognition?> Observe(string stage, double after = -1)
        {
            ModuleVisualRecognition seen;
            try
            {
                if (!Ready() && (runtime.Resume is not { } resume || !await resume(stage, token).ConfigureAwait(false))) return null;
                if (!Ready()) return null;
                try { seen = await runtime.Observe(owner, binding, stage, token).ConfigureAwait(false); }
                catch (Exception error) when (error is (IOException or InvalidOperationException) && !Ready() && runtime.Resume is not null)
                {
                    if (!await runtime.Resume(stage + "-capture", token).ConfigureAwait(false) || !Ready()) return null;
                    seen = await runtime.Observe(owner, binding, stage + "-resumed", token).ConfigureAwait(false);
                }
                if (!Ready() && runtime.Resume is { } resumeAfterCapture)
                {
                    if (!await resumeAfterCapture(stage + "-check", token).ConfigureAwait(false) || !Ready()) return null;
                    seen = await runtime.Observe(owner, binding, stage + "-after-focus", token).ConfigureAwait(false);
                }
            }
            catch (Exception error) when (error is IOException or InvalidOperationException or OperationCanceledException)
            {
                if (frames.Count < 48) frames.Add(new { stage, error = error.Message });
                return null;
            }
            var checkedMs = runtime.Clock();
            var ready = Ready();
            var fresh = ModuleRecognition.AsObservation(seen, binding, geometry, checkedMs, ready, true, ready).Observation.Fresh;
            var newerThanReceipt = seen.Frame.CapturedMs > after;
            if (frames.Count < 48 || seen.Scene is not ("Unknown" or "Loading"))
                frames.Add(new { stage, seen.Frame, seen.Scene, seen.Reason, seen.VisualFacts, seen.Controls,
                    checkedMs = double.IsFinite(checkedMs) ? checkedMs : (double?)null,
                    ageMs = double.IsFinite(checkedMs) ? checkedMs - seen.Frame.CapturedMs : (double?)null, ready, fresh, newerThanReceipt });
            if (!newerThanReceipt || !fresh || !ready) return null;
            disconnected = seen.Scene == W101DisconnectDialog.Scene;
            if (game is not null && seen.Scene == boardScene) boardVerified = true;
            return disconnected ? null : seen;
        }
        async Task<RoutineReceipt?> Apply(ModuleAction action, ModuleVisualRecognition seen)
        {
            if (!Usable(seen)) return null;
            var decision = new ModuleDecision(Id, action.ActionId, "fresh-verified-fairgrounds-state",
                Guid.NewGuid().ToString("N"), action.ActionId, action);
            var receipt = await runtime.Dispatch(owner, decision, seen, () => Usable(seen), token).ConfigureAwait(false);
            receipts.Add(receipt);
            if (!receipt.InputReleased || receipt.ProposalId != decision.ProposalId || receipt.ActionId != action.ActionId)
            {
                owner.Input!.RequireRecovery("Fairgrounds input release was not verified for the current proposal.");
                return null;
            }
            return receipt.Accepted && double.IsFinite(receipt.TimeMs) && receipt.TimeMs >= seen.Frame.CapturedMs ? receipt : null;
        }

        async Task<double?> ApplyExit(ModuleAction action, ModuleVisualRecognition panel)
        {
            var previousReceipts = receipts.Count;
            if (await Apply(action, panel).ConfigureAwait(false) is { } accepted) return accepted.TimeMs;
            if (token.IsCancellationRequested || owner.Input?.RecoveryRequired == true || receipts.Count == previousReceipts)
                return null;
            // A rejected transport receipt can still leave the panel dismissed.
            // Require a fresh successor scene without issuing a second click.
            var receipt = receipts[^1];
            return double.IsFinite(receipt.TimeMs) && receipt.TimeMs >= panel.Frame.CapturedMs ? receipt.TimeMs : null;
        }

        async Task<ModuleVisualRecognition?> ObserveTransition(string stage, double after = -1,
            Func<ModuleVisualRecognition, bool>? predecessor = null)
        {
            var readLoading = runtime.ReadLoading;
            var attempt = 0;
            var unchanged = 0;
            var pendingFile = Path.Combine(owner.Directory, gamePrefix + "-pause.json");
            var wasLoading = false;
            var clientLoading = false;
            var visualLoadingPending = false;
            string? pendingScene = null;
            IDisposable? paused = null;
            try
            {
                while (!token.IsCancellationRequested)
                {
                    var suffix = attempt == 0 ? stage : $"{stage}-{attempt}";
                    var seen = await Observe(suffix, after).ConfigureAwait(false);
                    if (!clientLoading && seen is { Scene: not ("Unknown" or "Loading") } &&
                        (predecessor is null || !predecessor(seen) || ++unchanged >= 5))
                    {
                        if (pendingScene is not null)
                            GameExperiments.WriteAtomic(pendingFile, new { state = "ready", stage, scene = seen.Scene });
                        return seen;
                    }
                    if (disconnected) return null;
                    // NORMAL mode: an alt-tab or desktop activity pauses the transition; resume after the
                    // wrapper's quiet-focus countdown instead of abandoning the cycle.
                    if (!Ready() && (runtime.Resume is not { } resumeTransition ||
                        !await resumeTransition(suffix + "-resume", token).ConfigureAwait(false) || !Ready())) return null;
                    visualLoadingPending |= seen?.Scene == "Loading";
                    var retryLimit = readLoading is null ? 7 : MaximumTransitionRetries;
                    if ((readLoading is null || game is not null || clientLoading || visualLoadingPending) && attempt >= retryLimit)
                    {
                        if (clientLoading || visualLoadingPending)
                            loadingTransitionFailure = new(stage, attempt, visualLoadingPending, clientLoading);
                        return null;
                    }
                    if (readLoading is not null)
                    {
                        paused ??= owner.FocusBudget?.Pause();
                        var scene = clientLoading ? "Loading" : seen?.Scene ?? "Unreadable";
                        wasLoading |= scene == "Loading";
                        if (scene != pendingScene)
                        {
                            pendingScene = scene;
                            GameExperiments.WriteAtomic(pendingFile, new
                            {
                                state = "paused", stage, scene,
                                message = scene == "Loading" ? "Waiting for Wizard101 to load." : "Requested refresh. Retrying the observation."
                            });
                        }
                        var refreshImmediately = false;
                        if ((clientLoading || seen?.Scene is null or "Unknown" or "Loading") && attempt is 0 or 3 or 8 or 16)
                        {
                            var backend = await readLoading(owner, token).ConfigureAwait(false);
                            refreshImmediately = wasLoading && backend == false;
                            if (backend is { } loading) wasLoading = clientLoading = loading;
                            if (backend == false) visualLoadingPending = false;
                            if (refreshImmediately) after = Math.Max(after, runtime.Clock());
                            frames.Add(new { stage = suffix + "-client-loading", loading = backend, refreshImmediately });
                        }
                        if (!Ready()) return null;
                        if (!refreshImmediately)
                        {
                            var delayMs = Math.Min(2500, 750 + attempt * 250);
                            await (runtime.DelayTransition?.Invoke(delayMs, token) ?? Task.Delay(delayMs, token)).ConfigureAwait(false);
                        }
                    }
                    attempt++;
                }
            }
            finally { paused?.Dispose(); }
            return null;
        }

        var initial = !captureGame
            ? await Observe("before-open").ConfigureAwait(false)
            : await ObserveTransition("before-open").ConfigureAwait(false);
        if (initial is not { } start)
            return Finish("Fresh fairgrounds sigil prompt was unavailable.");
        if (guided == FairgroundsGuidedPhase.Finish)
        {
            if (start.Scene == scoresScene || start.Scene == rewardsScene)
                return await CloseGameAndRestoreIdle(start).ConfigureAwait(false);
            return Finish("Waiting for a verified minigame result. No closure input was sent.");
        }
        if (recoveryOnly)
        {
            if (AtSigil(start)) return await RestoreIdle(start).ConfigureAwait(false);
            if (Selector(start)) return await DismissSelector(start).ConfigureAwait(false);
            if (start.Scene == instructionsScene || start.Scene == boardScene || start.Scene == scoresScene ||
                start.Scene == rewardsScene || IsSorceryPaused(start))
                return await CloseGameAndRestoreIdle(start).ConfigureAwait(false);
            return Finish("Fairgrounds recovery needs a verified panel or sigil.");
        }
        if (runtime.QuickRefill is { } quick && AtSigil(start))
        {
            var baseline = await quick.ReadPotions(owner, token).ConfigureAwait(false);
            beforePotions = baseline is { Exact: true } ? baseline with { VisitId = owner.Request.Id } : null;
            if (quick.RequireRefill && (beforePotions is null || beforePotions.Usable >= beforePotions.Capacity))
            {
                refillStatus = beforePotions is null ? "baseline-unavailable" : "already-full";
                return await RestoreIdle(start).ConfigureAwait(false);
            }
            if (await ObserveTransition("quick-refill-before-open", start.Frame.CapturedMs).ConfigureAwait(false) is not { } fresh || !AtSigil(fresh))
                return Finish("Conjuration lost its verified starting point.");
            start = fresh;
        }
        return await ContinueFrom(start).ConfigureAwait(false);

        // Continue the cycle from any verified screen; also used to start the next round from the sigil.
        async Task<OperationOutcome> ContinueFrom(ModuleVisualRecognition start)
        {
        if (captureGame && start.Scene == instructionsScene)
            return await CaptureOrCloseInstructions(start).ConfigureAwait(false);
        if (captureGame && (start.Scene == scoresScene || start.Scene == boardScene || start.Scene == rewardsScene || IsSorceryPaused(start)))
        {
            if (guided == FairgroundsGuidedPhase.Start)
                return Finish("Guided learning needs a fresh minigame start. The current game was left open.");
            return await CloseGameAndRestoreIdle(start).ConfigureAwait(false);
        }
        var panel = start;
        if (!Selector(start))
        {
            if (!AtSigil(start)) return Finish("Fresh fairgrounds sigil prompt was unavailable.");
            var actionsBeforeOpen = receipts.Count;
            var opened = await Apply(Open, start).ConfigureAwait(false);
            if (opened is null && receipts.Count == actionsBeforeOpen && Ready() &&
                await ObserveTransition("before-open-refresh", start.Frame.CapturedMs).ConfigureAwait(false) is { } refreshed && AtSigil(refreshed))
                opened = await Apply(Open, refreshed).ConfigureAwait(false);
            if (captureGame && opened is null && receipts.Count > actionsBeforeOpen &&
                receipts[^1] is { Accepted: false, InputReleased: true, TimeMs: var rejectedAt } &&
                Ready() && await ObserveTransition("before-open-recheck", rejectedAt, AtSigil).ConfigureAwait(false) is { } rechecked)
            {
                if (Selector(rechecked)) panel = rechecked;
                else if (AtSigil(rechecked)) opened = await Apply(Open, rechecked).ConfigureAwait(false);
            }
            if (!Selector(panel))
            {
                if (opened is null)
                    return Finish("Selector interaction was not confirmed by the transport.");
                var current = !captureGame
                    ? await Observe("after-open", opened.TimeMs).ConfigureAwait(false)
                    : await ObserveTransition("after-open", opened.TimeMs, AtSigil).ConfigureAwait(false);
                if (current is null || !Selector(current))
                    return Finish("Selector was not independently observed after X.");
                panel = current;
            }
        }
        selectorVerified = true;

        if (captureGame && HasControl(panel, selectGame))
        {
            if (await Apply(selectGame, panel).ConfigureAwait(false) is not { } selected)
            {
                if (await ObserveTransition("selector-recovery", panel.Frame.CapturedMs).ConfigureAwait(false) is { } openSelector && Selector(openSelector))
                {
                    gameFailure = "Minigame selection was not confirmed by the transport.";
                    return await DismissSelector(openSelector).ConfigureAwait(false);
                }
                return Finish("Minigame selection was not confirmed by the transport.");
            }
            var seen = await ObserveTransition(gamePrefix + "-instructions", selected.TimeMs, Selector).ConfigureAwait(false);
            if (seen?.Scene == instructionsScene)
                return await CaptureOrCloseInstructions(seen).ConfigureAwait(false);
            if (seen is not null && Selector(seen))
            {
                if (game is null && HasControl(seen, selectGame) &&
                    await Apply(selectGame, seen).ConfigureAwait(false) is { } retried)
                {
                    seen = await ObserveTransition("conjuration-instructions-retry", retried.TimeMs, Selector).ConfigureAwait(false);
                    if (seen?.Scene == instructionsScene)
                        return await CaptureOrCloseInstructions(seen).ConfigureAwait(false);
                }
                if (seen is not null && Selector(seen))
                {
                    gameFailure = "Minigame instructions were not verified after selection.";
                    return await DismissSelector(seen).ConfigureAwait(false);
                }
            }
            return Finish("Minigame instructions were not verified after selection.");
        }
        if (captureGame) gameFailure = "The requested minigame tile was not verified in the selector.";
        return await DismissSelector(panel).ConfigureAwait(false);
        }

        static bool HasControl(ModuleVisualRecognition panel, ModuleAction action) =>
            panel.Controls.Any(control => control.ControlId == action.ControlId);

        async Task<OperationOutcome> CaptureOrCloseInstructions(ModuleVisualRecognition instructions)
        {
            instructionsVerified = HasControl(instructions, closeGame);
            if (inspectInstructions)
            {
                // Read every page: follow the shared next-page arrow (each page is saved as evidence), then close.
                for (var page = 2; page <= 6 && game is not null && HasControl(instructions, game.NextPage) && Ready(); page++)
                {
                    if (await Apply(game.NextPage, instructions).ConfigureAwait(false) is not { } turned) break;
                    if (await ObserveTransition($"{gamePrefix}-instructions-page-{page}", turned.TimeMs).ConfigureAwait(false) is not { } next ||
                        next.Scene != instructionsScene) break;
                    instructions = next;
                }
                return await CloseGameAndRestoreIdle(instructions).ConfigureAwait(false);
            }
            if (runtime.QuickRefill is { RequireRefill: true } && beforePotions is null)
                return await CloseGameAndRestoreIdle(instructions).ConfigureAwait(false);
            if (game == W101FairgroundsGame.SorceryStones && HasControl(instructions, playGame) && instructionsVerified)
            {
                var confirmed = await ObserveTransition(gamePrefix + "-play-confirmation", instructions.Frame.CapturedMs).ConfigureAwait(false);
                if (confirmed is null) return Finish("A fresh Sorcery Stones instructions frame was unavailable.");
                if (confirmed.Scene != instructionsScene ||
                    !W101FairgroundsRuntime.StableControl(instructions, confirmed, playGame.ControlId) ||
                    !W101FairgroundsRuntime.StableControl(instructions, confirmed, closeGame.ControlId))
                {
                    gameFailure = "Sorcery Stones Play and Close did not agree on fresh instructions frames.";
                    if (AtSigil(confirmed)) return await RestoreIdle(confirmed).ConfigureAwait(false);
                    if (Selector(confirmed)) return await DismissSelector(confirmed).ConfigureAwait(false);
                    if (confirmed.Scene == instructionsScene || confirmed.Scene == boardScene ||
                        confirmed.Scene == scoresScene || confirmed.Scene == rewardsScene)
                        return await CloseGameAndRestoreIdle(confirmed).ConfigureAwait(false);
                    return Finish(gameFailure);
                }
                instructions = confirmed;
            }
            if (HasControl(instructions, playGame) && (game is null || HasControl(instructions, closeGame)))
            {
                var beforePlay = receipts.Count;
                if (await Apply(playGame, instructions).ConfigureAwait(false) is not { } played)
                {
                    gameFailure = "Minigame Play was not verified.";
                    if (token.IsCancellationRequested || owner.Input?.RecoveryRequired == true)
                        return Finish(gameFailure);

                    var boundary = instructions.Frame.CapturedMs;
                    if (receipts.Count > beforePlay && double.IsFinite(receipts[^1].TimeMs))
                        boundary = Math.Max(boundary, receipts[^1].TimeMs);
                    var reconciled = await ObserveTransition(gamePrefix + "-play-reconcile", boundary).ConfigureAwait(false);
                    if (reconciled is not null && AtSigil(reconciled)) return await RestoreIdle(reconciled).ConfigureAwait(false);
                    if (reconciled is not null && Selector(reconciled)) return await DismissSelector(reconciled).ConfigureAwait(false);
                    if (guided == FairgroundsGuidedPhase.Start && reconciled?.Scene == boardScene)
                        return Finish("Play changed the board but its input receipt was unverified. The current game was left open.");
                    if (reconciled is not null && (reconciled.Scene == instructionsScene || reconciled.Scene == boardScene ||
                        reconciled.Scene == scoresScene || reconciled.Scene == rewardsScene))
                        return await CloseGameAndRestoreIdle(reconciled).ConfigureAwait(false);
                    return Finish(gameFailure);
                }
                playDispatched = true;
                var after = played.TimeMs;
                var requireBoardExit = game == W101FairgroundsGame.SorceryStones;
                if (requireBoardExit || runtime.BoardCapture?.WaitForBoard == true)
                {
                    var startBoard = await ObserveTransition(gamePrefix + "-before-recording", after,
                        seen => seen.Scene == instructionsScene || Selector(seen) ||
                            requireBoardExit && (IsSorceryPaused(seen) || seen.Scene == boardScene && !HasControl(seen, closeGame))).ConfigureAwait(false);
                    if (startBoard is not null && IsSorceryPaused(startBoard))
                    {
                        if (await Apply(ResumeSorcery, startBoard).ConfigureAwait(false) is not { } resumed)
                        {
                            gameFailure = "Sorcery Stones resume was unverified.";
                            var boundary = receipts.Count > 0 ? Math.Max(after, receipts[^1].TimeMs) : after;
                            var current = await ObserveTransition(gamePrefix + "-resume-reconcile", boundary).ConfigureAwait(false);
                            if (current is not null && (current.Scene == boardScene || current.Scene == scoresScene ||
                                current.Scene == rewardsScene || IsSorceryPaused(current)))
                                return await CloseGameAndRestoreIdle(current).ConfigureAwait(false);
                            return Finish(gameFailure);
                        }
                        startBoard = await ObserveTransition(gamePrefix + "-after-resume", resumed.TimeMs,
                            seen => IsSorceryPaused(seen) || seen.Scene == boardScene && !HasControl(seen, closeGame)).ConfigureAwait(false);
                        if (startBoard is not null && IsSorceryPaused(startBoard))
                        {
                            gameFailure = "Sorcery Stones still showed Pause after the resume input.";
                            return await CloseGameAndRestoreIdle(startBoard).ConfigureAwait(false);
                        }
                    }
                    if (startBoard is not null && AtSigil(startBoard)) return await RestoreIdle(startBoard).ConfigureAwait(false);
                    if (startBoard is not null && Selector(startBoard)) return await DismissSelector(startBoard).ConfigureAwait(false);
                    if (startBoard?.Scene is { } startScene &&
                        (startScene == instructionsScene || startScene == scoresScene || startScene == rewardsScene))
                        return await CloseGameAndRestoreIdle(startBoard).ConfigureAwait(false);
                    if (startBoard?.Scene != boardScene) return Finish("A fresh minigame board was unavailable for recording.");
                    if (guided == FairgroundsGuidedPhase.Start)
                    {
                        return Finish("Playable board verified. Controls handed to the player.");
                    }
                    if (requireBoardExit && !HasControl(startBoard, closeGame))
                        return Finish("Sorcery Stones active-board exit was unavailable for recording.");
                    after = startBoard.Frame.CapturedMs;
                }
                if (guided == FairgroundsGuidedPhase.Start)
                    return Finish("Guided learning requires a verified playable board.");
                // Count a round only when this visit actually plays one (not an end screen left from before).
                roundsPlayed++;
                try { captureCount = await recordBoard!(owner, after, token).ConfigureAwait(false); }
                catch (Exception error) when (error is W101CaptureLayoutChangedException or W101ModuleReadinessChangedException &&
                    !token.IsCancellationRequested && owner.Input?.RecoveryRequired != true)
                {
                    gameFailure = "Minigame observation was interrupted.";
                }
                if (runtime.NaturalFinish) after = runtime.Clock();
                if (await ObserveTransition("after-" + gamePrefix, after).ConfigureAwait(false) is { } boardReturn)
                {
                    // Back outside: the sigil prompt can lag the scene by a frame or two; wait for it.
                    if (boardReturn.Scene == "OutsideCandidate" && !AtSigil(boardReturn) &&
                        await ObserveTransition("after-" + gamePrefix + "-sigil", boardReturn.Frame.CapturedMs,
                            seen => seen.Scene == "OutsideCandidate" && !AtSigil(seen)).ConfigureAwait(false) is { } outside)
                        boardReturn = outside;
                    // The game returned to the sigil by itself: the cycle reopens it while rounds are left.
                    if (AtSigil(boardReturn) && game is not null && RoundFinishedReopen())
                        return await ContinueFrom(boardReturn).ConfigureAwait(false);
                    if (AtSigil(boardReturn)) return await RestoreIdle(boardReturn).ConfigureAwait(false);
                    if (Selector(boardReturn)) return await DismissSelector(boardReturn).ConfigureAwait(false);
                    if (runtime.NaturalFinish && (boardReturn.Scene == boardScene || IsSorceryPaused(boardReturn)))
                        return Finish("The minigame is still active. Idle recovery needs a verified exit to the sigil.");
                    // Repeat rounds straight from the end page while more were requested.
                    if (boardReturn.Scene == instructionsScene && RoundFinishedPlayAgain(boardReturn))
                        return await CaptureOrCloseInstructions(boardReturn).ConfigureAwait(false);
                    // Games such as Skull Riders end on a High Scores page with PLAY! and the close X,
                    // which reads as their instructions page; close it like any other end panel.
                    if (boardReturn.Scene == boardScene || boardReturn.Scene == scoresScene || boardReturn.Scene == rewardsScene ||
                        boardReturn.Scene == instructionsScene || IsSorceryPaused(boardReturn))
                        return await CloseGameAndRestoreIdle(boardReturn).ConfigureAwait(false);
                }
                return Finish("Minigame capture ended before a return to the sigil was verified.");
            }
            gameFailure = "The requested minigame Play control was not verified.";
            return await CloseGameAndRestoreIdle(instructions).ConfigureAwait(false);
        }

        // Legacy visit path only (multi-round play now runs through W101FairgroundsRoutineHost and the routine graphs).
        bool RoundFinishedReopen() => roundsPlayed < (runtime.BoardCapture?.Rounds ?? 1) && Ready();

        bool RoundFinishedPlayAgain(ModuleVisualRecognition seen) =>
            roundsPlayed < (runtime.BoardCapture?.Rounds ?? 1) && HasControl(seen, playGame) && Ready();

        bool IsSorceryPaused(ModuleVisualRecognition seen) => game == W101FairgroundsGame.SorceryStones &&
            seen.Scene == SorceryStonesVision.PausedScene;

        async Task<OperationOutcome> CloseGameAndRestoreIdle(ModuleVisualRecognition panel)
        {
            var scores = panel.Scene == scoresScene;
            var rewards = panel.Scene == rewardsScene;
            var label = "after-" + gamePrefix + (scores ? "-scores-close" : rewards ? "-rewards-continue" : "-close");
            var close = rewards ? rewardsContinue : closeGame;
            if (!HasControl(panel, close) || await ApplyExit(close, panel).ConfigureAwait(false) is not { } closedAt)
                return Finish("Minigame closure was not verified.");
            for (int attempt = 0; attempt < (game is null ? 8 : 1); attempt++)
            {
                var stage = attempt == 0 ? label : $"{label}-{attempt}";
                var back = await ObserveTransition(stage, closedAt, seen => seen.Scene == panel.Scene).ConfigureAwait(false);
                if (rewards && back is not null && (AtSigil(back) || Selector(back) ||
                    back.Scene == scoresScene && HasControl(back, closeGame))) rewardsContinued = true;
                // After the rewards panel some games show their PLAY!/close end page: repeat or close it.
                if (rewards && back is not null && back.Scene == instructionsScene && game is not null)
                {
                    if (RoundFinishedPlayAgain(back))
                        return await CaptureOrCloseInstructions(back).ConfigureAwait(false);
                    return await CloseGameAndRestoreIdle(back).ConfigureAwait(false);
                }
                // Some games (Doodle Doug) return from a closed board to their PLAY! page: close that too.
                if (!rewards && !scores && panel.Scene == boardScene && back is not null && back.Scene == instructionsScene && game is not null)
                    return await CloseGameAndRestoreIdle(back).ConfigureAwait(false);
                if (back is not null && AtSigil(back)) return await RestoreIdle(back).ConfigureAwait(false);
                if (back is not null && Selector(back)) return await DismissSelector(back).ConfigureAwait(false);
                if (!scores && back?.Scene == scoresScene)
                    return await CloseGameAndRestoreIdle(back).ConfigureAwait(false);
                if (!rewards && !scores && back?.Scene == rewardsScene)
                    return await CloseGameAndRestoreIdle(back).ConfigureAwait(false);
                if (disconnected || !Ready() || back is { Scene: not "Unknown" }) break;
            }
            return Finish("Minigame dismissal did not return to a recognized selector or sigil.");
        }

        async Task<OperationOutcome> DismissSelector(ModuleVisualRecognition panel)
        {
        // OCR labels identify only the modal. A separate pixel/control reader
        // must verify the close button before any click may be proposed.
        if (game is not null && !HasControl(panel, Close) &&
            await ObserveTransition(gamePrefix + "-selector-recheck", panel.Frame.CapturedMs).ConfigureAwait(false) is { } rechecked &&
            Selector(rechecked)) panel = rechecked;
        if (!panel.Controls.Any(control => control.ControlId == CloseControl))
            return Finish("Selector opened, but its close control was unverified.");
        if (await ApplyExit(Close, panel).ConfigureAwait(false) is not { } closedAt)
            return Finish("Selector dismissal was not confirmed by the transport.");
        if (await ObserveTransition("after-close", closedAt, Selector).ConfigureAwait(false) is not { } outside || !AtSigil(outside))
            return Finish("Selector dismissal lacked a fresh return to the sigil.");
        selectorDismissed = true;
        return await RestoreIdle(outside).ConfigureAwait(false);
        }

        async Task<OperationOutcome> RestoreIdle(ModuleVisualRecognition outside)
        {
            Task<ModuleVisualRecognition?> RecheckSigil(double after) => !captureGame
                ? Observe("after-idle", after)
                : ObserveTransition("after-idle", after, scene => scene.Scene == "OutsideCandidate");
            if (!Usable(outside))
            {
                if (await Observe("before-idle", outside.Frame.CapturedMs).ConfigureAwait(false) is not { } refreshed ||
                    !AtSigil(refreshed)) return Finish("Return to the sigil needs a fresh read before Idle.");
                outside = refreshed;
            }
        if (outside.Scene == "NativeIdle")
        {
                var recheck = await RecheckSigil(outside.Frame.CapturedMs).ConfigureAwait(false);
            if (recheck is null || !AtSigil(recheck)) return Finish("Native Idle recheck could not verify the sigil.");
            if (recheck.Scene == "NativeIdle")
            {
                idleVerified = true;
                return await CompleteIdle().ConfigureAwait(false);
            }
            outside = recheck;
        }

        idle = await W101IdleFailsafe.RunAsync(owner, new(IdleRetries: 1), Ready, (attempt, ct) =>
        {
            var idleDirectory = Path.Combine(owner.Directory, attempt == 0 ? "idle-finalizer" : "idle-finalizer-recheck");
            Directory.CreateDirectory(idleDirectory);
            var child = owner with { Directory = idleDirectory, Request = owner.Request with { Id = Guid.NewGuid().ToString("N") } };
            return runtime.EnsureIdle(child, ct);
        }, null, token).ConfigureAwait(false);
        if (idle.Outcome?.State == OperationState.Completed && idle.SkippedReason is null &&
                await RecheckSigil(outside.Frame.CapturedMs).ConfigureAwait(false) is { Scene: "NativeIdle" } after && AtSigil(after))
            idleVerified = true;
        return idleVerified ? await CompleteIdle().ConfigureAwait(false) :
            Finish("Returned to the sigil; native Idle was not verified.");
        }

        async Task<OperationOutcome> CompleteIdle()
        {
            if (runtime.QuickRefill is not { } refill) return Finish("Return to the sigil and native Idle verified.");
            if (refillStatus == "already-full") return Finish("All potion bottles were already usable. Native Idle verified.");
            if (refill.RequireRefill && beforePotions is null)
            {
                refillStatus = "baseline-unavailable";
                return Finish("Quick Refill needs a verified starting potion count. Native Idle verified.");
            }
            var level = refill.StopEvidence()?.Level;
            bool levelVerified = refill.RequestedStopLevel is { } requested
                ? level == requested
                : level is >= W101ConjurationRefill.StopLevel and <= W101ConjurationRefill.MaximumCloseLevel;
            bool verifyRefill = refill.RequireRefill && levelVerified && rewardsContinued;
            for (int attempt = 0; attempt < 3 && Ready(); attempt++)
            {
                var result = await refill.ReadPotions(owner, token).ConfigureAwait(false);
                if (result is not null) afterPotions = result with { VisitId = owner.Request.Id };
                if (!verifyRefill && afterPotions is { Exact: true }) break;
                if (verifyRefill && W101ConjurationRefill.HasNewUsablePotion(beforePotions, afterPotions))
                {
                    refillStatus = "refilled";
                    return Finish("Quick Refill verified an additional usable potion and native Idle.");
                }
            }
            if (!levelVerified)
            {
                refillStatus = "level-unverified";
                return Finish("Conjuration did not verify its closing level. Native Idle verified.");
            }
            if (!rewardsContinued)
            {
                refillStatus = "rewards-unverified";
                return Finish("Conjuration could not verify Rewards continuation. Native Idle verified.");
            }
            if (!refill.RequireRefill)
            {
                refillStatus = "target-reached";
                return Finish($"Conjuration reached level {level}. Rewards and native Idle verified.");
            }
            if (W101ConjurationRefill.HasNewVisiblePartial(beforePotions, afterPotions))
            {
                refillStatus = "fractional-charge-visible";
                return Finish("Quick Refill saw a partial bottle. Native Idle verified.");
            }
            refillStatus = afterPotions is null ? "result-unavailable" : "no-usable-increase";
            return Finish("Quick Refill could not verify an additional usable potion. Native Idle verified.");
        }
    }
}
