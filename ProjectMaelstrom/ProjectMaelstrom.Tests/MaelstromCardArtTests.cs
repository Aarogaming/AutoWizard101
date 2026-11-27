using Emgu.CV;
using Emgu.CV.CvEnum;
using Emgu.CV.Structure;
using ProjectMaelstrom.Utilities;

namespace ProjectMaelstrom.Tests;

public sealed class MaelstromCardArtTests
{
    [Fact]
    public void GrayEnlargedAndColoredDuplicatesRetainTheirNamesOnly()
    {
        var pack = Path.Combine(AppContext.BaseDirectory, "Resources", "Templates", "CombatHandArt");
        using var frame = new Mat(758, 1282, DepthType.Cv8U, 3);
        frame.SetTo(new MCvScalar(30, 40, 50));
        void Place(string file, int x, int width, int height)
        {
            using var art = new Mat(Path.Combine(pack, file + ".png"), ImreadModes.Color);
            using var roi = new Mat(frame, new Rectangle(x, 345, width, height));
            CvInvoke.Resize(art, roi, roi.Size);
        }
        Place("Deck", 265, 53, 30);
        Assert.Empty(MaelstromVision.ReadHandArtwork(frame, pack));
        var empty = MaelstromVision.ReviewFromCapture(frame, pack, 640, 0);
        Assert.Equal("reduced", empty.Source);
        Assert.Equal(640, empty.SourceSize.Width);
        Place("Pixie-gray", 390, 88, 66);
        Place("Pixie-color", 550, 44, 33);
        Place("Reshuffle-gray", 680, 44, 33);
        var found = MaelstromVision.ReadHandArtwork(frame, pack);
        Assert.Equal(new[] { "Pixie", "Pixie", "Reshuffle" }, found.Select(r => r.VisualName));
        Assert.Equal("enlarged", found[0].HoverAppearance);
        Assert.Equal("gray-looking", found[0].Appearance);
        Assert.Equal("colored", found[1].Appearance);
        Assert.All(found, card => Assert.Null(card.Playable));
        var retry = MaelstromVision.ReviewFromCapture(frame, pack, 320, null);
        Assert.Equal("original", retry.Source);
        Assert.Equal(frame.Size, retry.SourceSize);
        Assert.Equal(found.ToArray(), retry.Cards.ToArray());
    }
}
