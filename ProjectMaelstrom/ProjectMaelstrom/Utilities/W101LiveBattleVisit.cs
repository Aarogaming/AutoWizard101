using System.Globalization;
using System.Text.Json;

namespace ProjectMaelstrom.Utilities;

internal sealed record W101LiveBattleVisitRuntime(
    Func<OperationContext, CancellationToken, Task<OperationOutcome>> Enter,
    Func<OperationContext, CancellationToken, Task<OperationOutcome>> Battle,
    Func<OperationContext, CancellationToken, Task<OperationOutcome>> Return,
    Func<OperationContext, CancellationToken, Task<OperationOutcome>>? RecoverAtGate = null);

/// <summary>The supervised Twoface's Lair visit. Entry, the existing Battle
/// runner and the walk back borrow one scheduler lease and one control scope.</summary>
internal static class W101LiveBattleVisit
{
    internal const string Id = "w101.twofaces-battle-visit";
    internal const string BattleEndedAtGate = "battle-ended-at-world-gate";
    private const string RecoveryNeeded = "battle-recovery-needed";
    private const string RecoveryReplan = "battle-recovery-replan";
    private const string Version = "w101-twofaces-battle-visit-v2";
    private const int MaximumBattleSessions = 14;

    internal static async Task<OperationReceipt> RunAsync(GameWindow window, string workspace, string wizard, string output,
        bool resumeInterior, bool returnFromGate = false, bool fromMinigame = false, bool fleeActive = false,
        bool captureLoadout = false, bool seaChicken = false, string? planningEvidence = null)
    {
        if (captureLoadout ? wizard.Length != 64 || !wizard.All(Uri.IsHexDigit) :
            !ulong.TryParse(wizard, NumberStyles.None, CultureInfo.InvariantCulture, out var ownerId) || ownerId == 0 ||
            wizard != ownerId.ToString(CultureInfo.InvariantCulture))
            throw new ArgumentException(captureLoadout ? "Supply the verified wizard character key for loadout capture." :
                "Supply the reviewed wizard owner ID.");
        if (Directory.Exists(output) || File.Exists(output)) throw new IOException("Choose a new battle visit directory.");
        var card = seaChicken || fleeActive || captureLoadout || returnFromGate ? null : W101DungeonEntryCard.Load(workspace);
        var target = WizwalkerTarget.FromWindow(window);
        if (!W101UiTreeOperation.SupportsClientImage(target.ImageSha256))
            throw new InvalidOperationException("The combat reader does not support this build.");
        var launch = WizwalkerLaunch.FromWorkspace(workspace) with { Worker = Path.Combine(workspace, "tools", "w101_ui_tree.py") };
        var admission = W101NavigationProbe.Prepare(new(target, true), launch, true, "W", 100).Request;
        var pins = new Dictionary<string, string>(admission.Pins, StringComparer.OrdinalIgnoreCase);
        foreach (var (name, hash) in new[]
        {
            ("w101_combat_reader.py", W101CombatRuntime.FieldReaderSha256), ("w101_duel_reader.py", W101CombatRuntime.DuelReaderSha256),
            ("w101_pose_reader.py", W101UiTreeOperation.PoseReaderSha256),
            ("w101_zone_reader.py", "2c50619b1f004af7acc2e6c159efe4a787cb75b02ea042db38ecf61bbfb4ff13"),
            ("w101_moving_pose.py", "59c279dde2a8e97d03e0fc1823d7fbb85528c85803a9bffc73abec4dd45eb4b6")
        })
        {
            var path = Path.GetFullPath(Path.Combine(Path.GetDirectoryName(launch.Worker)!, name));
            if (!string.Equals(GameExperiments.Digest(path), hash, StringComparison.OrdinalIgnoreCase))
                throw new InvalidDataException("The reviewed Battle dependency changed: " + name);
            pins[path] = hash;
        }
        var reviewer = File.Exists(W101CombatLogReplay.LocalReviewer) ? W101CombatLogReplay.LocalReviewer : null;
        if (reviewer is not null) pins[reviewer] = GameExperiments.Digest(reviewer);
        Func<W101UiTreeResult, bool> landing = seaChicken ? read => W101SeaChickenInterior.IsRecoveryLanding(read, wizard) : IsRecoveryLanding;
        var request = OperationRequestSnapshot.Freeze(admission with
        {
            Operation = captureLoadout ? W101DeckEvidenceVisit.Id : seaChicken ? "w101.sea-chicken-battle" : Id, Version = Version,
            TimeoutSeconds = captureLoadout ? 120 : 1800, Pins = pins, PersistentFocusWait = true
        });
        await using var scheduler = new OperationScheduler(output);
        var operation = scheduler.Submit(request, async (owner, token) =>
        {
            if (seaChicken && !W101SeaChickenInterior.PlanningEvidence(planningEvidence, target, wizard, out var qualification))
                return new OperationOutcome(OperationState.Interrupted, qualification, []);
            var client = GameWindows.ClientSize(target.Window);
            await using var scope = await W101ControlScope.CreateAsync(owner, target.Window, client, token,
                activateWhenQuiet: true, resumable: true).ConfigureAwait(false);
            if (captureLoadout)
                return await W101DeckEvidenceVisit.RunAsync(owner, target, launch, scope, wizard, token).ConfigureAwait(false);
            if (returnFromGate)
                return await W101LiveBattleReturn.RunAsync(owner, target, launch, scope, token, fromWorldGate: true).ConfigureAwait(false);
            var geometry = $"{client.Width}x{client.Height}.client";
            var input = W101CombatInput.ForForegroundVisit(target, geometry, client, scope.Tag, FrameTimeline.TimestampMs);
            if (fleeActive) return await FleeOwnedAsync(owner, target, launch, scope,
                new(target, launch, wizard, geometry, client, scope.Ready, reviewer), input, token).ConfigureAwait(false);
            W101BattleRescue.Encounter? encounter = null;
            async Task<OperationOutcome> ApproachInterior(OperationContext stage, CancellationToken ct)
            {
                var approach = await W101LiveBattleInterior.ApproachAsync(stage, target, launch, scope, card!, wizard, ct).ConfigureAwait(false);
                encounter = approach.Duel;
                return approach.Outcome;
            }
            int focusResumes = 0;
            async Task<bool> Resume(CancellationToken ct) => scope.Ready() ||
                await scope.ResumeWithCountdownAsync(Path.Combine(owner.Directory, $"battle-resume-{++focusResumes:D2}"), ct).ConfigureAwait(false);
            return await RunOwnedAsync(owner, new(
                async (stage, ct) =>
                {
                    if (seaChicken) return await W101SeaChickenInterior.ApproachAsync(stage, target, launch, scope, wizard, ct, planningEvidence).ConfigureAwait(false);
                    if (resumeInterior) return await ApproachInterior(stage, ct).ConfigureAwait(false);
                    if (fromMinigame)
                    {
                        var recovery = await RecoverOutboundOptionsAsync(stage, target, launch, scope, ct).ConfigureAwait(false);
                        if (recovery is { State: not OperationState.Completed }) return recovery;
                        var approachFolder = Directory.CreateDirectory(Path.Combine(stage.Directory, "outbound")).FullName;
                        var outbound = await W101LiveBattleReturn.RunAsync(stage with { Directory = approachFolder }, target, launch, scope, ct,
                            toDungeon: true).ConfigureAwait(false);
                        if (recovery is not null) outbound = outbound with { Artifacts = [.. recovery.Artifacts, .. outbound.Artifacts] };
                        if (outbound.State != OperationState.Completed) return outbound;
                    }
                    var entry = await EnterAsync(stage, target, launch, scope, card!, ct).ConfigureAwait(false);
                    if (entry.State is not (OperationState.Completed or OperationState.Unknown)) return entry;
                    var approach = await ApproachInterior(stage, ct).ConfigureAwait(false);
                    return approach with { Artifacts = [.. entry.Artifacts, .. approach.Artifacts] };
                },
                async (stage, ct) =>
                {
                    if (!seaChicken && encounter is null)
                        return new(OperationState.Interrupted, "named-interior-owned-duel-unverified", []);
                    var reader = new W101LiveBattleReading(target, launch, wizard, geometry, client, scope.Ready, reviewer, rescue: encounter);
                    var turn = W101BattleRescue.CreateRuntime(reader, input, scope, Resume, allowEncounterRecovery: true);
                    var limits = new W101CombatBattleLimits(MaximumTurns: 12, TimeoutSeconds: 540, MaximumReads: 256,
                        TurnLimits: new(TimeoutSeconds: 80, MaximumReads: 40, MaximumAgeMilliseconds: 2000));
                    var battle = encounter?.PrepareBattle(target, turn, limits, pins) ??
                        W101CombatBattleOperation.Prepare(target, true, turn, limits, pins,
                            snapshot => snapshot.PlayerSubjectId is null || snapshot.PlayerSubjectId == wizard);
                    var evidence = new List<string>();
                    for (var attempt = 0; ; attempt++)
                    {
                        var folder = attempt == 0 ? stage.Directory :
                            Directory.CreateDirectory(Path.Combine(stage.Directory, $"resume-round-{attempt:D2}")).FullName;
                        var result = await battle.Execute(stage with { Directory = folder }, ct).ConfigureAwait(false);
                        evidence.AddRange(result.Artifacts);
                        if (VerifiedVictory(result)) return result with { State = OperationState.Completed,
                            Message = "battle-victory-observed", Artifacts = [.. evidence] };
                        if (result.State is OperationState.Cancelled or OperationState.CleanupFailed || ct.IsCancellationRequested)
                            return result with { Artifacts = [.. evidence] };
                        var (pending, nextRound) = await ObservePendingOutcomeAsync(stage with { Directory = folder }, target, launch, reader, input, scope.Ready,
                            Resume, result, canResume: attempt < MaximumBattleSessions - 1, ct, landing, seaChicken).ConfigureAwait(false);
                        evidence.AddRange(pending.Artifacts.Except(result.Artifacts, StringComparer.Ordinal));
                        if (pending.Message == RecoveryNeeded)
                        {
                            var recoveryFolder = Directory.CreateDirectory(Path.Combine(folder, "flee-recovery")).FullName;
                            var recovered = await FleeOwnedAsync(stage with { Directory = recoveryFolder }, target, launch, scope,
                                reader, input, ct, returnToSigil: false, recoveryLanding: landing, interiorZone: seaChicken ? W101SeaChickenInterior.Zone : W101LiveBattleInterior.Zone).ConfigureAwait(false);
                            evidence.AddRange(recovered.Artifacts);
                            if (recovered.Message == RecoveryReplan && attempt < MaximumBattleSessions - 1) continue;
                            return recovered with { Artifacts = [.. evidence] };
                        }
                        if (!nextRound) return pending with { Artifacts = [.. evidence] };
                    }
                },
                async (stage, ct) =>
                {
                    if (seaChicken) return await W101SeaChickenInterior.FinishAsync(stage, target, launch, scope, wizard, true, ct).ConfigureAwait(false);
                    var exit = await W101LiveBattleExit.RunAsync(stage, target, launch, scope, ct).ConfigureAwait(false);
                    if (exit.State != OperationState.Completed) return exit;
                    var returned = await W101LiveBattleReturn.RunAsync(stage, target, launch, scope, ct, fromVerifiedExit: true).ConfigureAwait(false);
                    return returned with { Artifacts = [.. exit.Artifacts, .. returned.Artifacts] };
                },
                (stage, ct) => seaChicken ? W101SeaChickenInterior.FinishAsync(stage, target, launch, scope, wizard, false, ct) : W101LiveBattleReturn.RunAsync(stage, target, launch, scope, ct, fromWorldGate: true)), token, seaChicken).ConfigureAwait(false);
        });

        using var stop = new CancellationTokenSource();
        async Task WatchStopAsync()
        {
            while (!stop.IsCancellationRequested)
            {
                if (File.Exists(Path.Combine(output, "stop.request"))) { operation.Cancel(); return; }
                await Task.Delay(150, stop.Token).ConfigureAwait(false);
            }
        }
        var stopWatch = WatchStopAsync();
        try
        {
            var result = await operation.Completion.ConfigureAwait(false);
            GameExperiments.WriteAtomic(Path.Combine(output, "visit-receipt.json"), result);
            return result;
        }
        finally
        {
            await stop.CancelAsync().ConfigureAwait(false);
            try { await stopWatch.ConfigureAwait(false); }
            catch (OperationCanceledException) when (stop.IsCancellationRequested) { }
        }
    }

