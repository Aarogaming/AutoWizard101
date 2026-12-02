using System.Security.Cryptography;
using System.Text.Json;
using ProjectMaelstrom.Utilities;

namespace ProjectMaelstrom.Tests;

[Collection("Windows OCR")]
public sealed class W101MenuRecognitionTests
{
    [Theory]
    [InlineData(false)]
    [InlineData(true)]
    public async Task BlankWhiteClientWithholdsRecognitionWithoutSpendingOcrTime(bool useRecordedFrame)
    {
        var path = Environment.GetEnvironmentVariable("MAELSTROM_BLANK_CLIENT_REPLAY");
        if (useRecordedFrame && string.IsNullOrEmpty(path)) return;
        using var image = useRecordedFrame ? new Bitmap(path!) : new Bitmap(1280, 720);
        if (!useRecordedFrame)
        {
            using var graphics = Graphics.FromImage(image);
            graphics.Clear(Color.White);
            graphics.FillRectangle(Brushes.Gray, 0, 0, image.Width, 30);
        }
        var frame = new ModuleVisualFrame(new('a', 64), 100, image.Size, Binding, "saved-ocr");
        var reads = 0;
        Task<PetDanceMenuText> Read(Bitmap pixels, CancellationToken token)
        {
            reads++;
            return Task.FromResult(new PetDanceMenuText(pixels.Size, []));
        }
        var result = await W101MenuRecognition.ReadCapturedBitmapAsync(image, frame, CancellationToken.None, Read, 5000);
        Assert.Equal("Unknown", result.Scene);
        Assert.Equal(W101MenuRecognition.BlankClientFrameReason, result.Reason);
        Assert.Empty(result.Controls);
        Assert.Empty(result.VisualFacts);
        Assert.Equal(0, reads);

        image.SetPixel(image.Width / 2, image.Height / 2, Color.LightBlue);
        result = await W101MenuRecognition.ReadCapturedBitmapAsync(image, frame, CancellationToken.None, Read, 5000);
        Assert.Equal("no-supported-menu-recognition", result.Reason);
        Assert.Equal(1, reads);
    }

    [Theory]
    [InlineData("MAELSTROM_FAIRGROUNDS_IDLE_FOCUS_FRAME")]
    [InlineData("MAELSTROM_FAIRGROUNDS_IDLE_FOCUS_HOLDOUT")]
    public async Task FocusedIdleSigilReadRequiresBothVisibleCues(string variable)
    {
        var path = Environment.GetEnvironmentVariable(variable);
        if (string.IsNullOrEmpty(path)) return;
        using var image = new Bitmap(path);
        var frame = new ModuleVisualFrame(GameExperiments.Digest(path), 100, image.Size, Binding, "saved-ocr");
        var result = await W101MenuRecognition.ReadFairgroundsIdleAsync(image, frame, CancellationToken.None);
        Assert.NotNull(result);
        Assert.Equal("NativeIdle", result.Scene);
        Assert.Contains(W101MenuRecognition.FairgroundsPromptFact, result.VisualFacts);
        Assert.Empty(result.Controls);

        using var noPrompt = new Bitmap(image);
        using (var graphics = Graphics.FromImage(noPrompt))
            graphics.FillRectangle(Brushes.Black, 0, image.Height * 4 / 5, image.Width, image.Height / 5);
        Assert.Null(await W101MenuRecognition.ReadFairgroundsIdleAsync(noPrompt, frame, CancellationToken.None));
        using (var graphics = Graphics.FromImage(image))
            graphics.FillRectangle(Brushes.Black, 0, 0, image.Width, image.Height / 6);
        Assert.Null(await W101MenuRecognition.ReadFairgroundsIdleAsync(image, frame, CancellationToken.None));
    }

    [Fact]
    public async Task ReplaysTheMissedIdleBannerFromTheSameSigilFrame()
    {
        var path = Environment.GetEnvironmentVariable("MAELSTROM_FAIRGROUNDS_IDLE_RECHECK_FRAME");
        if (string.IsNullOrEmpty(path)) return;
        using var image = new Bitmap(path);
        var frame = new ModuleVisualFrame(GameExperiments.Digest(path), 100, image.Size,
            new("recorded-wizard", "tiny-hud", "recorded-sigil"), "local-windows-ocr");
        var outside = new ModuleVisualRecognition(frame, "OutsideCandidate", [], [W101MenuRecognition.FairgroundsPromptFact], "fixture");
        var recognized = await W101MenuRecognition.ConfirmIdleBannerAsync(image, outside, CancellationToken.None);
        Assert.Equal("NativeIdle", recognized.Scene);
        Assert.Equal(outside.VisualFacts, recognized.VisualFacts);
        using (var graphics = Graphics.FromImage(image)) graphics.FillRectangle(Brushes.Black, 950, 40, 650, 130);
        Assert.Equal(outside, await W101MenuRecognition.ConfirmIdleBannerAsync(image, outside, CancellationToken.None));
    }

    [Fact]
    public void YellowLabelContrastSeparatesGraphicsButtonsWithoutIncreasingOcrPasses()
    {
        // Representative yellow ink and red/purple background. Both become white
        // under the old dark-text mode, erasing the letters before OCR sees them.
        byte[] source = [0, 235, 250, 255, 70, 30, 190, 255, 100, 100, 100, 255, 30, 220, 30, 255];
        var dark = source.ToArray(); PetDanceMenuOcrContrast.Apply(dark, PetDanceTextContrast.DarkText);
        Assert.Equal(dark[0], dark[4]);
        var yellow = source.ToArray(); PetDanceMenuOcrContrast.Apply(yellow, PetDanceTextContrast.YellowText);
        Assert.Equal((byte)0, yellow[0]);
        Assert.Equal((byte)255, yellow[4]); Assert.Equal((byte)255, yellow[8]); Assert.Equal((byte)255, yellow[12]);
        Assert.All(Enumerable.Range(0, 4), index => Assert.Equal((byte)255, yellow[index * 4 + 3]));
    }

