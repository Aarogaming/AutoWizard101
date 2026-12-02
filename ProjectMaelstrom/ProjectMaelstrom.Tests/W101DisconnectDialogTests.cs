using System.Security.Cryptography;
using ProjectMaelstrom.Utilities;

namespace ProjectMaelstrom.Tests;

[Collection("Windows OCR")]
public sealed class W101DisconnectDialogTests
{
    private static readonly RoutineBinding Binding = new("window", "geometry", "dialog-fixture");

    [Theory]
    [InlineData(true, false, true)]
    [InlineData(false, true, true)]
    [InlineData(false, false, false)]
    public void RequiresDialogContextAndOverridesIdleAndSelector(bool heading, bool buttons, bool expected)
    {
        var size = new Size(1280, 720);
        PetDanceMenuWord Word(string label, int x, int y, int width) => new(label, new(x, y, width, 14));
        var words = new List<PetDanceMenuWord>
        {
            Word("YOU", 595, 34, 28), Word("ARE", 630, 34, 25), Word("IDLE", 661, 34, 28),
            Word("SELECT", 550, 456, 45), Word("A", 600, 456, 8), Word("GAME", 614, 456, 34),
            Word("TO", 652, 456, 17), Word("PLAY", 674, 456, 26),
            Word("SKULL", 473, 320, 32), Word("RIDERS", 510, 320, 36), Word("CONJURATION", 735, 320, 89),
            Word("POTION", 647, 414, 38), Word("MOTION", 691, 414, 43),
            Word("disconnected", 536, 363, 85), Word("due", 626, 363, 22),
            Word("to", 653, 363, 12), Word("inactivity", 670, 363, 62)
        };
        if (heading) words.Add(Word("ATTENTION", 602, 325, 76));
        if (buttons) words.AddRange([Word("RECONNECT", 599, 393, 67), Word("QUIT", 715, 393, 27)]);
        var frame = new ModuleVisualFrame(new('a', 64), 100, size, Binding, "manual-annotation");
        var text = new PetDanceMenuText(size, words);
        Assert.Equal(expected, W101DisconnectDialog.IsVisible(text));
        var result = W101MenuRecognition.Classify(frame, text);
        Assert.Equal(expected ? W101DisconnectDialog.Scene : "NativeIdle", result.Scene);
        if (expected)
        {
            Assert.Equal([W101DisconnectDialog.VisibleFact], result.VisualFacts);
            Assert.Empty(result.Controls);
        }
    }

    [Theory]
    [InlineData("after-open.bmp")]
    [InlineData("selector-confirmation.bmp")]
    public async Task RecordedObscuredSelectorIsDisconnectedAndOffersNoControls(string name)
    {
        var folder = Environment.GetEnvironmentVariable("MAELSTROM_DISCONNECT_REPLAY_ROOT");
        if (string.IsNullOrEmpty(folder)) return;
        var bytes = await File.ReadAllBytesAsync(Path.Combine(folder, name));
        using var stream = new MemoryStream(bytes);
        using var bitmap = new Bitmap(stream);
        var frame = new ModuleVisualFrame(Convert.ToHexString(SHA256.HashData(bytes)), 100,
            bitmap.Size, Binding, "saved-ocr");
        var result = await W101MenuRecognition.ReadCapturedBitmapAsync(bitmap, frame, CancellationToken.None);
        if (result.Scene != W101DisconnectDialog.Scene)
        {
            var read = await new PetDanceMenuOcr().ReadAsync(bitmap, CancellationToken.None);
            Assert.Fail(string.Join(" | ", read.Words.Where(word => word.Bounds.X > bitmap.Width * .32f &&
                word.Bounds.Right < bitmap.Width * .68f && word.Bounds.Y > bitmap.Height * .37f && word.Bounds.Bottom < bitmap.Height * .67f)
                .Select(word => $"{word.Text} {word.Bounds}")));
        }
        Assert.Equal([W101DisconnectDialog.VisibleFact], result.VisualFacts);
        Assert.Empty(result.Controls);
        var journalOcr = await new PetDanceMenuOcr().ReadAsync(bitmap, CancellationToken.None);
        Assert.True(W101DisconnectDialog.IsVisible(journalOcr));
    }
}
