namespace ProjectMaelstrom.Utilities;

internal enum SorceryStoneState { Empty, Ordinary, Blocked, Unknown, Moving }

/// <summary>Special stones from the official player's guide ("Sorcery Stones continued"): a pinwheel matches any
/// stone; a jewel matches any stone and also destroys the other stones of the matched colour; a coloured bomb
/// destroys nearby stones when matched (a large explosion with 4 others). Bomb reach is not documented.</summary>
internal enum SorceryStoneKind { Plain, Pinwheel, Jewel, Bomb }

internal readonly record struct SorceryStone(SorceryStoneState State, int Color = 0, SorceryStoneKind Kind = SorceryStoneKind.Plain)
{
    internal bool IsColored => State == SorceryStoneState.Ordinary && Color > 0;
    internal bool IsWild => State == SorceryStoneState.Ordinary && Kind is SorceryStoneKind.Pinwheel or SorceryStoneKind.Jewel;
    /// <summary>A stone that can be swapped and matched: coloured (plain or bomb) or wild.</summary>
    internal bool IsMatchable => IsColored || IsWild;
    internal bool IsSpecial => State == SorceryStoneState.Ordinary && Kind != SorceryStoneKind.Plain;
}

/// <summary>A planned swap. Matches is the first wave; PredictedWaves/ChainValue come from the full cascade,
/// FollowUpValue from the best clearing reply on the board it leaves, Score is the two-ply score and DeepScore
/// the three-ply score when the beam search ran (SorceryStonesChains).</summary>
internal sealed record SorceryStoneSwap(int Row, int LeftColumn, (int Row, int Column)[] Matches, int HighestStackRelief,
    int PredictedWaves = 1, int ChainValue = 0, int FollowUpValue = 0, int Score = 0, long DeepScore = 0)
{
    /// <summary>A setup clears nothing now: it only arranges stones for the chain FollowUpValue predicts next.</summary>
    internal bool Setup => Matches.Length == 0;
}

/// <summary>Ranks horizontal swaps of ordinary adjacent stones in a settled, rising grid. Survival first when
/// the highest stack is in the top third of the board (relieve it, then the best chain); otherwise the
/// predicted chain value now plus the best follow-up chain, then relief, then stones in the first wave.</summary>
internal static class SorceryStonesBoard
{
    private const int MaximumAxis = 16;

    /// <summary>Rows from the ceiling at which the highest stack counts as dangerous (at least one).</summary>
    internal static int DangerRows(int height) => Math.Max(1, height / 3);

    internal static SorceryStoneSwap? Plan(SorceryStone[][] rows, bool settled)
    {
        if (!settled || rows is not { Length: >= 2 and <= MaximumAxis } ||
            rows[0] is not { Length: >= 2 and <= MaximumAxis } firstRow) return null;
        int height = rows.Length, width = firstRow.Length;
        if (rows.Any(row => row is null || row.Length != width || row.Any(stone =>
            stone.State is not (SorceryStoneState.Empty or SorceryStoneState.Ordinary or SorceryStoneState.Blocked) ||
            stone.State == SorceryStoneState.Ordinary && (stone.IsWild ? stone.Color != 0 : stone.Color is < 1 or > 16)))) return null;
        var board = rows.Select(row => (SorceryStone[])row.Clone()).ToArray();
        var top = Enumerable.Repeat(height, width).ToArray();
        var contiguousEnd = new int[width];
        for (int column = 0; column < width; column++)
        {
            for (int row = 0; row < height; row++)
            {
                var stone = board[row][column];
                if (stone.State != SorceryStoneState.Empty && top[column] == height) top[column] = row;
                if (!stone.IsMatchable) continue;
                // A repeated falling or partly obscured tile can look unchanged across two frames.
                if (row + 1 < height && board[row + 1][column].State == SorceryStoneState.Empty) return null;
                if (Same(board, row + 1, column, stone) && Same(board, row + 2, column, stone) ||
                    Same(board, row, column + 1, stone) && Same(board, row, column + 2, stone)) return null;
            }
            int end = top[column];
            while (end < height && board[end][column].IsMatchable) end++;
            contiguousEnd[column] = end;
        }
        var highest = top.Min();
        var danger = highest < DangerRows(height);
        var cells = SorceryStonesChains.Encode(board);
        // Special stones: matching is wild-aware, so settledness and first-wave cells come from the simulator.
        var specials = board.Any(row => row.Any(stone => stone.IsSpecial));
        if (specials && SorceryStonesChains.HasVisibleMatch(cells, width)) return null;
        var predictGravity = !board.Any(row => row.Any(stone => stone.State == SorceryStoneState.Blocked));
        // Setups (swaps that clear nothing but prepare a chain) only away from danger and only where the
        // whole board can be predicted (no blocked stones).
        var setups = !danger && predictGravity;
        SorceryStoneSwap? best = null, setup = null;
        var candidates = new List<SorceryStoneSwap>();
        for (int row = 0; row < height; row++)
            for (int column = 0; column < width - 1; column++)
            {
                var left = board[row][column];
                var right = board[row][column + 1];
                if (!left.IsMatchable || !right.IsMatchable || left == right) continue;
                var matched = new HashSet<(int Row, int Column)>();
                if (specials) matched.UnionWith(SorceryStonesChains.FirstWave(cells, width, row, column));
                else
                {
                    board[row][column] = right;
                    board[row][column + 1] = left;
                    FindLines(board, row, column, right, matched);
                    FindLines(board, row, column + 1, left, matched);
                    board[row][column] = left;
                    board[row][column + 1] = right;
                }
                if (matched.Count == 0)
                {
                    // A swap that only lines up three wild stones has no documented outcome: never take it.
                    if (!setups || specials && SorceryStonesChains.Evaluate(cells, width, row, column, predictGravity).Now.Uncertain) continue;
                    var next = SorceryStonesChains.SetupValue(cells, width, row, column);
                    var setupCandidate = new SorceryStoneSwap(row, column, [], 0, 0, 0, next, next * SorceryStonesChains.FollowUpPercent);
                    candidates.Add(setupCandidate);
                    if (next > 0 && (setup is null || next > setup.FollowUpValue)) setup = setupCandidate;
                    continue;
                }
                int relief = matched.Count(cell => top[cell.Column] == highest && cell.Row < contiguousEnd[cell.Column]);
                var (now, followUp, score) = SorceryStonesChains.Evaluate(cells, width, row, column, predictGravity);
                var candidate = new SorceryStoneSwap(row, column, matched.OrderBy(cell => cell.Row).ThenBy(cell => cell.Column).ToArray(),
                    relief, now.Waves, now.Value, followUp, score);
                candidates.Add(candidate);
                if (best is null || Better(candidate, best, danger)) best = candidate;
            }
        if (!danger && predictGravity && candidates.Count > 0) return DeepChoice(candidates, cells, width);
        // With no clear available a setup is the only progress; otherwise it must clearly beat the best clear.
        return setup is not null && (best is null || (long)setup.Score * 100 > (long)best.Score * SorceryStonesChains.SetupMarginPercent)
            ? setup : best;
    }

