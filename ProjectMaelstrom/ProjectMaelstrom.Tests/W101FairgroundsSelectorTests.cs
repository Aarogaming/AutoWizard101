using System.Drawing.Imaging;
using System.Security.Cryptography;
using ProjectMaelstrom.Utilities;

namespace ProjectMaelstrom.Tests;

[Collection("Windows OCR")]
public sealed class W101FairgroundsSelectorTests
{
    private static readonly RoutineBinding Binding = new("window", "geometry", "fairgrounds");

    [Theory]
    [InlineData("after-open.bmp")]
    [InlineData("selector-confirmation.bmp")]
    public async Task FocusedConjurationSelectorRetainsItsControlOnBothRecordedFrames(string name)
    {
        var folder = Environment.GetEnvironmentVariable("MAELSTROM_CONJURATION_SELECTOR_PAIR");
        if (string.IsNullOrEmpty(folder)) return;
        var path = Path.Combine(folder, name);
        using var image = new Bitmap(path);
        var frame = new ModuleVisualFrame(GameExperiments.Digest(path), 100, image.Size, Binding, "saved-ocr");
        var recognized = Assert.IsType<ModuleVisualRecognition>(await W101MenuRecognition.ReadNamedFairgroundsSelectorAsync(
            image, frame, W101FairgroundsGame.Conjuration, CancellationToken.None));
        Assert.Equal(W101FairgroundsSelector.Scene, recognized.Scene);
        Assert.Single(recognized.Controls, control => control.ControlId == W101FairgroundsVisit.ConjurationControl);
        Assert.Single(recognized.Controls, control => control.ControlId == W101FairgroundsVisit.CloseControl);
    }

    [Fact]
    public async Task SmallBastionSelectorVerifiesBothControlsAndRequiresItsFooter()
    {
        var path = Environment.GetEnvironmentVariable("MAELSTROM_SMALL_FAIRGROUNDS_SELECTOR_FRAME");
        if (string.IsNullOrEmpty(path)) return;
        using var image = new Bitmap(path);
        Assert.Equal(new Size(1282, 759), image.Size);
        var frame = new ModuleVisualFrame(GameExperiments.Digest(path), 100, image.Size, Binding, "saved-ocr");
        var scene = await W101MenuRecognition.ReadNamedFairgroundsSelectorAsync(
            image, frame, W101FairgroundsGame.Conjuration, CancellationToken.None);
        if (scene is null)
        {
            var reader = new PetDanceMenuOcr();
            var review = new List<string>();
            foreach (var crop in new[] { new Rectangle(535, 489, 174, 24), new Rectangle(458, 353, 366, 23), new Rectangle(458, 447, 366, 24) })
                foreach (var contrast in new[] { PetDanceTextContrast.Color, PetDanceTextContrast.BlackInk,
                    PetDanceTextContrast.YellowText, PetDanceTextContrast.DarkText })
                {
                    var words = await reader.ReadRegionAsync(image, crop, 4, CancellationToken.None, contrast, 8);
                    review.Add($"{crop.Y} {contrast}: {string.Join(" ", words.Select(word => word.Text))}");
                }
            Assert.Fail(string.Join(Environment.NewLine, review));
        }
        Assert.Equal(W101FairgroundsSelector.Scene, scene.Scene);
        Assert.True(Assert.Single(scene.Controls, control => control.ControlId == W101FairgroundsVisit.ConjurationControl)
            .Bounds.Contains(780, 364));
        Assert.True(Assert.Single(scene.Controls, control => control.ControlId == W101FairgroundsVisit.CloseControl)
            .Bounds.Contains(820, 499));

        using var obscured = new Bitmap(image);
        using (var graphics = Graphics.FromImage(obscured))
            graphics.FillRectangle(Brushes.Wheat, 532, 486, 183, 26);
        using var evidence = new MemoryStream();
        obscured.Save(evidence, ImageFormat.Bmp);
        var obscuredFrame = frame with { ImageSha256 = Convert.ToHexString(SHA256.HashData(evidence.ToArray())) };
        Assert.Null(await W101MenuRecognition.ReadNamedFairgroundsSelectorAsync(
            obscured, obscuredFrame, W101FairgroundsGame.Conjuration, CancellationToken.None));
    }