    internal static async Task<OperationOutcome> RunOwnedAsync(OperationContext owner, W101LiveBattleVisitRuntime runtime,
        CancellationToken token, bool seaChicken = false)
    {
        OperationOutcome? entry = null, battle = null, returned = null;
        var report = Path.Combine(owner.Directory, seaChicken ? "sea-chicken-visit.json" : "twofaces-visit.json");
        var stage = "admission";
        bool Owned() => owner.Request.WritesGame && !owner.Request.DelegatedInput &&
            owner.Input is { CanDispatch: true } && ReferenceEquals(owner.Input, GameInputLease.Current);
        OperationContext Child(string name)
        {
            var path = Path.Combine(owner.Directory, name);
            Directory.CreateDirectory(path);
            return owner with { Directory = path };
        }
        void Checkpoint(OperationState state, string reason, bool finished)
        {
            var entryMayHaveStarted = entry is { State: OperationState.Completed or OperationState.Unknown } ||
                entry?.Artifacts.Any(path => Path.GetFileName(path) == "sigil-entry.json") == true ||
                File.Exists(Path.Combine(owner.Directory, "01-entry", "sigil-entry.json"));
            var victoryObserved = battle?.State == OperationState.Completed;
            var terminalObserved = victoryObserved ||
                battle is { State: OperationState.Failed, Message: BattleEndedAtGate };
            var nativeIdleVerified = returned?.State == OperationState.Completed;
            GameExperiments.WriteAtomic(report, new { schemaVersion = 1, operationId = owner.Request.Id,
                stage, finished, updatedUtc = DateTime.UtcNow, state, reason, entry, battle, returned,
                victoryObserved, terminalObserved, nativeIdleVerified,
                battleOutcomePending = entryMayHaveStarted && !terminalObserved,
                idleRecoveryPending = stage != "admission" && !nativeIdleVerified });
        }
        void BeginStage(string name, string reason)
        {
            stage = name;
            Checkpoint(OperationState.Running, reason, finished: false);
        }
        OperationOutcome Result(OperationState state, string reason)
        {
            if (owner.Input?.RecoveryRequired == true) state = OperationState.CleanupFailed;
            Checkpoint(state, reason, finished: true);
            return new(state, reason, [report]);
        }
        if (!Owned()) return Result(OperationState.Failed, "battle-visit-owner-unavailable");
        try
        {
            token.ThrowIfCancellationRequested();
            BeginStage("entry", "checking-approach-and-sigil");
            entry = await runtime.Enter(Child("01-entry"), token).ConfigureAwait(false);
            if (entry.State is not (OperationState.Completed or OperationState.Unknown))
                return Result(entry.State, entry.Message);
            if (!Owned()) return Result(OperationState.Interrupted, "battle-owner-lost-after-entry");
            // Unknown delivery may already have started the encounter. Observe it under
            // this lease and never press the entry key again from an ambiguous receipt.
            token.ThrowIfCancellationRequested();
            BeginStage("battle", "waiting-for-verified-battle-outcome");
            battle = await runtime.Battle(Child("02-battle"), token).ConfigureAwait(false);
            if (battle.State == OperationState.Failed && battle.Message == BattleEndedAtGate && Owned() &&
                runtime.RecoverAtGate is { } recover)
            {
                BeginStage("gate-return", "returning-from-verified-world-gate-landing");
                returned = await recover(Child("03-gate-return"), token).ConfigureAwait(false);
                return Result(returned.State == OperationState.Completed ? OperationState.Failed : returned.State,
                    returned.State == OperationState.Completed ? (seaChicken ? "sea-chicken-defeat-recovery-idle" : "battle-ended-returned-to-minigame-sigil-in-idle") : returned.Message);
            }
            if (battle.State != OperationState.Completed) return Result(battle.State, battle.Message);
            if (!Owned()) return Result(OperationState.Interrupted, "battle-owner-lost-before-return");
            token.ThrowIfCancellationRequested();
            BeginStage("return", seaChicken ? "verifying-ship-battle-exit-and-idle" : "returning-to-minigame-sigil-and-verifying-idle");
            returned = await runtime.Return(Child("03-return"), token).ConfigureAwait(false);
            return Result(returned.State, returned.State == OperationState.Completed ?
                "twofaces-victory-return-and-native-idle-observed" : returned.Message);
        }
        catch (OperationCanceledException) when (token.IsCancellationRequested)
        { return Result(OperationState.Cancelled, "battle-visit-cancelled"); }
        catch (Exception error)
        { return Result(entry is null ? OperationState.Failed : OperationState.Interrupted, error.Message); }
    }

