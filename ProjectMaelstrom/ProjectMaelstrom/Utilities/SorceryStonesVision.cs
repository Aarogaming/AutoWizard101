namespace ProjectMaelstrom.Utilities;

/// <summary>The annotated cell centers for one source frame and vertical rise phase.</summary>
internal sealed record SorceryStonesVisualGrid(Size FrameSize, PointF TopLeft, SizeF Pitch, int Rows, int Columns)
{
    internal PointF Center(int column, int row) => new(TopLeft.X + column * Pitch.Width, TopLeft.Y + row * Pitch.Height);

    internal bool Fits(Size size)
    {
        if (FrameSize != size || !ModuleRecognition.ValidGeometry(size) || Rows is < 2 or > 16 || Columns is < 2 or > 16 ||
            !float.IsFinite(TopLeft.X) || !float.IsFinite(TopLeft.Y) || !float.IsFinite(Pitch.Width) ||
            !float.IsFinite(Pitch.Height) || Pitch.Width < 10 || Pitch.Height < 10) return false;
        var last = Center(Columns - 1, Rows - 1);
        return TopLeft.X - Pitch.Width * .31f >= 0 && TopLeft.Y - Pitch.Height * .31f >= 0 &&
            last.X + Pitch.Width * .31f < size.Width - 1 && last.Y + Pitch.Height * .31f < size.Height - 1;
    }
}

internal sealed record SorceryStonesPhaseRead(SorceryStonesVisualGrid Grid, SorceryStone[][] Stones,
    int OrdinaryCells, int UncertainCells);

internal sealed record SorceryStonesHud(ModuleVisualRecognition Panel, Rectangle ScoreStrip, Rectangle LevelStrip,
    SorceryStonesVisualGrid? GridGuide, SorceryStonesVisualGrid? EarlierPhaseGuide = null, Rectangle? BlocksStrip = null);
internal sealed record SorceryStonesLevelGlyph(float AspectRatio, bool[] Ink);

/// <summary>Conservative appearance matching for manually annotated Sorcery Stones replay.</summary>
internal sealed class SorceryStonesVision
{
    internal const string PlayAppearanceFact = "wizard101.sorcery-stones.play-appearance-visible";
    internal const string PausedScene = "SorceryStonesPaused";
    internal const string PauseFact = "wizard101.sorcery-stones.pause-banner";
    internal const string ArchivedHudDigest = "0fe740847ccb09ae9b2658318c93e2e781db31cec5473f1afb296a562090e91b";
    internal const string BastionHudDigest = "8801ac7be607bc24747f40bf99858078a030d5ee455db555e549f212f519a5f6";
    private static readonly PetDanceMenuWord[] ArchivedHudWords =
    [
        new("SORCERY", new(158, 1, 83, 19), "archive"), new("STONES", new(245, 1, 76, 19), "archive"),
        new("SCORE", new(58, 247, 41, 12), "archive"), new("INFO", new(385, 247, 24, 12), "archive"),
        new("LEVEL", new(57, 315, 51, 15), "archive")
    ];
    private static readonly PetDanceMenuWord[] BastionHudWords =
    [
        new("SORCERY", new(1103, 319, 174, 42), "retained-bastion"), new("STONES", new(1279, 319, 160, 42), "retained-bastion"),
        new("SCORE", new(885, 846, 91, 31), "retained-bastion"), new("INFO", new(1581, 846, 65, 31), "retained-bastion"),
        new("LEVEL", new(886, 988, 105, 40), "retained-bastion")
    ];
    private const int SampleSize = 25;
    private const double MaxMeanChannelError = 34;
    private const double MinimumSeparation = 12;
    private const int LevelGlyphColumns = 12, LevelGlyphRows = 16;
    private static readonly Rectangle BastionScoreStrip = Rectangle.FromLTRB(795, 911, 1057, 956);
    private readonly (int Color, Color[] Samples)[] _references;
    private readonly (SorceryStoneKind Kind, int Color, Color[] Samples)[] _specials;

    private SorceryStonesVision((int Color, Color[] Samples)[] references,
        (SorceryStoneKind Kind, int Color, Color[] Samples)[]? specials = null)
    {
        _references = references;
        _specials = specials ?? [];
    }

    private const int ObstacleColor = -1;

    /// <summary>Special stones and obstacles this reader can recognise (none until <see cref="WithSpecialStones"/>).</summary>
    internal int SpecialReferenceCount => _specials.Length;

