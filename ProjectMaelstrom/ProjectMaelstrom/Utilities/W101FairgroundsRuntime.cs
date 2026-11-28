using System.Drawing.Imaging;
using System.Security.Cryptography;

namespace ProjectMaelstrom.Utilities;

/// <summary>One foreground visual selector visit. The existing reviewed reader
/// confirms loading and supports post-dismissal Idle.</summary>
internal static class W101FairgroundsRuntime
{
    private const int MaximumEvidenceBytes = 36 * 1024 * 1024;
    internal const string ConjurationNoLimitVersion = "conjuration-rust-game-no-limit-v1";
    internal const string PotionMotionNoLimitVersion = "potion-motion-game-no-limit-v1";
    internal static bool ShouldRunConjurationMatcher(bool playRounds, int previewCount) => playRounds || previewCount > 0;
    internal static bool SupportsConjurationStopLevel(int level) => level is >= 2 and <= 5;

    internal static PreparedDeckJob Prepare(WizwalkerSession session, WizwalkerLaunch launch, bool enabled,
        bool activateWhenQuiet = false, bool captureConjuration = false, string? matchProfile = null,
        string? matcherLibrary = null, bool playAll = false, bool quickRefill = false, bool capturePotionMotion = false,
        bool potionMotionOneDrag = false, bool potionMotionPlayAll = false, bool captureDuelingDiego = false,
        int? conjurationStopLevel = null, W101FairgroundsGame? inspectGame = null, bool noLimit = false,
        string? sorceryHudReference = null, bool recoverSorcery = false, int sorcerySwapCount = 0,
        FairgroundsGuidedPhase guidedDiego = FairgroundsGuidedPhase.None, int? potionMotionTimeoutSeconds = null,
        bool diegoJumpTrial = false, string? diegoPlayPack = null, W101FairgroundsGame? playGame = null, bool closeOnly = false, int rounds = 1)
    {
        // One shared wrapper (tile, PLAY!, close/continue, Idle) for every game; Skull Riders adds its play loop.
        var playSkullRiders = playGame == W101FairgroundsGame.SkullRiders;
        // Diego and Sorcery Stones keep their proven option sets (sprite pack; HUD reference + swaps); the routine host
        // drives the cycle and calls their players as the round step.
        var diegoViaRoutine = playGame == W101FairgroundsGame.DuelingDiego && captureDuelingDiego && diegoPlayPack is not null;
        var sorceryViaRoutine = playGame == W101FairgroundsGame.SorceryStones && sorceryHudReference is not null && sorcerySwapCount > 0;
        if (playGame == W101FairgroundsGame.DuelingDiego && !diegoViaRoutine)
            throw new ArgumentException("Dueling Diego play requires --play-dueling-diego <sprite pack>.");
        if (playGame is not null && (inspectGame is not null || captureDuelingDiego && !diegoViaRoutine || capturePotionMotion || captureConjuration ||
            sorceryHudReference is not null && !sorceryViaRoutine))
            throw new ArgumentException("A Fairgrounds game play visit requires its own visit.");
        // Conjuration through the routine host: its proven matcher-backed full game is the round player.
        var playConjuration = playGame == W101FairgroundsGame.Conjuration;
        if (playConjuration)
        {
            if (matchProfile is null || matcherLibrary is null)
                throw new ArgumentException("Conjuration play requires a pinned match profile and the native matcher.");
            captureConjuration = true;
            playAll = true;
            noLimit = true;
        }
        if (diegoPlayPack is not null && (!captureDuelingDiego || diegoJumpTrial || guidedDiego != FairgroundsGuidedPhase.None))
            throw new ArgumentException("Native Diego play requires its own visit.");
        if (diegoJumpTrial && (!captureDuelingDiego || guidedDiego != FairgroundsGuidedPhase.None))
            throw new ArgumentException("The single Diego jump requires its own visit.");
        if (guidedDiego != FairgroundsGuidedPhase.None && !captureDuelingDiego)
            throw new ArgumentException("The guided phases require a Dueling Diego visit.");
        if (playAll && (!captureConjuration || matchProfile is null || matcherLibrary is null))
            throw new ArgumentException("Conjuration Full Game requires a matcher-backed visit.");
        if (quickRefill && (playAll || !captureConjuration || matchProfile is null || matcherLibrary is null))
            throw new ArgumentException("Quick Refill requires its own matcher-backed visit.");
        if (noLimit && !(playAll && !conjurationStopLevel.HasValue || potionMotionPlayAll))
            throw new ArgumentException("No-limit requires Potion Motion Full Game or Conjuration Full Game without a stop level.");
        if (potionMotionTimeoutSeconds is { } timeout && (!potionMotionPlayAll || noLimit || timeout is < 30 or > 300))
            throw new ArgumentException("A 30–300 second test timeout requires Potion Motion Full Game.");
        if (conjurationStopLevel is { } stopLevel && (!SupportsConjurationStopLevel(stopLevel) ||
            !captureConjuration || matchProfile is null || matcherLibrary is null || !(playAll || quickRefill)))
            throw new ArgumentException("A Conjuration stop level from 2 through 5 requires matcher-backed play.");
        if (new[] { capturePotionMotion, captureConjuration, captureDuelingDiego, inspectGame is not null,
                sorceryHudReference is not null }.Count(selected => selected) > 1)
            throw new ArgumentException("Select one minigame per visit.");
        var sorceryDigest = sorceryHudReference is not null && File.Exists(sorceryHudReference)
            ? GameExperiments.Digest(sorceryHudReference) : null;
        if ((sorceryHudReference is not null || recoverSorcery) &&
            sorceryDigest is not (SorceryStonesVision.ArchivedHudDigest or SorceryStonesVision.BastionHudDigest))
            throw new ArgumentException("Sorcery Stones requires a calibrated HUD reference.");
        var playSorcery = sorcerySwapCount > 0;
        if (sorcerySwapCount is < 0 or > W101SorceryStonesTrial.MaximumSwaps ||
            playSorcery && (recoverSorcery || sorceryDigest != SorceryStonesVision.BastionHudDigest))
            throw new ArgumentException("Sorcery Stones scoring requires the calibrated Bastion board and a dedicated visit.");
        var playPotionMotion = potionMotionOneDrag || potionMotionPlayAll;
        if (playPotionMotion && (!capturePotionMotion || potionMotionOneDrag && potionMotionPlayAll))
            throw new ArgumentException("Potion Motion drag requires a dedicated capture visit.");
        noLimit |= FullGameRunsWithoutDeadline(playAll, conjurationStopLevel, potionMotionPlayAll, potionMotionTimeoutSeconds);
        var namedGame = capturePotionMotion ? W101FairgroundsGame.PotionMotion :
            captureDuelingDiego ? W101FairgroundsGame.DuelingDiego :
            sorceryHudReference is not null ? W101FairgroundsGame.SorceryStones :
            playGame ?? inspectGame;
        var captureGame = captureConjuration || namedGame is not null;
        var playRounds = playAll || quickRefill;
        var defaultRefillStop = quickRefill && !conjurationStopLevel.HasValue;
        var admitted = W101IdleCycleOperation.Prepare(session, launch, enabled, mode: "idle").Request;
        var request = admitted with { Operation = W101FairgroundsVisit.Id, PersistentFocusWait = true,
            Version = captureConjuration ? "conjuration-capture-v1" : "selector-visit-v2", TimeoutSeconds = 65 };
        if (capturePotionMotion) request = request with
        {
            Version = noLimit ? PotionMotionNoLimitVersion : potionMotionPlayAll ? "potion-motion-game-v1" :
                potionMotionOneDrag ? "potion-motion-drag-v1" : "potion-motion-preview-v1",
            TimeoutSeconds = noLimit ? 0 : potionMotionTimeoutSeconds ?? 100
        };
        if (captureDuelingDiego) request = request with
        {
            Version = diegoJumpTrial ? "dueling-diego-jump-trial-v1" : guidedDiego switch
            {
                FairgroundsGuidedPhase.Start => "dueling-diego-guided-start-v1",
                FairgroundsGuidedPhase.Finish => "dueling-diego-guided-finish-v1",
                _ => "dueling-diego-capture-v1"
            },
            TimeoutSeconds = 100
        };
        if (diegoPlayPack is not null)
        {
            var pins = new Dictionary<string, string>(request.Pins);
            foreach (var path in W101DuelingDiegoSprites.PackFiles(diegoPlayPack))
                pins[path] = GameExperiments.Digest(path);
            // Leave room for the existing result dismissal and Idle checks after play ends.
            request = request with { Version = "dueling-diego-native-game-v1", TimeoutSeconds = 900, Pins = pins };
        }
        if (sorceryHudReference is not null) request = request with
        {
            Version = recoverSorcery ? "sorcery-stones-recovery-v1" : sorcerySwapCount > 1 ? "sorcery-stones-consecutive-v1" :
                playSorcery ? "sorcery-stones-swap-v1" : "sorcery-stones-capture-v1",
            TimeoutSeconds = sorcerySwapCount <= 1 ? 100 : 68 + 32 * sorcerySwapCount,
            Pins = new Dictionary<string, string>(request.Pins) { [sorceryHudReference] = sorceryDigest! }
        };
        if (inspectGame is not null) request = request with { Version = inspectGame.Id + "-inspect-v1", TimeoutSeconds = 100 };
        if (playGame is not null) request = request with { Version = playGame.Id + (closeOnly ? "-close-v1" : "-native-game-v1"), TimeoutSeconds = closeOnly ? 100 : Math.Min(1800, 300 + 300 * rounds) };
        if (matchProfile is not null && captureConjuration && matcherLibrary is not null)
        {
            var pins = new Dictionary<string, string>(request.Pins)
            {
                [matchProfile] = GameExperiments.Digest(matchProfile),
                [matcherLibrary] = GameExperiments.Digest(matcherLibrary)
            };
            request = request with { Version = noLimit ? ConjurationNoLimitVersion :
                conjurationStopLevel.HasValue ? "conjuration-target-level-v1" :
                quickRefill ? "conjuration-quick-refill-v1" :
                playAll ? "conjuration-rust-game-v1" : "conjuration-rust-match-v1",
                TimeoutSeconds = noLimit ? 0 : conjurationStopLevel.HasValue || playAll ? 900 : quickRefill ? 160 : request.TimeoutSeconds, Pins = pins };
        }
        return new(request, async (owner, token) =>
        {
            var target = session.Target;
            using var matcher = matchProfile is not null && matcherLibrary is not null && captureConjuration
                ? W101ConjurationMatch.Load(matcherLibrary, matchProfile) : null;
            using var sorceryReference = sorceryHudReference is null ? null : new Bitmap(sorceryHudReference);
            using var diegoSprites = diegoPlayPack is null ? null : new W101DuelingDiegoSprites(diegoPlayPack);
            // Shared PLAY!/close templates: checked inline on every panel read before any OCR.
            using var panelVision = W101FairgroundsPanel.TryLoadDefault();
            await W101MenuRecognition.PrepareAsync(token).ConfigureAwait(false);
            await using var scope = await W101ControlScope.CreateAsync(owner, target.Window,
                GameWindows.ClientSize(target.Window), token, activateWhenQuiet, resumable: true).ConfigureAwait(false);
            var geometry = WindowObserver.GetCaptureSize(target.Window);
            if ((long)geometry.Width * geometry.Height * 4 + 1024 > MaximumEvidenceBytes)
                throw new InvalidDataException("Fairgrounds capture exceeds its lossless evidence budget.");
            var menu = new PetDanceMenuInput(scope.Tag);
            var idle = W101IdleCycleOperation.CreateRuntime(target, launch, scope, geometry);
            var loadingReads = 0;
            var potionReads = 0;
            var useVisualPotions = false;
            bool? potionMotionVerified = playPotionMotion ? false : null;
            bool? sorcerySwapVerified = playSorcery ? false : null;
            var diegoJumpVerified = false;
            bool? diegoGameOutcome = diegoSprites is null ? null : false;
            var gamePlayer = playGame is null ? null : W101FairgroundsPlayers.For(playGame);
            bool? playOutcome = gamePlayer is not null || playGame == W101FairgroundsGame.PotionMotion || playConjuration ? false : null;
            var resultGame = captureConjuration ? W101FairgroundsGame.Conjuration : namedGame;
            using var hostResults = resultGame is null || inspectGame is not null
                ? null : W101MinigameResultReader.ForClient(target, resultGame);
            var playedGame = false;
            var expectDiegoRewards = guidedDiego == FairgroundsGuidedPhase.Finish;
            var expectSorceryRewards = recoverSorcery;
            var transportDiagnostics = new List<object>();

            static bool AtOutsideSigil(ModuleVisualRecognition? seen) => seen?.Scene == W101DisconnectDialog.Scene ||
                seen is { Scene: "NativeIdle" or "OutsideCandidate" } &&
                seen.VisualFacts.Contains(W101MenuRecognition.FairgroundsPromptFact);

            async Task<ModuleVisualRecognition> ReadInspection(Bitmap image, ModuleVisualFrame frame, string stage,
                W101FairgroundsGame game, CancellationToken ct)
            {
                // At the sigil, recognize the outside prompt before spending the
                // same frame's dispatch budget on unrelated panel OCR.
                var outsideFirst = stage.StartsWith("before-open", StringComparison.Ordinal) ||
                    stage.StartsWith("after-idle", StringComparison.Ordinal) ||
                    stage.StartsWith($"after-{game.Id}-close", StringComparison.Ordinal) || stage.StartsWith("after-close", StringComparison.Ordinal);
                var outside = outsideFirst && !expectSorceryRewards && !recoverSorcery
                    ? await W101MenuRecognition.ReadCapturedBitmapAsync(image, frame, ct, collectConjuration: true).ConfigureAwait(false) : null;
                if (AtOutsideSigil(outside)) return outside!;
                if (sorceryReference is not null && (expectSorceryRewards || outsideFirst || stage.Contains("play-reconcile", StringComparison.Ordinal) ||
                    stage.Contains("before-recording", StringComparison.Ordinal) || stage.Contains("resume-reconcile", StringComparison.Ordinal) ||
                    stage.StartsWith("sorcery-stones-after-resume", StringComparison.Ordinal) ||
                    stage.StartsWith("after-sorcery-stones", StringComparison.Ordinal)) &&
                    await W101MenuRecognition.ReadSorceryStonesBoardOrExitAsync(image, frame, sorceryReference,
                        expectSorceryRewards, ct).ConfigureAwait(false) is { } active)
                    return active;
                var instructionsFirst = stage.Contains("instructions", StringComparison.Ordinal) ||
                    // Routine-graph steps (fairgrounds-round-entry-N, ...) can meet any panel: check shared buttons first.
                    stage.StartsWith("fairgrounds-", StringComparison.Ordinal) ||
                    stage.StartsWith("before-open", StringComparison.Ordinal) ||
                    sorceryReference is not null && stage.Contains("play-", StringComparison.Ordinal) ||
                    // Skull Riders ends on a single page with HELP / PLAY! and the close control.
                    playGame is not null && (stage.Contains("play-", StringComparison.Ordinal) ||
                        stage.StartsWith("after-" + game.Id, StringComparison.Ordinal));
                // The game was chosen by its verified tile in this visit, so a panel showing the shared
                // PLAY! and close buttons is that game's panel. No OCR needed.
                if (instructionsFirst && panelVision?.Read(image) is { Play: { } templatePlay, Close: { } templateClose } buttons)
                {
                    ModuleVisualControl[] found = sorceryReference is not null || playGame is not null
                        ? [new(game.Close.ControlId, templateClose), new(game.Play.ControlId, templatePlay)]
                        : [new(game.Close.ControlId, templateClose)];
                    if (buttons.Next is { } templateNext) found = [.. found, new(game.NextPage.ControlId, templateNext)];
                    return new(frame, game.Instructions, found, [SorceryStonesVision.PlayAppearanceFact],
                        $"{game.Id}-shared-panel-templates");
                }
                // An active Skull Riders board keeps the same close X but has no PLAY!; recognize it so a
                // game left open by an interrupted run can be closed and Idle restored.
                if (playGame is not null && panelVision?.Read(image) is { Play: null, Close: { } boardClose })
                {
                    // The close X template is an exact pixel match; without PLAY! it is the active board.
                    var arenaOpen = !playSkullRiders || W101SkullRidersPlay.CalibratedArena(image.Size) is { } arenaBox &&
                        SkyAt(image, arenaBox) > 0.5;
                    if (arenaOpen)
                        return new(frame, game.Board, [new(game.Close.ControlId, boardClose)], [], game.Id + "-board-close-template");
                }
                var panel = instructionsFirst
                    ? await W101MenuRecognition.ReadFairgroundsInstructionsAsync(image, frame, game, ct,
                        includePlayControl: sorceryReference is not null || playGame is not null).ConfigureAwait(false) : null;
                if (panel is not null) return panel;
                // Pixel-only end-panel fallback is used only without the shared templates; with them, an end
                // page counts once PLAY! (or the rewards Continue) is visible, so a page mid fade-in is re-read.
                if (playSkullRiders && panelVision is null && stage.StartsWith("after-skull-riders", StringComparison.Ordinal) &&
                    W101SkullRidersPlay.RecognizeEndPanel(image, frame) is { } ended)
                    return ended;
                var selector = await W101MenuRecognition.ReadNamedFairgroundsSelectorAsync(image, frame, game, ct).ConfigureAwait(false);
                if (selector is not null) return selector;
                var fallback = outside ?? await W101MenuRecognition.ReadCapturedBitmapAsync(image, frame, ct, collectConjuration: true).ConfigureAwait(false);
                // The tickets/rewards panel is shared by every Fairgrounds game; the reader names it after
                // Conjuration, so give it the current game's scene and continue control.
                if (playGame is not null && fallback.Scene == W101ConjurationInstructions.RewardsScene)
                    return fallback with
                    {
                        Scene = game.Rewards,
                        Controls = fallback.Controls.Select(control => control.ControlId == W101FairgroundsVisit.ConjurationRewardControl
                            ? control with { ControlId = game.ContinueRewards.ControlId } : control).ToArray(),
                        Reason = fallback.Reason + "+shared-rewards-panel"
                    };
                return sorceryReference is not null && fallback.Scene == "OutsideCandidate" && !AtOutsideSigil(fallback)
                    ? fallback with { Scene = "Unknown", Controls = [], VisualFacts = [] } : fallback;
            }

            async Task<ModuleVisualRecognition> ReadDiego(Bitmap image, ModuleVisualFrame frame, string stage, CancellationToken ct)
            {
                var game = W101FairgroundsGame.DuelingDiego;
                var outsideFirst = stage.StartsWith("before-open", StringComparison.Ordinal) ||
                    stage.StartsWith("after-idle", StringComparison.Ordinal) || stage.StartsWith("after-close", StringComparison.Ordinal) ||
                    stage.StartsWith("after-dueling-diego-scores-close", StringComparison.Ordinal);
                var outside = outsideFirst
                    ? await W101MenuRecognition.ReadCapturedBitmapAsync(image, frame, ct, collectConjuration: true).ConfigureAwait(false) : null;
                if (AtOutsideSigil(outside)) return outside!;
                var selectorFirst = stage.StartsWith("before-open", StringComparison.Ordinal) ||
                    stage.StartsWith("after-open", StringComparison.Ordinal) || stage.Contains("selector-", StringComparison.Ordinal);
                var selector = selectorFirst
                    ? await W101MenuRecognition.ReadNamedFairgroundsSelectorAsync(image, frame, game, ct).ConfigureAwait(false)
                    : null;
                if (selector is not null) return selector;
                var panel = await W101MenuRecognition.ReadDuelingDiegoAsync(image, frame, expectDiegoRewards, ct).ConfigureAwait(false);
                if (panel is not null) return panel;
                if (!selectorFirst)
                {
                    selector = await W101MenuRecognition.ReadNamedFairgroundsSelectorAsync(image, frame, game, ct).ConfigureAwait(false);
                    if (selector is not null) return selector;
                }
                outside ??= await W101MenuRecognition.ReadCapturedBitmapAsync(image, frame, ct, collectConjuration: true).ConfigureAwait(false);
                return W101MenuRecognition.IsConjurationPanel(outside.Scene)
                    ? new(frame, "Unknown", [], [], "diego-unattributed-fairgrounds-panel") : outside;
            }

            Task<ModuleVisualRecognition> Capture(OperationContext context, RoutineBinding binding, string name, CancellationToken ct,
                string? refreshScene = null) =>
                W101ModuleObserver.ReadCapturedFrameAsync(target, geometry, scope.Ready, async (bitmap, stamp, cancellation) =>
                {
                    // Keep a bounded lossless receipt and OCR the original
                    // pixels without a PNG encode, copy and decode round trip.
                    using var encoded = new MemoryStream();
                    bitmap.Save(encoded, ImageFormat.Bmp);
                    var bytes = encoded.GetBuffer().AsMemory(0, checked((int)encoded.Length));
                    var hash = Convert.ToHexString(SHA256.HashData(bytes.Span)).ToLowerInvariant();
                    var frame = new ModuleVisualFrame(hash, stamp, geometry, binding, "local-windows-ocr");
                    var expectOutside = name.StartsWith("after-potion-motion-scores-close", StringComparison.Ordinal) ||
                        name.StartsWith("after-idle", StringComparison.Ordinal) || name.StartsWith("after-close", StringComparison.Ordinal) ||
                        name.StartsWith("before-idle", StringComparison.Ordinal);
                    var conjurationSelector = captureConjuration && (name.StartsWith("after-open", StringComparison.Ordinal) ||
                        name.StartsWith("selector-", StringComparison.Ordinal) || name.Contains("-selector-confirmation", StringComparison.Ordinal));
                    var potionSigil = capturePotionMotion && name.StartsWith("before-open", StringComparison.Ordinal)
                        ? await W101MenuRecognition.ReadCapturedBitmapAsync(bitmap, frame, cancellation, collectConjuration: true).ConfigureAwait(false)
                        : null;
                    var existingSelector = conjurationSelector
                        ? await W101MenuRecognition.ReadNamedFairgroundsSelectorAsync(bitmap, frame,
                            W101FairgroundsGame.Conjuration, cancellation).ConfigureAwait(false)
                        : !captureGame && !expectOutside
                        ? await W101MenuRecognition.ReadNamedFairgroundsSelectorAsync(bitmap, frame,
                            W101FairgroundsGame.SorceryStones, cancellation).ConfigureAwait(false) : null;
                    var seen = (AtOutsideSigil(potionSigil) ? potionSigil : existingSelector) ?? (captureGame && IsLoadingFrame(bitmap)
                        ? new ModuleVisualRecognition(frame with { TextOrigin = ModuleRecognition.LoadingVisionOrigin }, "Loading", [], [],
                            "wizard101-loading-artwork")
                        : captureDuelingDiego
                        ? await ReadDiego(bitmap, frame, name, cancellation).ConfigureAwait(false)
                        : (inspectGame ?? playGame) is { } inspection
                        ? await ReadInspection(bitmap, frame, name, inspection, cancellation).ConfigureAwait(false)
                        : sorceryReference is not null
                        ? await ReadInspection(bitmap, frame, name, W101FairgroundsGame.SorceryStones, cancellation).ConfigureAwait(false)
                        : capturePotionMotion && !expectOutside
                        ? await W101MenuRecognition.ReadPotionMotionAsync(bitmap, frame,
                            name.StartsWith("after-open", StringComparison.Ordinal) || name.Contains("selector-confirmation", StringComparison.Ordinal),
                            name.StartsWith("after-potion-motion-close", StringComparison.Ordinal) ||
                                potionMotionPlayAll && name.StartsWith("after-potion-motion", StringComparison.Ordinal) ||
                                refreshScene == W101PotionMotionPanels.Scores ||
                                name == "before-open" && !playPotionMotion, cancellation).ConfigureAwait(false)
                            ?? potionSigil ?? await W101MenuRecognition.ReadCapturedBitmapAsync(bitmap, frame, cancellation, collectConjuration: true).ConfigureAwait(false)
                        : refreshScene is null
                        ? await W101MenuRecognition.ReadCapturedBitmapAsync(bitmap, frame, cancellation, captureGame || expectOutside).ConfigureAwait(false)
                        : await W101MenuRecognition.RefreshConjurationPanelAsync(bitmap, frame, refreshScene, cancellation).ConfigureAwait(false));
                    if (seen.VisualFacts.Contains(W101FairgroundsSelector.VisibleFact) && CloseBounds(seen) is null &&
                        await W101MenuRecognition.ReadNamedFairgroundsSelectorAsync(bitmap, frame,
                            namedGame ?? (captureConjuration ? W101FairgroundsGame.Conjuration : W101FairgroundsGame.SorceryStones),
                            cancellation).ConfigureAwait(false) is { } shaded)
                        seen = shaded;
                    if (name.StartsWith("after-idle", StringComparison.Ordinal))
                        seen = await W101MenuRecognition.ConfirmIdleBannerAsync(bitmap, seen, cancellation).ConfigureAwait(false);
                    var pending = captureGame && seen.Scene is "Unknown" or "Loading";
                    var evidencePath = Path.Combine(context.Directory, pending ? "pending-" + seen.Scene + ".bmp" : name + ".bmp");
                    // Play visits keep every unrecognized after-round frame (bounded) so outros can be studied.
                    if (playGame is not null && pending && name.StartsWith("after-", StringComparison.Ordinal) &&
                        Directory.GetFiles(context.Directory, "pending-after-*.bmp").Length < 30)
                        evidencePath = Path.Combine(context.Directory, "pending-" + name + ".bmp");
                    if (capturePotionMotion && pending && name.EndsWith("-2", StringComparison.Ordinal))
                        evidencePath = Path.Combine(context.Directory, name + ".bmp");
                    if (inspectGame is { } inspected && pending && (name == $"{inspected.Id}-instructions" ||
                        name == $"{inspected.Id}-instructions-1" || name == $"{inspected.Id}-instructions-2"))
                        evidencePath = Path.Combine(context.Directory, name + ".bmp");
                    if (sorceryReference is not null && pending && (name == "sorcery-stones-before-recording" ||
                        name == "sorcery-stones-before-recording-4"))
                        evidencePath = Path.Combine(context.Directory, name + ".bmp");
                    if (!pending || !File.Exists(evidencePath))
                    {
                        await using var file = new FileStream(evidencePath, FileMode.CreateNew, FileAccess.Write, FileShare.Read);
                        await file.WriteAsync(bytes, cancellation).ConfigureAwait(false);
                    }
                    return seen;
                }, ct);
            async Task<ModuleVisualRecognition> Observe(OperationContext context, RoutineBinding binding, string stage, CancellationToken ct)
            {
                if (stage != "before-open") await Task.Delay(350, ct).ConfigureAwait(false);
                var first = await Capture(context, binding, stage, ct).ConfigureAwait(false);
                if (captureConjuration && W101MenuRecognition.IsConjurationPanel(first.Scene) &&
                    scope.Ready() && FrameTimeline.TimestampMs() - first.Frame.CapturedMs > ModuleRecognition.MaximumAgeMs - 50)
                    return await Capture(context, binding, stage + "-refresh", ct, first.Scene).ConfigureAwait(false);
                if (capturePotionMotion && W101PotionMotionPanels.IsPanel(first.Scene) &&
                    scope.Ready() && FrameTimeline.TimestampMs() - first.Frame.CapturedMs > ModuleRecognition.MaximumAgeMs - 50)
                    return await Capture(context, binding, stage + "-refresh", ct, first.Scene).ConfigureAwait(false);
                if (captureDuelingDiego && W101DuelingDiegoPanels.IsPanel(first.Scene) &&
                    scope.Ready() && FrameTimeline.TimestampMs() - first.Frame.CapturedMs > ModuleRecognition.MaximumAgeMs - 50)
                    return await Capture(context, binding, stage + "-refresh", ct).ConfigureAwait(false);
                if ((inspectGame ?? playGame) is { } inspection &&
                    first.Scene == inspection.Instructions && scope.Ready())
                {
                    var next = await Capture(context, binding, stage + "-instructions-confirmation", ct).ConfigureAwait(false);
                    return next.Scene == first.Scene && StableControl(first, next, inspection.Close.ControlId)
                        ? next : next with { Scene = "Unknown", Controls = [], VisualFacts = [] };
                }
                if (!NeedsSelectorConfirmation(stage, first)) return first;
                // Confirm that the candidate is in the same place in a second,
                // independently captured frame. The first frame after X can
                // still be opening; let the next frame start a new pair.
                var prefix = stage == "after-open" ? "selector-confirmation" : stage + "-selector-confirmation";
                var selectionControl = stage.StartsWith("after-open", StringComparison.Ordinal) || stage.StartsWith("before-open", StringComparison.Ordinal) ||
                    stage.StartsWith("fairgrounds-", StringComparison.Ordinal)   // routine-graph steps confirm the tile the same way
                    ? captureConjuration ? W101FairgroundsVisit.ConjurationControl : namedGame?.Select.ControlId : null;
                var confirmed = first with { Controls = [] };
                string? confirmedName = null;
                for (int attempt = 0; attempt < (selectionControl is not null ? 4 : 1) && scope.Ready(); attempt++)
                {
                    confirmedName = attempt == 0 ? prefix : $"{prefix}-{attempt}";
                    var next = await Capture(context, binding, confirmedName, ct).ConfigureAwait(false);
                    var stableClose = StableClose(first, next);
                    confirmed = next with { Controls = next.Controls.Where(control =>
                        control.ControlId == W101FairgroundsVisit.CloseControl ? stableClose :
                        (captureConjuration && control.ControlId == W101FairgroundsVisit.ConjurationControl ||
                         control.ControlId == namedGame?.Select.ControlId) && (capturePotionMotion || stableClose) &&
                        StableControl(first, next, control.ControlId)).ToArray() };
                    if (confirmed.Controls.Any(control => control.ControlId == (selectionControl ?? W101FairgroundsVisit.CloseControl))) break;
                    first = next;
                }
                // OCR of a busy screen can take longer than the freshness limit. When the
                // confirmed selector is close to stale, prove it is still current with a new
                // capture whose control pixels match, instead of another OCR pass.
                if (confirmedName is not null && confirmed.Controls.Length > 0 && scope.Ready() &&
                    FrameTimeline.TimestampMs() - confirmed.Frame.CapturedMs > ModuleRecognition.MaximumAgeMs - 100 &&
                    File.Exists(Path.Combine(context.Directory, confirmedName + ".bmp")))
                {
                    using var reference = new Bitmap(Path.Combine(context.Directory, confirmedName + ".bmp"));
                    var regions = confirmed.Controls.Select(control => control.Bounds).ToArray();
                    var refreshed = await W101ModuleObserver.ReadCapturedFrameAsync<ModuleVisualRecognition?>(target, geometry, scope.Ready,
                        (image, stamp, _) =>
                        {
                            if (stamp <= confirmed.Frame.CapturedMs || !ControlPixelsUnchanged(reference, image, regions))
                                return Task.FromResult<ModuleVisualRecognition?>(null);
                            using var encoded = new MemoryStream();
                            image.Save(encoded, ImageFormat.Bmp);
                            var bytes = encoded.GetBuffer().AsMemory(0, checked((int)encoded.Length));
                            var hash = Convert.ToHexString(SHA256.HashData(bytes.Span)).ToLowerInvariant();
                            File.WriteAllBytes(Path.Combine(context.Directory, confirmedName + "-pixel-refresh.bmp"), bytes.ToArray());
                            return Task.FromResult<ModuleVisualRecognition?>(confirmed with
                            {
                                Frame = confirmed.Frame with { ImageSha256 = hash, CapturedMs = stamp },
                                Reason = confirmed.Reason + "+pixel-refresh"
                            });
                        }, ct).ConfigureAwait(false);
                    if (refreshed is not null) return refreshed;
                }
                return confirmed;
            }
            async Task<RoutineReceipt> Dispatch(OperationContext context, ModuleDecision proposal, ModuleVisualRecognition evidence,
                Func<bool> ready, CancellationToken ct)
            {
                var plan = proposal.Action == W101FairgroundsVisit.Open
                    ? new PetDancePostGamePlan(PetDanceLifecycleAction.InteractX, true, "verified-fairgrounds-sigil")
                    : proposal.Action == W101FairgroundsVisit.Close && CloseBounds(evidence) is { } bounds
                        ? new PetDancePostGamePlan(PetDanceLifecycleAction.CloseFairgroundsSelector, true, "verified-fairgrounds-close", bounds)
                    : proposal.Action == W101FairgroundsVisit.SelectConjuration && captureConjuration &&
                      ControlBounds(evidence, W101FairgroundsVisit.ConjurationControl) is { } tile
                        ? new PetDancePostGamePlan(PetDanceLifecycleAction.Play, true, "verified-conjuration-tile", tile)
                    : proposal.Action == W101FairgroundsVisit.PlayConjuration && captureConjuration &&
                      evidence.Scene == W101ConjurationInstructions.Scene &&
                      ControlBounds(evidence, W101FairgroundsVisit.ConjurationPlayControl) is { } button
                        ? new PetDancePostGamePlan(PetDanceLifecycleAction.Play, true, "verified-conjuration-play", button)
                    : proposal.Action == W101FairgroundsVisit.CloseConjuration && captureConjuration &&
                      W101MenuRecognition.IsConjurationPanel(evidence.Scene) &&
                      ControlBounds(evidence, W101FairgroundsVisit.ConjurationCloseControl) is { } instructionsClose
                        ? new PetDancePostGamePlan(PetDanceLifecycleAction.CloseFairgroundsSelector, true, "verified-conjuration-close", instructionsClose)
                    : proposal.Action == W101FairgroundsVisit.ContinueConjurationRewards && captureConjuration &&
                      evidence.Scene == W101ConjurationInstructions.RewardsScene &&
                      ControlBounds(evidence, W101FairgroundsVisit.ConjurationRewardControl) is { } continueButton
                        ? new PetDancePostGamePlan(PetDanceLifecycleAction.CloseFairgroundsSelector, true, "verified-conjuration-rewards-continue", continueButton)
                        : namedGame is not null ? NamedGamePlan(namedGame, proposal.Action, evidence) : null;
                if (plan is null || !ready())
                    return new(proposal.ProposalId!, proposal.ActionId!, FrameTimeline.TimestampMs(), false, true);
                var sent = await menu.DispatchAsync(plan, target.Window, geometry, ready, ct, scope.Ready).ConfigureAwait(false);
                if (sent.Accepted && sent.InputReleased &&
                    (proposal.Action == namedGame?.Play && namedGame is not null || proposal.Action == W101FairgroundsVisit.PlayConjuration))
                    playedGame = true;
                if (transportDiagnostics.Count < 32)
                    transportDiagnostics.Add(new { proposal.ActionId, proposal.ProposalId, sent.Accepted, sent.InputReleased, sent.Reason });
                if (captureDuelingDiego && sent.Accepted && sent.InputReleased)
                {
                    var game = W101FairgroundsGame.DuelingDiego;
                    if (proposal.Action == game.Play || proposal.Action == game.Close && evidence.Scene == game.Board)
                        expectDiegoRewards = true;
                    else if (proposal.Action == game.Select ||
                        proposal.Action == game.Close && evidence.Scene == game.Scores)
                        expectDiegoRewards = false;
                }
                if (sorceryReference is not null && sent.Accepted && sent.InputReleased)
                {
                    var game = W101FairgroundsGame.SorceryStones;
                    if (proposal.Action == game.Play) expectSorceryRewards = true;
                    else if (proposal.Action == game.Select || proposal.Action == game.Close && evidence.Scene == game.Scores)
                        expectSorceryRewards = false;
                }
                return new(proposal.ProposalId!, proposal.ActionId!, FrameTimeline.TimestampMs(), sent.Accepted, sent.InputReleased);
            }
            Task<bool> Resume(string stage, CancellationToken ct)
            {
                expectDiegoRewards = guidedDiego == FairgroundsGuidedPhase.Finish || diegoSprites is not null && playedGame;
                expectSorceryRewards = false;
                bool CaptureSizeMatches()
                {
                    try { return WindowObserver.GetCaptureSize(target.Window) == geometry; }
                    catch (Exception error) when (error is InvalidOperationException or System.Runtime.InteropServices.COMException)
                    { return false; }
                }
                return scope.ResumeWithCountdownAsync(Path.Combine(owner.Directory, "resume-" + stage), ct, CaptureSizeMatches);
            }

            // Read-only UI-tree survey for background awareness: one scoped, restored read per scene change
            // (bounded), saved under ui-survey/<label>, so minigame windows can be mapped from the backend.
            var surveyReads = 0;
            async Task<W101FairgroundsUiScene?> SurveyUiTree(OperationContext context, string label, CancellationToken ct)
            {
                if (!scope.Ready() || surveyReads >= 30) return null;
                var safe = new string(label.Select(c => char.IsAsciiLetterOrDigit(c) || c == '-' ? c : '-').ToArray());
                var child = context with { Directory = Path.Combine(context.Directory, "ui-survey", $"{surveyReads:D2}-{safe}") };
                Directory.CreateDirectory(child.Directory);
                try
                {
                    var sample = await W101UiTreeOperation.ReadOwnedAsync(child, target, launch, surveyReads++, ct).ConfigureAwait(false);
                    if (!sample.CleanupConfirmed || !sample.HookRestored)
                    {
                        context.Input?.RequireRecovery("Fairgrounds UI-tree survey did not verify reader cleanup.");
                        return null;
                    }
                    // Classify the saved tree: the client's own windows say which screen is up.
                    var file = Directory.GetFiles(child.Directory, "ui-observations.jsonl", SearchOption.AllDirectories).FirstOrDefault();
                    return file is not null && W101FairgroundsUiScenes.Load(file) is { } tree
                        ? W101FairgroundsUiScenes.Classify(tree.Windows, tree.Title) : null;
                }
                catch (W101UiObservationUnavailableException) { return null; }
                catch (W101UiObservationCancelledException) { return null; }
                catch
                {
                    context.Input?.RequireRecovery("Fairgrounds UI-tree survey ended without a cleanup receipt.");
                    throw;
                }
            }

            async Task<bool?> ReadLoading(OperationContext context, CancellationToken ct)
            {
                if (!scope.Ready() || loadingReads >= 4) return null;
                var child = context with { Directory = Path.Combine(context.Directory, "loading-checks") };
                try
                {
                    var sample = await W101UiTreeOperation.ReadOwnedAsync(child, target, launch, loadingReads++, ct).ConfigureAwait(false);
                    if (!sample.CleanupConfirmed || !sample.HookRestored)
                    {
                        context.Input?.RequireRecovery("Fairgrounds loading observation did not verify reader cleanup.");
                        return null;
                    }
                    var now = DateTime.UtcNow.Ticks;
                    return sample.Target == target && sample.SchemaVersion == 1 && sample.Operation == W101UiTreeOperation.Version &&
                        sample.SourceSha256 == WizwalkerOperation.SourceSha256 && sample.Status == "observed" && scope.Ready() &&
                        sample.ObservedUtcTicks > 0 && sample.ObservedUtcTicks <= now &&
                        now - sample.ObservedUtcTicks <= TimeSpan.FromSeconds(2).Ticks ? sample.Loading : null;
                }
                catch (W101UiObservationUnavailableException) { return null; }
                catch (W101UiObservationCancelledException) { return null; }
                catch
                {
                    context.Input?.RequireRecovery("Fairgrounds loading observer ended without a cleanup receipt.");
                    throw;
                }
            }

            async Task<W101PotionSnapshot?> ReadPotions(OperationContext context, CancellationToken ct)
            {
                if (!scope.Ready()) return null;
                var child = context with { Directory = Path.Combine(context.Directory, "potion-observations") };
                var index = potionReads++;
                if (!useVisualPotions)
                {
                    try
                    {
                        var sample = await W101UiTreeOperation.ReadOwnedAsync(child, target, launch, index, ct,
                            includePoseContext: false, includeResourceContext: true).ConfigureAwait(false);
                        if (sample.RunId != context.Request.Id || !scope.Ready()) return null;
                        if (W101ConjurationRefill.ReadSnapshot(sample, target, DateTime.UtcNow.Ticks) is { } current)
                            return current;
                    }
                    catch (W101UiObservationUnavailableException) { }
                    catch (W101UiObservationCancelledException) when (!ct.IsCancellationRequested) { return null; }
                    catch
                    {
                        if (!ct.IsCancellationRequested)
                            context.Input?.RequireRecovery("Potion observation ended without a cleanup receipt.");
                        throw;
                    }
                }

                // Once the source is selected, keep it consistent across the
                // result comparison. Only the selected W101 HUD is retained.
                if (index > 0 && !useVisualPotions || !scope.Ready()) return null;
                async Task<(W101PotionSnapshot? Snapshot, double Stamp)> ObservePotions(int sample) =>
                    await W101ModuleObserver.ReadCapturedFrameAsync<(W101PotionSnapshot? Snapshot, double Stamp)>(
                        target, geometry, scope.Ready, (image, stamp, cancel) =>
                    {
                        var count = W101ConjurationRefill.ReadTinyHud(image);
                        if (count is not { } stock || stamp > FrameTimeline.TimestampMs() || FrameTimeline.TimestampMs() - stamp > 300)
                            return Task.FromResult<(W101PotionSnapshot?, double)>((null, stamp));
                        var ticks = DateTime.UtcNow.Ticks;
                        using var hud = image.Clone(W101ConjurationRefill.HudRegion, PixelFormat.Format32bppArgb);
                        var path = Path.Combine(context.Directory, $"quick-refill-hud-{index:D2}-{sample}.png");
                        hud.Save(path, ImageFormat.Png);
                        return Task.FromResult<(W101PotionSnapshot?, double)>((new(target, ticks, stock.Usable, stock.Exact ? 4 : null,
                            Source: "tiny-hud-upright-bottles", ImageSha256: GameExperiments.Digest(path),
                            Exact: stock.Exact, VisitId: context.Request.Id, PartialChargeVisible: stock.PartialChargeVisible), stamp));
                    }, ct).ConfigureAwait(false);
                try
                {
                    var first = await ObservePotions(0).ConfigureAwait(false);
                    await Task.Delay(100, ct).ConfigureAwait(false);
                    var second = await ObservePotions(1).ConfigureAwait(false);
                    if (first.Snapshot is null || second.Snapshot is null || second.Stamp <= first.Stamp ||
                        first.Snapshot.Usable != second.Snapshot.Usable ||
                        first.Snapshot.PartialChargeVisible != second.Snapshot.PartialChargeVisible || !scope.Ready()) return null;
                    useVisualPotions = true;
                    return first.Snapshot.Exact && second.Snapshot.Exact ? second.Snapshot : second.Snapshot with { Exact = false, Capacity = null };
                }
                catch (InvalidOperationException) when (!ct.IsCancellationRequested && context.Input?.RecoveryRequired != true) { return null; }
            }

            var runtime = new W101FairgroundsVisitRuntime(scope.Ready, FrameTimeline.TimestampMs, Observe, Dispatch,
                (context, ct) => W101IdleCycleOperation.RunPendingIdleAsync(context, target, idle, scope, ct), Resume,
                captureConjuration && !playConjuration ? PlayConjurationAsync : null, ReadLoading,
                quickRefill || conjurationStopLevel.HasValue
                    ? new(ReadPotions, () => matcher?.StopLevelVerified, conjurationStopLevel, RequireRefill: quickRefill) : null,
                RoutineBoardCapture(),
                VerifyConjurationGameplay: matcher is not null && !quickRefill && !conjurationStopLevel.HasValue
                    ? () => matcher.MatchVerified && (!playAll || matcher.NaturalResultReached) : null,
                NaturalFinish: potionMotionPlayAll || playAll && !conjurationStopLevel.HasValue,
                VerifyDiegoJump: diegoJumpTrial ? () => diegoJumpVerified : null,
                SurveyUiTree: playGame is null ? null : SurveyUiTree);

            async Task<int> PlayConjurationAsync(OperationContext context, double after, CancellationToken ct)
                {
                    var frames = new List<W101ConjurationMatch.PreviewFrame>();
                    var previewIndex = 0;
                    var count = await W101ConjurationBurst.CaptureAsync(target, geometry, context.Directory, after, scope.Ready, ct,
                        matcher is null ? null : (bitmap, stamp) => frames.Add(matcher.Inspect(bitmap, stamp, playRounds))).ConfigureAwait(false);
                    if (matcher is not null && ShouldRunConjurationMatcher(playRounds, count))
                        await matcher.RunAsync(target, geometry, context.Directory, frames, scope.Ready, menu, ct,
                            playRounds ? async (level, stamp, cancellation) =>
                            {
                                var roundDirectory = Path.Combine(context.Directory, $"conjuration-level-{level:D2}-preview-{++previewIndex:D2}");
                                Directory.CreateDirectory(roundDirectory);
                                var next = new List<W101ConjurationMatch.PreviewFrame>();
                                await W101ConjurationBurst.CaptureAsync(target, geometry, roundDirectory, stamp, scope.Ready,
                                    cancellation, (bitmap, time) => next.Add(matcher.Inspect(bitmap, time, fullGrid: true)),
                                    maximumSavedFrames: noLimit ? 0 : W101ConjurationBurst.MaximumFrames).ConfigureAwait(false);
                                return next;
                            } : null, playRounds ? Resume : null,
                            conjurationStopLevel ?? (defaultRefillStop ? W101ConjurationRefill.StopLevel : null),
                            afterPlay: after, minimumStopScore: defaultRefillStop ? W101ConjurationRefill.LastVerifiedRefillScore : 0,
                            maximumStopLevel: defaultRefillStop ? W101ConjurationRefill.MaximumCloseLevel : null).ConfigureAwait(false);
                    return count;
                }

            W101FairgroundsBoardCapture? RoutineBoardCapture() =>
                inspectGame is not null ? new(inspectGame, Record: null) :
                namedGame is not null ? new(namedGame, guidedDiego != FairgroundsGuidedPhase.None ? null : async (context, after, ct) =>
                {
                    // Conjuration: its proven matcher-backed full game, driven by the routine host.
                    if (playConjuration)
                    {
                        var frames = await PlayConjurationAsync(context, after, ct).ConfigureAwait(false);
                        playOutcome = matcher is not null && matcher.MatchVerified && matcher.NaturalResultReached;
                        return frames;
                    }
                    if (diegoSprites is not null)
                    {
                        var result = await W101DuelingDiegoPlay.RunAsync(context, target.Window, geometry, after,
                            scope.Ready, scope.Tag, diegoSprites, Resume, ct).ConfigureAwait(false);
                        diegoGameOutcome = result.NaturalResult;
                        return result.Frames;
                    }
                    // Potion Motion: its proven full-game player, now driven by the routine host.
                    if (playGame == W101FairgroundsGame.PotionMotion)
                    {
                        var result = await W101PotionMotionTrial.RunAsync(target, geometry, context.Directory, after,
                            scope.Ready, menu, fullGame: true, noLimit: true, Resume, ct).ConfigureAwait(false);
                        playOutcome = result.Verified;
                        return result.Frames;
                    }
                    // The wrapper has pressed PLAY!; the game's own player (if any) plays the round.
                    if (gamePlayer is not null)
                    {
                        var result = await gamePlayer.PlayAsync(new(context, target.Window, geometry, after, scope.Ready, scope.Tag, () => scope.ReadinessReason, Resume), ct)
                            .ConfigureAwait(false);
                        playOutcome = result.NaturalResult;
                        return result.Frames;
                    }
                    if (diegoJumpTrial)
                    {
                        var result = await W101DuelingDiegoJump.RunAsync(context, target.Window, geometry, after,
                            scope.Ready, scope.Tag, ct).ConfigureAwait(false);
                        diegoJumpVerified = result.Verified;
                        return result.Frames;
                    }
                    if (playPotionMotion)
                    {
                        var result = await W101PotionMotionTrial.RunAsync(target, geometry, context.Directory, after,
                            scope.Ready, menu, potionMotionPlayAll, noLimit, potionMotionPlayAll ? Resume : null, ct).ConfigureAwait(false);
                        potionMotionVerified = result.Verified;
                        return result.Frames;
                    }
                    if (playSorcery && sorceryReference is not null)
                    {
                        var result = await W101SorceryStonesTrial.RunAsync(context, target, geometry, sorceryReference,
                            after, scope.Ready, menu, sorcerySwapCount, ct).ConfigureAwait(false);
                        sorcerySwapVerified = result.Verified;
                        return result.Observations;
                    }
                    var board = Directory.CreateDirectory(Path.Combine(context.Directory, namedGame.Id + "-board"));
                    return await W101ConjurationBurst.CaptureAsync(target, geometry, board.FullName, after, scope.Ready, ct,
                        namedGame: captureDuelingDiego || sorceryReference is not null ? namedGame : null,
                        maximumSavedFrames: sorceryReference is not null ? 24 : W101ConjurationBurst.MaximumFrames)
                        .ConfigureAwait(false);
                }, diegoSprites is not null ? () => diegoGameOutcome : (gamePlayer is not null || playGame == W101FairgroundsGame.PotionMotion || playConjuration) && !closeOnly ? () => playOutcome : playPotionMotion ? () => potionMotionVerified :
                    playSorcery ? () => sorcerySwapVerified : null,
                    WaitForBoard: captureDuelingDiego, RecoveryOnly: recoverSorcery || closeOnly, Rounds: rounds, Guided: guidedDiego) : null;
            // Minigame play and close-only visits run through the shared routine graph runner; inspections and the
            // older per-game capture paths keep the existing visit until they are migrated.
            var outcome = playGame is not null
                ? await W101FairgroundsRoutineHost.RunOwnedAsync(owner, geometry, runtime, playGame, closeOnly ? 0 : rounds, token,
                    playGame == W101FairgroundsGame.PotionMotion && !closeOnly ? ReadPotions : null,
                    boardCaptureOnly: !closeOnly && gamePlayer is null && playGame != W101FairgroundsGame.PotionMotion &&
                        !playConjuration && !diegoViaRoutine && !playSorcery).ConfigureAwait(false)
                : await W101FairgroundsVisit.RunOwnedAsync(owner, geometry, runtime, token).ConfigureAwait(false);
            if (playedGame)
            {
                var path = Path.Combine(owner.Directory, "minigame-host-result.json");
                try
                {
                    GameExperiments.WriteAtomic(path, new { game = resultGame?.Id, source = "wizard101-client-host-log",
                        candidate = hostResults?.Read(), qualified = false });
                    outcome = outcome with { Artifacts = [.. outcome.Artifacts, path] };
                }
                catch (Exception error) when (error is IOException or UnauthorizedAccessException) { }
            }
            if (transportDiagnostics.Count == 0) return outcome;
            var diagnostics = Path.Combine(owner.Directory, "fairgrounds-transport.json");
            try
            {
                GameExperiments.WriteAtomic(diagnostics, transportDiagnostics);
                return outcome with { Artifacts = [.. outcome.Artifacts, diagnostics] };
            }
            catch (Exception error) when (error is IOException or UnauthorizedAccessException)
            {
                // Keep the scheduler's action and cleanup outcome if optional diagnostics cannot be saved.
                return outcome;
            }
        });
    }

