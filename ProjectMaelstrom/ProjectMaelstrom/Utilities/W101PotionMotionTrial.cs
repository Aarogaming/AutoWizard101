using System.Drawing.Imaging;
using System.Runtime.InteropServices;

namespace ProjectMaelstrom.Utilities;

/// <summary>Owned drags with settled-board verification and optional score evidence.</summary>
internal static class W101PotionMotionTrial
{
    internal const string ReportName = "potion-motion-drag.json";
    internal sealed record Result(int Frames, bool Verified);
    internal sealed record Observation(int? Score, int? Level, double Stamp, PotionMotionBoard? Board);
    private sealed record SlideSample(Observation? Frame, double CheckedMs, string Decision);
    private sealed record Slide(PotionMotionMove Move, int? BeforeScore, int? AfterScore, int? Level,
        double Dispatched, double Observed, string Verification);
    private sealed record DelayedBoard(Bitmap Image, Rectangle Bounds, double Stamp, int? Score, int? Level);
    private static readonly Rectangle BoardEvidenceBounds = new(958, 455, 635, 645);
    private const double UnchangedGridGraceMs = 15000;

    internal static bool IsDelayedBoardEvidence(double releasedMs, double capturedMs) =>
        double.IsFinite(releasedMs) && double.IsFinite(capturedMs) && capturedMs - releasedMs >= 6000;

    internal static async Task<(int? Score, int? Level)> ReadFooterAsync(Bitmap image, PetDanceMenuOcr ocr, CancellationToken token)
    {
        // Leave room for both the leading score digits and the trailing level digits.
        var left = image.Width * 44 / 100;
        var right = image.Width * 56 / 100;
        var strip = Rectangle.FromLTRB(left, image.Height * 73 / 100, right, image.Height * 80 / 100);
        var primary = ParseFooter(await ocr.ReadRegionAsync(image, strip, 2, token, PetDanceTextContrast.DarkText)
            .ConfigureAwait(false));
        if (primary.Score.HasValue) return primary;

        // The parchment rails in the broad strip can suppress an otherwise clear text line.
        var line = Rectangle.FromLTRB(left, image.Height * 75 / 100, right, image.Height * 78 / 100);
        var narrow = ParseFooter(await ocr.ReadRegionAsync(image, line, 3, token, PetDanceTextContrast.BlackInk, whitePadding: 8)
            .ConfigureAwait(false));
        if (narrow.Score.HasValue) return narrow;

        // OCR sometimes drops the whole row when the two separated fields share a crop.
        var center = image.Width / 2;
        var score = Rectangle.FromLTRB(left, line.Top, center, line.Bottom);
        var level = Rectangle.FromLTRB(center, line.Top, right, line.Bottom);
        var scoreWords = await ocr.ReadRegionAsync(image, score, 3, token, PetDanceTextContrast.BlackInk, whitePadding: 8)
            .ConfigureAwait(false);
        var levelWords = await ocr.ReadRegionAsync(image, level, 3, token, PetDanceTextContrast.BlackInk, whitePadding: 8)
            .ConfigureAwait(false);
        var split = ParseFooter([.. scoreWords, .. levelWords]);
        return (split.Score, split.Level ?? narrow.Level ?? primary.Level);
    }

    private static (int? Score, int? Level) ParseFooter(IReadOnlyList<PetDanceMenuWord> words)
    {
        var line = string.Join(" ", words.OrderBy(word => word.Bounds.Left).Select(word => word.Text));
        return W101ConjurationMatch.ParseScore(line.StartsWith("Level", StringComparison.OrdinalIgnoreCase) ? line : "Score: " + line);
    }

    internal sealed class SlideProgressWindow(double startedMs, int? startingScore)
    {
        private const double QuietMs = 2500;
        private const int MaximumRefreshes = 2;
        private readonly int _startingScore = startingScore ?? -1;
        private double _lastProgressMs = startedMs;
        private int _highestScore = startingScore ?? -1;
        private bool _boardReadAtHighestScore;
        private int _refreshes;

        internal bool SawScoreAdvance => _startingScore >= 0 && _highestScore > _startingScore;

        internal bool CanRead(double now) => now - _lastProgressMs is >= 0 and < QuietMs;