    private static async Task<OperationOutcome> EnterAsync(OperationContext owner, WizwalkerTarget target, WizwalkerLaunch launch,
        W101ControlScope scope, W101DungeonEntryCard card, CancellationToken token)
    {
        W101UiTreeResult? prompt = null;
        bool Ready() => scope.Ready() && prompt is not null &&
            card.AtEntrance(target, owner.Request.Id, prompt, DateTime.UtcNow.Ticks) &&
            prompt.CombatContext is { PlanningVisible: false, HandVisible: false, DuelCandidates: null, DuelContinuityCandidate: null };
        var started = System.Diagnostics.Stopwatch.StartNew();
        for (var index = 0; index < 8 && started.Elapsed < TimeSpan.FromSeconds(15); index++)
        {
            if (!scope.Ready() && !await scope.ResumeWithCountdownAsync(Path.Combine(owner.Directory, $"entry-resume-{index:D2}"), token)
                .ConfigureAwait(false)) break;
            prompt = await W101UiTreeOperation.ReadOwnedAsync(owner, target, launch, index, token, false,
                includeCombatContext: true).ConfigureAwait(false);
            if (Ready()) break;
            await Task.Delay(200, token).ConfigureAwait(false);
        }
        if (!Ready()) return new(OperationState.Failed, "verified-current-twofaces-prompt-required", []);
        var action = new ModuleAction("game.interact", "keyboard-pulse", "X", 40, "w101.interaction");
        var decision = new ModuleDecision(Id, "enter", "verified-twofaces-prompt", Guid.NewGuid().ToString("N"), action.ActionId, action);
        var receipt = await W101ModuleInput.DispatchAsync(decision, owner, Ready,
            (key, release) => W101ModuleInput.Send(target, key, release), FrameTimeline.TimestampMs, token, scope.Ready).ConfigureAwait(false);
        var path = Path.Combine(owner.Directory, "sigil-entry.json");
        GameExperiments.WriteAtomic(path, new { prompt = prompt!.StableInteractionTitle, receipt });
        return new(!receipt.InputReleased ? OperationState.CleanupFailed : receipt.Accepted ? OperationState.Completed : OperationState.Unknown,
            receipt.Accepted ? "twofaces-entry-input-released" : "twofaces-entry-delivery-unconfirmed", [path]);
    }

