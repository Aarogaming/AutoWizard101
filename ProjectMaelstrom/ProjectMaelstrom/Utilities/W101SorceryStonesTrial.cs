using System.Drawing.Imaging;
using System.Security.Cryptography;

namespace ProjectMaelstrom.Utilities;

/// <summary>Verifies settled board clears and optional score changes under the fairgrounds owner.</summary>
internal static class W101SorceryStonesTrial
{
    internal const string ReportName = "sorcery-stones-swap.json";
    internal const int MaximumSwaps = 36;
    private static readonly Rectangle BoardPixels = new(1104, 371, 333, 703);
    private sealed record BlocksReading(int Count, ModuleVisualFrame Frame);

    internal static async Task<(int Observations, bool Verified)> RunAsync(OperationContext owner, WizwalkerTarget target,
        Size geometry, Bitmap reference, double afterPlay, Func<bool> ready, PetDanceMenuInput menu, int swapCount,
        CancellationToken token)
    {
        var binding = new RoutineBinding(owner.Request.Target, $"capture-{geometry.Width}x{geometry.Height}", owner.Request.Id + ".sorcery-swap");
        ModuleVisualFrame Frame(string digest, double stamp) => new(digest, stamp, geometry, binding, "selected-window-capture");
        var referenceFrame = Frame(SorceryStonesVision.BastionHudDigest, 0);
        var hud = SorceryStonesVision.FindCenteredGameplayHud(reference, referenceFrame, reference);
        if (hud?.GridGuide is not { } guide || SorceryStonesVision.ReadLevelGlyph(reference, hud.LevelStrip) is not { } glyph)
            return (0, false);

        var vision = SorceryStonesVision.CalibrateBastion(reference, guide);
        if (vision is null) return (0, false);
        // Special stones (pinwheel, jewel, bombs) from the installed art, read-only; without it they read as Unknown.
        if (SorceryStonesArt.Installed is { } art) vision = vision.WithSpecialStones(art);

        var levels = new Dictionary<int, SorceryStonesLevelGlyph> { [1] = glyph };
        var ocr = new PetDanceMenuOcr();
        var observations = 0;
        var samples = new List<object>();
        var recentSamples = new Queue<object>();
        var rejections = new Dictionary<string, int>(StringComparer.Ordinal);
        var reason = "opening-pair-unverified";
        SorceryStonesScoredGrid? previous = null, before = null, outcomeFrame = null;
        SorceryStonesSwapEvidence? proposal = null;
        SorceryStonesSwapOutcome? outcome = null;
        RoutineReceipt? receipt = null;
        double? admittedAtMs = null;
        var resultObserved = false;
        var lastResultCheck = double.NegativeInfinity;
        int? disputedPriorScore = null, recoveredScore = null;
        await using var capture = new W101ModuleObserver.FrameReader(target, geometry, ready);

        void Reject(string cue) => rejections[cue] = rejections.GetValueOrDefault(cue) + 1;

        async Task CheckResultAsync(Bitmap image, ModuleVisualFrame frame, CancellationToken ct)
        {
            if (frame.CapturedMs - lastResultCheck < 1000) return;
            lastResultCheck = frame.CapturedMs;
            var result = await W101MenuRecognition.ReadSorceryStonesBoardOrExitAsync(image, frame, reference,
                expectRewards: true, ct).ConfigureAwait(false);
            resultObserved = W101MinigameResultReader.ResultControl(W101FairgroundsGame.SorceryStones, result,
                rewardsSettled: true) is not null;
        }

        Task<SorceryStonesScoredGrid?> Read(double after) => capture.ReadAsync(async (image, stamp, ct) =>
        {
            if (SorceryStonesVision.HasOpeningCountdown(image))
            {
                Reject("opening-countdown");
                return null;
            }
            var digest = Digest(image, BoardPixels);
            var frame = Frame(digest, stamp);
            if (SorceryStonesVision.FindCenteredGameplayHud(image, frame, reference) is not { } currentHud)
            {
                Reject("gameplay-hud-unreadable");
                await CheckResultAsync(image, frame, ct).ConfigureAwait(false);
                return null;
            }
            if (await vision.ReadScoredBoardAsync(image, frame, currentHud, levels, ocr, ct, Reject, scoreOptional: true)
                .ConfigureAwait(false) is not { } read)
            {
                await CheckResultAsync(image, frame, ct).ConfigureAwait(false);
                return null;
            }
            observations++;
            var sample = new { stamp, digest, read.Score, read.Level, top = read.Grid.Grid.TopLeft.Y,
                knownCells = read.Grid.Stones.Sum(row => row.Count(stone => stone.State is not (SorceryStoneState.Unknown or SorceryStoneState.Moving))) };
            if (samples.Count < 160)
                samples.Add(sample);
            if (recentSamples.Count == 96) recentSamples.Dequeue();
            recentSamples.Enqueue(sample);
            return read;
        }, token, after);

        Task<BlocksReading?> ReadCounter(double after) => capture.ReadAsync<BlocksReading?>(async (image, stamp, ct) =>
        {
            var frame = Frame(Digest(image, BoardPixels), stamp);
            if (SorceryStonesVision.FindCenteredGameplayHud(image, frame, reference) is not { } panel ||
                panel.BlocksStrip is not { } strip ||
                SorceryStonesVision.ReadLevelGlyph(image, panel.LevelStrip) is not { } level ||
                SorceryStonesVision.MatchLevelGlyph(level, levels) != 1) return null;
            return await SorceryStonesVision.ReadBlocksRemainingAsync(image, panel, ocr, ct).ConfigureAwait(false) is { } count
                ? new BlocksReading(count, frame with { ImageSha256 = Digest(image, strip) }) : null;
        }, token, after);

        async Task PlaySwap(double evidenceAfter, int proposalWindowMs, int? lastVerifiedScore)
        {
            var proposalDeadline = FrameTimeline.TimestampMs() + proposalWindowMs;
            var maximumProposalDeadline = proposalDeadline + 5000;
            while (!resultObserved && ready() && FrameTimeline.TimestampMs() < proposalDeadline)
            {
                var after = previous is null ? evidenceAfter : previous.Grid.Frame.CapturedMs + 35;
                var current = await Read(after).ConfigureAwait(false);
                if (current is null) continue;
                var now = FrameTimeline.TimestampMs();
                if (previous is { } prior)
                    proposalDeadline = SorceryStonesSwapGate.ExtendSearchAfterScoreChange(prior, current, lastVerifiedScore,
                        now, proposalDeadline, maximumProposalDeadline);
                if (previous is { } candidate && candidate.Level == current.Level &&
                    SorceryStonesSwapGate.Propose(candidate.Grid, current.Grid, now,
                        SorceryStonesSwapGate.MaximumRefreshIntervalMs) is { } planned)
                {
                    var refreshDeadline = current.Grid.Frame.CapturedMs + SorceryStonesSwapGate.MaximumRefreshIntervalMs;
                    while (!resultObserved && ready() && FrameTimeline.TimestampMs() < refreshDeadline)
                    {
                        var latest = await Read(current.Grid.Frame.CapturedMs + 35).ConfigureAwait(false);
                        if (latest is null || latest.Grid.Frame.ImageSha256 == current.Grid.Frame.ImageSha256) continue;
                        if (SorceryStonesSwapGate.RefreshProposal(planned, current, latest, FrameTimeline.TimestampMs(), scoreOptional: true) is { } refreshed)
                        {
                            var scoreBasis = current.Score == latest.Score ? latest.Score : null;
                            if (lastVerifiedScore is { } priorScore && scoreBasis is { } agreed && agreed < priorScore)
                            {
                                disputedPriorScore = priorScore;
                                recoveredScore = agreed;
                                Reject("score-baseline-recovered");
                            }
                            before = latest with { Score = scoreBasis };
                            proposal = refreshed;
                        }
                        break;
                    }
                    if (proposal is not null) break;
                    Reject("pair-refresh-unverified");
                }
                previous = current;
            }

            if (!resultObserved && proposal is not null && before is not null && ready())
            {
                var id = Guid.NewGuid().ToString("N");
                var pair = proposal.PairCenter;
                var evidenceTimeMs = proposal.Frame.CapturedMs;
                var bounds = new RectangleF(pair.X - 1, pair.Y - 1, 2, 2);
                var swap = new PetDancePostGamePlan(PetDanceLifecycleAction.SorcerySwap, true, "verified-sorcery-pair", bounds);
                bool Admit()
                {
                    if (!ready()) return false;
                    var stamp = FrameTimeline.TimestampMs();
                    if (stamp - evidenceTimeMs is < 0 or > ModuleRecognition.MaximumAgeMs) return false;
                    admittedAtMs = stamp;
                    return true;
                }
                var sent = await menu.DispatchAsync(swap, target.Window, geometry, Admit, token, ready).ConfigureAwait(false);
                receipt = new(id, SorceryStonesSwapGate.SwapActionId, FrameTimeline.TimestampMs(), sent.Accepted, sent.InputReleased);
                reason = sent.Reason;
                if (sent.Accepted && sent.InputReleased)
                {
                    reason = "swap-outcome-unverified";
                    const double outcomeWindowMs = SorceryStonesSwapGate.MaximumOutcomeWindowMs;
                    while (!resultObserved && ready() && FrameTimeline.TimestampMs() - receipt.TimeMs <= outcomeWindowMs)
                    {
                        var after = outcomeFrame is null ? receipt.TimeMs : outcomeFrame.Grid.Frame.CapturedMs + 35;
                        var current = await Read(after).ConfigureAwait(false);
                        if (current is null) continue;
                        if (outcomeFrame is not null && SorceryStonesSwapGate.Verify(proposal, id, receipt, before,
                            outcomeFrame, current, FrameTimeline.TimestampMs(), outcomeWindowMs,
                            SorceryStonesSwapGate.MaximumRefreshIntervalMs, allowIncomingRow: true,
                            admittedAtMs: admittedAtMs, scoreOptional: true) is { } verified)
                        {
                            outcome = verified;
                            reason = verified.Setup ? "setup-swap-verified" :
                                verified.AfterScore.HasValue ? "scoring-swap-verified" : "board-clear-verified-score-unknown";
                            break;
                        }
                        outcomeFrame = current;
                    }
                }
            }
            if (resultObserved) reason = "result-panel-observed";
        }

        var moves = new List<object>(swapCount);
        var verifiedMoves = 0;
        var scoredMoves = 0;
        var nextEvidenceAfter = afterPlay;
        int? lastVerifiedScore = null;
        for (var step = 0; step < swapCount; step++)
        {
            reason = step == 0 ? "opening-pair-unverified" : "next-pair-unverified";
            previous = before = outcomeFrame = null;
            proposal = null;
            outcome = null;
            receipt = null;
            admittedAtMs = null;
            BlocksReading? blocks = null;
            // Following a clear, a settled board can have no scoring pair until a new row rises.
            try { await PlaySwap(nextEvidenceAfter, step == 0 ? 10000 : 22000, lastVerifiedScore).ConfigureAwait(false); }
            catch (W101FrameUnavailableException) when (owner.Input?.RecoveryRequired != true) { reason = "capture-unavailable"; }
            catch (W101ModuleReadinessChangedException) when (owner.Input?.RecoveryRequired != true) { reason = "target-paused"; }

            if (swapCount > 2 && outcome is { } settled && ready())
            {
                try { blocks = await ReadCounter(settled.ConfirmationFrame.CapturedMs).ConfigureAwait(false); }
                catch (W101FrameUnavailableException) when (owner.Input?.RecoveryRequired != true) { Reject("blocks-counter-capture-unavailable"); }
                catch (W101ModuleReadinessChangedException) when (owner.Input?.RecoveryRequired != true) { Reject("blocks-counter-target-paused"); }
            }

            moves.Add(new { step = step + 1, reason, proposal, receipt, admittedAtMs, outcome, blocks,
                lastObservedScore = outcomeFrame?.Score, lastObservedLevel = outcomeFrame?.Level });
            if (outcome is null) break;
            verifiedMoves++;
            if (outcome.AfterScore.HasValue && !outcome.Setup) scoredMoves++;
            nextEvidenceAfter = outcome.ConfirmationFrame.CapturedMs;
            lastVerifiedScore = outcome.AfterScore;
        }

        var verifiedVisit = verifiedMoves == swapCount;

        try
        {
            GameExperiments.WriteAtomic(Path.Combine(owner.Directory, ReportName), new
            {
                verified = verifiedVisit, reason, observations, samples, recentSamples, rejections, proposal, receipt, swapCount, verifiedMoves, scoredMoves,
                specialStoneReferences = vision.SpecialReferenceCount,
                disputedPriorScore, recoveredScore, resultObserved, moves,
                plannedMatches = proposal?.Move.Matches.Select(cell => new { cell.Row, cell.Column }),
                before = before is null ? null : new { before.Score, before.Level, before.Grid.Frame, before.Grid.Grid, before.Grid.Stones },
                lastResult = outcomeFrame is null ? null : new { outcomeFrame.Score, outcomeFrame.Level, outcomeFrame.Grid.Frame, outcomeFrame.Grid.Grid, outcomeFrame.Grid.Stones },
                outcome, digestRegion = BoardPixels
            });
        }
        catch (Exception error) when (error is IOException or UnauthorizedAccessException) { return (observations, false); }
        return (observations, verifiedVisit);
    }

    private static string Digest(Bitmap image, Rectangle region)
    {
        using var crop = image.Clone(region, PixelFormat.Format24bppRgb);
        using var bytes = new MemoryStream();
        crop.Save(bytes, ImageFormat.Bmp);
        return Convert.ToHexString(SHA256.HashData(bytes.GetBuffer().AsSpan(0, (int)bytes.Length))).ToLowerInvariant();
    }
}
