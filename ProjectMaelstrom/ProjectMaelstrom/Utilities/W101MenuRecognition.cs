using System.Security.Cryptography;

namespace ProjectMaelstrom.Utilities;

/// <summary>Wizard101 vocabulary over the existing menu OCR and classifiers. This
/// adapter identifies visible menus and exact control text; it does not navigate,
/// infer world/home/clear-area facts, bind outcomes or send input.</summary>
internal static class W101MenuRecognition
{
    internal const int MaximumPngBytes = 8 * 1024 * 1024;
    internal const int ReadTimeoutMs = 5000;
    internal const string FairgroundsPromptFact = "wizard101.fairgrounds.prompt-visible";
    internal const string BlankClientFrameReason = "blank-white-client-frame";
    private static readonly SemaphoreSlim ReaderGate = new(1, 1);
    private static PetDanceMenuOcr? _reader;
    // Normalized glyphs from the 2560 × 1440 Tiny UI Options recovery receipt.
    private const string TinyIdleGlyph = "gAAAAPngAH778Hh++/h4fvu8eH77jnhw8454cPOOeHzzjnh88454fPOOeHjzjnhw8554cPP8f37z+H9/I/B+Pg==";
    private const string TinyOkGlyph = "B8AAGD/wfj8/+H5+fHx//Hh8f/D4fH/g+Hx/wPh8f4D4fH+A+Hx/wPh8f+D4fH/gePh9+H/wfHw/8Hw+D4BAAA==";

    // Initialize the small local OCR engine before acquiring time-sensitive pixels.
    // No screen capture, recognition job, network or model is started here.
    internal static async Task PrepareAsync(CancellationToken token)
    {
        await ReaderGate.WaitAsync(token).ConfigureAwait(false);
        try
        {
            token.ThrowIfCancellationRequested();
            await (_reader ??= new PetDanceMenuOcr()).PrepareAsync(token).ConfigureAwait(false);
        }
        finally { ReaderGate.Release(); }
    }

    public static ModuleVisualRecognition Classify(ModuleVisualFrame frame, PetDanceMenuText text) => Classify(frame, text, null);

    private static ModuleVisualRecognition Classify(ModuleVisualFrame frame, PetDanceMenuText text, Bitmap? image,
        bool collectConjuration = false, W101FairgroundsGame? namedSelectorGame = null)
    {
        ModuleRecognition.ValidateFrame(frame);
        ArgumentNullException.ThrowIfNull(text);
        if (text.ImageSize != frame.Geometry) throw new InvalidDataException("Text geometry differs from its bound image.");
        ModuleVisualRecognition Result(string scene, string reason, string? controlId = null, RectangleF? bounds = null,
            bool strong = true) => new(frame, scene, controlId is not null && bounds is { } rectangle
                ? [new(controlId, rectangle)] : [], strong ? ["wizard101.ui"] : [], reason);
        var postgame = PetDancePostGameClassifier.Classify(text, out var normalizedWords);
        if (W101DisconnectDialog.IsVisible(frame.Geometry, normalizedWords))
            return new(frame, W101DisconnectDialog.Scene, [], [W101DisconnectDialog.VisibleFact], "observed-inactivity-disconnect-dialog");
        ModuleVisualRecognition WithFairgroundsPrompt(ModuleVisualRecognition result) => postgame.FairgroundsPrompt
            ? result with { VisualFacts = [.. result.VisualFacts, FairgroundsPromptFact] } : result;
        switch (postgame.Scene)
        {
            case PetDanceScene.MenuObserved: return Result("MenuObserved", postgame.Reason, "game-menu.idle", postgame.ActionBounds);
            case PetDanceScene.GameResult: return Result("GameResult", postgame.Reason, "pet-dance.next", postgame.ActionBounds);
            case PetDanceScene.SnackOffer: return Result("SnackOffer", postgame.Reason, "pet-dance.finish-without-snack", postgame.ActionBounds);
        }
        if (W101FairgroundsSelector.Recognize(frame.Geometry, normalizedWords) is { } evidence)
        {
            var idle = postgame.Scene == PetDanceScene.NativeIdle;
            var close = image is null ? null : W101FairgroundsClose.Find(image, evidence.Footer, shadedArtwork: namedSelectorGame is not null);
            var selector = Result(idle ? "NativeIdle" : W101FairgroundsSelector.Scene, "fairgrounds-selector-footer-and-game-labels",
                W101FairgroundsVisit.CloseControl, close);
            var controls = selector.Controls;
            if (collectConjuration && image is not null && evidence.ConjurationLabel is { } tile)
                controls = [.. controls, new(W101FairgroundsVisit.ConjurationControl, tile)];
            if (namedSelectorGame is { } game && close is not null && evidence.LabelAtExpectedTile(game.Id) is { } namedTile)
                controls = [.. controls, new(game.Select.ControlId, namedTile)];
            return selector with
            {
                Controls = controls,
                VisualFacts = [.. selector.VisualFacts, W101FairgroundsSelector.VisibleFact,
                    .. evidence.VisibleGames.Select(W101FairgroundsSelector.GameVisibleFact)]
            };
        }
        if (postgame.Scene == PetDanceScene.NativeIdle && !collectConjuration)
            return WithFairgroundsPrompt(Result("NativeIdle", postgame.Reason));
        if (W101CharacterSelectionVision.IsVisible(frame.Geometry, normalizedWords))
            return new(frame, W101CharacterSelectionVision.Scene, [], [W101CharacterSelectionVision.VisibleFact],
                "character-selection-footer");
        if (collectConjuration && image is not null &&
            W101ConjurationInstructions.FindRewardsContinue(image, normalizedWords) is { } continueButton)
            return Result(W101ConjurationInstructions.RewardsScene, "conjuration-rewards-title-and-continue",
                W101FairgroundsVisit.ConjurationRewardControl, continueButton);
        if (W101ConjurationInstructions.ReadLabels(frame.Geometry, normalizedWords) is { } labels)
        {
            var facts = new List<string> { W101ConjurationInstructions.VisibleFact };
            var controls = new List<ModuleVisualControl>();
            var playVisible = image is not null && W101ConjurationInstructions.HasPlayAppearance(image, labels.Play);
            if (playVisible)
            {
                facts.Add(W101ConjurationInstructions.PlayAppearanceFact);
                if (collectConjuration) controls.Add(new(W101FairgroundsVisit.ConjurationPlayControl, labels.Play));
            }
            if (labels.PageFact is { } pageFact) facts.Add(pageFact);
            if (image is not null && labels.PageFact == W101ConjurationInstructions.FirstPageFact &&
                W101ConjurationInstructions.HasNextArrowAppearance(image, labels.Title))
                facts.Add(W101ConjurationInstructions.NextArrowAppearanceFact);
            if (image is not null && W101ConjurationInstructions.FindClose(image, labels.Title, labels.Play) is { } close)
            {
                facts.Add(W101ConjurationInstructions.CloseAppearanceFact);
                if (collectConjuration) controls.Add(new(W101FairgroundsVisit.ConjurationCloseControl, close));
            }
            return new(frame, W101ConjurationInstructions.Scene, controls.ToArray(), facts.ToArray(), "conjuration-title-and-instruction-footer");
        }
        if (collectConjuration && image is not null &&
            W101ConjurationInstructions.FindBoardClose(image, normalizedWords) is { } boardClose)
            return Result(W101ConjurationInstructions.BoardScene, "conjuration-title-score-level-and-close",
                W101FairgroundsVisit.ConjurationCloseControl, boardClose);
        if (collectConjuration && image is not null &&
            W101ConjurationInstructions.FindScoresClose(image, normalizedWords) is { } scoresClose)
            return Result(W101ConjurationInstructions.ScoresScene, "conjuration-title-high-scores-and-close",
                W101FairgroundsVisit.ConjurationCloseControl, scoresClose);
        if (postgame.Scene == PetDanceScene.NativeIdle)
            return WithFairgroundsPrompt(Result("NativeIdle", postgame.Reason));
        var entry = PetDanceEntryVision.Classify(text, frame.ImageSha256, frame.CapturedMs);
        if (entry.Scene is PetDanceScene.InstructionsUnselected or PetDanceScene.InstructionsReady)
        {
            var cancel = UniqueCancel(text);
            return Result("SigilMenu.dance", cancel is null ? "dance-menu-cancel-control-unverified" : "dance-menu-and-cancel-text",
                cancel is null ? null : "sigil.dance.cancel", cancel);
        }
        if (postgame.Scene == PetDanceScene.OutsideAfterGame)
            return WithFairgroundsPrompt(Result("OutsideCandidate", "outside-prompt-needs-receipt-bound-transition", strong: false));
        return Result("Unknown", "no-supported-menu-recognition", strong: false);
    }