    [Theory]
    [InlineData(1280, 720, false)]
    [InlineData(2560, 1440, true)]
    public void VisibleSelectorIdentifiesTheModalAndPreservesExplicitIdle(int width, int height, bool idle)
    {
        var text = SelectorText(new(width, height), idle);
        var result = Classify(text);
        ModuleRecognition.Validate(result);
        Assert.Equal(idle ? "NativeIdle" : W101FairgroundsSelector.Scene, result.Scene);
        Assert.Contains(W101FairgroundsSelector.VisibleFact, result.VisualFacts);
        Assert.Contains("wizard101.fairgrounds.game.conjuration.visible", result.VisualFacts);
        Assert.DoesNotContain("wizard101.fairgrounds.game.dueling-diego.visible", result.VisualFacts);
        Assert.DoesNotContain(W101MenuRecognition.FairgroundsPromptFact, result.VisualFacts);
        Assert.Empty(result.Controls);
    }

    [Theory]
    [InlineData(false)]
    [InlineData(true)]
    public void MissingOrAmbiguousGameDoesNotInheritSelectorConfidence(bool duplicate)
    {
        var source = SelectorText(new(1280, 720), false);
        var words = source.Words.Where(word => duplicate || word.Text != "CONJURATION").ToList();
        words.AddRange([new("DOODLE", new(580, 320, 50, 13)), new("DOUG", new(635, 320, 35, 13))]);
        if (duplicate) words.Add(new("CONJURATION", new(500, 350, 89, 13)));
        var result = Classify(source with { Words = words.ToArray() });
        Assert.Equal(W101FairgroundsSelector.Scene, result.Scene);
        Assert.Contains("wizard101.fairgrounds.game.doodle-doug.visible", result.VisualFacts);
        Assert.DoesNotContain("wizard101.fairgrounds.game.conjuration.visible", result.VisualFacts);
        Assert.Empty(result.Controls);
    }

    [Fact]
    public void IncompleteOrMisplacedTextDoesNotEstablishASelector()
    {
        var source = SelectorText(new(1280, 720), false);
        PetDanceMenuText KeepThrough(int count) => source with { Words = source.Words.Take(count).ToArray() };
        Assert.DoesNotContain(W101FairgroundsSelector.VisibleFact, Classify(KeepThrough(5)).VisualFacts);
        Assert.DoesNotContain(W101FairgroundsSelector.VisibleFact, Classify(KeepThrough(8)).VisualFacts);
        Assert.DoesNotContain(W101FairgroundsSelector.VisibleFact, Classify(source with { Words = source.Words.Skip(5).ToArray() }).VisualFacts);
        var wrongRow = source.Words.ToArray();
        for (var index = 8; index < wrongRow.Length; index++)
            wrongRow[index] = wrongRow[index] with { Bounds = wrongRow[index].Bounds with { Y = 318 } };
        Assert.DoesNotContain(W101FairgroundsSelector.VisibleFact, Classify(source with { Words = wrongRow }).VisualFacts);
        var invalid = source.Words.Append(new PetDanceMenuWord("invalid", new(-1, 3, 7, 8))).ToArray();
        Assert.DoesNotContain(W101FairgroundsSelector.VisibleFact, Classify(source with { Words = invalid }).VisualFacts);
    }

    [Fact]
    public void StaleOrForeignSelectorEvidenceIsNotUsableByAModule()
    {
        var result = Classify(SelectorText(new(1280, 720), false));
        ModuleObservation Observe(RoutineBinding binding, double time) =>
            ModuleRecognition.AsObservation(result, binding, result.Frame.Geometry, time, true, true, true);
        Assert.Contains(W101FairgroundsSelector.VisibleFact, Observe(Binding, 120).VerifiedFacts!);
        Assert.Empty(Observe(Binding with { TargetId = "other-window" }, 120).VerifiedFacts!);
        Assert.Empty(Observe(Binding, 401).VerifiedFacts!);
    }

