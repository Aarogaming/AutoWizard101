using System.Drawing;
using ProjectMaelstrom.Utilities;

namespace ProjectMaelstrom.Tests;

public sealed class W101CombatHandPlacementTests
{
    private static W101CombatHandAnchor Word(string value, float x, float y, int scale) =>
        new(value, new RectangleF((x - 12) * scale, (y - 5) * scale, 24 * scale, 10 * scale));

    private static W101CombatHandAnchor[] Cues(int scale, int count) =>
    [
        Word("PASS", 518, 412, scale), Word("FLEE", 761, 412, scale),
        Word("Select", 588, 304, scale), Word("Discard", 703, 304, scale),
        Word("Cards", 639.5f - count * 243 * 67 / 373f / 2, 350, scale)
    ];

    [Theory]
    [InlineData(1, 7)]
    [InlineData(2, 6)]
    public void LocatesTheCurrentCardRowAtDifferentSizes(int scale, int count)
    {
        using var image = new Bitmap(1280 * scale, 690 * scale);
        using (var graphics = Graphics.FromImage(image))
        {
            graphics.Clear(Color.FromArgb(35, 27, 53));
            var pitch = 243 * 67 / 373f;
            for (int slot = 1; slot <= count; slot++)
            {
                var center = 639.5f + (count / 2f - slot + 1) * pitch;
                graphics.FillRectangle(Brushes.Wheat, (int)Math.Round((center - pitch * .45f) * scale), 325 * scale,
                    (int)Math.Round(pitch * .9f * scale), 58 * scale);
            }
        }
        var hand = W101CombatHandPlacement.Locate(image, Cues(scale, count));
        Assert.Equal("aligned", hand.State);
        Assert.Equal(count, hand.ExpectedCards);
        Assert.Equal(Enumerable.Range(1, count), hand.Cards.Select(card => card.SlotFromRight));
        Assert.All(hand.Cards, card => Assert.Equal(325 * scale, card.Bounds.Top));
    }

    [Fact]
    public void TargetingOrMissingEdgesCannotProduceAUsableHand()
    {
        using var image = new Bitmap(1280, 690);
        var cues = Cues(1, 7);
        Assert.Equal("planning-cues-missing", W101CombatHandPlacement.Locate(image, cues.Where(word => word.Text != "Discard").ToArray()).State);
        Assert.Equal("card-edges-unconfirmed", W101CombatHandPlacement.Locate(image, cues).State);
    }
}