    internal static async Task<ModuleVisualRecognition> RefreshConjurationPanelAsync(Bitmap image, ModuleVisualFrame frame,
        string expectedScene, CancellationToken token)
    {
        ModuleRecognition.ValidateFrame(frame);
        if (image.Size != frame.Geometry) throw new InvalidDataException("Capture geometry changed while refreshing Conjuration.");
        if (!IsConjurationPanel(expectedScene))
            throw new ArgumentException("The focused read requires a recognized Conjuration panel.", nameof(expectedScene));
        using var deadline = CancellationTokenSource.CreateLinkedTokenSource(token);
        deadline.CancelAfter(ReadTimeoutMs);
        var top = expectedScene == W101ConjurationInstructions.BoardScene ? 22 : 34;
        var region = expectedScene == W101ConjurationInstructions.RewardsScene
            ? W101ConjurationInstructions.RewardsRegion(image.Size)
            : Rectangle.FromLTRB(image.Width * 35 / 100, image.Height * top / 100,
                image.Width * 65 / 100, image.Height * 79 / 100);
        await ReaderGate.WaitAsync(deadline.Token).ConfigureAwait(false);
        try
        {
            var reader = _reader ??= new PetDanceMenuOcr();
            var words = expectedScene == W101ConjurationInstructions.RewardsScene
                ? await W101ConjurationInstructions.ReadRewardsWordsAsync(reader, image, deadline.Token).ConfigureAwait(false)
                : await reader.ReadRegionAsync(image, region, 2, deadline.Token).ConfigureAwait(false);
            var result = Classify(frame with { TextOrigin = "local-windows-ocr" }, new(image.Size, words), image, collectConjuration: true);
            return result.Scene == expectedScene || result.Scene == W101DisconnectDialog.Scene ? result :
                new(result.Frame, "Unknown", [], [], "conjuration-panel-changed");
        }
        finally { ReaderGate.Release(); }
    }

    internal static bool IsConjurationPanel(string scene) =>
        scene is W101ConjurationInstructions.Scene or W101ConjurationInstructions.BoardScene or
            W101ConjurationInstructions.ScoresScene or W101ConjurationInstructions.RewardsScene;

    internal static async Task<ModuleVisualRecognition?> ReadFairgroundsIdleAsync(Bitmap image, ModuleVisualFrame frame,
        CancellationToken token)
    {
        ModuleRecognition.ValidateFrame(frame);
        if (image.Size != frame.Geometry) throw new InvalidDataException("Idle sigil image geometry changed.");
        var band = IdleBannerRegion(image.Size);
        var strip = FairgroundsPromptRegion(image.Size);
        if (!ModuleRecognition.ValidBounds(band, image.Size) || !ModuleRecognition.ValidBounds(strip, image.Size)) return null;
        await ReaderGate.WaitAsync(token).ConfigureAwait(false);
        try
        {
            var reader = _reader ??= new PetDanceMenuOcr();
            var banner = await reader.ReadRegionAsync(image, band, 2, token, PetDanceTextContrast.YellowText).ConfigureAwait(false);
            var prompt = await reader.ReadRegionAsync(image, strip, 2, token).ConfigureAwait(false);
            frame = frame with { TextOrigin = "local-windows-ocr" };
            var seen = Classify(frame, new(image.Size, [.. banner, .. prompt]));
            if (seen.Scene == "NativeIdle" && !seen.VisualFacts.Contains(FairgroundsPromptFact))
            {
                var rescuedPrompt = await RetryFairgroundsTitleAsync(image, reader, prompt, token).ConfigureAwait(false);
                seen = Classify(frame, new(image.Size, [.. banner, .. rescuedPrompt]));
            }
            return seen.Scene == "NativeIdle" && seen.VisualFacts.Contains(FairgroundsPromptFact) ? seen : null;
        }
        finally { ReaderGate.Release(); }
    }

