using System.Drawing;
using System.Text.Json;
using ProjectMaelstrom.Utilities;
using ProjectMaelstrom.Utilities.Contracts;

namespace ProjectMaelstrom.Tests;

public sealed class SavedFrameSearchTests
{
    [Fact]
    public async Task ExpandsTheRequestedRegionOnlyAfterAMiss()
    {
        var result = await SavedFrameSearch.FindTextAsync(new Size(400, 400), "Idle", null, new(.25, .25, .25, .25),
            (area, _) => Task.FromResult<IReadOnlyList<PetDanceMenuWord>>([
                new("IDLE", new(91, 137, 20, 12)), new("IDLE", new(40, 137, 20, 12))
            ]), CancellationToken.None);

        Assert.Equal("found", result.Status);
        Assert.Collection(result.Passes,
            pass => Assert.Equal(new Rectangle(100, 100, 100, 100), Assert.Single(pass.Areas)),
            pass => Assert.Equal(new Rectangle(88, 88, 124, 124), Assert.Single(pass.Areas)));
        Assert.Equal(.2275, Assert.Single(result.Matches).Normalized.X, 5);
    }

    [Fact]
    public async Task TwoDistinctLabelsInOnePaneRemainAmbiguous()
    {
        var result = await SavedFrameSearch.FindTextAsync(new Size(300, 300), "Help", [8], null,
            (_, _) => Task.FromResult<IReadOnlyList<PetDanceMenuWord>>([
                new("Help", new(115, 230, 26, 12)), new("HELP", new(160, 265, 24, 11)),
                new("Help", new(82, 240, 17, 11)), new("HELP", new(116, 230, 25, 12))
            ]), CancellationToken.None);

        Assert.Equal("ambiguous", result.Status);
        Assert.Equal(2, result.Matches.Length);
        Assert.Single(result.Passes);
    }

    [Fact]
    public async Task NeverJoinsWordsFromDifferentLinesIntoOneLabel()
    {
        var result = await SavedFrameSearch.FindTextAsync(new Size(300, 300), "Continue Game", null, null,
            (_, _) => Task.FromResult<IReadOnlyList<PetDanceMenuWord>>([
                new("Continue", new(40, 120, 26, 12)), new("Game", new(69, 138, 22, 12)),
                new("Continue", new(40, 195, 26, 12)), new("Game", new(68, 196, 22, 12))
            ]), CancellationToken.None);

        Assert.Equal(new RectangleF(40, 195, 50, 13), Assert.Single(result.Matches).Pixels);
    }

    [Fact]
    public async Task RefusesAnInvalidRegionBeforeCallingTheRecognizer()
    {
        await Assert.ThrowsAsync<InvalidDataException>(() => SavedFrameSearch.FindTextAsync(new Size(300, 300), "Idle",
            null, new NormalizedRect(.95, .25, .2, .25), (_, _) => throw new InvalidOperationException(), CancellationToken.None));
    }

    [Theory]
    [InlineData("unexpected", "Idle", null)]
    [InlineData("yellow-text", null, "template.png")]
    public async Task RejectsUnsupportedContrastBeforeOpeningImages(string contrast, string? label, string? template)
    {
        var folder = Directory.CreateTempSubdirectory("maelstrom-image-search-");
        try
        {
            var requestPath = Path.Combine(folder.FullName, "request.json");
            var reportPath = Path.Combine(folder.FullName, "report.json");
            File.WriteAllBytes(requestPath, JsonSerializer.SerializeToUtf8Bytes(
                new SavedFrameSearchRequest("absent.png", label, Template: template, Contrast: contrast), JobDeckRules.Json));
            await Assert.ThrowsAsync<InvalidDataException>(() => SavedFrameSearch.RunAsync([SavedFrameSearch.Shortcut, requestPath, reportPath]));
            Assert.False(File.Exists(reportPath));
        }
        finally { folder.Delete(recursive: true); }
    }