        internal bool TryRefresh(double now)
        {
            if (_refreshes >= MaximumRefreshes || !double.IsFinite(now) || now - _lastProgressMs < QuietMs) return false;
            _refreshes++;
            _lastProgressMs = now;
            return true;
        }

        internal void Observe(Observation? frame, double checkedMs)
        {
            if (frame is null || frame.Score is not { } score || score <= _startingScore || score < _highestScore ||
                frame.Stamp < _lastProgressMs || checkedMs - frame.Stamp is not (>= 0 and <= ModuleRecognition.MaximumAgeMs)) return;
            if (score == _highestScore && (_boardReadAtHighestScore || frame.Board is null)) return;
            _highestScore = score;
            _boardReadAtHighestScore = frame.Board is not null;
            _lastProgressMs = frame.Stamp;
        }
    }

    internal static async Task<Result> RunAsync(WizwalkerTarget target, Size geometry, string directory, double after,
        Func<bool> ready, PetDanceMenuInput menu, bool fullGame, bool noLimit,
        Func<string, CancellationToken, Task<bool>>? resume, CancellationToken token)
    {
        int frames = 0;
        var path = Path.Combine(directory, ReportName);
        var reason = "qualified-board-unavailable";
        Observation? before = null, settled = null, outcome = null, lastDragBaseline = null;
        PotionMotionMove? move = null;
        PetDanceMenuReceipt? receipt = null;
        double? dispatched = null;
        DelayedBoard? delayedBoard = null;
        var slides = new List<Slide>();
        var lastDrag = new List<SlideSample>();
        var unconfirmedOnBoard = new HashSet<PotionMotionMove>();
        PotionMotionBoard? retryBoard = null;
        int attemptedDrags = 0, unchangedGridReplans = 0;
        int boardRefreshes = 0, resultRefreshes = 0, resumes = 0;
        int paletteLevel = 1;
        var studiedLevels = new HashSet<int>();
        var unreadableLevels = new Dictionary<int, double>();
        var persistentUnreadableLevels = new HashSet<int>();
        string? naturalEnd = null;
        bool verified = false;
        var ocr = new PetDanceMenuOcr();
        await using var capture = new W101ModuleObserver.FrameReader(target, geometry, ready);
        using var levelThree = fullGame ? new PotionMotionLevelThreeRecorder(directory) : null;
        int evidenceSequence = 0;
        bool sawLevelThree = false;
        bool resumeBlocked = false;
        var deadline = fullGame ? double.PositiveInfinity : FrameTimeline.TimestampMs() + 15000;
        double lastResultCheck = double.NegativeInfinity;

        async Task<bool> ReadyToRead()
        {
            token.ThrowIfCancellationRequested();
            if (resumeBlocked) return false;
            return ready() || await TryResume().ConfigureAwait(false);
        }

        async Task<bool> TryResume()
        {
            if (resume is null || resumeBlocked || GameInputLease.Current?.RecoveryRequired == true) return false;
            await capture.DisposeAsync().ConfigureAwait(false);
            if (!await resume($"potion-motion-{resumes + 1}", token).ConfigureAwait(false))
            {
                resumeBlocked = true;
                reason = "window-recovery-unverified";
                return false;
            }
            resumes++;
            return ready();
        }

        async Task<Observation?> Read(double laterThan, bool initial)
        {
            var sequence = initial ? ++evidenceSequence : evidenceSequence;
            try
            {
                return await capture.ReadAsync<Observation?>(async (image, stamp, ct) =>
                {
                    if (stamp <= laterThan) return null;
                    var (score, level) = await ReadFooterAsync(image, ocr, ct).ConfigureAwait(false);
                    if (score is null || level is null)
                    {
                        if (fullGame && stamp - lastResultCheck >= 1000)
                        {
                            lastResultCheck = stamp;
                            naturalEnd = await ReadResult(image, ct).ConfigureAwait(false);
                        }
                        if (naturalEnd is not null || !fullGame) return null;
                    }
                    var freshLevelThree = level == 3 && Fresh(stamp);
                    sawLevelThree |= freshLevelThree;
                    var grid = W101PotionMotionVision.BastionOpeningGrid;
                    var readingBoard = fullGame || initial || score > before?.Score;
                    var board = initial && !fullGame ? W101PotionMotionVision.ReadOpeningBoard(image, grid, level ?? 0)
                        : readingBoard ? W101PotionMotionVision.ReadBoard(image, grid, level ?? paletteLevel) : null;
                    if (initial && freshLevelThree && score is { } measured) levelThree?.Observe(image, sequence, stamp, measured);
                    if (readingBoard && board is null && level is > 1 && Fresh(stamp))
                    {
                        if (unreadableLevels.Count < 8 && unreadableLevels.TryAdd(level.Value, stamp))
                            image.Save(Path.Combine(directory, $"potion-motion-level-{level}-unreadable.bmp"), ImageFormat.Bmp);
                        else if (unreadableLevels.TryGetValue(level.Value, out var firstUnknown) &&
                            stamp - firstUnknown >= 2500 && persistentUnreadableLevels.Add(level.Value))
                            image.Save(Path.Combine(directory, $"potion-motion-level-{level}-persistent-unreadable.png"), ImageFormat.Png);
                    }
                    if (!initial && board is null) RetainDelayedBoard(image, stamp, score, level);
                    if (initial && board is null) return null;
                    frames++;
                    if (initial && frames <= 2 || !initial && before is not null && score > before.Score && slides.Count == 0)
                        image.Save(Path.Combine(directory, initial ? $"potion-motion-before-{frames}.bmp" : "potion-motion-after.bmp"), ImageFormat.Bmp);
                    if (initial && level is > 1 && studiedLevels.Count < 8 && studiedLevels.Add(level.Value))
                        image.Save(Path.Combine(directory, $"potion-motion-level-{level}-first-grid.bmp"), ImageFormat.Bmp);
                    return new Observation(score, level, stamp, board);
                }, token, laterThan).ConfigureAwait(false);
            }
            catch (W101FrameUnavailableException) when (fullGame && GameInputLease.Current?.RecoveryRequired != true)
            {
                return null;
            }
            catch (Exception error) when (error is W101ModuleReadinessChangedException or W101CaptureLayoutChangedException && resume is not null)
            {
                _ = await TryResume().ConfigureAwait(false);
                return null;
            }
        }

        bool Fresh(double stamp)
        {
            var age = FrameTimeline.TimestampMs() - stamp;
            return ready() && age >= 0 && age <= ModuleRecognition.MaximumAgeMs;
        }

        void RetainDelayedBoard(Bitmap image, double stamp, int? score, int? level)
        {
            if (!fullGame || naturalEnd is not null || !ready() || before is not { } baseline ||
                dispatched is not { } release || !IsDelayedBoardEvidence(release, stamp))
                return;
            var previous = delayedBoard;
            // Prefer a later frame with score progress to one without a usable footer.
            if (previous is not null && (previous.Score > baseline.Score || !(score > baseline.Score))) return;
            delayedBoard = new(image.Clone(BoardEvidenceBounds, PixelFormat.Format24bppRgb),
                BoardEvidenceBounds, stamp, score, level);
            previous?.Image.Dispose();
        }

        try
        {
            if (geometry != W101PotionMotionVision.QualifiedCaptureSize) return new(0, false);
            while ((fullGame || attemptedDrags == 0) && naturalEnd is null && FrameTimeline.TimestampMs() < deadline &&
                await ReadyToRead().ConfigureAwait(false))
            {
                before = settled = null;
                reason = "qualified-board-unavailable";
                const int readsPerCapture = 12;
                int reads = 0, settledAtResume = resumes;
                while ((fullGame || reads < readsPerCapture * 2) && naturalEnd is null &&
                    FrameTimeline.TimestampMs() < deadline && await ReadyToRead().ConfigureAwait(false))
                {
                    if (reads != 0 && reads % readsPerCapture == 0)
                    {
                        await capture.DisposeAsync().ConfigureAwait(false);
                        settled = null;
                        boardRefreshes++;
                    }
                    if (settledAtResume != resumes)
                    {
                        settled = null;
                        settledAtResume = resumes;
                    }
                    reads++;
                    var seen = await Read(settled?.Stamp ?? after, initial: true).ConfigureAwait(false);
                    if (seen?.Board is not { } board)
                    {
                        await Task.Delay(130, token).ConfigureAwait(false);
                        continue;
                    }
                    if (settled?.Board is { } previous &&
                        (fullGame ? SameObservedLevel(settled, seen) : settled.Score == seen.Score && settled.Level == seen.Level) &&
                        seen.Stamp - settled.Stamp >= 60 && SameGrid(previous, board) &&
                        board.FindMatches().Count == 0 && Fresh(seen.Stamp))
                    {
                        before = seen;
                        paletteLevel = seen.Level ?? settled.Level ?? paletteLevel;
                        break;
                    }
                    if (settled is null || seen.Stamp - settled.Stamp >= 60 || !SameGrid(settled.Board!, board))
                        settled = seen;
                }
                if (before?.Board is not { } initial) break;
                if (retryBoard is not null && !SameGrid(retryBoard, initial))
                {
                    retryBoard = null;
                    unconfirmedOnBoard.Clear();
                }
                move = fullGame ? initial.FindRefillMove(unconfirmedOnBoard)
                    : initial.FindBestMove(allowWrapping: true, maxDisplacement: null, excluded: unconfirmedOnBoard);
                if (move is null || W101PotionMotionVision.MoveEndpoints(move, geometry) is not { } points)
                {
                    reason = unconfirmedOnBoard.Count == 0 ? "no-supported-slide" : "no-untried-slide-on-unchanged-grid";
                    if (fullGame)
                    {
                        after = before.Stamp;
                        await Task.Delay(250, token).ConfigureAwait(false);
                        continue;
                    }
                    break;
                }
                attemptedDrags++;
                lastDrag.Clear();
                delayedBoard?.Image.Dispose();
                delayedBoard = null;
                lastDragBaseline = before;
                outcome = null;
                receipt = await menu.DragPotionMotionAsync(target.Window, geometry, points.From, points.To,
                    () => Fresh(before.Stamp), ready, token).ConfigureAwait(false);
                dispatched = FrameTimeline.TimestampMs();
                if (!receipt.Accepted || !receipt.InputReleased)
                {
                    reason = receipt.Reason;
                    break;
                }
                reason = "score-increase-unverified";
                Observation? resultCandidate = null;
                var resultAfter = dispatched.Value;
                var unchangedCheckFrom = resultAfter + UnchangedGridGraceMs;
                var progress = new SlideProgressWindow(dispatched.Value, before.Score);
                var checkedAtResume = resumes;
                while (naturalEnd is null && await ReadyToRead().ConfigureAwait(false))
                {
                    var now = FrameTimeline.TimestampMs();
                    if (now >= deadline) break;
                    if (checkedAtResume != resumes)
                    {
                        resultCandidate = null;
                        checkedAtResume = resumes;
                        unchangedCheckFrom = now + UnchangedGridGraceMs;
                    }
                    if (progress.TryRefresh(now))
                    {
                        await capture.DisposeAsync().ConfigureAwait(false);
                        resultCandidate = null;
                        resultRefreshes++;
                    }
                    var quiet = !progress.CanRead(now);
                    if (quiet && !fullGame) break;
                    var seen = await Read(resultAfter, initial: false).ConfigureAwait(false);
                    var checkedMs = FrameTimeline.TimestampMs();
                    var decision = ReviewSlideSample(before, resultCandidate, seen, checkedMs, ready(), allowBoardProgress: fullGame,
                        unchangedCheckFrom: fullGame && !progress.SawScoreAdvance ? unchangedCheckFrom : null);
                    if (lastDrag.Count == 32) lastDrag.RemoveAt(0);
                    lastDrag.Add(new(seen, checkedMs, decision));
                    if (decision != "target-not-ready") progress.Observe(seen, checkedMs);
                    if (seen is not null)
                    {
                        outcome = seen;
                        resultAfter = seen.Stamp;
                        if (decision is "verified" or "verified-board-progress")
                        {
                            slides.Add(new(move, before.Score, seen.Score, seen.Level, dispatched.Value, seen.Stamp, decision));
                            OperationPerformance.Observe(OperationTimingStage.InputReceiptToVerifiedOutcome, dispatched.Value, seen.Stamp);
                            paletteLevel = seen.Level ?? resultCandidate?.Level ?? paletteLevel;
                            reason = decision == "verified" ? "positive-score-after-drag" : "verified-board-progress-after-drag";
                            break;
                        }
                        if (decision == "verified-unchanged-grid")
                        {
                            retryBoard = initial;
                            unconfirmedOnBoard.Add(move);
                            unchangedGridReplans++;
                            reason = "replan-from-unchanged-grid";
                            break;
                        }
                        if (resultCandidate is null || seen.Stamp - resultCandidate.Stamp >= 60 ||
                            !SameObservedLevel(resultCandidate, seen) || !fullGame && resultCandidate.Score != seen.Score ||
                            resultCandidate.Board is null && seen.Board is not null)
                            resultCandidate = seen;
                    }
                    await Task.Delay(quiet ? 250 : 100, token).ConfigureAwait(false);
                }
                if (reason is not ("positive-score-after-drag" or "verified-board-progress-after-drag" or "replan-from-unchanged-grid")) break;
                after = outcome!.Stamp;
            }
            if (fullGame && naturalEnd is null && receipt is not { InputReleased: false } &&
                await ReadyToRead().ConfigureAwait(false))
                naturalEnd = await WaitForResult().ConfigureAwait(false);
            verified = OutcomeVerified(fullGame, slides.Count, attemptedDrags, naturalEnd);
            return new(frames, verified);
        }
        catch (InvalidOperationException) when (!ready())
        {
            reason = "target-not-ready";
            return new(frames, false);
        }
        finally
        {
            using var retained = delayedBoard?.Image;
            object? delayedBoardEvidence = null;
            if (delayedBoard is { } unresolved && reason == "score-increase-unverified")
            {
                const string file = "potion-motion-delayed-board.png";
                try
                {
                    unresolved.Image.Save(Path.Combine(directory, file), ImageFormat.Png);
                    delayedBoardEvidence = new { file, unresolved.Bounds, unresolved.Stamp, unresolved.Score, unresolved.Level };
                }
                catch (Exception error) when (error is IOException or UnauthorizedAccessException or ExternalException)
                {
                    delayedBoardEvidence = new { error = "delayed-board-save-failed" };
                }
            }
            GameExperiments.WriteAtomic(path, new
            {
                verified, reason, frames, move, receipt, dispatched, attemptedDrags, slides, naturalEnd, boardRefreshes, resultRefreshes,
                resumes, unchangedGridReplans, noLimit,
                allSlidesVerified = slides.Count > 0 && slides.Count == attemptedDrags,
                levelThreeEvidence = levelThree?.Status,
                delayedBoardEvidence,
                lastDragEvidence = lastDrag.Select(sample => new { sample.CheckedMs, sample.Decision, frame = FrameEvidence(sample.Frame) }),
                lastDragBaseline = FrameEvidence(lastDragBaseline),
                before = before is null ? null : new { before.Score, before.Level, before.Stamp },
                after = outcome is null ? null : new { outcome.Score, outcome.Level, outcome.Stamp }
            });
        }

        async Task<string?> WaitForResult()
        {
            var until = FrameTimeline.TimestampMs() + 50000;
            while (ready() && FrameTimeline.TimestampMs() < until)
            {
                var evidenceRecorder = sawLevelThree && levelThree?.TryReserveResultSample() == true ? levelThree : null;
                var sequence = evidenceRecorder is not null ? ++evidenceSequence : evidenceSequence;
                var panel = await capture.ReadAsync<string?>(async (image, stamp, ct) =>
                {
                    if (stamp <= after) return null;
                    var end = await ReadResult(image, ct).ConfigureAwait(false);
                    if (end is null && evidenceRecorder is not null)
                    {
                        var (score, level) = await ReadFooterAsync(image, ocr, ct).ConfigureAwait(false);
                        if (score is { } value && level == 3 && Fresh(stamp))
                            evidenceRecorder.Observe(image, sequence, stamp, value);
                    }
                    return end;
                }, token, after).ConfigureAwait(false);
                if (panel is not null) return panel;
                await Task.Delay(evidenceRecorder is not null ? 130 : 750, token).ConfigureAwait(false);
            }
            return null;
        }

        async Task<string?> ReadResult(Bitmap image, CancellationToken ct)
        {
            var header = Rectangle.FromLTRB(image.Width * 40 / 100, image.Height * 38 / 100,
                image.Width * 60 / 100, image.Height * 51 / 100);
            var words = await ocr.ReadRegionAsync(image, header, 2, ct, PetDanceTextContrast.DarkText).ConfigureAwait(false);
            _ = PetDancePostGameClassifier.Classify(new(image.Size, words), out var normalized);
            var end = W101PotionMotionPanels.FindHighScoresClose(image, normalized) is not null
                ? W101PotionMotionPanels.Scores : null;
            if (end is null)
            {
                var wordsAtTop = await W101ConjurationInstructions.ReadRewardsWordsAsync(ocr, image, ct).ConfigureAwait(false);
                if (W101ConjurationInstructions.FindRewardsContinue(image, wordsAtTop) is not null)
                    end = W101PotionMotionPanels.Rewards;
            }
            if (end is not null && ready())
            {
                image.Save(Path.Combine(directory, "potion-motion-natural-result.bmp"), ImageFormat.Bmp);
                return end;
            }
            return null;
        }
    }

