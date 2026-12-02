using System.Drawing;
using ProjectMaelstrom.Utilities;

namespace ProjectMaelstrom.Tests;

[Collection("Windows OCR")]
public sealed class W101FairgroundsInstructionsTests
{
    private static readonly Size Geometry = new(2544, 1372);

    private static ModuleVisualFrame Frame(Size size) =>
        new(new string('a', 64), 100, size, new("target", "geometry", "fairgrounds"), "manual-annotation");

    private static PetDanceMenuWord Word(string text, float xPercent, float yPercent, float width = 120, float height = 36) =>
        new(text, new RectangleF(Geometry.Width * xPercent - width / 2, Geometry.Height * yPercent - height / 2, width, height));

    [Fact]
    public void SinglePageInstructionsAreRecognizedFromTheTitleAndThePlayButton()
    {
        using var image = new Bitmap(Geometry.Width, Geometry.Height);
        PetDanceMenuWord[] words = [Word("SKULL", .47f, .41f), Word("RIDERS", .53f, .41f, 150), Word("PLAY", .50f, .76f, 110)];
        var result = W101MenuRecognition.RecognizeFairgroundsInstructions(image, Frame(Geometry), W101FairgroundsGame.SkullRiders, words);
        var recognized = Assert.IsType<ModuleVisualRecognition>(result);
        Assert.Equal(W101FairgroundsGame.SkullRiders.Instructions, recognized.Scene);
    }

    [Fact]
    public void InstructionsWithoutAPageLabelOrAPlayButtonAreNotRecognized()
    {
        using var image = new Bitmap(Geometry.Width, Geometry.Height);
        PetDanceMenuWord[] words = [Word("SKULL", .47f, .41f), Word("RIDERS", .53f, .41f, 150)];
        Assert.Null(W101MenuRecognition.RecognizeFairgroundsInstructions(image, Frame(Geometry), W101FairgroundsGame.SkullRiders, words));
        // A title for a different game is still refused even with an anchor present.
        PetDanceMenuWord[] wrong = [Word("HOT", .48f, .41f), Word("SHOTS", .53f, .41f), Word("PLAY", .50f, .76f, 110)];
        Assert.Null(W101MenuRecognition.RecognizeFairgroundsInstructions(image, Frame(Geometry), W101FairgroundsGame.SkullRiders, wrong));
    }

    [Fact]
    public void MultiPageInstructionsStillAnchorOnThePageLabel()
    {
        using var image = new Bitmap(Geometry.Width, Geometry.Height);
        PetDanceMenuWord[] words = [Word("DOODLE", .47f, .41f, 150), Word("DOUG", .53f, .41f), Word("PAGE", .60f, .76f, 100)];
        var recognized = Assert.IsType<ModuleVisualRecognition>(
            W101MenuRecognition.RecognizeFairgroundsInstructions(image, Frame(Geometry), W101FairgroundsGame.DoodleDoug, words));
        Assert.Equal(W101FairgroundsGame.DoodleDoug.Instructions, recognized.Scene);
    }

    /// <summary>Opt-in replay of a real single-page instructions capture through native OCR
    /// (set MAELSTROM_SKULL_RIDERS_INSTRUCTIONS to a saved skull-riders-instructions.bmp).</summary>
    [Fact]
    public async Task ReplaysARealSkullRidersInstructionsCapture()
    {
        var path = Environment.GetEnvironmentVariable("MAELSTROM_SKULL_RIDERS_INSTRUCTIONS");
        if (string.IsNullOrEmpty(path)) return;
        using var image = new Bitmap(path);
        var frame = new ModuleVisualFrame(GameExperiments.Digest(path), 100, image.Size, new("target", "geometry", "fairgrounds"), "selected-window-capture");
        var recognized = Assert.IsType<ModuleVisualRecognition>(
            await W101MenuRecognition.ReadFairgroundsInstructionsAsync(image, frame, W101FairgroundsGame.SkullRiders, CancellationToken.None));
        Assert.Equal(W101FairgroundsGame.SkullRiders.Instructions, recognized.Scene);
        var close = Assert.Single(recognized.Controls);
        Assert.Equal(W101FairgroundsGame.SkullRiders.Close.ControlId, close.ControlId);
        Assert.InRange(close.Bounds.Left, image.Width * .64f, image.Width * .72f);
    }

    /// <summary>Opt-in: every capture listed in MAELSTROM_SKULL_RIDERS_PLAY_PANELS ('; '-separated)
    /// must read as Skull Riders instructions with both Play and Close controls.</summary>
    [Fact]
    public async Task SkullRidersPanelsExposePlayAndClose()
    {
        var list = Environment.GetEnvironmentVariable("MAELSTROM_SKULL_RIDERS_PLAY_PANELS");
        if (string.IsNullOrEmpty(list)) return;
        foreach (var path in list.Split(';', StringSplitOptions.RemoveEmptyEntries))
        {
            using var image = new Bitmap(path);
            var frame = new ModuleVisualFrame(GameExperiments.Digest(path), 100, image.Size, new("target", "geometry", "fairgrounds"), "selected-window-capture");
            var recognized = await W101MenuRecognition.ReadFairgroundsInstructionsAsync(image, frame, W101FairgroundsGame.SkullRiders,
                CancellationToken.None, includePlayControl: true);
            Assert.True(recognized is not null, $"unrecognized: {path}");
            Assert.Contains(recognized!.Controls, control => control.ControlId == W101FairgroundsGame.SkullRiders.Play.ControlId);
            Assert.Contains(recognized.Controls, control => control.ControlId == W101FairgroundsGame.SkullRiders.Close.ControlId);
        }
    }

    /// <summary>Opt-in: MAELSTROM_SKULL_RIDERS_END_PANEL is a High Scores capture; it must read as the
    /// Scores scene with one close control, and the instructions captures must not.</summary>
    [Fact]
    public void SkullRidersEndPanelIsRecognizedWithoutOcr()
    {
        var path = Environment.GetEnvironmentVariable("MAELSTROM_SKULL_RIDERS_END_PANEL");
        if (string.IsNullOrEmpty(path)) return;
        using var image = new Bitmap(path);
        var frame = new ModuleVisualFrame(GameExperiments.Digest(path), 100, image.Size, new("target", "geometry", "fairgrounds"), "selected-window-capture");
        var ended = Assert.IsType<ModuleVisualRecognition>(W101SkullRidersPlay.RecognizeEndPanel(image, frame));
        Assert.Equal(W101FairgroundsGame.SkullRiders.Scores, ended.Scene);
        var close = Assert.Single(ended.Controls);
        Assert.InRange(close.Bounds.Left, image.Width * .64f, image.Width * .72f);
    }
}