    internal static bool FullGameRunsWithoutDeadline(bool conjurationFullGame, int? stopLevel,
        bool potionMotionFullGame, int? potionMotionTimeoutSeconds) =>
        conjurationFullGame && stopLevel is null || potionMotionFullGame && potionMotionTimeoutSeconds is null;

    internal static PetDancePostGamePlan? NamedGamePlan(W101FairgroundsGame game, ModuleAction? action, ModuleVisualRecognition evidence)
    {
        var sorceryPaused = game == W101FairgroundsGame.SorceryStones && evidence.Scene == SorceryStonesVision.PausedScene &&
            evidence.VisualFacts.Contains(SorceryStonesVision.PauseFact);
        if (action == W101FairgroundsVisit.ResumeSorcery && sorceryPaused && ControlBounds(evidence, game.Close.ControlId) is not null)
            return new(PetDanceLifecycleAction.SorceryResume, true, "verified-sorcery-pause-banner");
        if (action is null || ControlBounds(evidence, action.ControlId) is not { } bounds) return null;
        // Shared next-page arrow on multi-page instructions (template-verified, same spot for every game).
        if (action == game.NextPage && evidence.Scene == game.Instructions && ControlBounds(evidence, game.Close.ControlId) is not null)
            return new(PetDanceLifecycleAction.Play, true, $"verified-{game.Id}-next-page", bounds);
        if (action == game.Select && (evidence.Scene is W101FairgroundsSelector.Scene or "NativeIdle") &&
            evidence.VisualFacts.Contains(W101FairgroundsSelector.VisibleFact) &&
            (game != W101FairgroundsGame.DuelingDiego || CloseBounds(evidence) is not null) ||
            action == game.Play && evidence.Scene == game.Instructions && ControlBounds(evidence, game.Close.ControlId) is not null)
            return new(PetDanceLifecycleAction.Play, true, $"verified-{game.Id}-entry", bounds);
        if (action == game.Close && (evidence.Scene == game.Instructions || evidence.Scene == game.Board || evidence.Scene == game.Scores || sorceryPaused) ||
            action == game.ContinueRewards && evidence.Scene == game.Rewards &&
            (game != W101FairgroundsGame.DuelingDiego || W101DuelingDiegoPanels.ResultControl(evidence) == action.ControlId))
            return new(PetDanceLifecycleAction.CloseFairgroundsSelector, true, $"verified-{game.Id}-dismissal", bounds);
        return null;
    }