    /// <summary>Adds special-stone references from installed art. Each art plain stone is matched to this reader's
    /// calibrated colour by its samples (it must pass the reader's own error and separation limits and be
    /// one-to-one); that mapping gives each bomb its colour. Bombs of colours not calibrated here stay unknown.</summary>
    internal SorceryStonesVision WithSpecialStones(SorceryStonesArt art)
    {
        const int channels = SampleSize * 3;
        var mapping = new Dictionary<string, int>(StringComparer.Ordinal);
        foreach (var plain in art.Plain)
        {
            var scored = _references.GroupBy(reference => reference.Color)
                .Select(group => (Color: group.Key, Error: group.Min(reference => Error(plain.Samples, reference.Samples))))
                .OrderBy(item => item.Error).ToArray();
            if (scored.Length == 0 || scored[0].Error > MaxMeanChannelError * channels ||
                scored.Length > 1 && scored[1].Error - scored[0].Error < MinimumSeparation * channels) continue;
            mapping[plain.ColorName!] = scored[0].Color;
        }
        var claimed = mapping.GroupBy(item => item.Value).Where(group => group.Count() > 1).SelectMany(group => group.Select(item => item.Key)).ToHashSet();
        foreach (var name in claimed) mapping.Remove(name);
        // Obstacles are carried as Plain with colour -1 and read back as Blocked.
        var specials = art.Frames.Where(frame => frame.Kind is SorceryStoneKind.Pinwheel or SorceryStoneKind.Jewel)
            .Select(frame => (frame.Kind, 0, frame.Samples))
            .Concat(art.Obstacles.Select(frame => (SorceryStoneKind.Plain, ObstacleColor, frame.Samples)))
            .Concat(art.Frames.Where(frame => frame.Kind == SorceryStoneKind.Bomb && mapping.ContainsKey(frame.ColorName!))
                .Select(frame => (frame.Kind, mapping[frame.ColorName!], frame.Samples)))
            .ToArray();
        return new(_references, specials);
    }

    private static int Error(Color[] a, Color[] b)
    {
        int error = 0;
        for (int i = 0; i < SampleSize; i++)
            error += Math.Abs(a[i].R - b[i].R) + Math.Abs(a[i].G - b[i].G) + Math.Abs(a[i].B - b[i].B);
        return error;
    }

    internal static bool HasOpeningCountdown(Bitmap image)
    {
        int bright = 0;
        for (int y = image.Height * 38 / 100; y < image.Height * 43 / 100; y += 2)
        for (int x = image.Width * 48 / 100; x < image.Width * 52 / 100; x += 2)
        {
            var pixel = image.GetPixel(x, y);
            if (pixel.R >= 232 && pixel.G >= 232 && pixel.B < 40 && ++bright >= 60) return true;
        }
        return false;
    }

    internal static bool HasStones(Bitmap image, SorceryStonesVisualGrid grid)
    {
        if (!grid.Fits(image.Size)) return false;
        int visible = 0;
        for (int row = grid.Rows - 4; row < grid.Rows; row++)
        for (int column = 0; column < grid.Columns; column++)
        {
            var center = grid.Center(column, row);
            if (image.GetPixel((int)center.X, (int)center.Y).GetBrightness() >= .24f && ++visible >= 7) return true;
        }
        return false;
    }

    internal static SorceryStonesHud? FindCenteredGameplayHud(Bitmap image, ModuleVisualFrame frame, Bitmap reference)
    {
        if (image.Size != frame.Geometry) return null;
        if (reference.Size == W101PotionMotionVision.QualifiedCaptureSize)
        {
            if (image.Size != reference.Size || MatchGameplayHud(image, frame, reference, BastionHudWords) is not { } hud) return null;
            // The live tile centers sit left of the archived Score-to-Info projection.
            var grid = new SorceryStonesVisualGrid(image.Size, new(1130, 426), new(46.7f, 46.7f), 14, 7);
            var earlier = grid with { TopLeft = new(grid.TopLeft.X, grid.TopLeft.Y - grid.Pitch.Height / 2) };
            return hud with
            {
                GridGuide = grid,
                EarlierPhaseGuide = earlier,
                ScoreStrip = BastionScoreStrip,
                BlocksStrip = new(1498, 933, 228, 30)
            };
        }
        if (reference.Size != new Size(480, 360)) return null;
        var hints = new[] { .377f, .40f, .42f }.Select(fraction =>
        {
            var width = (int)Math.Round(image.Width * fraction);
            var height = width * reference.Height / reference.Width;
            return new Rectangle((image.Width - width) / 2, (image.Height - height) / 2, width, height);
        }).ToArray();
        return FindGameplayHudFromHints(image, frame, reference, ArchivedHudWords, hints, translationLimit: 32);
    }

