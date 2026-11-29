using System.Drawing.Imaging;
using System.Security.Cryptography;
using ProjectMaelstrom.Utilities;

namespace ProjectMaelstrom.Tests;

public sealed class W101FairgroundsCloseTests
{
    [Theory]
    [InlineData(1, 1.0f)]
    [InlineData(2, .72f)]
    public void FindsOnlyTheCircleWithDiagonalArmsAndReturnsImageLocalBounds(int scale, float buttonOffset)
    {
        using var image = new Bitmap(1280 * scale, 720 * scale);
        var footer = new RectangleF(550 * scale, 456 * scale, 150 * scale, 13 * scale);
        var center = Center(footer, buttonOffset);
        Draw(image, center, 16 * scale, "x");
        var match = Assert.IsType<RectangleF>(W101FairgroundsClose.Find(image, footer));
        Assert.True(match.Contains(center));
        Assert.InRange(match.Width, 29 * scale, 34 * scale);
        Assert.InRange(match.Height, 29 * scale, 34 * scale);
    }

    [Theory]
    [InlineData("solid")]
    [InlineData("plus")]
    [InlineData("square")]
    [InlineData("left")]
    [InlineData("off-row")]
    [InlineData("multiple")]
    public void RejectsLookalikesMissingOrAmbiguousCloseEvidence(string scene)
    {
        using var image = new Bitmap(1280, 720);
        var footer = new RectangleF(550, 456, 150, 13);
        if (scene == "multiple")
        {
            Draw(image, Center(footer, .67f), 14, "x");
            Draw(image, Center(footer, 1.09f), 14, "x");
        }
        else
        {
            var position = Center(footer, scene == "left" ? .2f : .86f);
            if (scene == "off-row") position.Y += 39;
            Draw(image, position, 16, scene == "off-row" || scene == "left" ? "x" : scene);
        }
        Assert.Null(W101FairgroundsClose.Find(image, footer));
    }

    [Theory]
    [InlineData("x", 1, true)]
    [InlineData("x", 2, true)]
    [InlineData("plus", 1, false)]
    [InlineData("square", 1, false)]
    [InlineData("solid", 1, false)]
    [InlineData("left", 1, false)]
    public void InstructionsCloseAppearanceRequiresTheDiscAndDiagonalGlyph(string style, int scale, bool expected)
    {
        using var image = new Bitmap(1280 * scale, 720 * scale);
        var title = new RectangleF(484 * scale, 313 * scale, 312 * scale, 18 * scale);
        var play = new RectangleF(617 * scale, 575 * scale, 46 * scale, 14 * scale);
        var point = new PointF((style == "left" ? 800 : 891) * scale, 585 * scale);
        Draw(image, point, 16 * scale, style == "left" ? "x" : style);
        Assert.Equal(expected, W101ConjurationInstructions.HasCloseAppearance(image, title, play));
    }

    [Fact]
    public async Task SameImageSelectorEvidenceIsRequiredBeforePublishingCloseControl()
    {
        var size = new Size(1280, 720);
        using var image = new Bitmap(size.Width, size.Height);
        var position = new PointF(829, 462);
        Draw(image, position, 16, "x");
        using var png = new MemoryStream();
        image.Save(png, ImageFormat.Png);
        var bytes = png.ToArray();
        var frame = new ModuleVisualFrame(Convert.ToHexString(SHA256.HashData(bytes)), 100, size,
            new("target", "geometry", "fairgrounds"), "saved-ocr");
        PetDanceMenuWord Word(string text, int x, int y, int width) => new(text, new(x, y, width, 13));
        var annotations = new PetDanceMenuText(size,
        [
            Word("SELECT", 550, 456, 45), Word("A", 600, 456, 8), Word("GAME", 614, 456, 34),
            Word("TO", 652, 456, 17), Word("PLAY", 674, 456, 26),
            Word("SKULL", 473, 320, 32), Word("RIDERS", 510, 320, 36), Word("CONJURATION", 735, 320, 89),
            Word("POTION", 647, 414, 38), Word("MOTION", 691, 414, 43)
        ]);

        var annotated = W101MenuRecognition.Classify(frame, annotations);
        Assert.Equal(W101FairgroundsSelector.Scene, annotated.Scene);
        Assert.Empty(annotated.Controls);
        var missingContext = await W101MenuRecognition.ReadPngAsync(bytes, frame, CancellationToken.None,
            (_, _) => Task.FromResult(annotations with { Words = annotations.Words.Take(5).ToArray() }));
        Assert.Empty(missingContext.Controls);
        var result = await W101MenuRecognition.ReadPngAsync(bytes, frame, CancellationToken.None, (_, _) => Task.FromResult(annotations));
        var control = Assert.Single(result.Controls);
        Assert.Equal(W101FairgroundsVisit.CloseControl, control.ControlId);
        Assert.True(control.Bounds.Contains(position));
        Assert.Equal(frame.ImageSha256.ToLowerInvariant(), result.Frame.ImageSha256);
    }

    private static PointF Center(RectangleF footer, float offset) =>
        new(footer.Right + footer.Width * offset, footer.Top + footer.Height / 2);

    private static void Draw(Bitmap image, PointF point, float radius, string style)
    {
        using var graphics = Graphics.FromImage(image);
        using var background = new SolidBrush(Color.FromArgb(146, 37, 22));
        using var ink = new Pen(Color.FromArgb(235, 82, 39), radius * .28f);
        var bounds = new RectangleF(point.X - radius, point.Y - radius, radius * 2, radius * 2);
        if (style == "square") graphics.FillRectangle(background, bounds);
        else graphics.FillEllipse(background, bounds);
        var reach = radius * .53f;
        if (style is "x" or "square")
        {
            graphics.DrawLine(ink, point.X - reach, point.Y - reach, point.X + reach, point.Y + reach);
            graphics.DrawLine(ink, point.X - reach, point.Y + reach, point.X + reach, point.Y - reach);
        }
        if (style == "plus")
        {
            graphics.DrawLine(ink, point.X - reach, point.Y, point.X + reach, point.Y);
            graphics.DrawLine(ink, point.X, point.Y - reach, point.X, point.Y + reach);
        }
    }
}