    // Sparse color signature from the observed Conjuration entry loading artwork.
    // A positive match can only defer input. Scene exit still needs fresh controls.
    internal static bool IsLoadingFrame(Bitmap image)
    {
        if (image.Width < 800 || image.Height < 450) return false;
        ReadOnlySpan<int> colors =
        [
            0x582529, 0x58250d, 0x3b3149, 0x503144, 0x0fb6de, 0x564f90, 0x6c6537, 0x374787, 0x394c91,
            0x871d2a, 0xb682bb, 0x2c1e13, 0x4e3a1a, 0x3f3425, 0x3a3038, 0x988934, 0x5d67b3, 0x272559,
            0x6c303e, 0xa57539, 0xbc98b2, 0x4a2a47, 0x8d6f8a, 0xbaa7ea, 0xa598cd, 0x382125, 0x7f525f,
            0x851e2f, 0x76494d, 0x946465, 0x83546c, 0x856773, 0xa28ec8, 0x5a5dbd, 0x494399, 0x4c47a2,
            0x4a2b2c, 0x6b384a, 0x4e2e3b, 0x5c3546, 0x725272, 0x5c4b74, 0x524973, 0x4d4573, 0x46418d,
            0x3e223e, 0x422442, 0x4e2d47, 0x5a395a, 0x523852, 0x493b62, 0x373052, 0x453d79, 0x3e3c79
        ];
        for (int y = 0; y < 6; y++)
        {
            var similar = 0;
            for (int x = 0; x < 9; x++)
            {
                var expected = Color.FromArgb(colors[y * 9 + x]);
                var sample = image.GetPixel((int)Math.Round(image.Width * (x + 1) / 10d),
                    (int)Math.Round(image.Height * (y + 1) / 7d));
                if (Math.Abs(expected.R - sample.R) + Math.Abs(expected.G - sample.G) + Math.Abs(expected.B - sample.B) <= 45)
                    similar++;
            }
            if (similar < 7) return false;
        }
        return true;
    }