    internal static SorceryStonesHud? FindGameplayHudFromHints(Bitmap image, ModuleVisualFrame frame, Bitmap reference,
        IReadOnlyList<PetDanceMenuWord> referenceWords, IReadOnlyList<Rectangle> panelHints, int translationLimit)
    {
        // Only search a small set of observed panel locations and sizes.
        // A matching score strip on two distinct boards cannot select one.
        if (panelHints.Count is < 1 or > 3) return null;
        SorceryStonesHud? matched = null;
        foreach (var hint in panelHints.Distinct())
        {
            var candidate = FindGameplayHud(image, frame, reference, referenceWords, hint, translationLimit);
            if (candidate is null) continue;
            if (matched is not null && (candidate.ScoreStrip != matched.ScoreStrip || candidate.LevelStrip != matched.LevelStrip))
                return null;
            matched ??= candidate;
        }
        return matched;
    }

    internal static SorceryStonesHud? FindGameplayHud(Bitmap image, ModuleVisualFrame frame, Bitmap reference,
        IReadOnlyList<PetDanceMenuWord> referenceWords, Rectangle panelHint, int translationLimit)
    {
        ModuleRecognition.ValidateFrame(frame);
        if (image.Size != frame.Geometry || translationLimit is < 0 or > 48 ||
            !ModuleRecognition.ValidBounds(panelHint, image.Size)) return null;

        var scores = referenceWords.Where(word => word.Text == "SCORE").Take(2).ToArray();
        if (scores.Length != 1 || !ModuleRecognition.ValidBounds(scores[0].Bounds, reference.Size)) return null;
        var scoreLabel = scores[0].Bounds;
        var nearScore = ProjectLabel(reference.Size, panelHint, scoreLabel);
        var candidates = new List<(Rectangle Panel, double Error)>();

        // Use the short Score label to rank nearby translations at the supplied scale.
        // It cannot admit a panel by itself. Recheck all five labels at the selected position.
        for (int dy = -translationLimit; dy <= translationLimit; dy++)
        for (int dx = -translationLimit; dx <= translationLimit; dx++)
        {
            var panel = panelHint;
            panel.Offset(dx, dy);
            if (!ModuleRecognition.ValidBounds(panel, image.Size)) continue;
            var score = nearScore;
            score.Offset(dx, dy);
            var error = MeanLabelError(reference, scoreLabel, image, score, columns: 6, rows: 4);
            if (error <= 32) candidates.Add((panel, error));
        }

        foreach (var candidate in candidates.OrderBy(candidate => candidate.Error).Take(12))
            if (MatchGameplayHud(image, frame, reference, referenceWords, candidate.Panel) is { } hud) return hud;
        return null;
    }

    internal static SorceryStonesHud? MatchGameplayHud(Bitmap image, ModuleVisualFrame frame,
        Bitmap reference, IReadOnlyList<PetDanceMenuWord> referenceWords, RectangleF? panelViewport = null)
    {
        ModuleRecognition.ValidateFrame(frame);
        var viewport = panelViewport ?? new RectangleF(0, 0, image.Width, image.Height);
        if (image.Size != frame.Geometry || referenceWords.Count != 5 ||
            !ModuleRecognition.ValidBounds(viewport, image.Size) ||
            referenceWords.Any(word => !ModuleRecognition.ValidBounds(word.Bounds, reference.Size))) return null;

        // An independently located panel can narrow the search within a window.
        // Every label still needs an appearance match in the current capture.
        var words = new List<PetDanceMenuWord>();
        foreach (var word in referenceWords)
        {
            var bounds = ProjectLabel(reference.Size, viewport, word.Bounds);
            if (!ModuleRecognition.ValidBounds(bounds, image.Size) ||
                MeanLabelError(reference, word.Bounds, image, bounds) > 32) return null;
            words.Add(word with { Bounds = bounds, RecognitionMethod = "sorcery-hud-reference" });
        }
        return RecognizeBoard(image, frame, words.ToArray());
    }

    private static RectangleF ProjectLabel(Size reference, RectangleF viewport, RectangleF label)
    {
        var scale = Math.Min(viewport.Width / reference.Width, viewport.Height / reference.Height);
        var left = viewport.X + (viewport.Width - reference.Width * scale) / 2;
        var top = viewport.Y + (viewport.Height - reference.Height * scale) / 2;
        return new(left + label.X * scale, top + label.Y * scale, label.Width * scale, label.Height * scale);
    }

    private static double MeanLabelError(Bitmap reference, RectangleF source, Bitmap image, RectangleF bounds,
        int columns = 28, int rows = 10)
    {
        var error = 0;
        for (int y = 0; y < rows; y++)
        for (int x = 0; x < columns; x++)
        {
            var nx = (x + .5f) / columns;
            var ny = (y + .5f) / rows;
            var a = reference.GetPixel((int)(source.X + nx * source.Width), (int)(source.Y + ny * source.Height));
            var b = image.GetPixel((int)(bounds.X + nx * bounds.Width), (int)(bounds.Y + ny * bounds.Height));
            error += Math.Abs(a.R - b.R) + Math.Abs(a.G - b.G) + Math.Abs(a.B - b.B);
        }
        return error / (3.0 * columns * rows);
    }