    private static async Task<OperationOutcome?> RecoverOutboundOptionsAsync(OperationContext owner, WizwalkerTarget target,
        WizwalkerLaunch launch, W101ControlScope scope, CancellationToken token)
    {
        var folder = Directory.CreateDirectory(Path.Combine(owner.Directory, "outbound-menu-recovery")).FullName;
        var context = owner with { Directory = folder };
        var read = await W101UiTreeOperation.ReadOwnedAsync(context, target, launch, 0, token,
            includePoseContext: true, includeCombatContext: true).ConfigureAwait(false);
        if (read.StableStates.GetValueOrDefault("menu") != true) return null;
        if (read is not { Status: "observed", Loading: false, HookRestored: true, CleanupConfirmed: true,
                PoseCandidate: { Position: { } position } pose,
                CombatContext: { HandVisible: false, PlanningVisible: false, DuelCandidates: null } } ||
            read.StableStates.GetValueOrDefault("dialogue") != false ||
            W101LiveBattleInterior.CharacterInZone(pose, "Khrysalis/KR_Z00_Hub") is null ||
            !W101LiveBattleReturn.IsNearMinigameApproach(position) || !scope.Ready())
            return new(OperationState.Interrupted, "The outbound Options recovery needs a fresh safe sigil position and control scope.", []);

        var runtime = W101IdleCycleOperation.CreateRuntime(target, launch, scope, WindowObserver.GetCaptureSize(target.Window));
        var binding = W101IdleCycle.Bind(target, $"capture-{runtime.Geometry.Width}x{runtime.Geometry.Height}", context.Request.Id);
        var visual = await runtime.Read(context, 1, binding, token).ConfigureAwait(false);
        bool Ready()
        {
            if (!scope.Ready()) return false;
            var scene = W101IdleCycleOperation.Observe(target, visual, binding, runtime.Clock(), runtime.UtcTicks());
            return scene.Scene == "MenuObserved" && scene.Fresh && scene.ControlVerified;
        }
        if (!Ready()) return new(OperationState.Interrupted, "The current Options panel could not be verified visually.", []);
        var action = W101IdleCycle.CloseMenu;
        var proposal = new ModuleDecision(Id, "close-options", "verified-options-at-minigame-sigil", Guid.NewGuid().ToString("N"), action.ActionId, action);
        var receipt = await runtime.Dispatch(context, proposal, visual, Ready, token).ConfigureAwait(false);
        var report = Path.Combine(folder, "close-options.json");
        GameExperiments.WriteAtomic(report, new { receipt });
        return new(!receipt.InputReleased ? OperationState.CleanupFailed : receipt.Accepted ? OperationState.Completed : OperationState.Unknown,
            receipt.Accepted ? "verified-options-close-input-released" : "verified-options-close-delivery-unconfirmed", [report]);
    }