    [Fact]
    public void IdleGlyphAcceptsActualHoverWhiteWithoutAuthorizingColorsAlone()
    {
        Assert.True(PetDanceMenuOcrContrast.IsIdleGlyphInk(Color.FromArgb(255, 255, 255)));
        Assert.True(PetDanceMenuOcrContrast.IsIdleGlyphInk(Color.FromArgb(255, 255, 0)));
        Assert.False(PetDanceMenuOcrContrast.IsIdleGlyphInk(Color.FromArgb(181, 169, 1)));
        Assert.False(PetDanceMenuOcrContrast.IsIdleGlyphInk(Color.FromArgb(156, 48, 74)));
        using var background = new Bitmap(80, 30);
        using (var graphics = Graphics.FromImage(background)) graphics.Clear(Color.White);
        Assert.Null(PetDanceMenuOcrContrast.FindIdleGlyph(background, new(0, 0, 80, 30)));
        using (var graphics = Graphics.FromImage(background)) graphics.Clear(Color.Purple);
        var packed = Convert.FromBase64String(PetDanceMenuOcrContrast.IdleGlyph);
        for (var y = 0; y < 16; y++)
            for (var x = 0; x < 37; x++)
                if ((packed[y * 5 + x / 8] & (128 >> (x % 8))) != 0) background.SetPixel(20 + x, 7 + y, Color.White);
        for (var y = 0; y < 30; y++) { background.SetPixel(5, y, Color.White); background.SetPixel(70, y, Color.White); }
        var diagnosticMask = new byte[80 * 30];
        for (var y = 0; y < 30; y++)
            for (var x = 0; x < 80; x++)
                diagnosticMask[y * 80 + x] = x is 5 or 70 ? (byte)0 : PetDanceMenuOcrContrast.IsIdleGlyphInk(background.GetPixel(x, y)) ? (byte)1 : (byte)0;
        Assert.Equal(new Rectangle(20, 7, 37, 16), PetDanceMenuOcrContrast.MatchIdleGlyph(diagnosticMask, 80, 30));
        var withRails = diagnosticMask.ToArray();
        for (var y = 0; y < 30; y++) { withRails[y * 80 + 5] = 1; withRails[y * 80 + 70] = 1; }
        PetDanceMenuOcrContrast.RemoveFullHeightRails(withRails, 80, 30);
        Assert.Equal(diagnosticMask, withRails);
        Assert.Equal(new Rectangle(20, 7, 37, 16), PetDanceMenuOcrContrast.FindIdleGlyph(background, new(0, 0, 80, 30)));
        // A separate cursor-like fragment is not silently discarded as decoration.
        background.SetPixel(65, 10, Color.White);
        Assert.Null(PetDanceMenuOcrContrast.FindIdleGlyph(background, new(0, 0, 80, 30)));
    }

    [Fact]
    public void CalibratedIdleGlyphMatchesScaledPixelsAndRejectsCorruption()
    {
        var packed = Convert.FromBase64String(PetDanceMenuOcrContrast.IdleGlyph);
        var mask = new byte[74 * 32];
        for (var y = 0; y < 32; y++)
            for (var x = 0; x < 74; x++)
                mask[y * 74 + x] = (packed[y / 2 * 5 + x / 2 / 8] & (128 >> (x / 2 % 8))) != 0 ? (byte)1 : (byte)0;
        Assert.Equal(new Rectangle(0, 0, 74, 32), PetDanceMenuOcrContrast.MatchIdleGlyph(mask, 74, 32));
        Assert.Null(PetDanceMenuOcrContrast.MatchIdleGlyph(new byte[74 * 32], 74, 32));
        Assert.Null(PetDanceMenuOcrContrast.MatchIdleGlyph(Enumerable.Repeat((byte)1, 74 * 32).ToArray(), 74, 32));
        for (var y = 0; y < 32; y++) Array.Reverse(mask, y * 74, 74);
        Assert.Null(PetDanceMenuOcrContrast.MatchIdleGlyph(mask, 74, 32));
        Assert.Null(PetDanceMenuOcrContrast.MatchIdleGlyph([], int.MaxValue, int.MaxValue));
    }

    [Fact]
    public void MissingIdleRescueRequiresThreeAlignedReadLabelsAndNeverSuppliesControlEvidence()
    {
        var text = new PetDanceMenuText(new(1282, 759), [new("GRAPHICS", new(585, 118, 89, 18)),
            new("QUIT", new(412, 602, 44, 16)), new("HELP", new(674, 602, 44, 16)), new("0K", new(813, 602, 27, 16))]);
        var region = PetDanceMenuOcrContrast.MissingIdleRegion(text);
        Assert.NotNull(region);
        Assert.True(region.Value.Contains(565, 610));
        Assert.Equal(PetDanceScene.Unknown, PetDancePostGameClassifier.Classify(text).Scene);
        Assert.Null(PetDanceMenuOcrContrast.MissingIdleRegion(text with { Words = text.Words.Take(3).ToArray() }));
        Assert.Null(PetDanceMenuOcrContrast.MissingIdleRegion(text with { Words = [.. text.Words, new("IDLE", new(545, 602, 40, 16))] }));
        Assert.Null(PetDanceMenuOcrContrast.MissingIdleRegion(text with { Words = [.. text.Words.Take(3), new("OK", new(813, 680, 27, 16))] }));
    }

