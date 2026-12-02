using System.Security.Cryptography;
using ProjectMaelstrom.Utilities;

namespace ProjectMaelstrom.Tests;

[Collection("Windows OCR")]
public sealed class W101CharacterSelectionVisionTests
{
    private static readonly RoutineBinding Binding = new("window", "geometry", "character-selection");

    [Theory]
    [InlineData(1280, 720)]
    [InlineData(2560, 1440)]
    public void CharacterSelectionNeedsTheOrderedBottomRow(int width, int height)
    {
        var size = new Size(width, height);
        PetDanceMenuWord Word(string label, int x, int y, int w) => new(label,
            new(x * width / 1280f, y * height / 720f, w * width / 1280f, 16 * height / 720f));
        var exit = Word("EXIT", 312, 674, 45);
        var options = Word("OPTIONS", 424, 675, 85);
        var play = Word("PLAY", 614, 675, 56);
        var frame = new ModuleVisualFrame(new string('a', 64), 100, size, Binding, "manual-annotation");
        ModuleVisualRecognition Classify(params PetDanceMenuWord[] words) => W101MenuRecognition.Classify(frame, new(size, words));

        AssertSelection(Classify(play, exit, options));
        Assert.DoesNotContain(W101CharacterSelectionVision.VisibleFact, Classify(play).VisualFacts);
        Assert.DoesNotContain(W101CharacterSelectionVision.VisibleFact, Classify(exit, options, Word("PLAY", 614, 640, 56)).VisualFacts);
        Assert.DoesNotContain(W101CharacterSelectionVision.VisibleFact, Classify(exit, options, Word("PLAY", 525, 675, 56)).VisualFacts);
        Assert.DoesNotContain(W101CharacterSelectionVision.VisibleFact, Classify(exit, options, play, Word("PLAY", 703, 675, 56)).VisualFacts);
    }

    [Theory]
    [InlineData(0)]
    [InlineData(1)]
    [InlineData(2)]
    public async Task RetainedSelectionFramesExposeNoControls(int sequence)
    {
        var directory = Environment.GetEnvironmentVariable("MAELSTROM_CHARACTER_SELECTION_REPLAY_ROOT");
        if (string.IsNullOrEmpty(directory)) return;
        var path = Path.Combine(directory, $"selection-{sequence}.png");
        var bytes = await File.ReadAllBytesAsync(path);
        using var stream = new MemoryStream(bytes);
        using var bitmap = new Bitmap(stream);
        var frame = new ModuleVisualFrame(Convert.ToHexString(SHA256.HashData(bytes)), 100, bitmap.Size, Binding, "saved-ocr");
        AssertSelection(await W101MenuRecognition.ReadCapturedBitmapAsync(bitmap, frame, CancellationToken.None));
        Assert.True(await W101CharacterSelectionVision.ReadFooterAsync(bitmap, CancellationToken.None));
    }

    private static void AssertSelection(ModuleVisualRecognition result)
    {
        ModuleRecognition.Validate(result);
        Assert.Equal(W101CharacterSelectionVision.Scene, result.Scene);
        Assert.Equal([W101CharacterSelectionVision.VisibleFact], result.VisualFacts);
        Assert.Empty(result.Controls);
    }
}