    internal static bool NeedsSelectorConfirmation(string stage, ModuleVisualRecognition seen) =>
        stage.StartsWith("after-open", StringComparison.Ordinal) ||
        seen.VisualFacts.Contains(W101FairgroundsSelector.VisibleFact);

    internal static bool StableClose(ModuleVisualRecognition first, ModuleVisualRecognition next) =>
        first.Frame.Binding == next.Frame.Binding && first.Frame.Geometry == next.Frame.Geometry &&
        next.Frame.CapturedMs > first.Frame.CapturedMs && next.Frame.CapturedMs - first.Frame.CapturedMs <= 2000 &&
        CloseBounds(first) is { } prior && CloseBounds(next) is { } current && PetDanceNativeIdle.BoundsStable(prior, current);

    private static RectangleF? CloseBounds(ModuleVisualRecognition frame)
    {
        if (frame.Scene is not (W101FairgroundsSelector.Scene or "NativeIdle") ||
            !frame.VisualFacts.Contains(W101FairgroundsSelector.VisibleFact)) return null;
        return ControlBounds(frame, W101FairgroundsVisit.CloseControl);
    }

    private static double SkyAt(Bitmap image, Rectangle arena)
    {
        using var crop = image.Clone(arena, PixelFormat.Format32bppArgb);
        return W101SkullRidersPlay.SkyFraction(crop);
    }