    [Fact]
    public void SavedRegularMenuGlyphColorsRemainInkWhileGoldButtonBordersDisappear()
    {
        // Samples from module-frame-05: yellow label core, two gold border tones,
        // and purple interior. Border removal leaves separate words for OCR.
        byte[] pixels = [0, 255, 255, 255, 1, 137, 148, 255, 1, 141, 148, 255, 66, 36, 132, 255];
        PetDanceMenuOcrContrast.Apply(pixels, PetDanceTextContrast.YellowText);
        Assert.Equal((byte)0, pixels[0]);
        Assert.All(new[] { 4, 8, 12 }, index => Assert.Equal((byte)255, pixels[index]));
    }

    [Fact]
    public void YellowContrastSelectionNeedsCenteredGraphicsHeadingAndCannotRecognizeMenuAlone()
    {
        var size = new Size(1282, 759);
        var heading = new PetDanceMenuText(size, [new("GRAPHICS", new(585, 118, 89, 18))]);
        Assert.True(PetDanceMenuOcrContrast.HasGraphicsHeading(heading));
        Assert.Equal(PetDanceScene.Unknown, PetDancePostGameClassifier.Classify(heading).Scene);
        Assert.False(PetDanceMenuOcrContrast.HasGraphicsHeading(heading with
        { Words = [new("GRAPHICS", new(20, 600, 89, 18))] }));
        Assert.False(PetDanceMenuOcrContrast.HasGraphicsHeading(heading with
        { Words = [new("GRAPHIC", new(585, 118, 89, 18))] }));
    }

    [Fact]
    public void ContrastKeepsOriginalColorModeAndRejectsInvalidRasters()
    {
        byte[] pixels = [12, 34, 56, 78];
        PetDanceMenuOcrContrast.Apply(pixels, PetDanceTextContrast.Color);
        Assert.Equal(new byte[] { 12, 34, 56, 78 }, pixels);
        Assert.Throws<InvalidDataException>(() => PetDanceMenuOcrContrast.Apply(new byte[3], PetDanceTextContrast.YellowText));
        Assert.Throws<InvalidDataException>(() => PetDanceMenuOcrContrast.Apply(pixels, (PetDanceTextContrast)999));
    }

    [Theory]
    [InlineData(640, 480)]
    [InlineData(1282, 759)]
    [InlineData(1920, 1080)]
    [InlineData(3840, 2160)]
    public void BroadOcrBandsIncludeRegularMenuAnchorsWithoutExtraRasterBudget(int width, int height)
    {
        var size = new Size(width, height);
        var header = PetDanceMenuOcrRegions.Header(size);
        var controls = PetDanceMenuOcrRegions.LowerControls(size);
        // Geometry coverage based on the observed Regular-UI layout, not a claim
        // that synthetic points establish OCR accuracy on these resolutions.
        Assert.True(header.Contains(new Point((int)(width * .5), (int)(height * .165))));
        Assert.True(header.Contains(new Point((int)(width * .5), (int)(height * .08))));
        Assert.True(controls.Contains(new Point((int)(width * .5), (int)(height * .794))));
        Assert.True(controls.Contains(new Point((int)(width * .5), (int)(height * .9))));
        Assert.True(new Rectangle(Point.Empty, size).Contains(header));
        Assert.True(new Rectangle(Point.Empty, size).Contains(controls));
        foreach (var region in new[] { header, controls })
        {
            var raster = PetDanceOcrRaster.Create(region.Size, 3, 4096);
            Assert.True((long)raster.Size.Width * raster.Size.Height <= PetDanceOcrRaster.MaximumPixels);
        }
    }

    [Fact]
    public void OcrBandsRemainNonemptyForSmallImagesAndRejectInvalidGeometry()
    {
        Assert.Equal(new Rectangle(0, 0, 1, 1), PetDanceMenuOcrRegions.Header(new(1, 1)));
        Assert.Equal(new Rectangle(0, 0, 1, 1), PetDanceMenuOcrRegions.LowerControls(new(1, 1)));
        Assert.Throws<ArgumentOutOfRangeException>(() => PetDanceMenuOcrRegions.Header(Size.Empty));
        Assert.Throws<ArgumentOutOfRangeException>(() => PetDanceMenuOcrRegions.LowerControls(new(8192, 8192)));
    }

    private static string Folder => Path.Combine(AppContext.BaseDirectory, "TestData", "Modules", "W101Menus");
    private static readonly RoutineBinding Binding = new("saved-window", "frame-1282x760", "offline.visit.one");
    private sealed record Case(byte[] Bytes, string Hash, string Scene, string[] Controls, PetDanceMenuText Text);
    private static Case ReadCase(string id)
    {
        using var document = JsonDocument.Parse(File.ReadAllBytes(Path.Combine(Folder, "recognition-cases.json")));
        Assert.False(document.RootElement.GetProperty("capture_times_available").GetBoolean());
        var item = document.RootElement.GetProperty("cases").EnumerateArray().Single(value => value.GetProperty("id").GetString() == id);
        Assert.Equal(JsonValueKind.Null, item.GetProperty("captured_ms").ValueKind);
        var bytes = File.ReadAllBytes(Path.Combine(Folder, item.GetProperty("image").GetString()!));
        var hash = item.GetProperty("source_image_sha256").GetString()!;
        Assert.Equal(hash, Convert.ToHexString(SHA256.HashData(bytes)).ToLowerInvariant());
        return new(bytes, hash, item.GetProperty("expected_scene").GetString()!,
            item.GetProperty("expected_control_ids").EnumerateArray().Select(value => value.GetString()!).ToArray(),
            item.GetProperty("text").Deserialize<PetDanceMenuText>(OperationModules.Json)!);
    }
    // The capture clock was not recorded in these fixtures. This is explicitly a
    // synthetic test clock; it is never claimed as original live timing evidence.
    private static ModuleVisualFrame Frame(Case sample) => new(sample.Hash, 100, sample.Text.ImageSize, Binding, "saved-ocr");