    internal static SorceryStonesHud? RecognizeBoard(Bitmap image, ModuleVisualFrame frame, PetDanceMenuWord[] words)
    {
        if (image.Size != frame.Geometry || !ModuleRecognition.ValidGeometry(image.Size)) return null;
        var viewport = new RectangleF(0, 0, image.Width, image.Height);
        var labels = words.Where(word => ModuleRecognition.ValidBounds(word.Bounds, image.Size)).ToArray();
        RectangleF? Find(string label) => PetDancePostGameClassifier.UniquePhrase(labels, label.Split(' '), viewport);
        if (Find("SORCERY STONES") is not { } title || Find("SCORE") is not { } score ||
            Find("INFO") is not { } info || Find("LEVEL") is not { } level) return null;

        var scoreCenter = Center(score);
        var infoCenter = Center(info);
        var levelCenter = Center(level);
        var span = infoCenter.X - scoreCenter.X;
        if (span < 140 || Center(title).X <= scoreCenter.X || Center(title).X >= infoCenter.X ||
            scoreCenter.Y - title.Bottom < span * .45f || Math.Abs(scoreCenter.Y - infoCenter.Y) > span * .04f ||
            Math.Abs(levelCenter.X - scoreCenter.X) > span * .12f ||
            levelCenter.Y - scoreCenter.Y < span * .15f || levelCenter.Y - scoreCenter.Y > span * .30f) return null;

        // The archived score strip sits below Score and uses the Score-to-Info span as its scale.
        var scoreStrip = Rectangle.Round(new RectangleF(scoreCenter.X - span * .184f, scoreCenter.Y + span * .075f,
            span * .37f, span * .066f));
        var levelStrip = Rectangle.Round(new RectangleF(level.Right + span * .006f, level.Top - span * .02f,
            span * .096f, level.Height + span * .04f));
        if (!ModuleRecognition.ValidBounds(scoreStrip, image.Size) || !ModuleRecognition.ValidBounds(levelStrip, image.Size)) return null;

        // Use the HUD anchors to bound the search. The click bounds come only
        // from the independently detected red X in the current image.
        var closeX = infoCenter.X + span * .18f;
        var closeY = levelCenter.Y + span * .06f;
        var reach = span * .072f;
        var search = Rectangle.Intersect(new Rectangle(Point.Empty, image.Size),
            Rectangle.Round(RectangleF.FromLTRB(closeX - reach, closeY - reach, closeX + reach, closeY + reach)));
        var close = W101FairgroundsClose.FindInRegion(image, search, closeY, span * .34f, shadedArtwork: true);
        var game = W101FairgroundsGame.SorceryStones;
        ModuleVisualControl[] controls = close is { } bounds ? [new(game.Close.ControlId, bounds)] : [];

        // The archived seven-column layout scales with the spacing between
        // Score and Info. This guide seeds the phase search; it is not a board read.
        var pitch = span * .0686f;
        var guide = new SorceryStonesVisualGrid(image.Size,
            new(scoreCenter.X + span * .30f, scoreCenter.Y - span * .647f), new(pitch, pitch), 14, 7);
        return new(new(frame, game.Board, controls, [], "sorcery-stones-gameplay-hud"), scoreStrip, levelStrip,
            guide.Fits(image.Size) ? guide : null);
    }

    private static PointF Center(RectangleF rect) => new(rect.X + rect.Width / 2, rect.Y + rect.Height / 2);

    internal async Task<SorceryStonesScoredGrid?> ReadScoredBoardAsync(Bitmap image, ModuleVisualFrame frame,
        SorceryStonesHud hud, IReadOnlyDictionary<int, SorceryStonesLevelGlyph> levels, PetDanceMenuOcr ocr,
        CancellationToken token, Action<string>? reject = null, bool scoreOptional = false)
    {
        token.ThrowIfCancellationRequested();
        ModuleRecognition.ValidateFrame(frame);
        if (image.Size != frame.Geometry || hud.Panel.Frame != frame ||
            hud.Panel.Scene != W101FairgroundsGame.SorceryStones.Board || hud.GridGuide is not { } guide)
        {
            reject?.Invoke("hud-binding-unverified");
            return null;
        }
        if (ReadLevelGlyph(image, hud.LevelStrip) is not { } digit || MatchLevelGlyph(digit, levels) is not { } level)
        {
            reject?.Invoke("level-unreadable");
            return null;
        }

        var phase = ReadNearPhase(image, guide);
        if (phase is null && hud.EarlierPhaseGuide is { } earlier)
            phase = ReadNearPhase(image, earlier);
        if (phase is null)
        {
            reject?.Invoke("grid-phase-unreadable");
            return null;
        }
        var score = await ReadScoreAsync(image, hud.ScoreStrip, ocr, token).ConfigureAwait(false);
        if (score is null)
        {
            reject?.Invoke("score-unreadable");
            if (!scoreOptional) return null;
        }

        return new(new(frame, phase.Grid, phase.Stones), score, level);
    }

