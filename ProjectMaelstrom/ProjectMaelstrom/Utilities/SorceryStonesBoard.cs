namespace ProjectMaelstrom.Utilities;

internal enum SorceryStoneState { Empty, Ordinary, Blocked, Unknown, Moving }

internal readonly record struct SorceryStone(SorceryStoneState State, int Color = 0)
{
    internal bool IsColored => State == SorceryStoneState.Ordinary && Color > 0;
}

internal sealed record SorceryStoneSwap(int Row, int LeftColumn, (int Row, int Column)[] Matches, int HighestStackRelief);

/// <summary>Ranks horizontal swaps of ordinary adjacent stones in a settled, rising grid.</summary>
internal static class SorceryStonesBoard
{
    private const int MaximumAxis = 16;

    internal static SorceryStoneSwap? Plan(SorceryStone[][] rows, bool settled)
    {
        if (!settled || rows is not { Length: >= 2 and <= MaximumAxis } ||
            rows[0] is not { Length: >= 2 and <= MaximumAxis } firstRow) return null;
        int height = rows.Length, width = firstRow.Length;
        if (rows.Any(row => row is null || row.Length != width || row.Any(stone =>
            stone.State is not (SorceryStoneState.Empty or SorceryStoneState.Ordinary or SorceryStoneState.Blocked) ||
            stone.State == SorceryStoneState.Ordinary && stone.Color is < 1 or > 16))) return null;
        var board = rows.Select(row => (SorceryStone[])row.Clone()).ToArray();
        var top = Enumerable.Repeat(height, width).ToArray();
        var contiguousEnd = new int[width];
        for (int column = 0; column < width; column++)
        {
            for (int row = 0; row < height; row++)
            {
                var stone = board[row][column];
                if (stone.State != SorceryStoneState.Empty && top[column] == height) top[column] = row;
                if (!stone.IsColored) continue;
                // A repeated falling or partly obscured tile can look unchanged across two frames.
                if (row + 1 < height && board[row + 1][column].State == SorceryStoneState.Empty) return null;
                if (Same(board, row + 1, column, stone) && Same(board, row + 2, column, stone) ||
                    Same(board, row, column + 1, stone) && Same(board, row, column + 2, stone)) return null;
            }
            int end = top[column];
            while (end < height && board[end][column].IsColored) end++;
            contiguousEnd[column] = end;
        }
        var highest = top.Min();
        SorceryStoneSwap? best = null;
        for (int row = 0; row < height; row++)
            for (int column = 0; column < width - 1; column++)
            {
                var left = board[row][column];
                var right = board[row][column + 1];
                if (!left.IsColored || !right.IsColored || left == right) continue;
                board[row][column] = right;
                board[row][column + 1] = left;
                var matched = new HashSet<(int Row, int Column)>();
                FindLines(board, row, column, right, matched);
                FindLines(board, row, column + 1, left, matched);
                board[row][column] = left;
                board[row][column + 1] = right;
                if (matched.Count == 0) continue;
                int relief = matched.Count(cell => top[cell.Column] == highest && cell.Row < contiguousEnd[cell.Column]);
                if (best is null || relief > best.HighestStackRelief ||
                    relief == best.HighestStackRelief && matched.Count > best.Matches.Length)
                    best = new(row, column, matched.OrderBy(cell => cell.Row).ThenBy(cell => cell.Column).ToArray(), relief);
            }
        return best;
    }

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
