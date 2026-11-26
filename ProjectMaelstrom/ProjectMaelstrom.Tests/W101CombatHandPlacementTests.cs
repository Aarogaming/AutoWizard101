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

    [Theory]
    [InlineData(false, 4)]
    [InlineData(true, 2)]
    [InlineData(false, 7)]
    public void AdvisoryCalibrationReflowsBothSidesWithoutAddingASlot(bool fleeOccluded, int hoverSlot)
    {
        using var image = new Bitmap(1280, 690);
        const int count = 7;
        var pitch = 243 * 67 / 373f;
        const int enlargedWidth = 82;
        var outwardShift = (enlargedWidth - pitch * .9f) / 2;
        var hoverCenter = (int)MathF.Round(639.5f + (count / 2f - hoverSlot + 1) * pitch);
        var hover = new Rectangle(hoverCenter - enlargedWidth / 2, 293, enlargedWidth, 123);
        using (var graphics = Graphics.FromImage(image))
        {
            graphics.Clear(Color.FromArgb(35, 27, 53));
            for (int slot = 1; slot <= count; slot++)
            {
                if (slot == hoverSlot) continue;
                var center = 639.5f + (count / 2f - slot + 1) * pitch + (slot < hoverSlot ? outwardShift : -outwardShift);
                graphics.FillRectangle(Brushes.Wheat, (int)Math.Round(center - pitch * .45f), 325,
                    (int)Math.Round(pitch * .9f), 58);
            }
            graphics.FillRectangle(Brushes.Goldenrod, hover);
            graphics.FillRectangle(Brushes.LightGoldenrodYellow, Rectangle.Inflate(hover, -2, -2));
        }

        var anchors = Cues(1, count).Where(word => word.Text != "Select" && word.Text != "Discard" && word.Text != "Cards" &&
            (!fleeOccluded || word.Text != "FLEE"))
            .Append(Word("Cards", 639.5f - count * pitch / 2 - outwardShift, 350, 1)).Append(Word(
                fleeOccluded ? "Full instruction" : "Partial instruction", 639.5f, 304, 1)).ToArray();
        Assert.Equal("planning-cues-missing", W101CombatHandPlacement.Locate(image, anchors).State);
        var advisory = W101CombatHandPlacement.Locate(image, anchors, advisory: true);
        Assert.Equal("aligned", advisory.State);
        Assert.Equal(count, advisory.ExpectedCards);
        Assert.Equal(hoverSlot, advisory.HoverSlotFromRight);
        Assert.Equal(Enumerable.Range(1, count).Where(slot => slot != hoverSlot),
            advisory.Cards.Select(card => card.SlotFromRight));
        var measured = Assert.IsType<Rectangle>(advisory.HoverPreview);
        // Either edge of the two-pixel bevel is a valid observation.
        Assert.InRange(Math.Abs(hover.Left - measured.Left), 0, 2);
        Assert.InRange(Math.Abs(hover.Right - measured.Right), 0, 2);
        Assert.Equal(hover.Top, measured.Top);
        Assert.Equal(hover.Bottom, measured.Bottom);
        Assert.Equal(fleeOccluded, advisory.Flee is null);
        Assert.All(advisory.Cards, card => Assert.False(card.Bounds.IntersectsWith(hover)));
        var arrow = W101CombatShimmer.ArrowBounds(measured, image.Size);
        Assert.InRange(Math.Abs(hover.Left + hover.Width / 2 - arrow.Left - arrow.Width / 2), 0, 1);
        Assert.True(arrow.Bottom < hover.Top);
    }
}