    internal static async Task<ModuleVisualRecognition> ConfirmIdleBannerAsync(Bitmap image, ModuleVisualRecognition outside,
        CancellationToken token)
    {
        ModuleRecognition.Validate(outside);
        if (image.Size != outside.Frame.Geometry) throw new InvalidDataException("Idle banner image geometry changed.");
        if (outside.Scene != "OutsideCandidate" || !outside.VisualFacts.Contains(FairgroundsPromptFact)) return outside;
        var band = IdleBannerRegion(image.Size);
        if (!ModuleRecognition.ValidBounds(band, image.Size)) return outside;
        await ReaderGate.WaitAsync(token).ConfigureAwait(false);
        try
        {
            var reader = _reader ??= new PetDanceMenuOcr();
            var read = await reader.ReadRegionAsync(image, band, 2, token, PetDanceTextContrast.YellowText).ConfigureAwait(false);
            var idle = PetDancePostGameClassifier.Classify(new(image.Size, read), out _);
            return idle.Scene == PetDanceScene.NativeIdle
                ? outside with { Scene = "NativeIdle", Reason = idle.Reason }
                : outside;
        }
        finally { ReaderGate.Release(); }
    }

    internal static async Task<ModuleVisualRecognition> ReadNativeIdleBannerAsync(Bitmap image, ModuleVisualFrame frame,
        CancellationToken token)
    {
        ModuleRecognition.ValidateFrame(frame);
        if (image.Size != frame.Geometry) throw new InvalidDataException("Idle banner image geometry changed.");
        var band = IdleBannerRegion(image.Size);
        if (!ModuleRecognition.ValidBounds(band, image.Size)) return new(frame, "Unknown", [], [], "idle-banner-area-unavailable");
        await ReaderGate.WaitAsync(token).ConfigureAwait(false);
        try
        {
            var reader = _reader ??= new PetDanceMenuOcr();
            var words = await reader.ReadRegionAsync(image, band, 2, token, PetDanceTextContrast.YellowText).ConfigureAwait(false);
            return Classify(frame with { TextOrigin = "local-windows-ocr" }, new(image.Size, words));
        }
        finally { ReaderGate.Release(); }
    }

    internal static async Task<ModuleVisualRecognition> ReadOptionsIdleAsync(Bitmap image, ModuleVisualFrame frame,
        CancellationToken token)
    {
        ModuleRecognition.ValidateFrame(frame);
        if (image.Size != frame.Geometry) throw new InvalidDataException("Options image geometry changed.");
        var bordered1440p = image.Size == new Size(2544, 1372);
        var header = bordered1440p ? new Rectangle(1186, 317, 143, 31) : Rectangle.FromLTRB(image.Width * 40 / 100, image.Height * 18 / 100,
            image.Width * 60 / 100, image.Height * 25 / 100);
        // These narrower crops exclude the bright button rails from the calibrated
        // 1440p layout. OCR still needs the actual title and three ordered words.
        Rectangle Slot(int left, int right) => Rectangle.FromLTRB(image.Width * left / 1000,
            image.Height * 704 / 1000, image.Width * right / 1000, image.Height * 734 / 1000);
        using var deadline = CancellationTokenSource.CreateLinkedTokenSource(token);
        deadline.CancelAfter(ReadTimeoutMs);
        await ReaderGate.WaitAsync(token).ConfigureAwait(false);
        try
        {
            var reader = _reader ??= new PetDanceMenuOcr();
            if (!bordered1440p)
            {
                var fullText = await reader.ReadAsync(image, deadline.Token).ConfigureAwait(false);
                var menu = Classify(frame with { TextOrigin = "local-windows-ocr" }, fullText);
                if (menu.Scene == "MenuObserved") return menu;
            }
            var title = await reader.ReadRegionAsync(image, header, 2, deadline.Token,
                PetDanceTextContrast.Color, bordered1440p ? 8 : 0).ConfigureAwait(false);
            var idleSlot = bordered1440p ? new Rectangle(1138, 981, 65, 33) : Slot(438, 477);
            var okSlot = bordered1440p ? new Rectangle(1504, 981, 51, 33) : Slot(591, 629);
            var contrast = bordered1440p ? PetDanceTextContrast.Color : PetDanceTextContrast.YellowText;
            var scale = bordered1440p ? 2 : 3;
            var idle = await reader.ReadRegionAsync(image, idleSlot, scale, deadline.Token, contrast, 8).ConfigureAwait(false);
            var helpSlot = bordered1440p ? new Rectangle(1311, 981, 75, 33) : Slot(511, 551);
            var help = await reader.ReadRegionAsync(image, helpSlot, scale, deadline.Token, contrast, 8).ConfigureAwait(false);
            var ok = await reader.ReadRegionAsync(image, okSlot, scale, deadline.Token, contrast, 8).ConfigureAwait(false);
            if (!idle.Any(word => word.Text.Equals("IDLE", StringComparison.OrdinalIgnoreCase)) &&
                PetDanceMenuOcrContrast.FindButtonGlyph(image, idleSlot, TinyIdleGlyph, 32, 55d / 24) is { } idleGlyph)
                idle = [new("IDLE", idleGlyph, "calibrated-options-glyph")];
            if (!ok.Any(word => word.Text.Equals("OK", StringComparison.OrdinalIgnoreCase)) &&
                PetDanceMenuOcrContrast.FindButtonGlyph(image, okSlot, TinyOkGlyph, 32, 41d / 25) is { } okGlyph)
                ok = [new("OK", okGlyph, "calibrated-options-glyph")];
            var text = new PetDanceMenuText(image.Size, [.. title, .. idle, .. help, .. ok]);
            var found = Classify(frame with { TextOrigin = "local-windows-ocr" }, text);
            if (found.Scene == "MenuObserved") return found;
            Rectangle SearchArea(int left, int top, int right, int bottom)
            {
                var area = Rectangle.FromLTRB(image.Width * left / 100, image.Height * top / 100,
                    image.Width * right / 100, image.Height * bottom / 100);
                area.Inflate(area.Width / 8, area.Height / 8);
                return Rectangle.Intersect(area, new(Point.Empty, image.Size));
            }
            var heading = SearchArea(41, 19, 59, 28);
            var controlRow = SearchArea(37, 67, 63, 78);
            var broadTitle = await reader.ReadRegionAsync(image, heading, 2, deadline.Token, whitePadding: 8).ConfigureAwait(false);
            foreach (var rowScale in new[] { 2, 1, 3 })
            {
                var broadControls = await reader.ReadRegionAsync(image, controlRow, rowScale, deadline.Token, whitePadding: 8).ConfigureAwait(false);
                var broad = Classify(found.Frame, new(image.Size, [.. broadTitle, .. broadControls]));
                if (broad.Scene == "MenuObserved") return broad;
            }
            return new(found.Frame, "Unknown", [], [], "options-idle-controls-unverified");
        }
        catch (OperationCanceledException) when (deadline.IsCancellationRequested && !token.IsCancellationRequested)
        {
            return new(frame, "Unknown", [], [], "options-idle-ocr-timeout");
        }
        finally { ReaderGate.Release(); }
    }