    internal static bool OutcomeVerified(bool fullGame, int verifiedSlides, int attemptedDrags, string? naturalEnd) =>
        verifiedSlides > 0 && (fullGame
            ? naturalEnd is W101PotionMotionPanels.Rewards or W101PotionMotionPanels.Scores
            : verifiedSlides == attemptedDrags);

    internal static string ReviewSlideSample(Observation baseline, Observation? first, Observation? current, double checkedMs,
        bool ready, bool allowBoardProgress = false, double? unchangedCheckFrom = null)
    {
        if (current is null) return "frame-or-footer-unavailable";
        if (!ready) return "target-not-ready";
        if (!double.IsFinite(checkedMs) || !double.IsFinite(current.Stamp) ||
            checkedMs - current.Stamp is < 0 or > ModuleRecognition.MaximumAgeMs) return "stale-frame";
        if (current.Level < baseline.Level || !allowBoardProgress && !(current.Score > baseline.Score)) return "score-did-not-advance";
        if (baseline.Board is not { } initial || current.Board is not { } board || first?.Board is not { } previous)
            return "waiting-for-readable-board-pair";
        if (!SameObservedLevel(first, current) || !allowBoardProgress && (first.Level != current.Level || first.Score != current.Score))
            return "score-or-level-changed-between-frames";
        if (current.Stamp - first.Stamp is not (>= 60 and <= 1200)) return "board-pair-timing-unverified";
        if (allowBoardProgress && first.Stamp >= unchangedCheckFrom && SameObservedLevel(baseline, current) &&
            SameObservedLevel(baseline, first) && !(first.Score > baseline.Score || current.Score > baseline.Score) &&
            SameGrid(previous, board) && SameGrid(initial, board) && board.FindMatches().Count == 0)
            return "verified-unchanged-grid";
        if (!SettledGridChanged(initial, previous, board)) return "changed-settled-grid-unverified";
        if (current.Score > baseline.Score && current.Score == first.Score) return "verified";
        return allowBoardProgress ? "verified-board-progress" : "score-did-not-advance";
    }