    private static bool VerifiedVictory(OperationOutcome result)
    {
        if (result.State == OperationState.CleanupFailed || result.Artifacts is not [var path] ||
            Path.GetFileName(path) != "combat-battle.json") return false;
        using var json = JsonDocument.Parse(GameExperiments.BoundedBytes(path, 1_000_000));
        return json.RootElement.GetProperty("victoryObserved").GetBoolean() &&
            json.RootElement.GetProperty("cleanupConfirmed").GetBoolean();
    }

    private static async Task<OperationOutcome> FleeOwnedAsync(OperationContext owner, WizwalkerTarget target,
        WizwalkerLaunch launch, W101ControlScope scope, W101LiveBattleReading reader, W101CombatInput input,
        CancellationToken token, bool returnToSigil = true, Func<W101UiTreeResult, bool>? recoveryLanding = null, string interiorZone = W101LiveBattleInterior.Zone)
    {
        var report = Path.Combine(owner.Directory, "battle-flee.json");
        W101CombatSnapshot? issuedFrom = null;
        RoutineReceipt? receipt = null;
        RoutineReceipt? confirmation = null;
        async Task<OperationOutcome> LandingAsync()
        {
            GameExperiments.WriteAtomic(report, new { issuedFrom, receipt, confirmation, landingVerified = true });
            if (!returnToSigil) return new(OperationState.Failed, BattleEndedAtGate, [report]);
            var result = await W101LiveBattleReturn.RunAsync(owner, target, launch, scope, token, fromWorldGate: true).ConfigureAwait(false);
            return result with { Artifacts = [report, .. result.Artifacts] };
        }
        W101UiTreeResult first;
        for (var index = 0; ; index++)
        {
            first = await W101UiTreeOperation.ReadOwnedAsync(owner, target, launch, index, token,
                includePoseContext: true, includeCombatContext: true).ConfigureAwait(false);
            if (first.Loading != true || !first.CleanupConfirmed || index == 31) break;
        }
        if ((recoveryLanding ?? IsRecoveryLanding)(first)) return await LandingAsync().ConfigureAwait(false);
        if (first is not { Loading: false, HookRestored: true, CleanupConfirmed: true, PoseCandidate: { } pose } ||
            W101LiveBattleInterior.CharacterInZone(pose, interiorZone) is null)
            return new(OperationState.Failed, "A current Twoface combat or verified Bastion landing is required for recovery.", []);

        var ocr = new PetDanceMenuOcr();
        var sawLoading = false;
        for (var index = 0; index < 26; index++)
        {
            token.ThrowIfCancellationRequested();
            if (!scope.Ready() && !await scope.ResumeWithCountdownAsync(Path.Combine(owner.Directory, $"flee-resume-{index:D2}"), token)
                .ConfigureAwait(false)) break;
            var read = await reader.ReadAsync(owner, target, index, token).ConfigureAwait(false);
            sawLoading |= read.Phase == W101CombatPhase.Loading;
            if (interiorZone == W101LiveBattleInterior.Zone && reader.WorldGateAfterDuel || (confirmation is not null || sawLoading) &&
                await AtRecoveryLandingAsync(owner, target, launch, index, token, recoveryLanding).ConfigureAwait(false))
                return await LandingAsync().ConfigureAwait(false);
            if (!returnToSigil && receipt is null && confirmation is null &&
                await reader.PlanAsync(read, token).ConfigureAwait(false) is not null)
                return new(OperationState.Interrupted, RecoveryReplan, []);
            if (confirmation is null && (read.Phase == W101CombatPhase.Unknown ||
                receipt is { Accepted: true, InputReleased: true } && read.Phase == W101CombatPhase.Planning) &&
                reader.CanConfirmFlee && scope.Ready() &&
                W101CombatShimmerLive.TryBounds(target.Window, out var window, out var client))
            {
                var captured = DateTime.UtcNow.Ticks;
                using var image = Capture.CaptureProvider.Default.CaptureRegion(window);
                if (image.Size == window.Size && await W101LiveBattleResult.FleeConfirmationAsync(image, ocr, token).ConfigureAwait(false) is { } button)
                {
                    var relative = new Rectangle(client.X - window.X, client.Y - window.Y, client.Width, client.Height);
                    bool ReadyConfirmation() => scope.Ready() && DateTime.UtcNow.Ticks - captured is >= 0 and <= TimeSpan.TicksPerSecond * 2 &&
                        W101CombatShimmerLive.TryBounds(target.Window, out var currentWindow, out var currentClient) &&
                        currentWindow == window && currentClient == client;
                    if (relative.Contains(Rectangle.Ceiling(button)) && ReadyConfirmation())
                    {
                        var bounds = new RectangleF((button.X - relative.X) / client.Width, (button.Y - relative.Y) / client.Height,
                            button.Width / client.Width, button.Height / client.Height);
                        var control = new W101CombatControl("confirm-flee", "confirm-flee", W101CombatControlRole.Flee, bounds, true);
                        var action = new W101CombatDispatch(Guid.NewGuid().ToString("N"), W101CombatTurnOperation.Flee,
                            read.Id, read.GeometryId, control);
                        confirmation = await input.DispatchAsync(action, owner, ReadyConfirmation, token).ConfigureAwait(false);
                        GameExperiments.WriteAtomic(report, new { issuedFrom, receipt, confirmation });
                        if (!confirmation.InputReleased) return new(OperationState.CleanupFailed, "Flee confirmation release was unverified.", [report]);
                        continue;
                    }
                }
            }
            if (receipt is not null || read.Phase != W101CombatPhase.Planning || !reader.NeedsFlee(read) ||
                read.Controls.Where(control => control.Role == W101CombatControlRole.Flee).ToArray() is not [{ Enabled: true } flee])
                continue;
            bool Ready() => scope.Ready() && DateTime.UtcNow.Ticks - read.ObservedUtcTicks is >= 0 and <= TimeSpan.TicksPerSecond * 2;
            if (!Ready()) continue;
            var proposal = new W101CombatDispatch(Guid.NewGuid().ToString("N"), W101CombatTurnOperation.Flee, read.Id, read.GeometryId, flee);
            issuedFrom = ReceiptSnapshot(read);
            receipt = await input.DispatchAsync(proposal, owner, Ready, token).ConfigureAwait(false);
            GameExperiments.WriteAtomic(report, new { issuedFrom, receipt });
            if (!receipt.InputReleased) return new(OperationState.CleanupFailed, "Flee input release was unverified.", [report]);
        }
        GameExperiments.WriteAtomic(report, new { issuedFrom, receipt, confirmation, landingVerified = false });
        return new(OperationState.Interrupted, "Native Flee and the Bastion landing could not both be verified.", [report]);
    }