    /// <summary>Reads a calibrated display strip. An unreadable or ambiguous
    /// score stays unknown. A score change alone cannot verify a swap.</summary>
    internal static async Task<int?> ReadScoreAsync(Bitmap image, Rectangle strip, PetDanceMenuOcr ocr, CancellationToken token)
    {
        if (!ModuleRecognition.ValidBounds(strip, image.Size) || strip.Width < 5 * strip.Height ||
            strip.Height is < 12 or > 100 || strip.Width > 640) return null;
        var bastion = image.Size == W101PotionMotionVision.QualifiedCaptureSize && strip == BastionScoreStrip;
        var words = await ocr.ReadRegionAsync(image, strip, 2, token, PetDanceTextContrast.BlackInk, 25).ConfigureAwait(false);
        var score = ParseScore(strip, words);
        if (!bastion || score is { } picked && HasMatchingBastionScoreStrokes(image, picked)) return score;
        // The wider raster retains more of the narrow strokes in the live digits.
        var alternate = await ocr.ReadRegionAsync(image, strip, 3, token, PetDanceTextContrast.BlackInk, 25).ConfigureAwait(false);
        return ParseScore(strip, alternate) is { } second && HasMatchingBastionScoreStrokes(image, second) ? second : null;
    }

    /// <summary>Checks ambiguous OCR digits against the retained live glyph strokes.</summary>
    internal static bool HasMatchingBastionScoreStrokes(Bitmap image, int score)
    {
        if (image.Size != W101PotionMotionVision.QualifiedCaptureSize || score is < 0 or > 99999999) return false;
        var digits = score.ToString("D8", System.Globalization.CultureInfo.InvariantCulture);
        for (var digit = 0; digit < digits.Length; digit++)
        {
            var glyph = digits[digit];
            if (glyph is not ('1' or '2' or '4' or '7')) continue;
            var left = (int)Math.Round(800 + 32.25 * digit);
            var top = -1;
            var upper = 0;
            var middle = 0;
            var rows = glyph is '2' or '4' ? 26 : 8;
            for (int y = 918; y < 955 && (top < 0 || y - top < rows); y++)
            {
                if (top >= 0 && y - top is >= 8 and < 19) continue;
                var ink = 0;
                for (var x = left; x < left + 26; x++)
                {
                    var pixel = image.GetPixel(x, y);
                    if (299 * pixel.R + 587 * pixel.G + 114 * pixel.B < 52000) ink++;
                }
                if (ink == 0) continue;
                if (top < 0) top = y;
                if (y - top < 8) upper = Math.Max(upper, ink);
                else middle = Math.Max(middle, ink);
            }
            var matches = glyph switch
            {
                '1' => upper is >= 4 and <= 14,
                // Two has the broad upper curve. Four has the long crossbar.
                '2' => upper >= 12 && middle is >= 5 and <= 13,
                '4' => upper is >= 4 and <= 10 && middle >= 17,
                '7' => upper >= 16,
                _ => false
            };
            if (top < 0 || !matches) return false;
        }
        return true;
    }

    internal static async Task<int?> ReadBlocksRemainingAsync(Bitmap image, SorceryStonesHud hud,
        PetDanceMenuOcr ocr, CancellationToken token)
    {
        if (hud.Panel.Frame.Geometry != image.Size || hud.Panel.Scene != W101FairgroundsGame.SorceryStones.Board ||
            hud.BlocksStrip is not { } strip || !ModuleRecognition.ValidBounds(strip, image.Size)) return null;
        var words = await ocr.ReadRegionAsync(image, strip, 3, token, PetDanceTextContrast.YellowText, 18).ConfigureAwait(false);
        return ParseBlocksRemaining(strip, words);
    }