    // Borderless Wizard101 draws the Idle text against the top of the raster.
    private static Rectangle IdleBannerRegion(Size size) => Rectangle.FromLTRB(size.Width * 40 / 100,
        0, size.Width * 60 / 100, size.Height * 11 / 100);

    private static Rectangle FairgroundsPromptRegion(Size size) => Rectangle.FromLTRB(size.Width * 38 / 100,
        size.Height * 82 / 100, size.Width * 61 / 100, size.Height * 95 / 100);

    private static async Task<IReadOnlyList<PetDanceMenuWord>> RetryFairgroundsTitleAsync(Bitmap image,
        PetDanceMenuOcr reader, IReadOnlyList<PetDanceMenuWord> words, CancellationToken token)
    {
        // The title sits on the short upper lip of the prompt. At small window sizes
        // the surrounding artwork can hide the first two words from strip OCR.
        var title = Rectangle.FromLTRB(image.Width * 39 / 100, image.Height * 84 / 100,
            image.Width * 51 / 100, image.Height * 88 / 100);
        var titleWords = await reader.ReadRegionAsync(image, title, 4, token, PetDanceTextContrast.BlackInk, 10).ConfigureAwait(false);
        if (titleWords.Any(word => word.Text.Equals("SIGIL", StringComparison.OrdinalIgnoreCase)) &&
            FindSmallFairgroundsTitlePrefix(image) is { } prefix)
            titleWords = [.. titleWords.Where(word => !prefix.IntersectsWith(Rectangle.Round(word.Bounds))), new("MINI", prefix)];
        return [.. titleWords, .. words.Where(word => !title.IntersectsWith(Rectangle.Round(word.Bounds)))];
    }

    private static Rectangle? FindSmallFairgroundsTitlePrefix(Bitmap image)
    {
        // Both retained Bastion layouts render MINI as the same eight dark pixel rows.
        // This supplies only that word. The classifier still requires the suffix
        // and the separate, aligned Press / To Play row.
        var firstRow = image.Size switch
        {
            { Width: 1282, Height: 759 } => 646,
            { Width: 1280, Height: 720 } => 608,
            _ => -1
        };
        if (firstRow < 0) return null;
        string[] glyph =
        [
            "...#...#...##.#...#####",
            "..##..##..###.##.######",
            "..##..##...##.#########",
            "..#######..##.#########",
            ".########..############",
            ".########..############",
            ".##.##.###.#####.##..##",
            "###.#..###.#####..#..##"
        ];
        const int width = 23;
        for (var top = firstRow; top <= firstRow + 2; top++)
            for (var left = 526; left <= 528; left++)
            {
                var mismatches = 0;
                for (var y = 0; y < glyph.Length; y++)
                    for (var x = 0; x < width; x++)
                    {
                        var pixel = image.GetPixel(left + x, top + y);
                        var ink = pixel.R < 110 && pixel.G < 110 && pixel.B < 110;
                        if (ink != (glyph[y][x] == '#')) mismatches++;
                    }
                if (mismatches <= 12) return new(left, top, width, glyph.Length);
            }
        return null;
    }

    /// <summary>Reads one expected game tile from an already captured selector.
    /// Input ownership and a fresh confirmation pair are the caller's responsibility.</summary>
    internal static async Task<ModuleVisualRecognition?> ReadNamedFairgroundsSelectorAsync(Bitmap image, ModuleVisualFrame frame,
        W101FairgroundsGame game, CancellationToken token)
    {
        ModuleRecognition.ValidateFrame(frame);
        if (image.Size != frame.Geometry) throw new InvalidDataException("Selector capture geometry changed.");
        var region = Rectangle.FromLTRB(image.Width * 35 / 100, image.Height * 34 / 100,
            image.Width * 65 / 100, image.Height * 69 / 100);
        if (!ModuleRecognition.ValidBounds(region, image.Size)) return null;
        using var deadline = CancellationTokenSource.CreateLinkedTokenSource(token);
        deadline.CancelAfter(ReadTimeoutMs);
        await ReaderGate.WaitAsync(deadline.Token).ConfigureAwait(false);
        try
        {
            var reader = _reader ??= new PetDanceMenuOcr();
            var words = await reader.ReadRegionAsync(image, region, 2, deadline.Token).ConfigureAwait(false);
            frame = frame with { TextOrigin = "local-windows-ocr" };
            var seen = Classify(frame, new(image.Size, words), image, namedSelectorGame: game);
            var selectorOffset = image.Size switch
            {
                { Width: 1282, Height: 759 } => 0,
                { Width: 1280, Height: 720 } => 38,
                _ => -1
            };
            if (selectorOffset >= 0 && seen.Scene == "Unknown")
            {
                // The small Bastion selector's yellow tile text and dark footer
                // need different contrast settings. The retained borderless
                // selector shifts the same rows up by the title-bar height.
                Rectangle Row(int left, int top, int right, int bottom) =>
                    Rectangle.FromLTRB(left, top - selectorOffset, right, bottom - selectorOffset);
                var footer = await reader.ReadRegionAsync(image, Row(535, 489, 709, 513),
                    4, deadline.Token, PetDanceTextContrast.BlackInk, 8).ConfigureAwait(false);
                var upper = await reader.ReadRegionAsync(image, Row(458, 353, 824, 376),
                    4, deadline.Token, PetDanceTextContrast.YellowText, 8).ConfigureAwait(false);
                var lower = await reader.ReadRegionAsync(image, Row(458, 447, 824, 471),
                    4, deadline.Token, PetDanceTextContrast.YellowText, 8).ConfigureAwait(false);
                // Retain each word's observed bounds. The selector still requires
                // the footer, labels across both rows, and the requested tile's slot.
                seen = Classify(frame, new(image.Size,
                [
                    .. footer.Select(word => word.Text == "S&ECT" ? word with { Text = "SELECT" } : word),
                    .. upper.Select(word => word.Text == "CONOR-RATION" ? word with { Text = "CONJURATION" } : word),
                    .. lower.Select(word => word.Text == "POT'ON" ? word with { Text = "POTION" } : word)
                ]), image, namedSelectorGame: game);
            }
            return seen.Scene == W101DisconnectDialog.Scene || seen.VisualFacts.Contains(W101FairgroundsSelector.VisibleFact)
                ? seen : null;
        }
        finally { ReaderGate.Release(); }
    }

