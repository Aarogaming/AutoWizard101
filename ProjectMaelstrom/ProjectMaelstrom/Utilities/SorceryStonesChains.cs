namespace ProjectMaelstrom.Utilities;

/// <summary>Chain prediction for Sorcery Stones. Stones never refill from above (new rows rise from the bottom),
/// so every wave of a cascade follows from the visible board: clear all lines of 3+, let stones fall, repeat
/// until nothing matches. Each wave scores its stones times 2^(wave-1), an ordinal stand-in that rewards longer
/// chains superlinearly until score deltas from verified swaps calibrate real values.
/// Special stones follow the official guide: a pinwheel or jewel is wild (a line of 3+ whose other stones share
/// one colour matches), and a matched jewel also destroys every stone of that colour on the board. What the guide
/// leaves open stops the prediction at that wave and marks it Uncertain instead of guessing: a matched bomb
/// (its reach is not documented) and a line of three or more wild stones with no colour.
/// Boards with opaque blocked stones predict only the first wave: how blocks fall has no evidence yet.
/// Rising rows during a cascade are not predicted (they arrive below and are unknown until seen).</summary>
internal static class SorceryStonesChains
{
    /// <summary>Plies searched: the swap now plus the best clearing reply on the board it leaves.
    /// Fixed (not time-dependent) so the gate and the verifier re-plan to the same swap.</summary>
    internal const int SearchDepth = 2;
    /// <summary>A follow-up is worth less than a clear now: the stack keeps rising while it waits.</summary>
    internal const int FollowUpPercent = 90;
    /// <summary>A setup is taken over the best clear only when worth this much more (percent): it gives nothing
    /// now and the stack keeps rising while the chain it prepares waits for the next move.</summary>
    internal const int SetupMarginPercent = 150;

    // Cell encoding: 0 empty, 1..16 colour, BombBase+colour a coloured bomb, wild stones, blocked.
    private const byte BombBase = 64, PinwheelCell = 200, JewelCell = 201, BlockedCell = 255;

    /// <summary>Uncertain: the rules stop being documented at the last wave (a bomb or an all-wild line).</summary>
    internal readonly record struct Outcome(int Waves, int Value, int Cleared, bool Uncertain = false);

    internal static byte[] Encode(SorceryStone[][] rows)
    {
        int height = rows.Length, width = rows[0].Length;
        var cells = new byte[height * width];
        for (int row = 0; row < height; row++)
            for (int column = 0; column < width; column++)
            {
                var stone = rows[row][column];
                cells[row * width + column] = stone.State == SorceryStoneState.Blocked ? BlockedCell :
                    stone.State != SorceryStoneState.Ordinary ? (byte)0 : stone.Kind switch
                    {
                        SorceryStoneKind.Pinwheel => PinwheelCell,
                        SorceryStoneKind.Jewel => JewelCell,
                        SorceryStoneKind.Bomb when stone.Color is >= 1 and <= 16 => (byte)(BombBase + stone.Color),
                        SorceryStoneKind.Plain when stone.Color is >= 1 and <= 16 => (byte)stone.Color,
                        _ => (byte)0
                    };
            }
        return cells;
    }

    /// <summary>True when the board already shows a match (or an undocumented all-wild line): not settled.</summary>
    internal static bool HasVisibleMatch(byte[] cells, int width)
    {
        Span<bool> mark = stackalloc bool[cells.Length];
        return MarkLines(cells, width, cells.Length / width, mark, out var uncertain) > 0 || uncertain;
    }

    /// <summary>Cells the first wave clears after a swap (lines and jewel colour sweeps), row-major.</summary>
    internal static (int Row, int Column)[] FirstWave(byte[] cells, int width, int row, int column)
    {
        var board = (byte[])cells.Clone();
        Swap(board, width, row, column);
        Span<bool> mark = stackalloc bool[board.Length];
        MarkLines(board, width, board.Length / width, mark, out _);
        var cleared = new List<(int, int)>();
        for (int i = 0; i < board.Length; i++) if (mark[i]) cleared.Add((i / width, i % width));
        return cleared.ToArray();
    }