    internal static bool StableControl(ModuleVisualRecognition first, ModuleVisualRecognition next, string id) =>
        first.Frame.Binding == next.Frame.Binding && first.Frame.Geometry == next.Frame.Geometry &&
        next.Frame.CapturedMs > first.Frame.CapturedMs && next.Frame.CapturedMs - first.Frame.CapturedMs <= 2000 &&
        ControlBounds(first, id) is { } prior && ControlBounds(next, id) is { } current && PetDanceNativeIdle.BoundsStable(prior, current);

    /// <summary>True when every control region looks the same in both captures (mean absolute
    /// channel difference at most <paramref name="tolerance"/>). Used to carry an OCR-confirmed
    /// static panel onto a newer frame without another slow OCR pass.</summary>
    internal static bool ControlPixelsUnchanged(Bitmap reference, Bitmap current, IEnumerable<RectangleF> regions, double tolerance = 12)
    {
        if (reference.Size != current.Size) return false;
        var any = false;
        foreach (var region in regions)
        {
            var box = Rectangle.Intersect(Rectangle.Round(region), new(Point.Empty, reference.Size));
            if (box.Width < 4 || box.Height < 4) return false;
            any = true;
            using var a = reference.Clone(box, PixelFormat.Format32bppArgb);
            using var b = current.Clone(box, PixelFormat.Format32bppArgb);
            var da = a.LockBits(new(Point.Empty, box.Size), ImageLockMode.ReadOnly, PixelFormat.Format32bppArgb);
            var db = b.LockBits(new(Point.Empty, box.Size), ImageLockMode.ReadOnly, PixelFormat.Format32bppArgb);
            try
            {
                var bytesA = new byte[da.Stride * box.Height];
                var bytesB = new byte[db.Stride * box.Height];
                System.Runtime.InteropServices.Marshal.Copy(da.Scan0, bytesA, 0, bytesA.Length);
                System.Runtime.InteropServices.Marshal.Copy(db.Scan0, bytesB, 0, bytesB.Length);
                long sum = 0, count = 0;
                for (var y = 0; y < box.Height; y += 2)
                for (var x = 0; x < box.Width; x += 2)
                {
                    var i = y * da.Stride + x * 4;
                    sum += Math.Abs(bytesA[i] - bytesB[i]) + Math.Abs(bytesA[i + 1] - bytesB[i + 1]) + Math.Abs(bytesA[i + 2] - bytesB[i + 2]);
                    count += 3;
                }
                if (count == 0 || sum / (double)count > tolerance) return false;
            }
            finally
            {
                a.UnlockBits(da);
                b.UnlockBits(db);
            }
        }
        return any;
    }

    private static RectangleF? ControlBounds(ModuleVisualRecognition frame, string id)
    {
        var controls = frame.Controls.Where(control => control.ControlId == id).Take(2).ToArray();
        return controls.Length == 1 && ModuleRecognition.ValidBounds(controls[0].Bounds, frame.Frame.Geometry) ? controls[0].Bounds : null;
    }
}
