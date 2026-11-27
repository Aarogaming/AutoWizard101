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
    // Also: P pinwheel, J jewel, a..i a bomb of colour 1..9.
    private static SorceryStone[][] Board(params string[] rows) => rows.Select(row => row.Select(cell => cell switch
    {
        '0' => default,
        '#' => new SorceryStone(SorceryStoneState.Blocked),
        'P' => new SorceryStone(SorceryStoneState.Ordinary, 0, SorceryStoneKind.Pinwheel),
        'J' => new SorceryStone(SorceryStoneState.Ordinary, 0, SorceryStoneKind.Jewel),
        >= 'a' and <= 'i' => new SorceryStone(SorceryStoneState.Ordinary, cell - 'a' + 1, SorceryStoneKind.Bomb),
        _ => new SorceryStone(SorceryStoneState.Ordinary, cell - '0')
    }).ToArray()).ToArray();

    private static SorceryStonesChains.Outcome SwapAndResolve(string[] rows, int row, int column, out byte[] cells)
    {
        cells = SorceryStonesChains.Encode(Board(rows));
        var width = rows[0].Length;
        var i = row * width + column;
        (cells[i], cells[i + 1]) = (cells[i + 1], cells[i]);
        return SorceryStonesChains.Resolve(cells, width, predictGravity: true);
    }

    [Fact]
    public void APinwheelCompletesALineOfAnyColour()
    {
        // Swapping the pinwheel next to two 3s makes 3 3 P: a match.
        var outcome = SwapAndResolve(["00000", "33P10", "12424"], 1, 2, out _);
        Assert.Equal(0, outcome.Waves);                               // swapping P and 1 gives 3 3 1 P: no match
        var lined = SwapAndResolve(["00000", "331P0", "12424"], 1, 2, out var cells);
        Assert.Equal(1, lined.Waves);                                 // 3 3 P 1: the pinwheel joins the 3s
        Assert.Equal(3, lined.Cleared);
        Assert.False(lined.Uncertain);
    }

    [Fact]
    public void AMatchedJewelAlsoClearsEveryStoneOfThatColour()
    {
        var outcome = SwapAndResolve(["20002", "221J0", "13131"], 1, 2, out var cells);
        // 2 2 J clears; the jewel then sweeps the two other 2s in the top row.
        Assert.Equal(1, outcome.Waves);
        Assert.Equal(5, outcome.Cleared);
        Assert.DoesNotContain((byte)2, cells);
    }

    [Fact]
    public void BombsAndAllWildLinesStopThePredictionAsUncertain()
    {
        var bomb = SwapAndResolve(["00000", "331c0", "12424"], 1, 2, out _);
        Assert.True(bomb.Uncertain);                                  // reach of a bomb is not documented
        Assert.Equal(1, bomb.Waves);
        var wilds = SorceryStonesChains.Encode(Board("00000", "PJ1P0", "12424"));
        var i = 1 * 5 + 2;
        (wilds[i], wilds[i + 1]) = (wilds[i + 1], wilds[i]);          // P J P in a row: no documented outcome
        Assert.True(SorceryStonesChains.Resolve(wilds, 5, predictGravity: true).Uncertain);
    }

    [Fact]
    public void PlansAWildMatchAndNeverAnUndocumentedOne()
    {
        var move = SorceryStonesBoard.Plan(Board("00000", "00000", "00000", "00000", "331P0", "12424"), settled: true);
        Assert.NotNull(move);
        Assert.Equal((4, 2), (move.Row, move.LeftColumn));
        Assert.Equal([(4, 0), (4, 1), (4, 2)], move.Matches);
        // A board that already shows 3 3 P is not settled.
        Assert.Null(SorceryStonesBoard.Plan(Board("00000", "00000", "00000", "00000", "33P10", "12424"), settled: true));
    }

    /// <summary>400 cases from tools/sorcery_stones_special_model.py (an independent model of the guide's rules):
    /// the native simulator must give the same waves, value and final board for every one.</summary>
    [Fact]
    public void AgreesWithTheIndependentSpecialStoneModel()
    {
        var path = Path.Combine(AppContext.BaseDirectory, "TestData", "SorceryStones", "special-cases.json");
        using var cases = System.Text.Json.JsonDocument.Parse(File.ReadAllText(path));
        var checkedCases = 0;
        foreach (var item in cases.RootElement.EnumerateArray())
        {
            var rows = item.GetProperty("board").EnumerateArray().Select(row => row.GetString()!).ToArray();
            var outcome = SwapAndResolve(rows, item.GetProperty("row").GetInt32(), item.GetProperty("column").GetInt32(), out var cells);
            var final = SorceryStonesChains.Encode(Board(item.GetProperty("final").EnumerateArray().Select(row => row.GetString()!).ToArray()));
            Assert.Equal(item.GetProperty("waves").GetInt32(), outcome.Waves);
            Assert.Equal(item.GetProperty("value").GetInt32(), outcome.Value);
            Assert.Equal(final, cells);
            checkedCases++;
        }
        Assert.Equal(400, checkedCases);
    }

    [Fact]
    public void SpecialStoneClearsAreCreditedOnlyOnAnAgreedScoreIncrease()
    {
        string[] rows = ["00000", "00000", "00000", "00000", "331P0", "12424", "24242"];
        var earlier = Observation(100, 'a', 100, rows);
        var baseline = Observation(160, 'b', 97, rows);
        var proposal = Assert.IsType<SorceryStonesSwapEvidence>(SorceryStonesSwapGate.Propose(earlier, baseline, 170));
        Assert.False(proposal.Move.Setup);
        string[] seen = ["00000", "00000", "00000", "00000", "00010", "12424", "24242"];
        var receipt = new RoutineReceipt("special-1", SorceryStonesSwapGate.SwapActionId, 180, true, true);
        SorceryStonesSwapOutcome? Check(int? afterScore) => SorceryStonesSwapGate.Verify(proposal, receipt.ProposalId, receipt,
            new(baseline, 82, 4), new(Observation(490, 'c', 94, seen), afterScore, 4),
            new(Observation(552, 'd', 92, seen), afterScore, 4), 560, scoreOptional: true);
        Assert.Equal(130, Check(130)?.AfterScore);
        Assert.Null(Check(null));    // no score: no credit, even with scoreOptional
        Assert.Null(Check(82));
    }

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

    [Fact]
    public void WithNoClearAvailableItSetsUpTheBestChainInsteadOfWaiting()
    {
        var board = Board("00000", "00000", "00000", "00022", "01021", "13411", "23122");
        var move = SorceryStonesBoard.Plan(board, settled: true);
        Assert.NotNull(move);
        Assert.True(move.Setup);
        Assert.Equal((4, 3), (move.Row, move.LeftColumn));
        Assert.Equal(9, move.FollowUpValue);   // the swap it enables next is a 2-wave chain
        Assert.Equal(0, move.PredictedWaves);
    }

    [Fact]
    public void TakesASetupOnlyWhenItClearlyBeatsClearingNow()
    {
        // Three plies (independent model): this setup leads to 72900 (48600 after the margin) against 30000 for
        // the best clear.
        var beats = SorceryStonesBoard.Plan(Board("00000", "00000", "00000", "10010", "40241", "22442", "21232"), settled: true);
        Assert.True(beats!.Setup);
        Assert.Equal((5, 3), (beats.Row, beats.LeftColumn));
        Assert.Equal(72900, beats.DeepScore);
        // Two plies preferred a setup here (540 against 300); one ply further the clear at (4,3) leads to more
        // (54300 against the setup's 54000 before its margin), so the deeper search clears.
        var deeper = SorceryStonesBoard.Plan(Board("00000", "00000", "00000", "04404", "03343", "44223", "12342"), settled: true);
        Assert.False(deeper!.Setup);
        Assert.Equal((4, 3), (deeper.Row, deeper.LeftColumn));
        Assert.Equal(54300, deeper.DeepScore);
        var loses = SorceryStonesBoard.Plan(Board("00000", "00000", "00000", "00003", "03032", "33143", "44132"), settled: true);
        Assert.False(loses!.Setup);                // worth 4 (360): better, but not by the 150% margin
        Assert.Equal(300, loses.Score);            // a 3-stone clear now (two tie; scan order takes the first)
    }

    [Fact]
    public void NeverSetsUpWhenTheStackIsNearTheTopOrBlocksAreOnTheBoard()
    {
        Assert.Null(SorceryStonesBoard.Plan(Board("00022", "01021", "13411", "23122"), settled: true));        // danger
        Assert.Null(SorceryStonesBoard.Plan(Board("00000", "00000", "#0000", "00022", "01021", "13411", "23122"), settled: true));
    }

    private static readonly string[] SetupBoard = ["00000", "00000", "00000", "00022", "01021", "13411", "23122"];

    private static SorceryStonesGridObservation Observation(double stamp, char hash, float originY, string[] rows)
    {
        Size geometry = new(480, 360);
        var frame = new ModuleVisualFrame(new(hash, 64), stamp, geometry, new("w101", "480x360", "stones"), "manual-annotation");
        return new(frame, new SorceryStonesVisualGrid(geometry, new(100, originY), new(30, 30), 7, 5), Board(rows));
    }

    [Theory]
    [InlineData("swapped", 82, true)]
    [InlineData("swapped-score-unread", null, true)]
    [InlineData("score-rose", 130, false)]
    [InlineData("not-swapped", 82, false)]
    [InlineData("extra-change", 82, false)]
    public void VerifiesASetupOnlyAsTheExactSwappedBoardWithNoScore(string scenario, int? afterScore, bool expected)
    {
        var earlier = Observation(100, 'a', 100, SetupBoard);
        var baseline = Observation(160, 'b', 97, SetupBoard);
        var proposal = Assert.IsType<SorceryStonesSwapEvidence>(SorceryStonesSwapGate.Propose(earlier, baseline, 170));
        Assert.True(proposal.Move.Setup);
        string[] seen = scenario switch
        {
            "not-swapped" => SetupBoard,
            "extra-change" => ["00000", "00000", "00000", "00022", "01012", "13412", "23122"],
            _ => ["00000", "00000", "00000", "00022", "01012", "13411", "23122"]
        };
        var after = Observation(490, 'c', 94, seen);
        var confirmed = Observation(552, 'd', 92, seen);
        var receipt = new RoutineReceipt("setup-1", SorceryStonesSwapGate.SwapActionId, 180, true, true);
        var score = scenario == "swapped-score-unread" ? (int?)null : 82;
        var outcome = SorceryStonesSwapGate.Verify(proposal, receipt.ProposalId, receipt, new(baseline, score, 4),
            new(after, afterScore, 4), new(confirmed, afterScore, 4), 560, scoreOptional: true);
        Assert.Equal(expected, outcome is not null);
        if (outcome is null) return;
        Assert.True(outcome.Setup);
        Assert.Equal(0, outcome.ClearWaves);
        Assert.Equal(afterScore, outcome.AfterScore);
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