    [Fact]
    public async Task PreservesDistinctTemplateMatchesAndRespectsTheRegion()
    {
        using var image = new Bitmap(120, 90);
        using var template = new Bitmap(12, 10);
        var random = new Random(7711);
        for (var y = 0; y < template.Height; y++)
            for (var x = 0; x < template.Width; x++)
                template.SetPixel(x, y, Color.FromArgb(random.Next(256), random.Next(256), random.Next(256)));
        using (var paint = Graphics.FromImage(image))
        {
            paint.Clear(Color.Black);
            paint.DrawImageUnscaled(template, 17, 19);
            paint.DrawImageUnscaled(template, 80, 56);
        }

        var both = await SavedFrameSearch.FindTemplateAsync(image, template, null, null, [1], .99, CancellationToken.None);
        Assert.Equal("ambiguous", both.Status);
        Assert.Equal(2, both.Matches.Length);
        var left = await SavedFrameSearch.FindTemplateAsync(image, template, null, new(0, 0, .5, .5), [1], .99, CancellationToken.None);
        Assert.Equal("found", left.Status);
        var match = Assert.Single(left.Matches);
        Assert.Equal(new RectangleF(17, 19, 12, 10), match.Pixels);
        Assert.Equal(1, match.Scale);
    }

    [Fact]
    public async Task ConstantTemplateDoesNotBecomeAFalsePositive()
    {
        using var image = new Bitmap(30, 30);
        using var flat = new Bitmap(8, 12);
        var result = await SavedFrameSearch.FindTemplateAsync(image, flat, null, null, [1], .9, CancellationToken.None);
        Assert.Equal("missing", result.Status);
        Assert.Empty(result.Matches);
    }

    [Fact]
    public async Task LocatesIdleOnTheRetainedOptionsFrameWhenSupplied()
    {
        var image = Environment.GetEnvironmentVariable("MAELSTROM_IMAGE_SEARCH_OPTIONS");
        if (image is null) return;
        var folder = Directory.CreateTempSubdirectory("maelstrom-image-search-").FullName;
        try
        {
            var requestPath = Path.Combine(folder, "request.json");
            var reportPath = Path.Combine(folder, "report.json");
            File.WriteAllBytes(requestPath, JsonSerializer.SerializeToUtf8Bytes(
                new SavedFrameSearchRequest(image, "Idle", Region: new(.426, .706, .22, .041)), JobDeckRules.Json));
            Assert.Equal(0, await SavedFrameSearch.RunAsync([SavedFrameSearch.Shortcut, requestPath, reportPath]));
            using var report = JsonDocument.Parse(File.ReadAllBytes(reportPath));
            Assert.Equal(GameExperiments.Digest(image), report.RootElement.GetProperty("frameSha256").GetString(), ignoreCase: true);
            Assert.Equal(0, report.RootElement.GetProperty("inputsSent").GetInt32());
            var match = Assert.Single(report.RootElement.GetProperty("Matches").EnumerateArray());
            Assert.InRange(match.GetProperty("Pixels").GetProperty("Left").GetSingle(), 1130, 1200);

            var templatePath = Path.Combine(folder, "idle.png");
            using var source = new Bitmap(image);
            using var template = source.Clone(new Rectangle(1137, 979, 65, 35), source.PixelFormat);
            template.Save(templatePath, System.Drawing.Imaging.ImageFormat.Png);
            var templateReport = Path.Combine(folder, "template-report.json");
            File.WriteAllBytes(requestPath, JsonSerializer.SerializeToUtf8Bytes(
                new SavedFrameSearchRequest(image, Template: templatePath, Region: new(.426, .706, .22, .041)), JobDeckRules.Json));
            Assert.Equal(0, await SavedFrameSearch.RunAsync([SavedFrameSearch.Shortcut, requestPath, templateReport]));
            using var output = JsonDocument.Parse(File.ReadAllBytes(templateReport));
            Assert.Equal(GameExperiments.Digest(templatePath), output.RootElement.GetProperty("template").GetProperty("sha256").GetString(), ignoreCase: true);
            var detected = Assert.Single(output.RootElement.GetProperty("Matches").EnumerateArray());
            Assert.Equal(1137, detected.GetProperty("Pixels").GetProperty("Left").GetSingle());
            Assert.Equal(0, output.RootElement.GetProperty("inputsSent").GetInt32());
        }
        finally { Directory.Delete(folder, true); }
    }
}
