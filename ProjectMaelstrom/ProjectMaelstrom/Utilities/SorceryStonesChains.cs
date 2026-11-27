namespace ProjectMaelstrom.Utilities;

/// <summary>Chain prediction for Sorcery Stones. Stones never refill from above (new rows rise from the bottom),
/// so every wave of a cascade follows from the visible board: clear all lines of 3+, let ordinary stones fall,
/// repeat until nothing matches. Each wave scores its stones times 2^(wave-1), an ordinal stand-in that
/// rewards longer chains superlinearly until score deltas from verified swaps calibrate real values.
/// Boards with opaque blocked stones predict only the first wave: how blocks fall has no evidence yet.
/// Rising rows during a cascade are not predicted (they arrive below and are unknown until seen).</summary>
internal static class SorceryStonesChains
{
    /// <summary>Plies searched: the swap now plus the best clearing reply on the board it leaves.
    /// Fixed (not time-dependent) so the gate and the verifier re-plan to the same swap.</summary>
    internal const int SearchDepth = 2;
    /// <summary>A follow-up is worth less than a clear now: the stack keeps rising while it waits.</summary>
    internal const int FollowUpPercent = 90;
    private const byte BlockedCell = 255;

    internal readonly record struct Outcome(int Waves, int Value, int Cleared);

    internal static byte[] Encode(SorceryStone[][] rows)
    {
        int height = rows.Length, width = rows[0].Length;
        var cells = new byte[height * width];
        for (int row = 0; row < height; row++)
            for (int column = 0; column < width; column++)
            {
                var stone = rows[row][column];
                cells[row * width + column] = stone.IsColored ? (byte)stone.Color :
                    stone.State == SorceryStoneState.Blocked ? BlockedCell : (byte)0;
            }
        return cells;
    }

    /// <summary>Resolves a board in place: clear every line, drop ordinary stones, repeat.</summary>
    internal static Outcome Resolve(byte[] cells, int width, bool predictGravity)
    {
        int height = cells.Length / width, waves = 0, value = 0, cleared = 0;
        Span<bool> mark = stackalloc bool[cells.Length];
        while (true)
        {
            mark.Clear();
            var count = MarkLines(cells, width, height, mark);
            if (count == 0) break;
            waves++;
            cleared += count;
            value += count << Math.Min(20, waves - 1);
            for (int i = 0; i < cells.Length; i++) if (mark[i]) cells[i] = 0;
            if (!predictGravity) break;
            for (int column = 0; column < width; column++)
            {
                var write = height - 1;
                for (int row = height - 1; row >= 0; row--)
                {
                    var cell = cells[row * width + column];
                    if (cell != 0) cells[write-- * width + column] = cell;
                }
                for (; write >= 0; write--) cells[write * width + column] = 0;
            }
        }
        return new(waves, value, cleared);
    }

    /// <summary>Total score of a swap: its own chain value plus FollowUpPercent of the best clearing reply.</summary>
    internal static (Outcome Now, int FollowUp, int Score) Evaluate(byte[] cells, int width, int row, int column, bool predictGravity)
    {
        var board = (byte[])cells.Clone();
        Swap(board, width, row, column);
        var now = Resolve(board, width, predictGravity);
        var followUp = SearchDepth >= 2 && now.Waves > 0 && predictGravity ? BestClear(board, width) : 0;
        return (now, followUp, now.Value * 100 + followUp * FollowUpPercent);
    }

    /// <summary>A setup is taken over the best clear only when worth this much more (percent): it gives nothing
    /// now and the stack keeps rising while the chain it prepares waits for the next move.</summary>
    internal const int SetupMarginPercent = 150;

    /// <summary>Value of a non-clearing swap: the best chain the next move can make on the board it leaves.
    /// Swapping two ordinary stones moves nothing else (no gravity), so the board after it is exact.</summary>
    internal static int SetupValue(byte[] cells, int width, int row, int column)
    {
        var board = (byte[])cells.Clone();
        Swap(board, width, row, column);
        return BestClear(board, width);
    }

    /// <summary>Best single-swap chain value on a settled board (0 when no swap clears).</summary>
    internal static int BestClear(byte[] cells, int width)
    {
        int height = cells.Length / width, best = 0;
        var scratch = new byte[cells.Length];
        for (int row = 0; row < height; row++)
            for (int column = 0; column < width - 1; column++)
            {
                byte left = cells[row * width + column], right = cells[row * width + column + 1];
                if (left is 0 or BlockedCell || right is 0 or BlockedCell || left == right) continue;
                Swap(cells, width, row, column);
                var clears = Completes(cells, width, height, row, column) || Completes(cells, width, height, row, column + 1);
                Swap(cells, width, row, column);
                if (!clears) continue;
                Array.Copy(cells, scratch, cells.Length);
                Swap(scratch, width, row, column);
                best = Math.Max(best, Resolve(scratch, width, predictGravity: true).Value);
            }
        return best;
    }

    private static void Swap(byte[] cells, int width, int row, int column)
    {
        var i = row * width + column;
        (cells[i], cells[i + 1]) = (cells[i + 1], cells[i]);
    }

    private static bool Matchable(byte cell) => cell is not (0 or BlockedCell);

    private static bool Completes(byte[] cells, int width, int height, int row, int column)
    {
        var color = cells[row * width + column];
        if (!Matchable(color)) return false;
        int run = 1;
        for (int c = column - 1; c >= 0 && cells[row * width + c] == color; c--) run++;
        for (int c = column + 1; c < width && cells[row * width + c] == color; c++) run++;
        if (run >= 3) return true;
        run = 1;
        for (int r = row - 1; r >= 0 && cells[r * width + column] == color; r--) run++;
        for (int r = row + 1; r < height && cells[r * width + column] == color; r++) run++;
        return run >= 3;
    }

    private static int MarkLines(byte[] cells, int width, int height, Span<bool> mark)
    {
        var count = 0;
        for (int row = 0; row < height; row++)
            for (int start = 0; start < width;)
            {
                var color = cells[row * width + start];
                var end = start + 1;
                while (end < width && cells[row * width + end] == color) end++;
                if (Matchable(color) && end - start >= 3)
                    for (int c = start; c < end; c++) count += Mark(mark, row * width + c);
                start = end;
            }
        for (int column = 0; column < width; column++)
            for (int start = 0; start < height;)
            {
                var color = cells[start * width + column];
                var end = start + 1;
                while (end < height && cells[end * width + column] == color) end++;
                if (Matchable(color) && end - start >= 3)
                    for (int r = start; r < end; r++) count += Mark(mark, r * width + column);
                start = end;
            }
        return count;
    }

    private static int Mark(Span<bool> mark, int i)
    {
        if (mark[i]) return 0;
        mark[i] = true;
        return 1;
    }
}