    internal static async Task<ModuleVisualRecognition?> ReadSorceryStonesInstructionsAsync(Bitmap image, ModuleVisualFrame frame,
        CancellationToken token, bool includePlayControl = false) =>
        await ReadFairgroundsInstructionsAsync(image, frame, W101FairgroundsGame.SorceryStones, token, includePlayControl).ConfigureAwait(false);

    internal static async Task<ModuleVisualRecognition?> ReadFairgroundsInstructionsAsync(Bitmap image, ModuleVisualFrame frame,
        W101FairgroundsGame game, CancellationToken token, bool includePlayControl = false)
    {
        ModuleRecognition.ValidateFrame(frame);
        if (image.Size != frame.Geometry) throw new InvalidDataException("Fairgrounds instructions capture geometry changed.");
        var (title, footer) = FairgroundsInstructionsRegions(image.Size);
        using var deadline = CancellationTokenSource.CreateLinkedTokenSource(token);
        deadline.CancelAfter(ReadTimeoutMs);
        await ReaderGate.WaitAsync(deadline.Token).ConfigureAwait(false);
        try
        {
            var reader = _reader ??= new PetDanceMenuOcr();
            var heading = await reader.ReadRegionAsync(image, title, 2, deadline.Token, PetDanceTextContrast.DarkText).ConfigureAwait(false);
            var buttons = await reader.ReadRegionAsync(image, footer, 2, deadline.Token, PetDanceTextContrast.YellowText).ConfigureAwait(false);
            _ = PetDancePostGameClassifier.Classify(new(image.Size, [.. heading, .. buttons]), out var words);
            return RecognizeFairgroundsInstructions(image, frame with { TextOrigin = "local-windows-ocr" }, game, words, includePlayControl);
        }
        finally { ReaderGate.Release(); }
    }

    internal static (Rectangle Title, Rectangle Footer) FairgroundsInstructionsRegions(Size image) =>
        (Rectangle.FromLTRB(image.Width * 39 / 100, image.Height * 36 / 100, image.Width * 62 / 100, image.Height * 45 / 100),
            Rectangle.FromLTRB(image.Width * 45 / 100, image.Height * 73 / 100, image.Width * 65 / 100, image.Height * 79 / 100));

    internal static ModuleVisualRecognition? RecognizeFairgroundsInstructions(Bitmap image, ModuleVisualFrame frame,
        W101FairgroundsGame game, PetDanceMenuWord[] words, bool includePlayControl = false)
    {
        if (image.Size != frame.Geometry || !ModuleRecognition.ValidGeometry(image.Size)) return null;
        var width = image.Width;
        var (title, footer) = FairgroundsInstructionsRegions(image.Size);
        var pageBand = Rectangle.FromLTRB(width * 55 / 100, footer.Top, footer.Right, footer.Bottom);
        var label = PetDancePostGameClassifier.UniquePhrase(words, game.Name.Replace("-", "").ToUpperInvariant().Split(' '), title);
        if (game == W101FairgroundsGame.ChooChooZoo && label is null)
            label = PetDancePostGameClassifier.UniquePhrase(words, ["CHOO", "CHOO", "ZOO"], title);
        // Multi-page instructions show "PAGE n of m" beside the close X. Single-page instructions (Skull Riders) have no
        // page label, so the PLAY button on the same footer row anchors the close search instead.
        var pageLabel = PetDancePostGameClassifier.UniquePhrase(words, ["PAGE"], pageBand);
        var anchor = pageLabel ?? PetDancePostGameClassifier.UniquePhrase(words, ["PLAY"], footer);
        if (label is null || anchor is not { } page) return null;

        var y = page.Top + page.Height / 2;
        var region = Rectangle.Round(RectangleF.FromLTRB(width * .65f, y - width * .026f,
            width * .72f, y + width * .026f));
        var close = W101FairgroundsClose.FindInRegion(image, region, y, width * .12f, shadedArtwork: true);
        var playBand = Rectangle.FromLTRB(footer.Left, footer.Top, pageBand.Left, footer.Bottom);
        var playLabel = game == W101FairgroundsGame.SorceryStones || game == W101FairgroundsGame.SkullRiders
            ? PetDancePostGameClassifier.UniquePhrase(words, ["PLAY"], playBand) : null;
        var playVisible = playLabel is { } play &&
            Math.Abs(play.Top + play.Height / 2 - y) <= Math.Max(play.Height, page.Height) &&
            W101ConjurationInstructions.HasPlayAppearance(image, play);
        ModuleVisualControl[] controls = close is { } bounds ? [new(game.Close.ControlId, bounds)] : [];
        if (includePlayControl && playVisible && close is not null && playLabel is { } verifiedPlay)
            controls = [.. controls, new(game.Play.ControlId, verifiedPlay)];
        return new(frame, game.Instructions, controls,
            playVisible ? [SorceryStonesVision.PlayAppearanceFact] : [], $"{game.Id}-title-and-instructions-page");
    }

