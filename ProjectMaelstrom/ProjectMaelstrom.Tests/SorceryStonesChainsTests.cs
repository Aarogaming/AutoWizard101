using System.Diagnostics;
using ProjectMaelstrom.Utilities;
using Xunit;
using Xunit.Abstractions;

namespace ProjectMaelstrom.Tests;

/// <summary>Chain prediction and lookahead for Sorcery Stones. Boards are rows top to bottom; digits are colours,
/// 0 is empty, # is a blocked stone. The two decision boards were found by an independent Python model of the
/// same rules (search for a board where the best chain differs from the biggest single clear).</summary>
public sealed class SorceryStonesChainsTests(ITestOutputHelper output)
{
    private static SorceryStone[][] Board(params string[] rows) => rows.Select(row => row.Select(cell => cell switch
    {
        '0' => default,
        '#' => new SorceryStone(SorceryStoneState.Blocked),
        _ => new SorceryStone(SorceryStoneState.Ordinary, cell - '0')
    }).ToArray()).ToArray();

    [Fact]
    public void PrefersATwoWaveChainOverTheBiggestSingleClear()
    {
        var board = Board("00000", "00000", "00000", "00441", "11421", "41144", "14142");
        var move = SorceryStonesBoard.Plan(board, settled: true);
        Assert.NotNull(move);
        Assert.Equal((4, 1), (move.Row, move.LeftColumn));   // 3 stones now, then 3 more fall into a line
        Assert.Equal(2, move.PredictedWaves);
        Assert.Equal(9, move.ChainValue);                     // 3 + 3×2; the 4-stone single clear is worth 4
    }

    [Fact]
    public void BreaksAnEqualClearByTheChainItLeavesForTheNextMove()
    {
        var board = Board("00000", "00000", "00000", "40000", "21410", "32334", "12321");
        var move = SorceryStonesBoard.Plan(board, settled: true);
        Assert.NotNull(move);
        Assert.Equal((5, 0), (move.Row, move.LeftColumn));    // scan order alone would take (4, 0)
        Assert.Equal(3, move.FollowUpValue);
    }

    [Fact]
    public void SurvivalStillComesFirstWhenTheStackNearsTheTop()
    {
        // Same shape as the long-standing relief case: the stack touches the ceiling.
        var board = Board("11210000", "23452312", "34563213", "45671121");
        var move = SorceryStonesBoard.Plan(board, settled: true);
        Assert.Equal((0, 2), (move!.Row, move.LeftColumn));
        Assert.Equal(3, move.HighestStackRelief);
    }

    [Fact]
    public void BlockedBoardsPredictOnlyTheFirstWave()
    {
        var open = Board("00000", "00441", "11421", "41144", "14142");
        var blocked = Board("#0000", "00441", "11421", "41144", "14142");
        Assert.Equal(2, SorceryStonesChains.Evaluate(SorceryStonesChains.Encode(open), 5, 2, 1, predictGravity: true).Now.Waves);
        var move = SorceryStonesBoard.Plan(blocked, settled: true);
        Assert.NotNull(move);
        Assert.Equal(1, move.PredictedWaves);   // how blocks fall has no evidence: no cascade is assumed
        Assert.Equal(0, move.FollowUpValue);
    }

    /// <summary>The chain simulator must agree with the cascade replay the live verifier already uses
    /// (ResolveOrdinarySwap) on every planned swap: same final board and same number of waves.</summary>
    [Fact]
    public void AgreesWithTheVerifiersCascadeReplayOnRandomSettledBoards()
    {
        var random = new Random(20261126);
        int planned = 0, chains = 0;
        for (int trial = 0; trial < 3000; trial++)
        {
            var board = RandomSettled(random, 14, 7, 5, 4, 11);
            if (SorceryStonesBoard.Plan(board, settled: true) is not { } move) continue;
            planned++;
            var replay = SorceryStonesBoard.ResolveOrdinarySwap(board, move);
            var cells = SorceryStonesChains.Encode(board);
            var i = move.Row * 7 + move.LeftColumn;
            (cells[i], cells[i + 1]) = (cells[i + 1], cells[i]);
            var outcome = SorceryStonesChains.Resolve(cells, 7, predictGravity: true);
            Assert.Equal(replay.ClearWaves, outcome.Waves);
            Assert.Equal(SorceryStonesChains.Encode(replay.Board), cells);
            Assert.Equal(replay.ClearWaves, move.PredictedWaves);
            if (outcome.Waves > 1) chains++;
        }
        Assert.True(planned > 1000, $"only {planned} plannable boards");
        Assert.True(chains > 50, $"only {chains} chains among {planned}");
        output.WriteLine($"{planned} planned boards, {chains} with chains");
    }

    [Fact]
    public void PlanIsDeterministicAndFastOnFullBoards()
    {
        var random = new Random(7);
        var boards = Enumerable.Range(0, 200).Select(_ => RandomSettled(random, 14, 7, 5, 9, 13)).ToArray();
        foreach (var board in boards.Take(20))
        {
            var (a, b) = (SorceryStonesBoard.Plan(board, settled: true), SorceryStonesBoard.Plan(board, settled: true));
            Assert.Equal(a is null, b is null);
            if (a is null || b is null) continue;
            Assert.Equal(a with { Matches = [] }, b with { Matches = [] });
            Assert.Equal(a.Matches, b.Matches);
        }
        var watch = Stopwatch.StartNew();
        var worst = 0.0;
        foreach (var board in boards)
        {
            var start = watch.Elapsed.TotalMilliseconds;
            SorceryStonesBoard.Plan(board, settled: true);
            worst = Math.Max(worst, watch.Elapsed.TotalMilliseconds - start);
        }
        var mean = watch.Elapsed.TotalMilliseconds / boards.Length;
        output.WriteLine($"mean {mean:F2} ms, worst {worst:F2} ms over {boards.Length} near-full 14x7 boards");
        Assert.True(mean < 25, $"mean {mean:F2} ms");
    }

    private static SorceryStone[][] RandomSettled(Random random, int height, int width, int colors, int minHeight, int maxHeight)
    {
        while (true)
        {
            var rows = Enumerable.Range(0, height).Select(_ => new SorceryStone[width]).ToArray();
            for (int column = 0; column < width; column++)
            {
                var stack = random.Next(minHeight, maxHeight + 1);
                for (int row = height - stack; row < height; row++)
                    rows[row][column] = new(SorceryStoneState.Ordinary, random.Next(1, colors + 1));
            }
            var cells = SorceryStonesChains.Encode(rows);
            if (SorceryStonesChains.Resolve(cells, width, predictGravity: false).Waves == 0) return rows;
        }
    }
}
