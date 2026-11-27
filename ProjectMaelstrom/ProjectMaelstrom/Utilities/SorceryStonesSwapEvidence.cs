namespace ProjectMaelstrom.Utilities;

internal sealed record SorceryStonesGridObservation(ModuleVisualFrame Frame, SorceryStonesVisualGrid Grid, SorceryStone[][] Stones);

internal sealed record SorceryStonesSwapEvidence(SorceryStoneSwap Move, PointF PairCenter, ModuleVisualFrame Frame);

internal sealed record SorceryStonesScoredGrid(SorceryStonesGridObservation Grid, int? Score, int? Level);

internal sealed record SorceryStonesSwapOutcome(string ProposalId, int? BeforeScore, int? AfterScore,
    double ReleaseToObservationMs, ModuleVisualFrame Frame, ModuleVisualFrame ConfirmationFrame, int ClearWaves,
    int IncomingRows = 0, bool Setup = false);

/// <summary>Admits a replay proposal using two recent reads in the same rising board.</summary>
internal static class SorceryStonesSwapGate
{
    internal const string SwapActionId = "fairgrounds.sorcery-stones.swap";
    internal const double MaximumRefreshIntervalMs = 350;
    internal const double OpeningOutcomeWindowMs = 3000;
    internal const double MaximumOutcomeWindowMs = 5000;
    private const double OutcomeWindowMs = 1250;

    internal static SorceryStonesSwapEvidence? Propose(SorceryStonesGridObservation previous,
        SorceryStonesGridObservation current, double nowMs) => Propose(previous, current, nowMs, 200);

    internal static SorceryStonesSwapEvidence? Propose(SorceryStonesGridObservation previous,
        SorceryStonesGridObservation current, double nowMs, double maximumIntervalMs)
    {
        try
        {
            ModuleRecognition.ValidateFrame(previous.Frame);
            ModuleRecognition.ValidateFrame(current.Frame);
        }
        catch (InvalidDataException) { return null; }
        var age = nowMs - current.Frame.CapturedMs;
        if (!double.IsFinite(nowMs) || age is < 0 or > ModuleRecognition.MaximumAgeMs ||
            maximumIntervalMs is not (>= 200 and <= MaximumRefreshIntervalMs) ||
            !AgreeOnRisingBoard(previous, current, maximumIntervalMs)) return null;

        var move = SorceryStonesBoard.Plan(current.Stones, settled: true);
        if (move is null) return null;
        return new(move, PairCenter(current.Grid, move), current.Frame);
    }

    /// <summary>Allows time to settle after an observed score change while searching, within the visit's hard bound.</summary>
    internal static double ExtendSearchAfterScoreChange(SorceryStonesScoredGrid previous, SorceryStonesScoredGrid current,
        int? lastVerifiedScore, double nowMs, double deadlineMs, double maximumDeadlineMs)
    {
        var interval = current.Grid.Frame.CapturedMs - previous.Grid.Frame.CapturedMs;
        var age = nowMs - current.Grid.Frame.CapturedMs;
        return lastVerifiedScore is { } score && current.Level is > 0 && current.Score > score &&
            previous.Score == current.Score && previous.Level == current.Level &&
            interval is >= 35 and <= MaximumRefreshIntervalMs && age is >= 0 and <= ModuleRecognition.MaximumAgeMs &&
            SameGrid(previous.Grid, current.Grid) &&
            !previous.Grid.Frame.ImageSha256.Equals(current.Grid.Frame.ImageSha256, StringComparison.OrdinalIgnoreCase)
            ? Math.Max(deadlineMs, Math.Min(maximumDeadlineMs, nowMs + 4000)) : deadlineMs;
    }

    /// <summary>Refreshes an existing plan with the current position of the
    /// same pair. The caller still needs the scheduler's input lease.</summary>
    internal static SorceryStonesSwapEvidence? RefreshProposal(SorceryStonesSwapEvidence proposal,
        SorceryStonesScoredGrid proposedFrom, SorceryStonesScoredGrid latest, double nowMs, bool scoreOptional = false)
    {
        var basis = proposedFrom.Grid;
        if (proposal.Frame != basis.Frame || !scoreOptional &&
            (proposedFrom.Score is not (>= 0 and <= 99999999) || latest.Score != proposedFrom.Score) ||
            proposedFrom.Level is not (> 0) || latest.Level != proposedFrom.Level ||
            Propose(basis, latest.Grid, nowMs, MaximumRefreshIntervalMs) is not { } refreshed || !SameSwap(proposal.Move, refreshed.Move) ||
            proposal.PairCenter != PairCenter(basis.Grid, refreshed.Move)) return null;

        return refreshed;
    }

