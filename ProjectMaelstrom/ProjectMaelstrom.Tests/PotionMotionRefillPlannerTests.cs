using ProjectMaelstrom.Utilities;

namespace ProjectMaelstrom.Tests;

public sealed class PotionMotionRefillPlannerTests
{
    // Two saved games. Each letter represents one observed bottle type, top row first.
    private static PotionMotionBoard Board(string rows) =>
        new(rows.Split('/').Select(row => row.Select(cell => cell.ToString()).ToArray()).ToArray());

    [Fact]
    public void LevelThirteenPreservesASecondSwipeInsteadOfTakingTheLargestImmediateClear()
    {
        var board = Board("PYPYBPG/KPKORIK/RKGBLKB/CLIOCYL/PBCROGK/GKOIKLO");
        Assert.Equal(new PotionMotionMove("column", 1, -1, 60, 6, true), board.FindBestMove());
        var safer = new PotionMotionMove("row", 1, 2, 30, 3, true);
        Assert.Equal(safer, board.FindRefillMove(null));

        var alias = safer with { Displacement = -5 };
        Assert.Equal(alias, board.FindRefillMove(new HashSet<PotionMotionMove> { safer }));
        var different = board.FindRefillMove(new HashSet<PotionMotionMove> { safer, alias });
        Assert.NotNull(different);
        Assert.NotEqual(safer, different);
        Assert.NotEqual(alias, different);
    }

    [Fact]
    public void LevelSixKeepsTheOriginalSwipeWhenItAlreadyHasAContinuation()
    {
        var board = Board("LKKCYKP/LICYPBO/BKOGIPO/RRLLKLI/YGPGKGP/CORPOCG");
        var original = new PotionMotionMove("column", 2, -2, 30, 3, true);
        Assert.Equal(original, board.FindBestMove());
        Assert.Equal(original, board.FindRefillMove(null));
    }

    [Fact]
    public void UnknownRefillsDoNotInventMovesAndASettlingBoardWaits()
    {
        var lastObserved = Board("GRGYBPG/CYLORIK/RLGBLKB/CBIOCYL/PKCROGK/GYOIKLO");
        Assert.Null(lastObserved.FindRefillMove(null));
        Assert.Null(Board("aaa/bcd").FindRefillMove(null));
        var singleMatch = Board("aab/bca");
        Assert.NotNull(singleMatch.FindBestMove());
        Assert.Equal(singleMatch.FindBestMove(), singleMatch.FindRefillMove(null));
    }
}