    private static async Task<bool> AtRecoveryLandingAsync(OperationContext owner, WizwalkerTarget target, WizwalkerLaunch launch,
        int index, CancellationToken token, Func<W101UiTreeResult, bool>? landing)
    {
        var directory = Directory.CreateDirectory(Path.Combine(owner.Directory, $"flee-landing-check-{index:D2}")).FullName;
        var read = await W101UiTreeOperation.ReadOwnedAsync(owner with { Directory = directory }, target, launch, 0, token,
            includePoseContext: true, includeCombatContext: true).ConfigureAwait(false);
        return (landing ?? IsRecoveryLanding)(read);
    }

    private static bool IsRecoveryLanding(W101UiTreeResult read) =>
        read is { Loading: false, HookRestored: true, CleanupConfirmed: true, PoseCandidate: { Position: { } position } pose,
            CombatContext: { PlanningVisible: false, HandVisible: false, Controls.Length: 0, DuelCandidates: null, DuelContinuityCandidate: null } } &&
        W101LiveBattleInterior.CharacterInZone(pose, "Khrysalis/KR_Z00_Hub") is not null &&
        (read.StableInteractionTitle == "World Gate" || W101LiveBattleReturn.IsDefeatLanding(position));

    private static async Task<(OperationOutcome Outcome, bool NextRound)> ObservePendingOutcomeAsync(OperationContext stage,
        WizwalkerTarget target, WizwalkerLaunch launch, W101LiveBattleReading reader, W101CombatInput input,
        Func<bool> ready, Func<CancellationToken, Task<bool>> resume,
        OperationOutcome battle, bool canResume, CancellationToken token, Func<W101UiTreeResult, bool> landing, bool seaChicken)
    {
        var (encounter, previousRound) = reader.CurrentDuel;
        using var limit = CancellationTokenSource.CreateLinkedTokenSource(token);
        limit.CancelAfter(TimeSpan.FromMinutes(5));
        var sawLoading = false;
        try
        {
            for (var index = 0; index < 90; index++)
            {
                if (!await resume(limit.Token).ConfigureAwait(false)) break;
                var state = await reader.ReadAsync(stage, target, index, limit.Token).ConfigureAwait(false);
                sawLoading |= state.Phase == W101CombatPhase.Loading;
                if (!seaChicken && reader.WorldGateAfterDuel ||
                    (sawLoading || encounter is not null && index % 5 == 0) &&
                    state.Phase is (W101CombatPhase.Unknown or W101CombatPhase.Loading) &&
                    await AtRecoveryLandingAsync(stage, target, launch, index, limit.Token, landing).ConfigureAwait(false))
                    return (new(OperationState.Failed, BattleEndedAtGate, battle.Artifacts), false);
                if (state is { Phase: W101CombatPhase.Victory, CleanupConfirmed: true, PlayerSubjectId: not null, EncounterId: not null })
                    return (new(OperationState.Completed, "battle-victory-observed-after-turn-watch", battle.Artifacts), false);
                if (reader.NeedsFlee(state))
                    return (new(OperationState.Interrupted, RecoveryNeeded, battle.Artifacts), false);
                if (canResume && (encounter is null || state.EncounterId == encounter) &&
                    await TryDiscardAsync(stage, target, reader, input, ready, state, limit.Token).ConfigureAwait(false) is { } discard)
                {
                    battle = battle with { Artifacts = [.. battle.Artifacts, discard.Path] };
                    if (!discard.Released) return (battle with { State = OperationState.CleanupFailed, Message = "discard-release-unverified" }, false);
                    if (discard.Verified) return (battle, true);
                }
                if (canResume && state is { Phase: W101CombatPhase.Planning, CleanupConfirmed: true, PlayerSubjectId: not null } &&
                    (encounter is null || state.EncounterId == encounter && state.Round > previousRound))
                    return (battle, true);
            }
        }
        catch (OperationCanceledException) when (!token.IsCancellationRequested) { }
        return (new(OperationState.Interrupted, "battle-outcome-still-unverified-after-owned-watch", battle.Artifacts), false);
    }

