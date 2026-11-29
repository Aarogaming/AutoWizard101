using System.Text.Json;
using ProjectMaelstrom.Utilities;

namespace ProjectMaelstrom.Tests;

public sealed class W101DeckEvidenceVisitTests
{
    [Theory]
    [InlineData(false, false, true, "Closed")]
    [InlineData(true, true, true, "Open")]
    [InlineData(true, false, true, "Unknown")]
    [InlineData(false, true, true, "Unknown")]
    [InlineData(true, true, false, "Unknown")]
    public void BookStateRequiresTwoCompleteAndMatchingTrees(bool openFirst, bool openSecond, bool complete, string expected)
    {
        using var lines = new StringReader(Tree(openFirst, true) + "\n" + Tree(openSecond, complete));
        Assert.Equal(expected, W101DeckEvidenceVisit.ObserveBook(lines).ToString());
    }

    [Fact]
    public void HiddenOrUnboundControlsCannotConfirmAnOpenSpellbook()
    {
        var unbound = Tree(true, true, parent: 1);
        using var lines = new StringReader(unbound + "\n" + unbound);
        Assert.Equal(W101DeckEvidenceVisit.BookState.Unknown, W101DeckEvidenceVisit.ObserveBook(lines));
    }

    [Fact]
    public void ReplaysTheRetainedCharacterBookAndOverworldTrees()
    {
        var path = Environment.GetEnvironmentVariable("MAELSTROM_BASTION_BOOK_REPLAY");
        if (string.IsNullOrEmpty(path)) return;
        using var open = File.OpenText(Path.Combine(path, "read-10", "ui-observations.jsonl"));
        using var closed = File.OpenText(Path.Combine(path, "read-02", "ui-observations.jsonl"));
        Assert.Equal(W101DeckEvidenceVisit.BookState.Open, W101DeckEvidenceVisit.ObserveBook(open));
        Assert.Equal(W101DeckEvidenceVisit.BookState.Closed, W101DeckEvidenceVisit.ObserveBook(closed));
    }

    [Fact]
    public void DeckCaptionIsTheSpellDeckHeaderAndNeedsBothAlignedWords()
    {
        var spell = new PetDanceMenuWord("Spell", new(1200, 309, 70, 25));
        var deck = new PetDanceMenuWord("Deck", new(1283, 309, 64, 25));
        Assert.True(W101DeckEvidenceVisit.HasDeckPageCaption(new(new(2560, 1440), [spell, deck])));
        Assert.False(W101DeckEvidenceVisit.HasDeckPageCaption(new(new(2560, 1440), [deck])));
        Assert.False(W101DeckEvidenceVisit.HasDeckPageCaption(new(new(2560, 1440), [spell, deck with { Bounds = new(1283, 609, 64, 25) }])));
    }

    [Fact]
    public void FullViewportDeckRecognizesTopBannerButIgnoresCardDescriptions()
    {
        var spell = new PetDanceMenuWord("Spell", new(439, 7, 70, 25));
        var deck = new PetDanceMenuWord("Deck", new(515, 7, 61, 25));
        Assert.True(W101DeckEvidenceVisit.HasDeckPageCaption(new(new(1037, 781), [spell, deck])));
        Assert.False(W101DeckEvidenceVisit.HasDeckPageCaption(new(new(1037, 781),
            [spell with { Bounds = new(439, 500, 70, 25) }, deck with { Bounds = new(515, 500, 61, 25) }])));
    }

    [Fact]
    public void NativeIdleCanCoverTheBookTitleButMustLeaveTheDeckNameVisible()
    {
        PetDanceMenuWord[] labels = [new("YOU", new(552, 63, 48, 25)),
            new("ARE", new(604, 63, 50, 25)), new("IDLE..", new(660, 63, 60, 25)),
            new("Boss", new(362, 198, 56, 25)), new("DECK", new(425, 198, 58, 25))];
        Assert.True(W101DeckEvidenceVisit.HasOpenDeckCaption(new(new(1282, 759), labels)));
        Assert.False(W101DeckEvidenceVisit.HasOpenDeckCaption(new(new(1282, 759), labels[..3])));
    }

    [Fact]
    public void ReplaysTheRetainedSpellDeckCaption()
    {
        var path = Environment.GetEnvironmentVariable("MAELSTROM_BASTION_DECK_REPLAY");
        if (string.IsNullOrEmpty(path)) return;
        using var doc = JsonDocument.Parse(File.ReadAllText(path));
        var words = doc.RootElement.GetProperty("words").Deserialize<PetDanceMenuText>()!;
        Assert.True(W101DeckEvidenceVisit.HasOpenDeckCaption(words));
    }

    private static string Tree(bool open, bool complete, int parent = 3)
    {
        static object Node(int index, int? parent, string name) => new { index, parent, name, visible = true, enabled = true };
        var nodes = new List<object> { Node(0, null, "Root"), Node(1, 0, "WorldView"), Node(2, 1, "windowHUD") };
        if (open) nodes.AddRange([Node(3, 1, "DeckConfiguration"), Node(4, 3, "Deck"), Node(5, parent, "Close_Button")]);
        return JsonSerializer.Serialize(new { kind = "tree", complete, nodes });
    }
}
