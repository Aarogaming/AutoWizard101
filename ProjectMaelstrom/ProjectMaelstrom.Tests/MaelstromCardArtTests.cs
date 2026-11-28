using Emgu.CV;
using Emgu.CV.CvEnum;
using Emgu.CV.Structure;
using ProjectMaelstrom.Utilities;

namespace ProjectMaelstrom.Tests;

public sealed class MaelstromCardArtTests
{
    [Fact]
    public void ThumbnailSearchIncludesInterveningWidthsAtTheSameAspectRatio()
    {
        var sizes = MaelstromVision.HandArtSearchSizes(new(44, 33), 1282).ToArray();
        Assert.Contains(new Size(26, 20), sizes);
        Assert.Equal(sizes.Distinct().Count(), sizes.Length);
        Assert.Equal(Enumerable.Range(sizes[0].Width, 33 - sizes[0].Width),
            sizes.Where(s => s.Width <= 32).Select(s => s.Width).Distinct());
    }

    [Fact]
    public void CatalogPreservesAmbiguousVariantsAndUnknownVisualNames()
    {
        var json = """
            {"journal_sha256":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa","records":[
              {"kind":"spell","display_name":"Pixie"},{"kind":"treasure","display_name":"PIXIE"},
              {"kind":"snack","display_name":"Pixie"},{"kind":"spell","display_name":null}]}
            """;
        using var stream = new MemoryStream(System.Text.Encoding.UTF8.GetBytes(json));
        var pixie = new HandArtObservation("Pixie", Rectangle.Empty, "gray-looking", "enlarged", .95);
        var report = MaelstromVision.CompareSpellCatalog(new("original", new(1280, 720), 0,
            [pixie, pixie with { VisualName = "Unknown" }]), stream);
        Assert.Equal(2, report.Cards[0].Candidates.Count);
        Assert.Empty(report.Cards[1].Candidates);
        Assert.Null(report.Cards[0].Observation.Playable);
    }

    [Fact]
    public void UntranslatedSpellUsesItsExactInternalNameAsACatalogCandidate()
    {
        var json = """
            {"journal_sha256":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa","records":[
              {"kind":"spell","display_name":null,"internal_name":"Colossal"},
              {"kind":"spell","display_name":null,"internal_name":"Colossal - Amulet"},
              {"kind":"spell","display_name":"Another Spell","internal_name":"Colossal"},
              {"kind":"snack","display_name":null,"internal_name":"Colossal"}]}
            """;
        using var stream = new MemoryStream(System.Text.Encoding.UTF8.GetBytes(json));
        var card = new HandArtObservation("Colossal", Rectangle.Empty, "colored", "uncertain", .94);
        var report = MaelstromVision.CompareSpellCatalog(new("original", new(1280, 720), 0, [card]), stream);
        var match = Assert.Single(Assert.Single(report.Cards).Candidates);
        Assert.Equal("Colossal", match.GetProperty("internal_name").GetString());
        Assert.Equal(System.Text.Json.JsonValueKind.Null, match.GetProperty("display_name").ValueKind);
        Assert.Null(report.Cards[0].Observation.Playable);
    }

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