    internal static async Task<ModuleVisualRecognition?> ReadPotionMotionAsync(Bitmap image, ModuleVisualFrame frame,
        bool selectorFirst, bool rewardsAllowed, CancellationToken token)
    {
        ModuleRecognition.ValidateFrame(frame);
        if (image.Size != frame.Geometry) throw new InvalidDataException("Potion Motion capture geometry changed.");
        await ReaderGate.WaitAsync(token).ConfigureAwait(false);
        try
        {
            var reader = _reader ??= new PetDanceMenuOcr();
            if (rewardsAllowed)
            {
                var header = Rectangle.FromLTRB(image.Width * 40 / 100, image.Height * 38 / 100,
                    image.Width * 60 / 100, image.Height * 51 / 100);
                var dark = await reader.ReadRegionAsync(image, header, 2, token, PetDanceTextContrast.DarkText).ConfigureAwait(false);
                _ = PetDancePostGameClassifier.Classify(new(image.Size, dark), out var scoreHeader);
                if (W101PotionMotionPanels.FindHighScoresClose(image, scoreHeader) is { } close)
                    return new(frame, W101PotionMotionPanels.Scores, [new(W101PotionMotionPanels.CloseControl, close)], [],
                        "potion-motion-title-high-scores-and-close");
            }
            var region = Rectangle.FromLTRB(image.Width * 35 / 100, image.Height * (selectorFirst || rewardsAllowed ? 34 : 16) / 100,
                image.Width * 65 / 100, image.Height * (selectorFirst ? 69 : 86) / 100);
            var read = await reader.ReadRegionAsync(image, region, selectorFirst ? 2 : 1, token).ConfigureAwait(false);
            _ = PetDancePostGameClassifier.Classify(new(image.Size, read), out var words);
            if (W101FairgroundsSelector.Recognize(image.Size, words) is { } selector)
            {
                var controls = new List<ModuleVisualControl>();
                if (W101FairgroundsClose.Find(image, selector.Footer) is { } close)
                    controls.Add(new(W101FairgroundsVisit.CloseControl, close));
                if (selector.PotionMotionLabel is { } label) controls.Add(new(W101PotionMotionPanels.SelectControl, label));
                return new(frame, W101FairgroundsSelector.Scene, controls.ToArray(), [W101FairgroundsSelector.VisibleFact],
                    "potion-motion-selector-footer-and-tile");
            }
            if (W101PotionMotionPanels.Recognize(image, frame, words) is { } panel) return panel;
            if (rewardsAllowed)
            {
                var rewards = await W101ConjurationInstructions.ReadRewardsWordsAsync(reader, image, token).ConfigureAwait(false);
                if (W101ConjurationInstructions.FindRewardsContinue(image, rewards) is { } button)
                    return new(frame, W101PotionMotionPanels.Rewards, [new(W101PotionMotionPanels.RewardControl, button)], [],
                        "owned-fairgrounds-rewards");
            }
            return null;
        }
        finally { ReaderGate.Release(); }
    }

    internal static async Task<ModuleVisualRecognition?> ReadDuelingDiegoAsync(Bitmap image, ModuleVisualFrame frame,
        bool expectRewards, CancellationToken token)
    {
        using var deadline = CancellationTokenSource.CreateLinkedTokenSource(token);
        deadline.CancelAfter(ReadTimeoutMs);
        await ReaderGate.WaitAsync(deadline.Token).ConfigureAwait(false);
        try
        {
            return await W101DuelingDiegoPanels.ReadAsync(image, frame, _reader ??= new PetDanceMenuOcr(),
                deadline.Token, expectRewards).ConfigureAwait(false);
        }
        finally { ReaderGate.Release(); }
    }

    internal static async Task<ModuleVisualRecognition?> ReadSorceryStonesBoardOrExitAsync(Bitmap image,
        ModuleVisualFrame frame, Bitmap reference, bool expectRewards, CancellationToken token)
    {
        var game = W101FairgroundsGame.SorceryStones;
        var hud = SorceryStonesVision.FindCenteredGameplayHud(image, frame, reference);
        await ReaderGate.WaitAsync(token).ConfigureAwait(false);
        try
        {
            var reader = _reader ??= new PetDanceMenuOcr();
            if (hud?.GridGuide is { } grid)
            {
                var banner = Rectangle.FromLTRB(image.Width * 43 / 100, image.Height * 35 / 100,
                    image.Width * 57 / 100, image.Height * 45 / 100);
                var bannerWords = await reader.ReadRegionAsync(image, banner, 2, token, PetDanceTextContrast.BlackInk).ConfigureAwait(false);
                _ = PetDancePostGameClassifier.Classify(new(image.Size, bannerWords), out var normalizedBanner);
                if (PetDancePostGameClassifier.UniquePhrase(normalizedBanner, ["PAUSE"], banner) is not null)
                    return hud.Panel with { Scene = SorceryStonesVision.PausedScene, VisualFacts = [SorceryStonesVision.PauseFact] };
                if (SorceryStonesVision.HasStones(image, grid))
                {
                    if (SorceryStonesVision.HasOpeningCountdown(image))
                        return hud.Panel with { Scene = "Unknown", Controls = [], Reason = "sorcery-opening-countdown" };
                    return hud.Panel;
                }
            }
            var header = Rectangle.FromLTRB(image.Width * 40 / 100, image.Height * 38 / 100,
                image.Width * 60 / 100, image.Height * 51 / 100);
            var dark = await reader.ReadRegionAsync(image, header, 2, token, PetDanceTextContrast.DarkText).ConfigureAwait(false);
            _ = PetDancePostGameClassifier.Classify(new(image.Size, dark), out var words);
            if (W101PotionMotionPanels.FindHighScoresClose(image, words, game) is { } scoresClose)
                return new(frame, game.Scores, [new(game.Close.ControlId, scoresClose)], [], "sorcery-title-high-scores-and-close");
            if (!expectRewards) return null;
            var rewards = await W101ConjurationInstructions.ReadRewardsWordsAsync(reader, image, token).ConfigureAwait(false);
            return W101ConjurationInstructions.FindRewardsContinue(image, rewards) is { } button
                ? new(frame, game.Rewards, [new(game.ContinueRewards.ControlId, button)], [], "owned-sorcery-rewards") : null;
        }
        finally { ReaderGate.Release(); }
    }