    [Theory]
    [InlineData(1280, 720, true, "MINI GAME SIGIL", true)]
    [InlineData(2560, 1440, false, "MINIGAME SIGIL", true)]
    [InlineData(2560, 1440, true, "MINI GAN SIGIL", true)]
    [InlineData(2560, 1440, true, "MINI GATE SIGIL", false)]
    [InlineData(1280, 720, false, "DANCE GAME SIGIL", false)]
    [InlineData(1280, 720, true, "", false)]
    public void FairgroundsCueRequiresLocalizedTitleAndPlayPromptWithoutProvidingAClick(
        int width, int height, bool idle, string title, bool expected)
    {
        var size = new Size(width, height);
        PetDanceMenuWord Word(string value, float x, float y, float w) =>
            new(value, new(x * width, y * height, w * width, .015f * height));
        var words = new List<PetDanceMenuWord>
        {
            Word("PRESS", .445f, .89f, .03f), Word("TO", .53f, .89f, .01f), Word("PLAY", .545f, .89f, .025f)
        };
        var x = .405f;
        foreach (var word in title.Split(' ', StringSplitOptions.RemoveEmptyEntries))
        {
            var wordWidth = word.Length * .004f;
            words.Add(Word(word, x, .85f, wordWidth));
            x += wordWidth + .003f;
        }
        if (idle)
            words.AddRange([Word("YOU", .46f, .055f, .022f), Word("ARE", .486f, .055f, .021f), Word("IDLE", .512f, .055f, .028f)]);
        var frame = new ModuleVisualFrame(new('a', 64), 100, size, Binding, "manual-annotation");
        var result = W101MenuRecognition.Classify(frame, new(size, words));
        Assert.Equal(idle ? "NativeIdle" : "OutsideCandidate", result.Scene);
        Assert.Equal(expected, result.VisualFacts.Contains(W101MenuRecognition.FairgroundsPromptFact));
        Assert.Empty(result.Controls);
        var titleOnly = W101MenuRecognition.Classify(frame, new(size, words.Skip(3).ToArray()));
        Assert.DoesNotContain(W101MenuRecognition.FairgroundsPromptFact, titleOnly.VisualFacts);
    }

    [Theory]
    [InlineData("MAELSTROM_FAIRGROUNDS_REPLAY_FRAME")]
    [InlineData("MAELSTROM_FAIRGROUNDS_CAPTURE_FRAME")]
    public async Task SavedFairgroundsSigilReplaysWhenFrameIsSupplied(string variable)
    {
        var path = Environment.GetEnvironmentVariable(variable);
        if (string.IsNullOrEmpty(path)) return;
        var bytes = await File.ReadAllBytesAsync(path);
        using var bitmap = new Bitmap(path);
        var frame = new ModuleVisualFrame(Convert.ToHexString(SHA256.HashData(bytes)), 100, bitmap.Size, Binding, "saved-ocr");
        var result = await W101MenuRecognition.ReadPngAsync(bytes, frame, CancellationToken.None);
        Assert.Empty(result.Controls);
        Assert.Equal("NativeIdle", result.Scene);
        if (!result.VisualFacts.Contains(W101MenuRecognition.FairgroundsPromptFact))
        {
            var read = await new PetDanceMenuOcr().ReadAsync(bitmap, CancellationToken.None);
            Assert.Fail(string.Join(" | ", read.Words.Where(word => word.Bounds.X > bitmap.Width * .35f &&
                word.Bounds.Right < bitmap.Width * .65f && word.Bounds.Y > bitmap.Height * .8f)
                .Select(word => $"{word.Text} {word.Bounds}")));
        }
        Assert.Contains(W101MenuRecognition.FairgroundsPromptFact, result.VisualFacts);
        var direct = await W101MenuRecognition.ReadCapturedBitmapAsync(bitmap, frame, CancellationToken.None);
        Assert.Equal(result.Scene, direct.Scene);
        Assert.Equal(result.VisualFacts, direct.VisualFacts);
        Assert.Equal(result.Controls, direct.Controls);
    }