    internal static int? ParseBlocksRemaining(Rectangle strip, IReadOnlyList<PetDanceMenuWord> words)
    {
        if (words.Count is < 3 or > 6) return null;
        var line = words.OrderBy(word => word.Bounds.Left).Where(word => word.Text != ":").ToArray();
        if (line.Length != 3 || !line[0].Text.Equals("Blocks", StringComparison.OrdinalIgnoreCase) ||
            !line[1].Text.TrimEnd(':').Equals("Remaining", StringComparison.OrdinalIgnoreCase) ||
            line[2].Text.Length is < 1 or > 3 || !line[2].Text.All(char.IsAsciiDigit)) return null;

        var y = Center(line[0].Bounds).Y;
        var right = (float)strip.Left;
        foreach (var word in line)
        {
            if (!strip.Contains(Point.Round(Center(word.Bounds))) || word.Bounds.Left < right ||
                Math.Abs(Center(word.Bounds).Y - y) > strip.Height * .25f) return null;
            right = word.Bounds.Right;
        }
        return int.TryParse(line[2].Text, out var count) ? count : null;
    }

    internal static SorceryStonesLevelGlyph? ReadLevelGlyph(Bitmap image, Rectangle strip)
    {
        if (!ModuleRecognition.ValidBounds(strip, image.Size) || strip.Width is < 12 or > 240 ||
            strip.Height is < 12 or > 240) return null;

        var mask = new bool[strip.Width * strip.Height];
        int left = strip.Width, right = -1, top = strip.Height, bottom = -1;
        for (int y = 0; y < strip.Height; y++)
        for (int x = 0; x < strip.Width; x++)
        {
            var pixel = image.GetPixel(strip.Left + x, strip.Top + y);
            if (pixel.B < 155 || pixel.B - pixel.R < 32 || pixel.B - pixel.G < 24) continue;
            mask[y * strip.Width + x] = true;
            left = Math.Min(left, x);
            right = Math.Max(right, x);
            top = Math.Min(top, y);
            bottom = Math.Max(bottom, y);
        }

        var width = right - left + 1;
        var height = bottom - top + 1;
        if (width < 4 || height < 6 || left == 0 || top == 0 || right >= strip.Width - 1 || bottom >= strip.Height - 1)
            return null;
        var ink = new bool[LevelGlyphColumns * LevelGlyphRows];
        for (int y = 0; y < LevelGlyphRows; y++)
        for (int x = 0; x < LevelGlyphColumns; x++)
        {
            var ix = left + (int)((x + .5f) * width / LevelGlyphColumns);
            var iy = top + (int)((y + .5f) * height / LevelGlyphRows);
            ink[y * LevelGlyphColumns + x] = mask[iy * strip.Width + ix];
        }
        return new((float)width / height, ink);
    }

    internal static int? MatchLevelGlyph(SorceryStonesLevelGlyph seen, IReadOnlyDictionary<int, SorceryStonesLevelGlyph> references)
    {
        if (seen.Ink.Length != LevelGlyphColumns * LevelGlyphRows || !float.IsFinite(seen.AspectRatio) || seen.AspectRatio <= 0)
            return null;
        var matches = references.Where(pair => pair.Key is >= 1 and <= 99 &&
            Math.Abs(seen.AspectRatio - pair.Value.AspectRatio) <= .18f && pair.Value.Ink.Length == seen.Ink.Length &&
            pair.Value.Ink.Zip(seen.Ink).Count(pixel => pixel.First != pixel.Second) <= seen.Ink.Length * .19)
            .Take(2).ToArray();
        return matches.Length == 1 ? matches[0].Key : null;
    }

    internal static int? ParseScore(Rectangle strip, IReadOnlyList<PetDanceMenuWord> words)
    {
        if (words.Count is < 1 or > 8) return null;
        var row = words.OrderBy(word => word.Bounds.Left).ToArray();
        var y = Center(row[0].Bounds).Y;
        var right = (float)strip.Left;
        // Windows OCR sometimes includes white padding in the vertical word box.
        var rowBounds = RectangleF.Inflate(strip, 0, strip.Height * .1f);
        foreach (var word in row)
        {
            if (!rowBounds.Contains(word.Bounds) || !strip.Contains(Point.Round(Center(word.Bounds))) || word.Bounds.Left < right ||
                Math.Abs(Center(word.Bounds).Y - y) > strip.Height * .2f ||
                word.Text.Length is < 1 or > 8 || !word.Text.All(char.IsAsciiDigit)) return null;
            right = word.Bounds.Right;
        }
        var digits = string.Concat(row.Select(word => word.Text));
        return digits.Length == 8 && right - row[0].Bounds.Left >= strip.Width * .7f && int.TryParse(digits, out var score)
            ? score : null;
    }

    internal static SorceryStonesVision? Calibrate(Bitmap image, SorceryStonesVisualGrid grid,
        IReadOnlyDictionary<Point, int> colors)
    {
        if (!grid.Fits(image.Size) || colors.Count is < 3 or > 32 ||
            colors.Any(item => item.Key.X < 0 || item.Key.X >= grid.Columns || item.Key.Y < 0 ||
                item.Key.Y >= grid.Rows || item.Value is < 1 or > 16) || colors.Values.Distinct().Count() < 3)
            return null;
        var references = colors.Select(item =>
            (Color: item.Value, Samples: Sample(image, grid, item.Key.X, item.Key.Y))).ToArray();
        return references.Any(reference => Dark(reference.Samples)) ? null : new(references);
    }