    /// <summary>Resolves a board in place: clear every line, drop stones, repeat.</summary>
    internal static Outcome Resolve(byte[] cells, int width, bool predictGravity)
    {
        int height = cells.Length / width, waves = 0, value = 0, cleared = 0;
        Span<bool> mark = stackalloc bool[cells.Length];
        while (true)
        {
            mark.Clear();
            var count = MarkLines(cells, width, height, mark, out var uncertain);
            if (count == 0) return new(waves, value, cleared, uncertain);
            waves++;
            cleared += count;
            value += count << Math.Min(20, waves - 1);
            for (int i = 0; i < cells.Length; i++)
                if (mark[i])
                {
                    if (cells[i] > BombBase && cells[i] <= BombBase + 16) uncertain = true;
                    cells[i] = 0;
                }
            if (uncertain) return new(waves, value, cleared, true);
            if (!predictGravity) return new(waves, value, cleared);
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
    }

    /// <summary>Total score of a swap: its own chain value plus FollowUpPercent of the best clearing reply.
    /// No follow-up is predicted after an uncertain wave.</summary>
    internal static (Outcome Now, int FollowUp, int Score) Evaluate(byte[] cells, int width, int row, int column, bool predictGravity)
    {
        var board = (byte[])cells.Clone();
        Swap(board, width, row, column);
        var now = Resolve(board, width, predictGravity);
        var followUp = SearchDepth >= 2 && now.Waves > 0 && predictGravity && !now.Uncertain ? BestClear(board, width) : 0;
        return (now, followUp, now.Value * 100 + followUp * FollowUpPercent);
    }

    /// <summary>First moves (clears and setups, ranked by the two-ply score) that get the third ply.
    /// Fixed so re-planning is deterministic; measured at about 1 ms extra per plan on full 14×7 boards.</summary>
    internal const int BeamWidth = 6;

    /// <summary>Three-ply score of a first move, scaled ×10000: its own chain value, then FollowUpPercent of the
    /// best second move (a clear with its own best reply, or a setup worth only that reply). No deeper prediction
    /// follows an uncertain wave.</summary>
    internal static long DeepScore(byte[] cells, int width, int row, int column, bool predictGravity)
    {
        var board = (byte[])cells.Clone();
        Swap(board, width, row, column);
        var now = Resolve(board, width, predictGravity);
        if (!predictGravity || now.Uncertain) return now.Value * 10000L;
        return now.Value * 10000L + FollowUpPercent * (long)BestTwoPly(board, width);
    }

    /// <summary>Best second move on a settled board, scaled ×100: value×100 plus FollowUpPercent of its best reply.
    /// Setups (moves that clear nothing) count only that reply.</summary>
    internal static int BestTwoPly(byte[] cells, int width)
    {
        int height = cells.Length / width, best = 0;
        var scratch = new byte[cells.Length];
        for (int row = 0; row < height; row++)
            for (int column = 0; column < width - 1; column++)
            {
                byte left = cells[row * width + column], right = cells[row * width + column + 1];
                if (!Matchable(left) || !Matchable(right) || left == right) continue;
                Array.Copy(cells, scratch, cells.Length);
                Swap(scratch, width, row, column);
                var now = Resolve(scratch, width, predictGravity: true);
                var score = now.Uncertain ? (now.Waves > 0 ? now.Value * 100 : 0) : now.Value * 100 + FollowUpPercent * BestClear(scratch, width);
                best = Math.Max(best, score);
            }
        return best;
    }

    /// <summary>Value of a non-clearing swap: the best chain the next move can make on the board it leaves.
    /// A swap that clears nothing moves nothing else (no gravity), so the board after it is exact.</summary>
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
        var specials = cells.Any(cell => cell > 16 && cell != BlockedCell);
        var scratch = new byte[cells.Length];
        for (int row = 0; row < height; row++)
            for (int column = 0; column < width - 1; column++)
            {
                byte left = cells[row * width + column], right = cells[row * width + column + 1];
                if (!Matchable(left) || !Matchable(right) || left == right) continue;
                if (!specials)
                {
                    Swap(cells, width, row, column);
                    var clears = Completes(cells, width, height, row, column) || Completes(cells, width, height, row, column + 1);
                    Swap(cells, width, row, column);
                    if (!clears) continue;
                }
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
    private static bool Wild(byte cell) => cell is PinwheelCell or JewelCell;
    private static int ColorOf(byte cell) => cell is >= 1 and <= 16 ? cell : cell > BombBase && cell <= BombBase + 16 ? cell - BombBase : 0;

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

    /// <summary>Marks every line of 3+ and jewel colour sweeps; returns the cells newly marked.
    /// For each colour, a maximal segment of that colour or wild stones matches when it is 3+ long and holds
    /// at least one stone of the colour. <paramref name="uncertain"/> reports an all-wild line of 3+.</summary>
    private static int MarkLines(byte[] cells, int width, int height, Span<bool> mark, out bool uncertain)
    {
        int count = 0, jewelColors = 0;
        uncertain = false;
        for (int row = 0; row < height; row++) count += MarkLine(cells, row * width, 1, width, mark, ref jewelColors, ref uncertain);
        for (int column = 0; column < width; column++) count += MarkLine(cells, column, width, height, mark, ref jewelColors, ref uncertain);
        for (int color = 1; jewelColors != 0 && color <= 16; color++)
            if ((jewelColors & (1 << color)) != 0)
                for (int i = 0; i < cells.Length; i++)
                    if (ColorOf(cells[i]) == color) count += Mark(mark, i);
        return count;
    }

    private static int MarkLine(byte[] cells, int start, int step, int length, Span<bool> mark, ref int jewelColors, ref bool uncertain)
    {
        int count = 0, colors = 0, wildRun = 0;
        var anyWild = false;
        for (int k = 0; k < length; k++)
        {
            var cell = cells[start + k * step];
            colors |= 1 << ColorOf(cell);
            anyWild |= Wild(cell);
            wildRun = Wild(cell) ? wildRun + 1 : 0;
            if (wildRun >= 3) uncertain = true;
        }
        if (!anyWild)
        {
            // Fast path: runs of one colour (plain and bomb stones of a colour match each other).
            for (int k = 0; k < length;)
            {
                var color = ColorOf(cells[start + k * step]);
                var end = k + 1;
                while (end < length && ColorOf(cells[start + end * step]) == color) end++;
                if (color != 0 && end - k >= 3)
                    for (int i = k; i < end; i++) count += Mark(mark, start + i * step);
                k = end;
            }
            return count;
        }
        for (int color = 1; color <= 16; color++)
        {
            if ((colors & (1 << color)) == 0) continue;
            for (int k = 0; k < length;)
            {
                int end = k, own = 0;
                var jewel = false;
                while (end < length)
                {
                    var cell = cells[start + end * step];
                    if (ColorOf(cell) == color) own++;
                    else if (!Wild(cell)) break;
                    jewel |= cell == JewelCell;
                    end++;
                }
                if (end - k >= 3 && own > 0)
                {
                    for (int i = k; i < end; i++) count += Mark(mark, start + i * step);
                    if (jewel) jewelColors |= 1 << color;
                }
                k = end == k ? k + 1 : end;
            }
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