    [Theory]
    [InlineData("MAELSTROM_CONJURATION_SIGIL_FRAME")]
    [InlineData("MAELSTROM_CONJURATION_BORDERLESS_SIGIL_FRAME")]
    public async Task ConjurationCollectionReplaysTinySigilPromptWhenFrameIsSupplied(string variable)
    {
        var path = Environment.GetEnvironmentVariable(variable);
        if (string.IsNullOrEmpty(path)) return;
        var bytes = await File.ReadAllBytesAsync(path);
        using var bitmap = new Bitmap(path);
        var frame = new ModuleVisualFrame(Convert.ToHexString(SHA256.HashData(bytes)), 100, bitmap.Size, Binding, "saved-ocr");
        var result = await W101MenuRecognition.ReadCapturedBitmapAsync(bitmap, frame, CancellationToken.None, collectConjuration: true);
        Assert.Equal("NativeIdle", result.Scene);
        if (!result.VisualFacts.Contains(W101MenuRecognition.FairgroundsPromptFact))
        {
            var strip = Rectangle.FromLTRB(bitmap.Width * 38 / 100, bitmap.Height * 82 / 100,
                bitmap.Width * 61 / 100, bitmap.Height * 95 / 100);
            var read = new PetDanceMenuOcr();
            var retry = await read.ReadRegionAsync(bitmap, strip, 2, CancellationToken.None);
            Assert.Fail(string.Join(" | ", retry.Select(word => $"{word.Text} {word.Bounds}")));
        }
        Assert.Contains(W101MenuRecognition.FairgroundsPromptFact, result.VisualFacts);
        Assert.Empty(result.Controls);
        var titleY = bitmap.Size switch
        {
            { Width: 1282, Height: 759 } => 646,
            { Width: 1280, Height: 720 } => 608,
            _ => -1
        };
        if (titleY < 0) return;

        using var obscuredTitle = new Bitmap(bitmap);
        using (var graphics = Graphics.FromImage(obscuredTitle))
            graphics.FillRectangle(Brushes.Wheat, 524, titleY, 28, 11);
        using var maskedEvidence = new MemoryStream();
        obscuredTitle.Save(maskedEvidence, System.Drawing.Imaging.ImageFormat.Bmp);
        var maskedFrame = frame with { ImageSha256 = Convert.ToHexString(SHA256.HashData(maskedEvidence.ToArray())) };
        var masked = await W101MenuRecognition.ReadCapturedBitmapAsync(
            obscuredTitle, maskedFrame, CancellationToken.None, collectConjuration: true);
        Assert.Equal("NativeIdle", masked.Scene);
        Assert.DoesNotContain(W101MenuRecognition.FairgroundsPromptFact, masked.VisualFacts);
    }

    [Fact]
    public async Task ConjurationCollectionReplaysUnobscuredSelectorWhenFrameIsSupplied()
    {
        var path = Environment.GetEnvironmentVariable("MAELSTROM_CONJURATION_SELECTOR_FRAME");
        if (string.IsNullOrEmpty(path)) return;
        var bytes = await File.ReadAllBytesAsync(path);
        using var bitmap = new Bitmap(path);
        var frame = new ModuleVisualFrame(Convert.ToHexString(SHA256.HashData(bytes)), 100, bitmap.Size, Binding, "saved-ocr");
        var result = await W101MenuRecognition.ReadCapturedBitmapAsync(bitmap, frame, CancellationToken.None, collectConjuration: true);
        if (!result.VisualFacts.Contains(W101FairgroundsSelector.VisibleFact))
        {
            var panel = Rectangle.FromLTRB(bitmap.Width * 35 / 100, bitmap.Height * 34 / 100,
                bitmap.Width * 65 / 100, bitmap.Height * 68 / 100);
            var read = new PetDanceMenuOcr();
            var retry = await read.ReadRegionAsync(bitmap, panel, 2, CancellationToken.None);
            Assert.Fail(string.Join(" | ", retry.Select(word => $"{word.Text} {word.Bounds}")));
        }
        Assert.Single(result.Controls, control => control.ControlId == W101FairgroundsVisit.ConjurationControl);
    }

    [Fact]
    public async Task NamedSelectorReplaysBorderlessCloseAndGameLabelsWhenFrameIsSupplied()
    {
        var path = Environment.GetEnvironmentVariable("MAELSTROM_BORDERLESS_SELECTOR_FRAME");
        if (string.IsNullOrWhiteSpace(path)) return;
        var bytes = await File.ReadAllBytesAsync(path);
        using var bitmap = new Bitmap(path);
        var frame = new ModuleVisualFrame(Convert.ToHexString(SHA256.HashData(bytes)), 100, bitmap.Size, Binding, "saved-ocr");
        using var cancel = new CancellationTokenSource(TimeSpan.FromSeconds(15));
        foreach (var game in new[] { W101FairgroundsGame.Conjuration, W101FairgroundsGame.SorceryStones })
        {
            var selector = await W101MenuRecognition.ReadNamedFairgroundsSelectorAsync(bitmap, frame, game, cancel.Token);
            Assert.NotNull(selector);
            Assert.Equal(W101FairgroundsSelector.Scene, selector.Scene);
            Assert.Contains(selector.Controls, control => control.ControlId == W101FairgroundsVisit.CloseControl);
            if (game == W101FairgroundsGame.Conjuration)
                Assert.Contains(selector.Controls, control => control.ControlId == game.Select.ControlId);
        }

        using var masked = new Bitmap(bitmap);
        using (var graphics = Graphics.FromImage(masked))
            graphics.FillRectangle(Brushes.Wheat, 535, 451, 174, 24);
        using var evidence = new MemoryStream();
        masked.Save(evidence, System.Drawing.Imaging.ImageFormat.Bmp);
        var maskedFrame = frame with { ImageSha256 = Convert.ToHexString(SHA256.HashData(evidence.ToArray())) };
        Assert.Null(await W101MenuRecognition.ReadNamedFairgroundsSelectorAsync(masked, maskedFrame,
            W101FairgroundsGame.Conjuration, cancel.Token));
    }

