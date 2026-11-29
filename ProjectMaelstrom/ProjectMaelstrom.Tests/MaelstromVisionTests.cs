using ProjectMaelstrom.Utilities;

namespace ProjectMaelstrom.Tests;

public sealed class MaelstromVisionTests
{
    [Theory]
    [InlineData(14, 38, 3)]
    [InlineData(90, 137, 5)]
    public void FindsMovedRowsUsingCallerSuppliedAppearance(int x, int y, int count)
    {
        using var frame = new Bitmap(520, 240);
        using (var paint = Graphics.FromImage(frame))
            for (int i = 0; i < count; i++)
                paint.FillRectangle(Brushes.Blue, x + i * 60, y, 54, 14);
        var row = Assert.Single(MaelstromVision.FindButtonRows(frame, count,
            color => color.B > 200 && color.R < 30, CancellationToken.None));
        Assert.Equal(new Rectangle(x, y, 54, 14), row[0]);
        Assert.Equal(count, row.Length);
        Assert.Empty(MaelstromVision.FindButtonRows(frame, count,
            color => color.R > 200, CancellationToken.None));
    }
}