    private sealed record DiscardReceipt(string Path, bool Released, bool Verified);

    private static async Task<DiscardReceipt?> TryDiscardAsync(OperationContext owner, WizwalkerTarget target, W101LiveBattleReading reader,
        W101CombatInput input, Func<bool> ready, W101CombatSnapshot before, CancellationToken token)
    {
        if (before is not { EncounterId: { } encounter, Round: { } round } || reader.DiscardCandidate(before) is not { } card ||
            !reader.VisibleDiscard(before, card)) return null;
        var oldHand = reader.HandSubjects(before);
        if (oldHand.Length < 2 || oldHand.Distinct(StringComparer.Ordinal).Count() != oldHand.Length ||
            !oldHand.Contains(card.SubjectId, StringComparer.Ordinal)) return null;
        var directory = Directory.CreateDirectory(Path.Combine(owner.Directory, $"discard-round-{round:D3}")).FullName;
        var context = owner with { Directory = directory };
        var report = Path.Combine(directory, "discard.json");
        bool Ready() => ready() && DateTime.UtcNow.Ticks - before.ObservedUtcTicks is >= 0 and <= TimeSpan.TicksPerSecond * 2;
        if (!Ready()) return null;
        var proposal = new W101CombatDispatch(Guid.NewGuid().ToString("N"), W101CombatTurnOperation.DiscardCard, before.Id, before.GeometryId, card);
        reader.AttemptDiscard(encounter, round);
        var receipt = await input.DispatchAsync(proposal, context, Ready, token).ConfigureAwait(false);
        GameExperiments.WriteAtomic(report, new { before = ReceiptSnapshot(before), oldHand, receipt });
        W101CombatSnapshot? after = null;
        string[] newHand = [];
        bool verified = false;
        if (receipt.Accepted && receipt.InputReleased)
        {
            for (var index = 0; index < 3 && ready(); index++)
            {
                after = await reader.ReadAsync(context, target, index, token).ConfigureAwait(false);
                newHand = reader.HandSubjects(after);
                if (W101LiveBattleReading.DiscardObserved(before, oldHand, after, newHand, card.SubjectId)) { verified = true; break; }
                if (after.Phase == W101CombatPhase.Planning && after.Round != round) break;
            }
        }
        if (verified) reader.AcknowledgeDiscard(encounter, round);
        GameExperiments.WriteAtomic(report, new { before = ReceiptSnapshot(before), oldHand, receipt,
            after = after is null ? null : ReceiptSnapshot(after), newHand, verified });
        return new(report, receipt.InputReleased, verified);
    }

    internal static W101CombatSnapshot ReceiptSnapshot(W101CombatSnapshot snapshot) =>
        snapshot with { PlannerInput = JsonSerializer.SerializeToElement<object?>(null) };
}
