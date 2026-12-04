using System;
using System.Collections.Generic;
using System.Linq;
using System.Text.Json;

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
        if (TryPlanViaRust(allowWrapping, maxDisplacement, excluded, refill: false, out var nativeMove))
        {
            return nativeMove;
        }
        if (FindMatches().Count != 0) return null;
        return ScoringMoves(allowWrapping, maxDisplacement).Where(m => excluded?.Contains(m) != true).MaxBy(Priority);
    }

    /// <summary>For ongoing play, keep the immediate best swipe if it preserves a visible next match.
    /// Otherwise prefer a scoring alternative with a continuation after gravity. New bottles are unknown.</summary>
    internal PotionMotionMove? FindRefillMove(IReadOnlySet<PotionMotionMove>? excluded)
    {
        if (TryPlanViaRust(allowWrapping: true, maxDisplacement: null, excluded, refill: true, out var nativeMove))
        {
            return nativeMove;
        }
        if (FindMatches().Count != 0) return null;
        var ranked = ScoringMoves(true, null).Where(m => excluded?.Contains(m) != true)
            .OrderByDescending(Priority);
        PotionMotionMove? first = null, backup = null;
        var tried = new HashSet<(string Axis, int Index, int Rotation)>();
        foreach (var move in ranked)
        {
            if (backup is not null && (move.Score, move.MatchedCellCount) != (backup.Score, backup.MatchedCellCount)) break;
            bool column = move.MoveType == "column";
            int length = column ? Rows : Cols;
            if (!tried.Add((move.MoveType, move.Index, (move.Displacement + length) % length))) continue;
            first ??= move;
            var remaining = ApplySlide(move.Index, move.Displacement, true, column).AfterVisibleClears();
            // Different directions on the same line can represent the same rotation.
            // Two independent lines provide a spare. No deeper search is needed.
            int needed = move == first ? 1 : 2;
            int lines = remaining.ScoringMoves(true, null).Select(m => (m.MoveType, m.Index)).Distinct().Take(needed).Count();
            if (lines == 0) continue;
            if (move == first || lines == 2) return move;
            backup ??= move;
        }
        return backup ?? first;
    }

    private bool TryPlanViaRust(
        bool allowWrapping,
        int? maxDisplacement,
        IReadOnlySet<PotionMotionMove>? excluded,
        bool refill,
        out PotionMotionMove? move)
    {
        move = null;
        var excludedPayload = excluded?.Select(m => new
        {
            move_type = m.MoveType,
            index = m.Index,
            displacement = m.Displacement,
            score = m.Score,
            matched_cell_count = m.MatchedCellCount,
            allow_wrapping = m.AllowWrapping
        }).ToArray() ?? [];
        string requestJson = JsonSerializer.Serialize(new
        {
            grid = _grid,
            allow_wrapping = allowWrapping,
            max_displacement = maxDisplacement,
            refill,
            excluded = excludedPayload
        });
        string raw = MaelstromRustBridge.SolvePotionMotionJson(requestJson);
        if (string.IsNullOrWhiteSpace(raw))
        {
            return false;
        }

        try
        {
            using var doc = JsonDocument.Parse(raw);
            var root = doc.RootElement;
            if (!root.TryGetProperty("ok", out var okProp) || okProp.ValueKind != JsonValueKind.True)
            {
                return false;
            }
            if (!root.TryGetProperty("move", out var moveProp) || moveProp.ValueKind == JsonValueKind.Null)
            {
                return true;
            }
            move = new PotionMotionMove(
                moveProp.GetProperty("move_type").GetString() ?? string.Empty,
                moveProp.GetProperty("index").GetInt32(),
                moveProp.GetProperty("displacement").GetInt32(),
                moveProp.GetProperty("score").GetInt32(),
                moveProp.GetProperty("matched_cell_count").GetInt32(),
                moveProp.GetProperty("allow_wrapping").GetBoolean());
            return true;
        }
        catch (JsonException)
        {
            return false;
        }
        catch (KeyNotFoundException)
        {
            return false;
        }
    }

    private PotionMotionBoard AfterVisibleClears()
    {
        var board = this;
        var groups = board.FindMatches();
        while (groups.Count > 0)
        {
            var cleared = groups.SelectMany(group => group).ToHashSet();
            var grid = board._grid.Select(row => (string[])row.Clone()).ToArray();
            for (int c = 0; c < Cols; c++)
            {
                int dest = Rows - 1;
                for (int r = Rows - 1; r >= 0; r--)
                    if (!cleared.Contains((r, c))) grid[dest--][c] = board._grid[r][c];
                while (dest >= 0) grid[dest--][c] = "unknown";
            }
            board = new PotionMotionBoard(grid);
            groups = board.FindMatches();
        }
        return board;
    }

    private static (int Score, int Cells, int Travel) Priority(PotionMotionMove move) =>
        (move.Score, move.MatchedCellCount, -Math.Abs(move.Displacement));

    private IEnumerable<PotionMotionMove> ScoringMoves(bool allowWrapping, int? maxDisplacement)
    {
        // Stable search order resolves equivalent ranks: column, row, index, signed shift.
        foreach (bool column in new[] { true, false })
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
                    yield return new PotionMotionMove(column ? "column" : "row", index, displacement, score, totalCells, allowWrapping);
                }
            }
        }
    }
}