    [Fact]
    public async Task ReadsAllEightNamedSlotsFromTheRetainedBastionSelector()
    {
        var path = Environment.GetEnvironmentVariable("MAELSTROM_POTION_MOTION_SELECTOR_REPLAY");
        if (string.IsNullOrEmpty(path)) return;
        using var image = new Bitmap(path);
        var bounds = Rectangle.FromLTRB(image.Width * 35 / 100, image.Height * 34 / 100,
            image.Width * 65 / 100, image.Height * 69 / 100);
        var captured = await new PetDanceMenuOcr().ReadRegionAsync(image, bounds, 2, CancellationToken.None);
        _ = PetDancePostGameClassifier.Classify(new(image.Size, captured), out var words);
        var selector = W101FairgroundsSelector.Recognize(image.Size, words);
        Assert.True(selector is not null, string.Join(" | ", words.Select(word => word.Text)));
        Assert.Equal(
            ["choo-choo-zoo", "conjuration", "doodle-doug", "dueling-diego", "hot-shots", "potion-motion", "skull-riders", "sorcery-stones"],
            selector.Slots.Keys.Order(StringComparer.Ordinal));
        Assert.Contains("potion-motion", selector.VisibleGames);
        var label = Assert.IsType<RectangleF>(selector.PotionMotionLabel);
        Assert.InRange(label.Left, image.Width * .49f, image.Width * .56f);
        Assert.Equal(label, selector.LabelAtExpectedTile("potion-motion"));
        var recognizedStones = selector.LabelAtExpectedTile("sorcery-stones");
        Assert.True(recognizedStones.HasValue, string.Join(" | ", words.Select(word => $"{word.Text} {word.Bounds}")));
        var stones = recognizedStones.Value;
        Assert.InRange(stones.Left, image.Width * .43f, image.Width * .48f);
        Assert.True(stones.Bottom < label.Top);
        Assert.NotNull(selector.LabelAtExpectedTile("dueling-diego"));
        var relocated = words.Select(word => word.Text is "POTION" or "MOTION"
            ? word with { Bounds = word.Bounds with { X = word.Bounds.X + image.Width * .07f } } : word).ToArray();
        Assert.Null(W101FairgroundsSelector.Recognize(image.Size, relocated)?.PotionMotionLabel);
    }

    [Theory]
    [InlineData("choo-choo-zoo", .56f, .63f)]
    [InlineData("sorcery-stones", .42f, .50f)]
    public async Task NamedSelectionNeedsItsSlotAndASeparateCloseGlyph(string gameId, float minimumTop, float maximumTop)
    {
        var path = Environment.GetEnvironmentVariable("MAELSTROM_POTION_MOTION_SELECTOR_REPLAY");
        if (string.IsNullOrEmpty(path)) return;
        using var image = new Bitmap(path);
        var frame = new ModuleVisualFrame(GameExperiments.Digest(path), 100, image.Size, Binding, "saved-ocr");
        var game = gameId == "sorcery-stones" ? W101FairgroundsGame.SorceryStones : W101FairgroundsGame.ChooChooZoo;
        var seen = Assert.IsType<ModuleVisualRecognition>(
            await W101MenuRecognition.ReadNamedFairgroundsSelectorAsync(image, frame, game, CancellationToken.None));
        Assert.Equal(W101FairgroundsSelector.Scene, seen.Scene);
        Assert.Contains(W101FairgroundsSelector.GameVisibleFact(game.Id), seen.VisualFacts);
        var selected = Assert.Single(seen.Controls, control => control.ControlId == game.Select.ControlId);
        var close = Assert.Single(seen.Controls, control => control.ControlId == W101FairgroundsVisit.CloseControl);
        Assert.Equal(2, seen.Controls.Length);
        Assert.InRange(selected.Bounds.Left, image.Width * .43f, image.Width * .48f);
        Assert.InRange(selected.Bounds.Top, image.Height * minimumTop, image.Height * maximumTop);

        using var occluded = new Bitmap(image);
        using (var graphics = Graphics.FromImage(occluded))
            graphics.FillRectangle(Brushes.Black, RectangleF.Inflate(close.Bounds, 3, 3));
        using var png = new MemoryStream();
        occluded.Save(png, ImageFormat.Png);
        frame = frame with { ImageSha256 = Convert.ToHexString(SHA256.HashData(png.ToArray())) };
        var withNoExit = Assert.IsType<ModuleVisualRecognition>(
            await W101MenuRecognition.ReadNamedFairgroundsSelectorAsync(occluded, frame, game, CancellationToken.None));
        Assert.Contains(W101FairgroundsSelector.GameVisibleFact(game.Id), withNoExit.VisualFacts);
        Assert.Empty(withNoExit.Controls);
    }

    [Fact]
    public void WithholdsChooChooZooWhenItsLabelIsInAnAdjacentSlot()
    {
        var source = SelectorText(new(1280, 720), false);
        PetDanceMenuWord[] named =
        [
            new("CHOOCHOO", new(563, 414, 49, 13)), new("ZOO", new(616, 414, 22, 13))
        ];
        Assert.NotNull(W101FairgroundsSelector.Recognize(source.ImageSize, [.. source.Words, .. named])
            ?.LabelAtExpectedTile("choo-choo-zoo"));
        var moved = named.Select(word => word with { Bounds = word.Bounds with { X = word.Bounds.X + 94 } });
        var selector = Assert.IsType<W101FairgroundsSelectionEvidence>(W101FairgroundsSelector.Recognize(source.ImageSize, [.. source.Words, .. moved]));
        Assert.Contains("choo-choo-zoo", selector.VisibleGames);
        Assert.Null(selector.LabelAtExpectedTile("choo-choo-zoo"));
    }