    internal static SorceryStonesVision? CalibrateBastion(Bitmap reference, SorceryStonesVisualGrid grid) =>
        Calibrate(reference, grid, new Dictionary<Point, int>
        {
            [new(0, 0)] = 1,
            [new(1, 0)] = 2,
            [new(4, 0)] = 3,
            [new(5, 0)] = 4,
            [new(0, 1)] = 5,
            [new(4, 1)] = 6
        });

    internal SorceryStone[][]? Read(Bitmap image, SorceryStonesVisualGrid grid)
    {
        var stones = ReadCells(image, grid);
        if (stones is not null) MarkMovingCursor(image, grid, stones);
        return stones;
    }

    private SorceryStone[][]? ReadCells(Bitmap image, SorceryStonesVisualGrid grid)
    {
        if (!grid.Fits(image.Size)) return null;
        var board = new SorceryStone[grid.Rows][];
        for (int row = 0; row < grid.Rows; row++)
        {
            board[row] = new SorceryStone[grid.Columns];
            for (int column = 0; column < grid.Columns; column++)
                board[row][column] = Classify(Sample(image, grid, column, row));
        }
        return board;
    }

    /// <summary>Refines the vertical origin of an already calibrated grid.
    /// A phase read supplies visual evidence only. A swap still requires the
    /// two-frame gate and a fully known board.</summary>
    internal SorceryStonesPhaseRead? ReadNearPhase(Bitmap image, SorceryStonesVisualGrid guide)
    {
        if (!guide.Fits(image.Size)) return null;
        const int stepsPerPitch = 16;
        const int radius = 6;
        var reads = new List<(int Step, SorceryStonesPhaseRead Read)>(radius * 2 + 1);
        for (int step = -radius; step <= radius; step++)
        {
            var grid = guide with { TopLeft = new(guide.TopLeft.X, guide.TopLeft.Y + step * guide.Pitch.Height / stepsPerPitch) };
            if (ReadCells(image, grid) is not { } stones) continue;
            reads.Add((step, Summarize(grid, stones)));
        }
        if (reads.Count != radius * 2 + 1) return null;

        var (bestStep, best) = reads.OrderByDescending(item => item.Read.OrdinaryCells)
            .ThenBy(item => item.Read.UncertainCells).ThenBy(item => Math.Abs(item.Step)).First();
        // Near-identical neighboring offsets are expected. Require agreement
        // across many cells and a clear advantage over a distinct phase.
        if (Math.Abs(bestStep) == radius || best.OrdinaryCells < 12 || best.OrdinaryCells < 3 * best.UncertainCells)
            return null;
        var competingSupport = reads.Where(item => Math.Abs(item.Step - bestStep) >= 3)
            .Max(item => item.Read.OrdinaryCells);
        if (best.OrdinaryCells - competingSupport < Math.Max(4, (best.OrdinaryCells + 7) / 8)) return null;
        MarkMovingCursor(image, best.Grid, best.Stones);
        return Summarize(best.Grid, best.Stones);
    }

    private static SorceryStonesPhaseRead Summarize(SorceryStonesVisualGrid grid, SorceryStone[][] stones)
    {
        var cells = stones.SelectMany(row => row);
        return new(grid, stones, cells.Count(cell => cell.State == SorceryStoneState.Ordinary),
            cells.Count(cell => cell.State is SorceryStoneState.Unknown or SorceryStoneState.Moving));
    }