    /// <summary>Beam search: the BeamWidth best clears and BeamWidth best setups by two-ply score (scan order breaks ties) get the
    /// three-ply score; a setup must still beat clearing by SetupMarginPercent. Only moves that lead somewhere
    /// (a clear now, or a setup with a reply) are taken.</summary>
    private static SorceryStoneSwap? DeepChoice(List<SorceryStoneSwap> candidates, byte[] cells, int width)
    {
        SorceryStoneSwap? chosen = null;
        long chosenValue = 0;
        // The top clears and the top setups each get a place, so setups can never crowd out every clear.
        var beam = candidates.Where(item => !item.Setup).OrderByDescending(item => item.Score).Take(SorceryStonesChains.BeamWidth)
            .Concat(candidates.Where(item => item.Setup).OrderByDescending(item => item.Score).Take(SorceryStonesChains.BeamWidth));
        foreach (var candidate in beam)
        {
            if (candidate.Setup && candidate.FollowUpValue == 0) continue;
            var deep = SorceryStonesChains.DeepScore(cells, width, candidate.Row, candidate.LeftColumn, predictGravity: true);
            var effective = candidate.Setup ? deep * 100 / SorceryStonesChains.SetupMarginPercent : deep;
            if (chosen is null || effective > chosenValue ||
                effective == chosenValue && (candidate.HighestStackRelief, candidate.Matches.Length).CompareTo((chosen.HighestStackRelief, chosen.Matches.Length)) > 0)
                (chosen, chosenValue) = (candidate with { DeepScore = deep }, effective);
        }
        return chosen;
    }

    // Strictly better only, so the first swap in scan order wins ties and re-planning is deterministic.
    private static bool Better(SorceryStoneSwap a, SorceryStoneSwap b, bool danger) => danger
        ? (a.HighestStackRelief, a.Score, a.Matches.Length).CompareTo((b.HighestStackRelief, b.Score, b.Matches.Length)) > 0
        : (a.Score, a.HighestStackRelief, a.Matches.Length).CompareTo((b.Score, b.HighestStackRelief, b.Matches.Length)) > 0;

    // Replay an already planned ordinary-only swap with no incoming rows.
    internal static (SorceryStone[][] Board, int ClearWaves) ResolveOrdinarySwap(SorceryStone[][] rows, SorceryStoneSwap move)
    {
        var board = rows.Select(row => (SorceryStone[])row.Clone()).ToArray();
        var swapRow = board[move.Row];
        (swapRow[move.LeftColumn], swapRow[move.LeftColumn + 1]) = (swapRow[move.LeftColumn + 1], swapRow[move.LeftColumn]);
        var matched = move.Matches.ToHashSet();
        var waves = 0;
        while (matched.Count > 0)
        {
            // Every wave removes stones and never introduces new ones.
            waves++;
            foreach (var (row, column) in matched) board[row][column] = default;
            for (int column = 0; column < board[0].Length; column++)
            {
                var write = board.Length - 1;
                for (int row = write; row >= 0; row--)
                    if (board[row][column].IsColored) board[write--][column] = board[row][column];
                while (write >= 0) board[write--][column] = default;
            }

            matched.Clear();
            for (int row = 0; row < board.Length; row++)
                for (int column = 0; column < board[row].Length; column++)
                    if (board[row][column].IsColored) FindLines(board, row, column, board[row][column], matched);
        }
        return (board, waves);
    }

    private static bool Same(SorceryStone[][] board, int row, int column, SorceryStone stone) =>
        (uint)row < (uint)board.Length && (uint)column < (uint)board[row].Length && board[row][column] == stone;

    private static void FindLines(SorceryStone[][] board, int row, int column, SorceryStone stone,
        HashSet<(int Row, int Column)> matched)
    {
        AddLine(0, 1);
        AddLine(1, 0);

        void AddLine(int dy, int dx)
        {
            int first = 0, last = 0;
            while (Same(board, row + (first - 1) * dy, column + (first - 1) * dx, stone)) first--;
            while (Same(board, row + (last + 1) * dy, column + (last + 1) * dx, stone)) last++;
            if (last - first < 2) return;
            for (int offset = first; offset <= last; offset++)
                matched.Add((row + offset * dy, column + offset * dx));
        }
    }
}