    [Theory]
    [InlineData(1, "STONES", true)]
    [InlineData(2, "STONES", true)]
    [InlineData(2, "STOÆS", false)]
    public void ExpectedTileRejectsSorceryTextInAnAdjacentColumn(int scale, string secondWord, bool visibleWhenDisplaced)
    {
        var source = SelectorText(new(1280 * scale, 720 * scale), false);
        var sorcery = new PetDanceMenuWord("SORCERY", new(553 * scale, 320 * scale, 44 * scale, 13 * scale));
        var stones = new PetDanceMenuWord(secondWord, new(602 * scale, 320 * scale, 39 * scale, 13 * scale));
        var selector = W101FairgroundsSelector.Recognize(source.ImageSize, [.. source.Words, sorcery, stones]);
        Assert.NotNull(selector);
        Assert.NotNull(selector.LabelAtExpectedTile("sorcery-stones"));

        PetDanceMenuWord MoveRight(PetDanceMenuWord word) =>
            word with { Bounds = word.Bounds with { X = word.Bounds.X + 85 * scale } };
        selector = W101FairgroundsSelector.Recognize(source.ImageSize, [.. source.Words, MoveRight(sorcery), MoveRight(stones)]);
        Assert.NotNull(selector);
        Assert.Equal(visibleWhenDisplaced, selector.VisibleGames.Contains("sorcery-stones"));
        Assert.Null(selector.LabelAtExpectedTile("sorcery-stones"));
    }

    [Fact]
    public async Task LocalWindowsOcrRecognizesIndependentSyntheticWordsThroughThePngEntryPoint()
    {
        using var bmp = new Bitmap(1280, 720);
        using (var g = Graphics.FromImage(bmp))
        using (var labels = new Font("Arial", 15, FontStyle.Regular, GraphicsUnit.Pixel))
        using (var footer = new Font("Arial", 16, FontStyle.Bold, GraphicsUnit.Pixel))
        {
            g.Clear(Color.White);
            g.DrawString("SELECT A GAME TO PLAY", footer, Brushes.Black, 539, 453);
            g.DrawString("SKULL RIDERS", labels, Brushes.Black, 452, 318);
            g.DrawString("CONJURATION", labels, Brushes.Black, 708, 318);
            g.DrawString("POTION MOTION", labels, Brushes.Black, 589, 412);
        }
        using var png = new MemoryStream();
        bmp.Save(png, ImageFormat.Png);
        var bytes = png.ToArray();
        var frame = new ModuleVisualFrame(Convert.ToHexString(SHA256.HashData(bytes)), 100, bmp.Size, Binding, "saved-ocr");
        var result = await W101MenuRecognition.ReadPngAsync(bytes, frame, CancellationToken.None);
        Assert.Equal(W101FairgroundsSelector.Scene, result.Scene);
        Assert.Equal("local-windows-ocr", result.Frame.TextOrigin);
        Assert.Contains("wizard101.fairgrounds.game.conjuration.visible", result.VisualFacts);
        Assert.Empty(result.Controls);
    }

    private static ModuleVisualRecognition Classify(PetDanceMenuText text) =>
        W101MenuRecognition.Classify(new(new('c', 64), 100, text.ImageSize, Binding, "manual-annotation"), text);

    private static PetDanceMenuText SelectorText(Size size, bool idle)
    {
        PetDanceMenuWord Word(string word, int x, int y, int width, int height = 13) => new(word,
            new(x * size.Width / 1280f, y * size.Height / 720f, width * size.Width / 1280f, height * size.Height / 720f));
        var words = new List<PetDanceMenuWord>
        {
            Word("SELECT", 550, 456, 45), Word("A", 600, 456, 8), Word("GAME", 614, 456, 34),
            Word("TO", 652, 456, 17), Word("PLAY", 674, 456, 26),
            Word("SKULL", 473, 320, 32), Word("RIDERS", 510, 320, 36), Word("CONJURATION", 735, 320, 89),
            Word("POTION", 647, 414, 38), Word("MOTION", 691, 414, 43)
        };
        if (idle)
        {
            words.AddRange([Word("YOU", 595, 34, 28), Word("ARE", 630, 34, 25), Word("IDLE", 661, 34, 28)]);
            words.AddRange([Word("MINI", 525, 612, 24), Word("GAME", 554, 612, 33), Word("SIGIL", 591, 612, 28),
                Word("PRESS", 564, 641, 35), Word("TO", 665, 641, 16), Word("PLAY", 686, 641, 28)]);
        }
        return new(size, words);
    }
}