    // The saved swapping pair shows two gold rails around dark sockets.
    // An ordinary yellow stone or an outline over filled tiles is insufficient.
    private static void MarkMovingCursor(Bitmap image, SorceryStonesVisualGrid grid, SorceryStone[][] stones)
    {
        var pitch = grid.Pitch;
        for (int row = 0; row < grid.Rows; row++)
            for (int column = 0; column + 1 < grid.Columns; column++)
            {
                var line = stones[row];
                if (line[column].State != SorceryStoneState.Unknown && line[column + 1].State != SorceryStoneState.Unknown)
                    continue;
                var left = grid.Center(column, row);
                var right = grid.Center(column + 1, row);
                var leftRail = left.X - pitch.Width * .44f;
                var rightRail = right.X + pitch.Width * .44f;
                if (leftRail - pitch.Width * .05f < 0 || rightRail + pitch.Width * .05f >= image.Width - 1 ||
                    !HasDarkSocket(left.X - pitch.Width * .23f, left.Y) || !HasDarkSocket(right.X + pitch.Width * .23f, right.Y) ||
                    !HasGoldRail(leftRail, left.Y) || !HasGoldRail(rightRail, right.Y)) continue;
                line[column] = line[column + 1] = new(SorceryStoneState.Moving);
                column++;
            }

        bool HasDarkSocket(float x, float y)
        {
            int dark = 0;
            for (int sample = -2; sample <= 2; sample++)
            {
                var pixel = At(x, y + sample * pitch.Height * .1f);
                if (pixel.R < 65 && pixel.G < 65 && pixel.B < 65) dark++;
            }
            return dark >= 4;
        }

        bool HasGoldRail(float x, float y)
        {
            int gold = 0;
            for (int row = -3; row <= 3; row++)
                for (int column = -1; column <= 1; column++)
                {
                    var pixel = At(x + column * pitch.Width * .05f, y + row * pitch.Height * .1f);
                    if (pixel.R < 175 || pixel.G < 120 || pixel.R - pixel.B < 65 || pixel.G - pixel.B < 45 ||
                        pixel.R > pixel.G * 1.5f) continue;
                    gold++;
                    break;
                }
            return gold >= 6;
        }

        Color At(float x, float y) => image.GetPixel((int)Math.Round(x), (int)Math.Round(y));
    }

    private SorceryStone Classify(Color[] samples)
    {
        if (Dark(samples)) return new(SorceryStoneState.Empty);
        if (samples.Count(pixel => pixel.R > 205 && pixel.G > 205 && pixel.B > 205) >= 18)
            return new(SorceryStoneState.Moving);
        Span<int> scores = stackalloc int[17];
        scores.Fill(int.MaxValue);
        foreach (var reference in _references)
        {
            int error = 0;
            for (int i = 0; i < SampleSize; i++)
            {
                var sample = samples[i];
                var target = reference.Samples[i];
                error += Math.Abs(sample.R - target.R) + Math.Abs(sample.G - target.G) + Math.Abs(sample.B - target.B);
            }
            scores[reference.Color] = Math.Min(scores[reference.Color], error);
        }

        int best = 0, next = int.MaxValue;
        for (int color = 1; color < scores.Length; color++)
        {
            if (scores[color] < scores[best])
            {
                next = scores[best];
                best = color;
            }
            else next = Math.Min(next, scores[color]);
        }
        const int channels = SampleSize * 3;
        if (_specials.Length > 0)
        {
            // Specials compete with every ordinary colour: each (kind, colour) is one class, and the winner must
            // pass the same error limit and beat the runner-up class by the same separation.
            int specialBest = int.MaxValue, specialIndex = -1;
            for (int i = 0; i < _specials.Length; i++)
            {
                var error = Error(samples, _specials[i].Samples);
                if (error < specialBest) (specialBest, specialIndex) = (error, i);
            }
            var special = specialIndex >= 0 ? _specials[specialIndex] : default;
            var otherSpecial = int.MaxValue;
            for (int i = 0; i < _specials.Length; i++)
                if (_specials[i].Kind != special.Kind || _specials[i].Color != special.Color)
                    otherSpecial = Math.Min(otherSpecial, Error(samples, _specials[i].Samples));
            var ordinaryBest = best > 0 ? scores[best] : int.MaxValue;
            if (specialBest < ordinaryBest)
                return specialBest <= MaxMeanChannelError * channels &&
                    Math.Min(ordinaryBest, otherSpecial) - specialBest >= MinimumSeparation * channels
                    ? special.Color == ObstacleColor ? new(SorceryStoneState.Blocked) : new(SorceryStoneState.Ordinary, special.Color, special.Kind)
                    : new(SorceryStoneState.Unknown);
            next = Math.Min(next, specialBest);
        }
        return best > 0 && scores[best] <= MaxMeanChannelError * channels &&
            next - scores[best] >= MinimumSeparation * channels
            ? new(SorceryStoneState.Ordinary, best) : new(SorceryStoneState.Unknown);
    }

    private static bool Dark(Color[] samples) =>
        samples.Count(pixel => pixel.R < 35 && pixel.G < 35 && pixel.B < 35) >= SampleSize - 1;

    private static Color[] Sample(Bitmap image, SorceryStonesVisualGrid grid, int column, int row)
    {
        var center = grid.Center(column, row);
        var samples = new Color[SampleSize];
        int index = 0;
        for (int dy = -2; dy <= 2; dy++)
            for (int dx = -2; dx <= 2; dx++)
                samples[index++] = image.GetPixel((int)Math.Round(center.X + dx * .14f * grid.Pitch.Width),
                    (int)Math.Round(center.Y + dy * .14f * grid.Pitch.Height));
        return samples;
    }
}