    private static bool SameObservedLevel(Observation first, Observation second) =>
        first.Level is null || second.Level is null || first.Level == second.Level;

    private static object? FrameEvidence(Observation? frame) => frame is null ? null : new
    {
        frame.Score, frame.Level, frame.Stamp,
        rows = frame.Board is not { } board ? null : Enumerable.Range(0, board.Rows)
            .Select(row => Enumerable.Range(0, board.Cols).Select(column => board.GetCell(row, column)).ToArray()).ToArray()
    };

    internal static bool HasSettledSlideOutcome(PotionMotionBoard before, PotionMotionBoard first, PotionMotionBoard second,
        int beforeScore, int resultScore) => resultScore > beforeScore && SettledGridChanged(before, first, second);

    private static bool SettledGridChanged(PotionMotionBoard before, PotionMotionBoard first, PotionMotionBoard second) => SameGrid(first, second) &&
        !SameGrid(before, second) && second.FindMatches().Count == 0;

    private static bool SameGrid(PotionMotionBoard prior, PotionMotionBoard current)
    {
        if (prior.Rows != current.Rows || prior.Cols != current.Cols) return false;
        for (int row = 0; row < current.Rows; row++)
            for (int column = 0; column < current.Cols; column++)
                if (prior.GetCell(row, column) != current.GetCell(row, column)) return false;
        return true;
    }
}
