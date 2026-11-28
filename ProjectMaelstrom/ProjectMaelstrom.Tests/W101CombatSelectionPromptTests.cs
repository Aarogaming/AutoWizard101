using ProjectMaelstrom.Utilities;

namespace ProjectMaelstrom.Tests;

public sealed class W101CombatSelectionPromptTests
{
    [Theory]
    [InlineData(0, W101CombatSelectionPrompt.Choose)]
    [InlineData(1, W101CombatSelectionPrompt.Enchant)]
    [InlineData(2, W101CombatSelectionPrompt.Target)]
    [InlineData(3, null)]
    [InlineData(4, W101CombatSelectionPrompt.Choose)]
    public void RecordedInstructionsAreIndependentOfCardBorders(int row, string? expected)
    {
        using var strips = new Bitmap(Path.Combine(AppContext.BaseDirectory, "TestData", "Combat", "selection-instructions.png"));
        using var image = new Bitmap(2544, 1372);
        using (var graphics = Graphics.FromImage(image))
            graphics.DrawImage(strips, new Rectangle(1010, 575, 500, 64), new Rectangle(0, row * 64, 500, 64), GraphicsUnit.Pixel);
        var hand = W101CombatHandPlacement.Read(image, readPrompt: true);
        Assert.Equal(expected, hand.SelectionMode);
        Assert.Empty(hand.Cards);
    }
}
