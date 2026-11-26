using System;
using System.Collections.Generic;
using System.Linq;

namespace ProjectMaelstrom.Utilities;

public record PotionMotionMove(
    string MoveType, // "row" or "column"
    int Index,
    int Displacement,
    int Score,
    int MatchedCellCount,
    bool AllowWrapping);

/// <summary>
/// Native C# implementation of the Potion Motion board solver and move planner.
/// Ported from tools/potion_motion_board.py.
/// Models rectangular grids, row/column slide displacements, 4-neighbor connected groups
/// (including bent L and T shapes), and heuristic candidate scoring for offline analysis.
/// </summary>
public sealed class PotionMotionBoard
{
    private const int MaxDimension = 16; // board-schema-v1.json
    private static readonly HashSet<string> UnknownTokens = new(StringComparer.OrdinalIgnoreCase)
    {
        "unknown", "empty", "none", "", "?"
    };

    private readonly string[][] _grid;
    public int Rows => _grid.Length;
    public int Cols => _grid[0].Length;

    public PotionMotionBoard(string[][] grid)
    {
        ArgumentNullException.ThrowIfNull(grid);
        if (grid.Length is < 1 or > MaxDimension || grid[0] is not { Length: >= 1 and <= MaxDimension })
        {
            throw new ArgumentException($"Both board dimensions must be between 1 and {MaxDimension}.", nameof(grid));
        }

        int colCount = grid[0].Length;
        _grid = new string[grid.Length][];
        for (int r = 0; r < grid.Length; r++)
        {
            if (grid[r] is not { } row || row.Length != colCount)
            {
                throw new ArgumentException($"Row {r} length does not match expected column count {colCount}.", nameof(grid));
            }
            _grid[r] = new string[colCount];
            for (int c = 0; c < colCount; c++)
            {
                string val = row[c]?.Trim().ToLowerInvariant() ?? "unknown";
                _grid[r][c] = val;
            }
        }
    }

    public string GetCell(int r, int c) => _grid[r][c];

    /// <summary>
    /// Finds all connected groups of >= 3 identical non-empty potion bottles (4-neighbor connectivity).
    /// </summary>
    public List<List<(int Row, int Col)>> FindMatches()
    {
        var visited = new bool[Rows, Cols];
        var matches = new List<List<(int Row, int Col)>>();

        for (int r = 0; r < Rows; r++)
        {
            for (int c = 0; c < Cols; c++)
            {
                if (visited[r, c])
                {
                    continue;
                }

                string color = _grid[r][c];
                if (UnknownTokens.Contains(color))
                {
                    visited[r, c] = true;
                    continue;
                }

                var group = new List<(int Row, int Col)>();
                var queue = new Queue<(int Row, int Col)>();
                queue.Enqueue((r, c));
                visited[r, c] = true;

                while (queue.Count > 0)
                {
                    var (currR, currC) = queue.Dequeue();
                    group.Add((currR, currC));

                    int[] dR = [-1, 1, 0, 0];
                    int[] dC = [0, 0, -1, 1];

                    for (int i = 0; i < 4; i++)
                    {
                        int nR = currR + dR[i];
                        int nC = currC + dC[i];

                        if (nR >= 0 && nR < Rows && nC >= 0 && nC < Cols && !visited[nR, nC])
                        {
                            if (string.Equals(_grid[nR][nC], color, StringComparison.OrdinalIgnoreCase))
                            {
                                visited[nR, nC] = true;
                                queue.Enqueue((nR, nC));
                            }
                        }
                    }
                }

                if (group.Count >= 3)
                {
                    matches.Add(group);
                }
            }
        }

        return matches;
    }

    /// <summary>
    /// Simulates sliding a row horizontally by a given displacement.
    /// </summary>
    public PotionMotionBoard ApplyRowSlide(int rowIndex, int displacement, bool allowWrapping = true) =>
        ApplySlide(rowIndex, displacement, allowWrapping, column: false);

    /// <summary>Simulates sliding a column by a given displacement, positive down.</summary>
    public PotionMotionBoard ApplyColumnSlide(int columnIndex, int displacement, bool allowWrapping = true) =>
        ApplySlide(columnIndex, displacement, allowWrapping, column: true);

    private PotionMotionBoard ApplySlide(int index, int displacement, bool allowWrapping, bool column)
    {
        int axisCount = column ? Cols : Rows;
        if (index < 0 || index >= axisCount) throw new ArgumentOutOfRangeException(nameof(index));
        int length = column ? Rows : Cols;
        int shift = allowWrapping ? displacement % length : displacement;
        if (shift == 0) return this;

        var newGrid = _grid.Select(row => (string[])row.Clone()).ToArray();
        bool changed = false;
        for (int destination = 0; destination < length; destination++)
        {
            long source = (long)destination - shift;
            if (allowWrapping) source = (source + length) % length;
            int row = column ? destination : index;
            int col = column ? index : destination;
            string cell = source < 0 || source >= length ? "empty" :
                column ? _grid[(int)source][index] : _grid[index][(int)source];
            changed |= cell != _grid[row][col];
            newGrid[row][col] = cell;
        }

        return changed ? new PotionMotionBoard(newGrid) : this;
    }

    /// <summary>
    /// Finds the highest-scoring candidate move after visible matches clear.
    /// </summary>
    public PotionMotionMove? FindBestMove(bool allowWrapping = true) => FindBestMove(allowWrapping, null);

    /// <summary>Ranks shifts up to the supplied limit per axis. Zero yields no move.</summary>
    public PotionMotionMove? FindBestMove(bool allowWrapping, int? maxDisplacement) =>
        FindBestMove(allowWrapping, maxDisplacement, excluded: null);

    /// <summary>Ranks the same moves while excluding attempts disproven on the current board.</summary>
    internal PotionMotionMove? FindBestMove(bool allowWrapping, int? maxDisplacement, IReadOnlySet<PotionMotionMove>? excluded)
    {
        if (maxDisplacement < 0) throw new ArgumentOutOfRangeException(nameof(maxDisplacement));
        if (FindMatches().Count != 0) return null;
        PotionMotionMove? bestMove = null;

        // After score, matched cells, and travel, search order breaks ties:
        // column, row, index, signed shift.
        SearchAxis(column: true);
        SearchAxis(column: false);
        return bestMove;

        void SearchAxis(bool column)
        {
            int axisCount = column ? Cols : Rows;
            int length = column ? Rows : Cols;
            int limit = Math.Min(length - 1, maxDisplacement ?? length - 1);
            for (int index = 0; index < axisCount; index++)
            {
                for (int displacement = -limit; displacement <= limit; displacement++)
                {
                    var simulated = ApplySlide(index, displacement, allowWrapping, column);
                    if (ReferenceEquals(simulated, this)) continue;
                    var matches = simulated.FindMatches();
                    if (matches.Count == 0) continue;
                    int totalCells = matches.Sum(group => group.Count);
                    int score = totalCells * 10 + (totalCells - 3 * matches.Count) * 5;
                    if (bestMove is null || score > bestMove.Score ||
                        score == bestMove.Score && (totalCells > bestMove.MatchedCellCount ||
                            totalCells == bestMove.MatchedCellCount &&
                            Math.Abs(displacement) < Math.Abs(bestMove.Displacement)))
                    {
                        var candidate = new PotionMotionMove(column ? "column" : "row", index, displacement, score, totalCells, allowWrapping);
                        if (excluded?.Contains(candidate) != true) bestMove = candidate;
                    }
                }
            }
        }
    }
}
