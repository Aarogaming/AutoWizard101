using System.Text.Json;
using ProjectMaelstrom.Utilities;

namespace ProjectMaelstrom.Tests;

[Collection("Windows OCR")]
public sealed class W101DuelingDiegoHudTests
{
    [Theory]
    [InlineData(0, "B09EB609654E3981C059F24009520F67437014563238EEFE28399B2CF4CFD3FE")]
    [InlineData(17, "805DF0D664F9ECE059FB89631FED79BD6E5819508A4F42864458B9820657BACB")]
    [InlineData(35, "AC1F6852B2824AF9D1084964C66D3A5D401562A697141928667B495F4A86D6C4")]
    [InlineData(53, "FB62E1EC991513C933CD443BEB9DEBB887C6BEF29DB64278BD9295C1616E5C5B")]
    public async Task ReadsTheReducedLiveCaptureHudAndWithholdsADarkPlayfield(int index, string expectedHash)
    {
        var folder = Environment.GetEnvironmentVariable("MAELSTROM_DIEGO_REDUCED_REPLAY");
        if (string.IsNullOrEmpty(folder)) return;
        var filename = $"dueling-diego-board-{index:D2}.png";
        var path = Path.Combine(folder, filename);
        var hash = GameExperiments.Digest(path);
        Assert.Equal(expectedHash, hash, ignoreCase: true);
        using var image = new Bitmap(path);
        Assert.Equal(new Size(1280, 690), image.Size);
        using var manifest = JsonDocument.Parse(File.ReadAllBytes(Path.Combine(folder, "dueling-diego-board-frames.json")));
        var sample = Assert.Single(manifest.RootElement.EnumerateArray(), row =>
            Path.GetFileName(row.GetProperty("Path").GetString()) == filename);
        var frame = new ModuleVisualFrame(hash, sample.GetProperty("CapturedMs").GetDouble(), image.Size,
            new("replay", "recorded-1280x690", "diego-reduced-burst"), "saved-ocr");
        var ocr = new PetDanceMenuOcr();
        var read = Assert.IsType<W101DuelingDiegoHudReading>(
            await W101DuelingDiegoHud.ReadAsync(image, frame, ocr, CancellationToken.None));
        Assert.True(read.PlayfieldReadable);
        Assert.Equal(frame.CapturedMs, read.Frame.CapturedMs);
        Assert.Equal(0, read.Score);
        Assert.InRange(read.Playfield.Left, 447, 465);
        Assert.InRange(read.Playfield.Right, 820, 843);
        Assert.True(read.Playfield.Contains(new PointF(550, 383)));
        if (index != 35) return;

        using (var graphics = Graphics.FromImage(image)) graphics.FillRectangle(Brushes.Black, read.Playfield);
        var masked = frame with { ImageSha256 = new('b', 64), TextOrigin = "injected-test-ocr" };
        var blocked = Assert.IsType<W101DuelingDiegoHudReading>(
            await W101DuelingDiegoHud.ReadAsync(image, masked, ocr, CancellationToken.None));
        Assert.Equal(0, blocked.Score);
        Assert.False(blocked.PlayfieldReadable);
    }

    [Theory]
    [InlineData(0, false, null)]
    [InlineData(6, true, 0)]
    [InlineData(9, true, 5)]
    [InlineData(61, false, 201)]
    [InlineData(62, false, 201)]
    [InlineData(63, true, 201)]
    [InlineData(108, true, 263)]
    [InlineData(114, false, null)]
    public async Task ReadsSavedDiegoHudWithoutMistakingAFadeForUsablePlay(int index, bool readable, int? score)
    {
        var folder = Environment.GetEnvironmentVariable("MAELSTROM_DIEGO_HUD_REPLAY");
        if (string.IsNullOrEmpty(folder)) return;
        using var manifest = JsonDocument.Parse(File.ReadAllBytes(Path.Combine(folder, "recording.json")));
        var source = manifest.RootElement.GetProperty("Frames")[index];
        var path = Path.Combine(folder, $"frame-{index:D4}.png");
        var hash = GameExperiments.Digest(path);
        Assert.Equal(hash, source.GetProperty("Sha256").GetString(), ignoreCase: true);
        using var image = new Bitmap(path);
        var frame = new ModuleVisualFrame(hash, source.GetProperty("TimeMs").GetDouble(), image.Size,
            new("recorded-wizard", "recorded-1282x752", "recorded-diego-visit"), "saved-ocr");
        var seen = await W101DuelingDiegoHud.ReadAsync(image, frame, new PetDanceMenuOcr(), CancellationToken.None);
        if (score is null)
        {
            Assert.Null(seen);
            return;
        }
        var result = Assert.IsType<W101DuelingDiegoHudReading>(seen);
        Assert.Equal(score, result.Score);
        Assert.Equal(readable, result.PlayfieldReadable);
        Assert.Equal(frame with { TextOrigin = "local-windows-ocr" }, result.Frame);
        Assert.InRange(result.Playfield.Left, 430, 460);
        Assert.InRange(result.Playfield.Right, 830, 870);
    }

    [Theory]
    [InlineData("0", null, 0, 0, 0)]
    [InlineData("O", null, 0, 0, 0)]
    [InlineData("201", null, 0, 0, 201)]
    [InlineData("2O1", null, 0, 0, null)]
    [InlineData("GEM", null, 0, 0, null)]
    [InlineData("20", "1", 779, 568, 201)]
    [InlineData("20", "1", 779, 574, null)]
    [InlineData("20", "1", 787, 568, null)]
    [InlineData("O", "1", 779, 568, null)]
    public void ReadsOnlyAnUnambiguousScoreNextToTheScoreLabel(string value, string? fragment, int x, int y, int? expected)
    {
        using var image = new Bitmap(1282, 752);
        using (var graphics = Graphics.FromImage(image)) graphics.Clear(Color.White);
        var frame = new ModuleVisualFrame(new('a', 64), 100, image.Size, new("target", "geometry", "diego"), "manual-annotation");
        PetDanceMenuWord[] words =
        [
            new("DUELING", new(580, 186, 66, 18)), new("DIEGO", new(652, 186, 53, 18)),
            new("HEALTH", new(476, 568, 51, 14)), new("SCORE", new(696, 568, 46, 14)),
            new(value, new(754, 568, 22, 14))
        ];
        if (fragment is not null) words = [.. words, new(fragment, new(x, y, 8, 14))];
        var seen = Assert.IsType<W101DuelingDiegoHudReading>(W101DuelingDiegoHud.Recognize(image, frame, words));
        Assert.Equal(expected, seen.Score);
        Assert.True(seen.PlayfieldReadable);
        Assert.Null(W101DuelingDiegoHud.Recognize(image, frame, words.Skip(1).ToArray()));
        Assert.Null(W101DuelingDiegoHud.Recognize(image, frame, words.Where(word => word.Text != "HEALTH").ToArray()));
        var duplicate = Assert.IsType<W101DuelingDiegoHudReading>(W101DuelingDiegoHud.Recognize(image, frame,
            [.. words, new("9", new(768, 568, 8, 14))]));
        Assert.Null(duplicate.Score);
    }
}