    [Fact]
    public async Task ConjurationCollectionReplaysLiveInstructionsWhenFrameIsSupplied()
    {
        var path = Environment.GetEnvironmentVariable("MAELSTROM_CONJURATION_LIVE_INSTRUCTIONS_FRAME");
        if (string.IsNullOrEmpty(path)) return;
        var bytes = await File.ReadAllBytesAsync(path);
        using var bitmap = new Bitmap(path);
        var frame = new ModuleVisualFrame(Convert.ToHexString(SHA256.HashData(bytes)), 100, bitmap.Size, Binding, "saved-ocr");
        var result = await W101MenuRecognition.ReadCapturedBitmapAsync(bitmap, frame, CancellationToken.None, collectConjuration: true);
        if (result.Scene != W101ConjurationInstructions.Scene || !result.Controls.Any(control => control.ControlId == W101FairgroundsVisit.ConjurationPlayControl))
        {
            var panel = Rectangle.FromLTRB(bitmap.Width * 35 / 100, bitmap.Height * 34 / 100,
                bitmap.Width * 65 / 100, bitmap.Height * 79 / 100);
            var retry = await new PetDanceMenuOcr().ReadRegionAsync(bitmap, panel, 2, CancellationToken.None);
            Assert.Fail($"{result.Scene}: {string.Join(" | ", retry.Where(word => word.Bounds.Y < bitmap.Height * .44 || word.Bounds.Y > bitmap.Height * .73)
                .Select(word => $"{word.Text} {word.Bounds}"))}");
        }
        Assert.Single(result.Controls, control => control.ControlId == W101FairgroundsVisit.ConjurationPlayControl);
        var refreshed = await W101MenuRecognition.RefreshConjurationPanelAsync(bitmap,
            frame with { CapturedMs = 110 }, W101ConjurationInstructions.Scene, CancellationToken.None);
        Assert.Equal(W101ConjurationInstructions.Scene, refreshed.Scene);
        Assert.Equal(110, refreshed.Frame.CapturedMs);
        Assert.Single(refreshed.Controls, control => control.ControlId == W101FairgroundsVisit.ConjurationPlayControl);
        var wrongPanel = await W101MenuRecognition.RefreshConjurationPanelAsync(bitmap, frame,
            W101ConjurationInstructions.BoardScene, CancellationToken.None);
        Assert.Equal("Unknown", wrongPanel.Scene);
        Assert.Empty(wrongPanel.Controls);
    }

    [Fact]
    public async Task ConjurationCollectionRecognizesRecordedBoardExitWhenFrameIsSupplied()
    {
        var path = Environment.GetEnvironmentVariable("MAELSTROM_CONJURATION_BOARD_FRAME");
        if (string.IsNullOrEmpty(path)) return;
        var bytes = await File.ReadAllBytesAsync(path);
        using var bitmap = new Bitmap(path);
        var frame = new ModuleVisualFrame(Convert.ToHexString(SHA256.HashData(bytes)), 100, bitmap.Size, Binding, "saved-ocr");
        var result = await W101MenuRecognition.ReadCapturedBitmapAsync(bitmap, frame, CancellationToken.None, collectConjuration: true);
        Assert.Equal(W101ConjurationInstructions.BoardScene, result.Scene);
        Assert.Single(result.Controls, control => control.ControlId == W101FairgroundsVisit.ConjurationCloseControl);
    }

    [Fact]
    public async Task ConjurationRewardsReplaysTheRecordedContinueControlWhenSupplied()
    {
        var path = Environment.GetEnvironmentVariable("MAELSTROM_CONJURATION_REWARDS_FRAME");
        if (string.IsNullOrEmpty(path)) return;
        var bytes = await File.ReadAllBytesAsync(path);
        using var bitmap = new Bitmap(path);
        var frame = new ModuleVisualFrame(Convert.ToHexString(SHA256.HashData(bytes)), 100, bitmap.Size, Binding, "saved-ocr");
        var detected = await W101MenuRecognition.ReadCapturedBitmapAsync(bitmap, frame, CancellationToken.None, collectConjuration: true);
        var refreshed = await W101MenuRecognition.RefreshConjurationPanelAsync(bitmap, frame,
            W101ConjurationInstructions.RewardsScene, CancellationToken.None);
        if (refreshed.Scene != W101ConjurationInstructions.RewardsScene)
        {
            var words = await W101ConjurationInstructions.ReadRewardsWordsAsync(new PetDanceMenuOcr(), bitmap, CancellationToken.None);
            Assert.Fail($"{refreshed.Scene}: {string.Join(" | ", words.Select(word => $"{word.Text} {word.Bounds}"))}");
        }
        Assert.Equal(W101ConjurationInstructions.RewardsScene, detected.Scene);
        Assert.Single(detected.Controls, item => item.ControlId == W101FairgroundsVisit.ConjurationRewardControl);
        Assert.Single(refreshed.Controls, item => item.ControlId == W101FairgroundsVisit.ConjurationRewardControl);
    }

    [Fact]
    public async Task ConjurationCollectionRecognizesRecordedScoreScreenWhenFrameIsSupplied()
    {
        var path = Environment.GetEnvironmentVariable("MAELSTROM_CONJURATION_SCORES_FRAME");
        if (string.IsNullOrEmpty(path)) return;
        var bytes = await File.ReadAllBytesAsync(path);
        using var bitmap = new Bitmap(path);
        var frame = new ModuleVisualFrame(Convert.ToHexString(SHA256.HashData(bytes)), 100, bitmap.Size, Binding, "saved-ocr");
        var result = await W101MenuRecognition.ReadCapturedBitmapAsync(bitmap, frame, CancellationToken.None, collectConjuration: true);
        Assert.Equal(W101ConjurationInstructions.ScoresScene, result.Scene);
        Assert.Equal(W101FairgroundsVisit.ConjurationCloseControl, Assert.Single(result.Controls).ControlId);
        var refreshed = await W101MenuRecognition.RefreshConjurationPanelAsync(bitmap,
            frame with { CapturedMs = 110 }, W101ConjurationInstructions.ScoresScene, CancellationToken.None);
        Assert.Equal(W101FairgroundsVisit.ConjurationCloseControl, Assert.Single(refreshed.Controls).ControlId);
    }

    [Fact]
    public void MissingMiddleTitleWordNeedsAnchoredGapAndCompletePlayRow()
    {
        var size = new Size(2544, 1372);
        PetDanceMenuWord Word(string text, int x, int y, int width, int height) => new(text, new(x, y, width, height));
        var words = new[] { Word("MINI", 1062, 1166, 41, 17), Word("SIGIL", 1167, 1166, 44, 17),
            Word("Press", 1137, 1221, 67, 22), Word("or", 1270, 1226, 26, 15),
            Word("to", 1361, 1222, 27, 20), Word("Play", 1401, 1219, 50, 29) };
        var frame = new ModuleVisualFrame(new('a', 64), 100, size, Binding, "manual-annotation");
        Assert.Contains(W101MenuRecognition.FairgroundsPromptFact, W101MenuRecognition.Classify(frame, new(size, words)).VisualFacts);
        Assert.DoesNotContain(W101MenuRecognition.FairgroundsPromptFact, W101MenuRecognition.Classify(frame,
            new(size, [.. words, Word("GATE", 1108, 1166, 50, 17)])).VisualFacts);
        Assert.DoesNotContain(W101MenuRecognition.FairgroundsPromptFact, W101MenuRecognition.Classify(frame,
            new(size, words.Where(word => word.Text != "or").ToArray())).VisualFacts);
    }

    [Theory]
    [InlineData("reward")]
    [InlineData("snack")]
    [InlineData("loading")]
    [InlineData("outside")]
    [InlineData("graphics-menu")]
    [InlineData("native-idle")]
    public void SavedActualOcrProducesBoundMenuScenesAndExactControls(string id)
    {
        var sample = ReadCase(id); var result = W101MenuRecognition.Classify(Frame(sample), sample.Text);
        ModuleRecognition.Validate(result);
        Assert.Equal(sample.Scene, result.Scene);
        Assert.Equal(sample.Controls, result.Controls.Select(control => control.ControlId).ToArray());
        Assert.Equal(sample.Hash, result.Frame.ImageSha256);
        Assert.Equal("saved-ocr", result.Frame.TextOrigin);
        Assert.All(result.Controls, control => Assert.True(ModuleRecognition.ValidBounds(control.Bounds, sample.Text.ImageSize)));
        if (id is "outside" or "loading") Assert.Empty(result.VisualFacts);
        else Assert.Equal(["wizard101.ui"], result.VisualFacts);
    }

    [Fact]
    public void DanceInstructionsUseObservedCancelWithoutInventingSelectedArenaOrPlayPermission()
    {
        var text = Instructions();
        var frame = new ModuleVisualFrame(new('a', 64), 100, text.ImageSize, Binding, "manual-annotation");
        var result = W101MenuRecognition.Classify(frame, text);
        Assert.Equal("SigilMenu.dance", result.Scene);
        Assert.Equal("sigil.dance.cancel", Assert.Single(result.Controls).ControlId);
        Assert.Equal(new RectangleF(463, 574, 45, 12), result.Controls[0].Bounds);
        Assert.Equal("manual-annotation", result.Frame.TextOrigin);
        var ambiguous = W101MenuRecognition.Classify(frame, text with { Words = [.. text.Words, new("CANCEL", new(600, 574, 45, 12))] });
        Assert.Equal("SigilMenu.dance", ambiguous.Scene);
        Assert.Empty(ambiguous.Controls);
        var unrelated = W101MenuRecognition.Classify(frame, text with { Words = text.Words.Where(word => word.Text != "DANCE").ToArray() });
        Assert.Equal("Unknown", unrelated.Scene);
        Assert.Empty(unrelated.Controls);
    }

    [Fact]
    public void NativeIdleKeepsPriorityOverUnderlyingDanceMenu()
    {
        var sample = ReadCase("native-idle");
        var text = sample.Text with { Words = [.. sample.Text.Words, .. Instructions().Words] };
        var result = W101MenuRecognition.Classify(Frame(sample), text);
        Assert.Equal("NativeIdle", result.Scene);
        Assert.Empty(result.Controls);
    }

    [Fact]
    public async Task EncodedImageSnapshotCannotBeReplacedDuringReadingAndReaderOriginIsTruthful()
    {
        var sample = ReadCase("graphics-menu");
        var result = await W101MenuRecognition.ReadPngAsync(sample.Bytes, Frame(sample), CancellationToken.None, (image, token) =>
        {
            Assert.Equal(sample.Text.ImageSize, image.Size);
            Array.Fill(sample.Bytes, (byte)0);
            return Task.FromResult(sample.Text);
        });
        Assert.Equal("MenuObserved", result.Scene);
        Assert.Equal(sample.Hash, result.Frame.ImageSha256);
        Assert.Equal("injected-test-ocr", result.Frame.TextOrigin);
    }

    [Fact]
    public async Task HashGeometryAndMalformedPngRejectionsHappenBeforeOcr()
    {
        var sample = ReadCase("graphics-menu"); var calls = 0;
        Task<PetDanceMenuText> Reader(Bitmap image, CancellationToken token) { calls++; return Task.FromResult(sample.Text); }
        await Assert.ThrowsAsync<InvalidDataException>(() => W101MenuRecognition.ReadPngAsync(sample.Bytes,
            Frame(sample) with { ImageSha256 = new('0', 64) }, CancellationToken.None, Reader));
        await Assert.ThrowsAsync<InvalidDataException>(() => W101MenuRecognition.ReadPngAsync(sample.Bytes,
            Frame(sample) with { Geometry = new(1280, 720) }, CancellationToken.None, Reader));
        var malformed = new byte[33];
        var badFrame = Frame(sample) with { ImageSha256 = Convert.ToHexString(SHA256.HashData(malformed)) };
        await Assert.ThrowsAsync<InvalidDataException>(() => W101MenuRecognition.ReadPngAsync(malformed, badFrame, CancellationToken.None, Reader));
        Assert.Equal(0, calls);
    }

    [Fact]
    public async Task CancelledReadDoesNotDisposePixelsStillBorrowedByTheReader()
    {
        var sample = ReadCase("graphics-menu"); using var cancellation = new CancellationTokenSource();
        var pending = new TaskCompletionSource<PetDanceMenuText>(); Bitmap? borrowed = null;
        var task = W101MenuRecognition.ReadPngAsync(sample.Bytes, Frame(sample), cancellation.Token, (image, token) =>
        {
            borrowed = image; cancellation.Cancel(); return pending.Task;
        });
        await Assert.ThrowsAnyAsync<OperationCanceledException>(() => task);
        Assert.NotNull(borrowed);
        Assert.Equal(sample.Text.ImageSize, borrowed.Size);
        pending.SetResult(sample.Text);
        for (var attempt = 0; attempt < 50; attempt++)
        {
            try { _ = borrowed.GetPixel(0, 0); }
            catch (ArgumentException) { return; }
            await Task.Delay(10);
        }
        Assert.Throws<ArgumentException>(() => borrowed.GetPixel(0, 0));
    }

    [Fact]
    public async Task StalledOcrReturnsCaptureOnlyEvidenceWithoutGrantingAControl()
    {
        var sample = ReadCase("graphics-menu");
        var stalled = new TaskCompletionSource<PetDanceMenuText>(TaskCreationOptions.RunContinuationsAsynchronously);
        var read = W101MenuRecognition.ReadPngAsync(sample.Bytes, Frame(sample), CancellationToken.None,
            (_, _) => stalled.Task, readTimeoutMs: 200);
        try
        {
            var result = await read.WaitAsync(TimeSpan.FromSeconds(3));
            Assert.Equal(("Unknown", "ocr-timeout"), (result.Scene, result.Reason));
            Assert.Equal("capture-only-ocr-degraded", result.Frame.TextOrigin);
            Assert.Equal(sample.Hash, result.Frame.ImageSha256);
            Assert.Empty(result.Controls);
            Assert.Empty(result.VisualFacts);
        }
        finally { stalled.TrySetResult(sample.Text); }
    }

    [Theory]
    [InlineData(false)]
    [InlineData(true)]
    public async Task DirectBitmapOcrSeparatesItsDeadlineFromCallerCancellation(bool cancelCaller)
    {
        var sample = ReadCase("graphics-menu");
        using var source = new MemoryStream(sample.Bytes);
        using var bitmap = new Bitmap(source);
        using var caller = new CancellationTokenSource();
        var frame = Frame(sample);
        var task = W101MenuRecognition.ReadCapturedBitmapAsync(bitmap, frame, caller.Token, async (borrowed, token) =>
        {
            if (cancelCaller) caller.Cancel();
            try { await Task.Delay(Timeout.Infinite, token); }
            finally { Assert.Equal(frame.Geometry, borrowed.Size); }
            return sample.Text;
        }, cancelCaller ? 5000 : 40);
        if (cancelCaller)
        {
            await Assert.ThrowsAnyAsync<OperationCanceledException>(() => task);
            return;
        }
        var degraded = await task.WaitAsync(TimeSpan.FromSeconds(3));
        Assert.Equal(frame with { TextOrigin = "selected-window-capture" }, degraded.Frame);
        Assert.Equal(("Unknown", "ocr-timeout"), (degraded.Scene, degraded.Reason));
        Assert.Empty(degraded.Controls);
        Assert.Empty(degraded.VisualFacts);
        ModuleRecognition.Validate(degraded);
    }

    [Fact]
    public async Task PreCancelledReadNeverCallsTheReaderAndMismatchedTextCannotBecomeEvidence()
    {
        var sample = ReadCase("graphics-menu"); using var cancellation = new CancellationTokenSource(); cancellation.Cancel();
        var calls = 0;
        await Assert.ThrowsAnyAsync<OperationCanceledException>(() => W101MenuRecognition.ReadPngAsync(sample.Bytes,
            Frame(sample), cancellation.Token, (image, token) => { calls++; return Task.FromResult(sample.Text); }));
        Assert.Equal(0, calls);
        await Assert.ThrowsAsync<InvalidDataException>(() => W101MenuRecognition.ReadPngAsync(sample.Bytes, Frame(sample),
            CancellationToken.None, (image, token) => Task.FromResult(sample.Text with { ImageSize = new(800, 600) })));
    }

    private static PetDanceMenuText Instructions() => new(new(1282, 760),
    [
        new("DANCE", new(591, 211, 50, 15)), new("GAME", new(646, 212, 45, 14)),
        new("OBJECTIVE", new(437, 343, 66, 11)), new("SELECT", new(604, 473, 36, 12)),
        new("LEVEL", new(643, 473, 32, 11)), new("PLAY!", new(778, 574, 42, 12)),
        new("CANCEL", new(463, 574, 45, 12))
    ]);
}