    public static Task<ModuleVisualRecognition> ReadPngAsync(byte[] encodedPng, ModuleVisualFrame frame, CancellationToken token) =>
        ReadPngCoreAsync(encodedPng, frame, token, ReadTextAsync, "local-windows-ocr");

    // The owned capture keeps the source bitmap alive and binds its retained
    // evidence digest before calling. Saved or external bytes use ReadPngAsync.
    internal static Task<ModuleVisualRecognition> ReadCapturedBitmapAsync(Bitmap image, ModuleVisualFrame frame, CancellationToken token,
        bool collectConjuration = false) => ReadCapturedBitmapAsync(image, frame, token, ReadTextAsync, ReadTimeoutMs, collectConjuration);

    internal static async Task<ModuleVisualRecognition> ReadCapturedBitmapAsync(Bitmap image, ModuleVisualFrame frame, CancellationToken token,
        Func<Bitmap, CancellationToken, Task<PetDanceMenuText>> readText, int readTimeoutMs, bool collectConjuration = false)
    {
        ModuleRecognition.ValidateFrame(frame);
        if (image.Size != frame.Geometry) throw new InvalidDataException("Captured geometry does not match its frame.");
        if (readTimeoutMs is < 1 or > ReadTimeoutMs) throw new ArgumentOutOfRangeException(nameof(readTimeoutMs));
        token.ThrowIfCancellationRequested();
        using var deadline = CancellationTokenSource.CreateLinkedTokenSource(token);
        deadline.CancelAfter(readTimeoutMs);
        try
        {
            // Cooperatively drain OCR before the caller can release the borrowed bitmap.
            return await ReadCapturedBitmapCoreAsync(image, frame, readText, collectConjuration, deadline.Token).ConfigureAwait(false);
        }
        catch (OperationCanceledException) when (deadline.IsCancellationRequested && !token.IsCancellationRequested)
        {
            return new(frame with { TextOrigin = "selected-window-capture" }, "Unknown", [], [], "ocr-timeout");
        }
    }

    private static async Task<ModuleVisualRecognition> ReadCapturedBitmapCoreAsync(Bitmap image, ModuleVisualFrame frame,
        Func<Bitmap, CancellationToken, Task<PetDanceMenuText>> readText, bool collectConjuration, CancellationToken token)
    {
        if (IsBlankWhiteViewport(image))
            return new(frame with { TextOrigin = "selected-window-capture" }, "Unknown", [], [], BlankClientFrameReason);
        var read = await readText(image, token).ConfigureAwait(false);
        token.ThrowIfCancellationRequested();
        frame = frame with { TextOrigin = "local-windows-ocr" };
        var result = Classify(frame, read, image, collectConjuration);
        if (!collectConjuration || result.Scene is not ("NativeIdle" or "OutsideCandidate" or "Unknown") ||
            result.VisualFacts.Contains(FairgroundsPromptFact)) return result;

        // The Tiny prompt can lose individual words in whole-window OCR.
        // Re-read its bounded strip as one unit, keeping the regular verification.
        var strip = FairgroundsPromptRegion(image.Size);
        await ReaderGate.WaitAsync(token).ConfigureAwait(false);
        try
        {
            if (result.Scene is "NativeIdle" or "OutsideCandidate")
            {
                var words = await _reader!.ReadRegionAsync(image, strip, 2, token).ConfigureAwait(false);
                var outsideWords = read.Words.Where(word => !strip.IntersectsWith(Rectangle.Round(word.Bounds))).ToArray();
                if (result.Scene == "OutsideCandidate")
                {
                    var bannerRegion = IdleBannerRegion(image.Size);
                    var banner = await _reader.ReadRegionAsync(image, bannerRegion, 2, token, PetDanceTextContrast.YellowText).ConfigureAwait(false);
                    outsideWords = [.. outsideWords.Where(word => !bannerRegion.IntersectsWith(Rectangle.Round(word.Bounds))), .. banner];
                }
                var prompt = Classify(frame, new(image.Size, [.. outsideWords, .. words]), image, collectConjuration);
                if (prompt.Scene is "NativeIdle" or "OutsideCandidate" && prompt.VisualFacts.Contains(FairgroundsPromptFact)) return prompt;
                if (prompt.Scene == "NativeIdle") result = prompt;
                var rescuedPrompt = await RetryFairgroundsTitleAsync(image, _reader!, words, token).ConfigureAwait(false);
                prompt = Classify(frame, new(image.Size, [.. outsideWords, .. rescuedPrompt]), image, collectConjuration);
                if (prompt.Scene is "NativeIdle" or "OutsideCandidate" && prompt.VisualFacts.Contains(FairgroundsPromptFact)) return prompt;
            }
            var panel = Rectangle.FromLTRB(image.Width * 35 / 100, image.Height * 34 / 100,
                image.Width * 65 / 100, image.Height * 68 / 100);
            if (result.Scene == "Unknown" && read.Words.Any(word => word.Text.Contains("CONTINUE", StringComparison.OrdinalIgnoreCase) ||
                word.Text.Contains("REWARDS", StringComparison.OrdinalIgnoreCase)))
            {
                var words = await W101ConjurationInstructions.ReadRewardsWordsAsync(_reader!, image, token).ConfigureAwait(false);
                var rewards = Classify(frame, new(image.Size, words), image, collectConjuration);
                if (rewards.Scene == W101ConjurationInstructions.RewardsScene) return rewards;
            }
            if (read.Words.Any(word => word.Text.Contains("CONCENTRATION", StringComparison.OrdinalIgnoreCase)))
            {
                var instructions = await RetryRegion(Rectangle.FromLTRB(panel.Left, image.Height * 22 / 100, panel.Right,
                    image.Height * 79 / 100)).ConfigureAwait(false);
                if (IsConjurationPanel(instructions.Scene)) return instructions;
            }
            var selector = await RetryRegion(panel).ConfigureAwait(false);
            if (selector.VisualFacts.Contains(W101FairgroundsSelector.VisibleFact)) return selector;
            var extended = await RetryRegion(Rectangle.FromLTRB(panel.Left, panel.Top, panel.Right,
                image.Height * 79 / 100)).ConfigureAwait(false);
            return IsConjurationPanel(extended.Scene) ? extended : result;

            async Task<ModuleVisualRecognition> RetryRegion(Rectangle region)
            {
                var retry = await _reader!.ReadRegionAsync(image, region, 2, token).ConfigureAwait(false);
                var revised = read with { Words = [.. retry, .. read.Words.Where(word =>
                    !region.IntersectsWith(Rectangle.Round(word.Bounds)))] };
                return Classify(frame, revised, image, collectConjuration);
            }
        }
        finally { ReaderGate.Release(); }
    }