    /// <summary>Verifies an ordinary-stone clear from an owned swap with two settled observations.
    /// A calibrated wrap may admit one new row when all predicted survivors still agree.</summary>
    internal static SorceryStonesSwapOutcome? Verify(SorceryStonesSwapEvidence proposal, string expectedProposalId,
        RoutineReceipt receipt, SorceryStonesScoredGrid before, SorceryStonesScoredGrid after,
        SorceryStonesScoredGrid confirmation, double nowMs, double outcomeWindowMs = OutcomeWindowMs,
        double confirmationIntervalMs = 200, bool allowIncomingRow = false, double? admittedAtMs = null,
        bool scoreOptional = false)
    {
        var basis = before.Grid;
        var outcome = after.Grid;
        try
        {
            ModuleRecognition.ValidateFrame(basis.Frame);
            ModuleRecognition.ValidateFrame(outcome.Frame);
            ModuleRecognition.ValidateFrame(confirmation.Grid.Frame);
        }
        catch (InvalidDataException) { return null; }

        var delay = outcome.Frame.CapturedMs - receipt.TimeMs;
        var admitted = admittedAtMs ?? receipt.TimeMs;
        var confirmed = confirmation.Grid;
        var age = nowMs - confirmed.Frame.CapturedMs;
        var pitch = basis.Grid.Pitch.Height;
        var rise = basis.Grid.TopLeft.Y - outcome.Grid.TopLeft.Y;
        var incoming = allowIncomingRow && rise < -pitch / 2 ? 1 : 0;
        rise += incoming * pitch;
        var confirmedRise = basis.Grid.TopLeft.Y - confirmed.Grid.TopLeft.Y + incoming * pitch;
        var verifiedScore = W101MinigameResultReader.AgreedScoreIncrease(before.Score, after.Score, confirmation.Score);
        // A setup clears nothing, so its evidence is an unchanged score (and the exact swapped board below).
        var setup = proposal.Move.Setup;
        int? unchangedScore = before.Score is { } held && after.Score == held && confirmation.Score == held ? held : null;
        if (string.IsNullOrWhiteSpace(expectedProposalId) || receipt.ProposalId != expectedProposalId ||
            receipt.ActionId != SwapActionId || !receipt.Accepted || !receipt.InputReleased ||
            !double.IsFinite(receipt.TimeMs) || !double.IsFinite(nowMs) || !double.IsFinite(admitted) ||
            outcomeWindowMs is not (> 0 and <= MaximumOutcomeWindowMs) ||
            confirmationIntervalMs is not (>= 200 and <= MaximumRefreshIntervalMs) ||
            admitted - basis.Frame.CapturedMs is < 0 or > ModuleRecognition.MaximumAgeMs ||
            receipt.TimeMs - admitted is < 0 or > ModuleRecognition.MaximumAgeMs ||
            delay <= 0 || confirmed.Frame.CapturedMs - receipt.TimeMs > outcomeWindowMs ||
            age is < 0 or > ModuleRecognition.MaximumAgeMs ||
            proposal.Frame != basis.Frame || outcome.Frame.ImageSha256.Equals(basis.Frame.ImageSha256, StringComparison.OrdinalIgnoreCase) ||
            confirmed.Frame.ImageSha256.Equals(basis.Frame.ImageSha256, StringComparison.OrdinalIgnoreCase) ||
            !SameGrid(basis, outcome) || rise < -1 || rise >= pitch / 2 ||
            confirmedRise < -1 || confirmedRise >= pitch / 2 ||
            !AgreeOnRisingBoard(outcome, confirmed, confirmationIntervalMs) ||
            before.Level is not (> 0) || before.Level != after.Level || after.Level != confirmation.Level ||
            !scoreOptional && (setup ? unchangedScore is null : verifiedScore is null) ||
            setup && verifiedScore is not null) return null;

        var planned = SorceryStonesBoard.Plan(basis.Stones, settled: true);
        if (planned is null || !SameSwap(planned, proposal.Move) ||
            proposal.PairCenter != PairCenter(basis.Grid, planned)) return null;

        var clearWaves = 1;
        // Special-stone clears (wild matches, jewel sweeps, bombs) are credited only on an agreed score increase:
        // their full board effect is not all documented, so no exact survivor board is claimed.
        if (!setup && basis.Stones.Any(row => row.Any(stone => stone.IsSpecial)))
            return verifiedScore is null ? null : new(receipt.ProposalId, before.Score, verifiedScore, delay, outcome.Frame,
                confirmed.Frame, Math.Max(1, planned.PredictedWaves), incoming);
        if (basis.Stones.Any(row => row.Any(stone => stone.State == SorceryStoneState.Blocked)))
        {
            if (setup) return null;
            if (incoming != 0) return null;
            // Continue to verify only single clears when the board includes opaque blocks.
            var cleared = planned.Matches.ToHashSet();
            for (int column = 0; column < basis.Grid.Columns; column++)
                if (!StonesMatchAfterClear(basis, outcome, planned, cleared, column)) return null;
        }
        else
        {
            var settled = SorceryStonesBoard.ResolveOrdinarySwap(basis.Stones, planned);
            // A single rise may introduce one fully visible bottom row. Every
            // prior survivor must be present exactly one row higher.
            if (incoming == 1 && (settled.Board[0].Any(stone => stone.IsColored) ||
                outcome.Stones[^1].Any(stone => !stone.IsColored))) return null;
            for (int row = 0; row < basis.Grid.Rows - incoming; row++)
                if (!settled.Board[row + incoming].AsSpan().SequenceEqual(outcome.Stones[row])) return null;
            clearWaves = settled.ClearWaves;
        }

        if (setup)
            return clearWaves == 0 ? new(receipt.ProposalId, unchangedScore, unchangedScore, delay, outcome.Frame, confirmed.Frame,
                0, incoming, Setup: true) : null;
        return new(receipt.ProposalId, verifiedScore.HasValue ? before.Score : null, verifiedScore,
            delay, outcome.Frame, confirmed.Frame, clearWaves, incoming);
    }

