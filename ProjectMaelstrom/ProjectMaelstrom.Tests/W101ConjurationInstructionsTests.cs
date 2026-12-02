using System.Security.Cryptography;
using ProjectMaelstrom.Utilities;

namespace ProjectMaelstrom.Tests;

[Collection("Windows OCR")]
public sealed class W101ConjurationInstructionsTests
{
    private static readonly RoutineBinding Binding = new("window", "geometry", "conjuration");

    [Theory]
    [InlineData(1280, 720)]
    [InlineData(2560, 1440)]
    public void TheTitleAndOrderedFooterMustBothBePresent(int width, int height)
    {
        var size = new Size(width, height);
        PetDanceMenuWord Word(string word, int x, int y, int w) => new(word,
            new(x * width / 1280f, y * height / 720f, w * width / 1280f, 13 * height / 720f));
        PetDanceMenuWord[] title = [Word("CONJURATION", 484, 296, 140), Word("CONCENTRATION", 630, 296, 165)];
        var scores = Word("SCORES", 480, 550, 44);
        var play = Word("PLAY!", 617, 550, 49);
        var page = Word("(page", 743, 548, 31);
        var evidence = new ModuleVisualFrame(new string('a', 64), 100, size, Binding, "manual-annotation");
        ModuleVisualRecognition Classify(PetDanceMenuWord[] words) => W101MenuRecognition.Classify(evidence, new(size, words));

        var recognized = Classify([.. title, scores, play, page]);
        Assert.Equal(W101ConjurationInstructions.Scene, recognized.Scene);
        Assert.Equal([W101ConjurationInstructions.VisibleFact], recognized.VisualFacts);
        Assert.Empty(recognized.Controls);
        Assert.DoesNotContain(W101ConjurationInstructions.VisibleFact, Classify(title).VisualFacts);
        Assert.DoesNotContain(W101ConjurationInstructions.VisibleFact, Classify([scores, play, page]).VisualFacts);
        Assert.DoesNotContain(W101ConjurationInstructions.VisibleFact,
            Classify([.. title, scores, play, Word("PAGE", 743, 581, 31)]).VisualFacts);
        Assert.DoesNotContain(W101ConjurationInstructions.VisibleFact,
            Classify([.. title, scores, play, page, Word("PLAY", 690, 550, 40)]).VisualFacts);

        var first = Word("1", 785, 548, 8);
        var last = Word("2", 785, 548, 8);
        var of = Word("of", 800, 548, 12);
        var total = Word("2)", 820, 548, 13);
        PetDanceMenuWord[] footer = [.. title, scores, play, page, of];
        Assert.Equal([W101ConjurationInstructions.VisibleFact, W101ConjurationInstructions.FirstPageFact],
            Classify([.. footer, first, total]).VisualFacts);
        Assert.Equal([W101ConjurationInstructions.VisibleFact, W101ConjurationInstructions.LastPageFact],
            Classify([.. footer, last, total]).VisualFacts);
        Assert.Equal([W101ConjurationInstructions.VisibleFact], Classify([.. footer, first, last, total]).VisualFacts);
        Assert.Equal([W101ConjurationInstructions.VisibleFact],
            Classify([.. footer, first, Word("3)", 820, 548, 13)]).VisualFacts);
        Assert.Equal([W101ConjurationInstructions.VisibleFact],
            Classify([.. footer, first, Word("2)", 820, 575, 13)]).VisualFacts);
    }

    [Fact]
    public async Task SavedInstructionsAreRecognizedWithoutClickTargets()
    {
        var path = Environment.GetEnvironmentVariable("MAELSTROM_CONJURATION_INSTRUCTIONS_FRAME");
        if (string.IsNullOrEmpty(path)) return;
        var bytes = await File.ReadAllBytesAsync(path);
        using var stream = new MemoryStream(bytes);
        using var frame = new Bitmap(stream);
        var evidence = new ModuleVisualFrame(Convert.ToHexString(SHA256.HashData(bytes)), 100,
            frame.Size, Binding, "saved-ocr");
        var result = await W101MenuRecognition.ReadCapturedBitmapAsync(frame, evidence, CancellationToken.None);
        if (result.Scene != W101ConjurationInstructions.Scene)
        {
            var read = await new PetDanceMenuOcr().ReadAsync(frame, CancellationToken.None);
            Assert.Fail(string.Join(" | ", read.Words.Where(word => word.Bounds.Left >= frame.Width * .23f &&
                word.Bounds.Right <= frame.Width * .77f).Select(word => $"{word.Text} {word.Bounds}")));
        }
        Assert.Contains(W101ConjurationInstructions.VisibleFact, result.VisualFacts);
        Assert.Contains(W101ConjurationInstructions.PlayAppearanceFact, result.VisualFacts);
        Assert.Contains(W101ConjurationInstructions.FirstPageFact, result.VisualFacts);
        Assert.Contains(W101ConjurationInstructions.NextArrowAppearanceFact, result.VisualFacts);
        Assert.Contains(W101ConjurationInstructions.CloseAppearanceFact, result.VisualFacts);
        Assert.DoesNotContain(W101FairgroundsSelector.VisibleFact, result.VisualFacts);
        Assert.Empty(result.Controls);
    }