    private static bool IsBlankWhiteViewport(Bitmap image)
    {
        // Sample the client interior; window chrome remains visible on an unrendered frame.
        // One dark or colored sample leaves the regular recognizer in charge.
        if (image.Width < 160 || image.Height < 120) return false;
        for (var row = 1; row < 10; row++)
            for (var column = 1; column < 10; column++)
            {
                var pixel = image.GetPixel(image.Width * column / 10, image.Height * row / 10);
                if (pixel.R < 248 || pixel.G < 248 || pixel.B < 248) return false;
            }
        return true;
    }

    internal static Task<ModuleVisualRecognition> ReadPngAsync(byte[] encodedPng, ModuleVisualFrame frame,
        CancellationToken token, Func<Bitmap, CancellationToken, Task<PetDanceMenuText>> readText,
        int readTimeoutMs = ReadTimeoutMs) =>
        ReadPngCoreAsync(encodedPng, frame, token, readText, "injected-test-ocr", readTimeoutMs);

    private static async Task<ModuleVisualRecognition> ReadPngCoreAsync(byte[] encodedPng, ModuleVisualFrame frame,
        CancellationToken token, Func<Bitmap, CancellationToken, Task<PetDanceMenuText>> readText, string origin,
        int readTimeoutMs = ReadTimeoutMs)
    {
        ArgumentNullException.ThrowIfNull(encodedPng);
        ArgumentNullException.ThrowIfNull(readText);
        ModuleRecognition.ValidateFrame(frame);
        token.ThrowIfCancellationRequested();
        if (encodedPng.Length is < 33 or > MaximumPngBytes) throw new InvalidDataException("Encoded frame exceeds PNG limits.");
        // Validate and decode the same private snapshot; callers cannot replace
        // the pixels while the asynchronous reader still borrows them.
        var snapshot = encodedPng.ToArray();
        var digest = Convert.ToHexString(SHA256.HashData(snapshot)).ToLowerInvariant();
        if (!digest.Equals(frame.ImageSha256, StringComparison.OrdinalIgnoreCase))
            throw new InvalidDataException("Encoded image does not match its frame hash.");
        if (readTimeoutMs is < 1 or > ReadTimeoutMs) throw new ArgumentOutOfRangeException(nameof(readTimeoutMs));
        using var deadline = CancellationTokenSource.CreateLinkedTokenSource(token);
        deadline.CancelAfter(readTimeoutMs);
        try
        {
            var read = await PetDanceEntryImageReview.ReadSnapshotAsync(snapshot, (image, cancellation) =>
            {
                if (image.Size != frame.Geometry) throw new InvalidDataException("Decoded geometry does not match its frame.");
                return readText(image, cancellation);
            }, deadline.Token).ConfigureAwait(false);
            using var image = read.Image;
            deadline.Token.ThrowIfCancellationRequested();
            return Classify(frame with { ImageSha256 = digest, TextOrigin = origin }, read.Text, image);
        }
        catch (OperationCanceledException) when (deadline.IsCancellationRequested && !token.IsCancellationRequested)
        {
            // Capture identity remains useful for review even when OCR cannot
            // establish a scene or a clickable control.
            return new(frame with { ImageSha256 = digest, TextOrigin = "capture-only-ocr-degraded" },
                "Unknown", [], [], "ocr-timeout");
        }
    }

    private static async Task<PetDanceMenuText> ReadTextAsync(Bitmap image, CancellationToken token)
    {
        // One local engine and one outstanding OCR job, including a reader that
        // is still unwinding after cancellation. This is not an input scheduler.
        await ReaderGate.WaitAsync(token).ConfigureAwait(false);
        try
        {
            token.ThrowIfCancellationRequested();
            var reader = _reader ??= new PetDanceMenuOcr();
            var read = await reader.ReadAsync(image, token).ConfigureAwait(false);
            if (!read.Words.Any(word => word.Text.Contains("CONJURATION", StringComparison.OrdinalIgnoreCase))) return read;
            PetDancePostGameClassifier.Classify(read, out var normalized);
            if (W101ConjurationInstructions.ReadLabels(image.Size, normalized) is not { PageFact: null } labels) return read;
            var crop = W101ConjurationInstructions.PageCrop(image.Size, labels.PageLabel);
            if (crop.Width <= 0 || crop.Height <= 0) return read;
            var page = await reader.ReadRegionAsync(image, crop, 3, token, PetDanceTextContrast.YellowText).ConfigureAwait(false);
            // Prefer the dedicated read when it overlaps the same footer word.
            return read with { Words = [.. page, .. read.Words] };
        }
        finally { ReaderGate.Release(); }
    }

    private static RectangleF? UniqueCancel(PetDanceMenuText text)
    {
        var region = new RectangleF(text.ImageSize.Width * .15f, text.ImageSize.Height * .5f,
            text.ImageSize.Width * .55f, text.ImageSize.Height * .45f);
        var controls = new List<RectangleF>();
        foreach (var word in text.Words)
        {
            var normalized = new string(word.Text.Where(char.IsLetterOrDigit).Select(char.ToUpperInvariant).ToArray());
            var bounds = word.Bounds;
            if (normalized != "CANCEL" || !region.Contains(bounds.Left + bounds.Width / 2, bounds.Top + bounds.Height / 2)) continue;
            if (controls.Any(existing =>
            {
                var overlap = RectangleF.Intersect(existing, bounds);
                return overlap.Width > 0 && overlap.Height > 0 && overlap.Width * overlap.Height >=
                    Math.Min(existing.Width * existing.Height, bounds.Width * bounds.Height) * .6f;
            })) continue;
            controls.Add(bounds);
        }
        return controls.Count == 1 ? controls[0] : null;
    }
}