    private static bool StonesMatchAfterClear(SorceryStonesGridObservation basis, SorceryStonesGridObservation outcome,
        SorceryStoneSwap planned, HashSet<(int Row, int Column)> cleared, int column)
    {
        // An unrelated column can contain opaque blocks if every cell in it is
        // invariant. A clear or swap in that column would require its own rule evidence.
        if (basis.Stones.Any(row => row[column].State == SorceryStoneState.Blocked) ||
            outcome.Stones.Any(row => row[column].State == SorceryStoneState.Blocked))
            return column != planned.LeftColumn && column != planned.LeftColumn + 1 &&
                !cleared.Any(cell => cell.Column == column) &&
                basis.Stones.Select(row => row[column]).SequenceEqual(outcome.Stones.Select(row => row[column]));

        var expected = new List<SorceryStone>(basis.Grid.Rows);
        var observed = new List<SorceryStone>(basis.Grid.Rows);
        for (int row = 0; row < basis.Grid.Rows; row++)
        {
            var sourceColumn = column;
            if (row == planned.Row)
            {
                if (column == planned.LeftColumn) sourceColumn++;
                else if (column == planned.LeftColumn + 1) sourceColumn--;
            }
            var source = basis.Stones[row][sourceColumn];
            var seen = outcome.Stones[row][column];
            if (source.State is not (SorceryStoneState.Empty or SorceryStoneState.Ordinary) ||
                seen.State is not (SorceryStoneState.Empty or SorceryStoneState.Ordinary)) return false;
            if (source.IsColored && !cleared.Contains((row, column))) expected.Add(source);
            if (seen.State == SorceryStoneState.Ordinary) observed.Add(seen);
            else if (observed.Count > 0) return false;
        }
        return expected.SequenceEqual(observed);
    }

    private static bool AgreeOnRisingBoard(SorceryStonesGridObservation previous, SorceryStonesGridObservation current,
        double maximumIntervalMs)
    {
        if (!SameGrid(previous, current) ||
            previous.Frame.ImageSha256.Equals(current.Frame.ImageSha256, StringComparison.OrdinalIgnoreCase)) return false;
        var interval = current.Frame.CapturedMs - previous.Frame.CapturedMs;
        var rise = previous.Grid.TopLeft.Y - current.Grid.TopLeft.Y;
        if (interval < 35 || interval > maximumIntervalMs || rise < -1 || rise > current.Grid.Pitch.Height * .16f) return false;
        for (int row = 0; row < current.Grid.Rows; row++)
            if (!previous.Stones[row].AsSpan().SequenceEqual(current.Stones[row])) return false;
        return true;
    }

    private static PointF PairCenter(SorceryStonesVisualGrid grid, SorceryStoneSwap move)
    {
        var left = grid.Center(move.LeftColumn, move.Row);
        var right = grid.Center(move.LeftColumn + 1, move.Row);
        return new((left.X + right.X) / 2, left.Y);
    }

    private static bool SameSwap(SorceryStoneSwap left, SorceryStoneSwap right) =>
        left.Row == right.Row && left.LeftColumn == right.LeftColumn && left.Matches.AsSpan().SequenceEqual(right.Matches);

    private static bool SameGrid(SorceryStonesGridObservation left, SorceryStonesGridObservation right) =>
        left.Frame.Binding == right.Frame.Binding && left.Frame.Geometry == right.Frame.Geometry &&
        left.Grid.Pitch == right.Grid.Pitch && left.Grid.Columns == right.Grid.Columns &&
        left.Grid.Rows == right.Grid.Rows && left.Grid.TopLeft.X == right.Grid.TopLeft.X && Fits(left) && Fits(right);

    private static bool Fits(SorceryStonesGridObservation observation) =>
        observation.Grid.Fits(observation.Frame.Geometry) &&
        observation.Stones.Length == observation.Grid.Rows &&
        observation.Stones.All(row => row is not null && row.Length == observation.Grid.Columns);
}