    [Theory]
    [InlineData("conjuration-level-03-preview-02/conjuration-board-00.png", W101ConjurationInstructions.BoardScene,
        W101FairgroundsVisit.ConjurationCloseControl)]
    [InlineData("after-conjuration-close.bmp", W101ConjurationInstructions.RewardsScene,
        W101FairgroundsVisit.ConjurationRewardControl)]
    [InlineData("after-conjuration-rewards-continue.bmp", W101ConjurationInstructions.ScoresScene,
        W101FairgroundsVisit.ConjurationCloseControl)]
    [InlineData("after-idle.bmp", "NativeIdle", null)]
    public async Task RecognizesSavedQuickRefillExitStagesWithoutInput(string file, string expectedScene, string? control)
    {
        var folder = Environment.GetEnvironmentVariable("MAELSTROM_CONJURATION_EXIT_REPLAY");
        if (string.IsNullOrEmpty(folder)) return;
        var bytes = await File.ReadAllBytesAsync(Path.Combine(folder, file));
        using var stream = new MemoryStream(bytes);
        using var image = new Bitmap(stream);
        var frame = new ModuleVisualFrame(Convert.ToHexString(SHA256.HashData(bytes)), 100, image.Size, Binding, "saved-ocr");
        var seen = await W101MenuRecognition.ReadCapturedBitmapAsync(image, frame, CancellationToken.None, collectConjuration: true);
        Assert.Equal(expectedScene, seen.Scene);
        if (control is null)
        {
            Assert.Empty(seen.Controls);
            Assert.Contains(W101MenuRecognition.FairgroundsPromptFact, seen.VisualFacts);
            return;
        }

        Assert.Equal(control, Assert.Single(seen.Controls).ControlId);
        var refreshed = await W101MenuRecognition.RefreshConjurationPanelAsync(image, frame, seen.Scene, CancellationToken.None);
        Assert.Equal(expectedScene, refreshed.Scene);
        Assert.Equal(control, Assert.Single(refreshed.Controls).ControlId);
    }

    [Theory]
    [InlineData(1)]
    [InlineData(2)]
    public void FirstPageArrowArtworkNeedsBothFacesAndTheGoldMark(int scale)
    {
        var title = new RectangleF(484 * scale, 313 * scale, 312 * scale, 18 * scale);
        using var bitmap = new Bitmap(1280 * scale, 720 * scale);
        using var graphics = Graphics.FromImage(bitmap);
        using var red = new SolidBrush(Color.FromArgb(168, 45, 55));
        graphics.Clear(Color.White);
        graphics.FillRectangle(red, 875 * scale, 440 * scale, 28 * scale, 30 * scale);
        graphics.FillRectangle(Brushes.Goldenrod, 887 * scale, 450 * scale, 4 * scale, 10 * scale);
        Assert.False(W101ConjurationInstructions.HasNextArrowAppearance(bitmap, title));
        graphics.FillRectangle(Brushes.Gray, 377 * scale, 440 * scale, 28 * scale, 30 * scale);
        Assert.True(W101ConjurationInstructions.HasNextArrowAppearance(bitmap, title));
        graphics.FillRectangle(red, 875 * scale, 440 * scale, 28 * scale, 30 * scale);
        Assert.False(W101ConjurationInstructions.HasNextArrowAppearance(bitmap, title));
        Assert.False(W101ConjurationInstructions.HasNextArrowAppearance(bitmap, title with { X = 0 }));
    }

    [Theory]
    [InlineData(true, true, true)]
    [InlineData(false, true, false)]
    [InlineData(true, false, false)]
    public void PlayAppearanceRequiresMaroonFillAndGoldRails(bool maroon, bool gold, bool expected)
    {
        using var bitmap = new Bitmap(200, 100);
        using (var graphics = Graphics.FromImage(bitmap))
        {
            graphics.Clear(Color.White);
            using var fill = new SolidBrush(Color.FromArgb(123, 33, 60));
            if (maroon) graphics.FillRectangle(fill, 64, 37, 74, 22);
            if (gold)
            {
                graphics.FillRectangle(Brushes.Gold, 64, 37, 74, 1);
                graphics.FillRectangle(Brushes.Gold, 64, 58, 74, 1);
            }
        }
        Assert.Equal(expected, W101ConjurationInstructions.HasPlayAppearance(bitmap, new(76, 40, 48, 14)));
        Assert.False(W101ConjurationInstructions.HasPlayAppearance(bitmap, new(176, 40, 48, 14)));
    }
}
