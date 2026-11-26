using System.Drawing.Imaging;
using System.Security.Cryptography;

namespace ProjectMaelstrom.Utilities;

/// <summary>Reads the saved Diego visit panels. Control bounds require both
/// a recognized scene and independently verified button artwork.</summary>
internal static class W101DuelingDiegoPanels
{
    internal const string FinalScoreFact = "wizard101.dueling-diego.final-score-visible";
    internal const string SettledRewardsFact = "wizard101.dueling-diego.rewards-settled";
    private const int RewardsSector = 2, ContinueFallbackSector = 5;

    internal static bool IsPanel(string scene)
    {
        var game = W101FairgroundsGame.DuelingDiego;
        return scene == game.Instructions || scene == game.Board || scene == game.Scores || scene == game.Rewards;
    }

    internal static async Task<ModuleVisualRecognition?> ReadAsync(Bitmap image, ModuleVisualFrame frame,
        PetDanceMenuOcr ocr, CancellationToken token, bool expectRewards = false, bool resultOnly = false, bool readNumericScore = true)
    {
        ModuleRecognition.ValidateFrame(frame);
        if (image.Size != frame.Geometry) throw new InvalidDataException("Diego capture geometry changed.");
        frame = frame with { TextOrigin = "local-windows-ocr" };
        var game = W101FairgroundsGame.DuelingDiego;
        // The fairgrounds share Rewards artwork. Attribute it to Diego
        // only when the caller has already established the active game.
        if (expectRewards)
        {
            var headingBand = RectangleF.FromLTRB(image.Width * .43f, image.Height * .02f,
                image.Width * .57f, image.Height * .08f);
            var heading = await ReadWords(headingBand, PetDanceTextContrast.DarkText).ConfigureAwait(false);
            if (PetDancePostGameClassifier.UniquePhrase(heading, ["REWARDS"], headingBand) is null)
                heading = await ReadWords(headingBand, PetDanceTextContrast.BlackInk).ConfigureAwait(false);
            if (PetDancePostGameClassifier.UniquePhrase(heading, ["REWARDS"], headingBand) is not null)
            {
                var score = readNumericScore ? await ReadRewardScoreAsync(image, ocr, token).ConfigureAwait(false) : null;
                if (score is null && !HasRenderedRewardScore(image))
                    return new(frame, "Unknown", [], [], "diego-rewards-awaiting-score");
                var searchBounds = Rectangle.Union(ScreenSearchGrid.Sector(image.Size, RewardsSector),
                    ScreenSearchGrid.Sector(image.Size, ContinueFallbackSector));
                Rectangle LabelBand(int top, int bottom) => Rectangle.FromLTRB(image.Width * 471 / 1000,
                    image.Height * top / 1000, image.Width * 53 / 100, image.Height * bottom / 1000);
                var broadLabelBand = Rectangle.FromLTRB(searchBounds.Left, image.Height * 295 / 1000,
                    searchBounds.Right, searchBounds.Bottom);

                // Try the calibrated crops first, then look through both sectors
                // for layouts that move the button down or scale differently.
                ModuleVisualControl[] rewardsControls = [];
                foreach (var (labelBand, scale, padding) in new[] { (LabelBand(309, 330), 1, 24),
                    (LabelBand(295, 332), 2, 24), (broadLabelBand, 2, 0) })
                {
                    if (!ModuleRecognition.ValidBounds(labelBand, image.Size) || labelBand.Width < 20 || labelBand.Height < 10)
                        continue;
                    var label = await ocr.ReadRegionAsync(image, labelBand, scale, token, whitePadding: padding).ConfigureAwait(false);
                    if (W101ConjurationInstructions.FindRewardsContinue(image, [.. heading, .. label], searchBounds) is not { } button ||
                        !(ScreenSearchGrid.ContainsCenter(image.Size, RewardsSector, button) ||
                            ScreenSearchGrid.ContainsCenter(image.Size, ContinueFallbackSector, button)))
                        continue;
                    rewardsControls = [new(game.ContinueRewards.ControlId, button)];
                    break;
                }
                return score.HasValue
                    ? new(frame, game.Rewards, rewardsControls, [FinalScoreFact], "diego-rewards-final-score")
                    : new(frame, game.Rewards, rewardsControls, [SettledRewardsFact], "diego-rewards-score-unreadable");
            }
        }
        var titleBand = RectangleF.FromLTRB(image.Width * .367f, image.Height * .369f,
            image.Width * .632f, image.Height * .46f);
        var titleWords = await ReadWords(titleBand, PetDanceTextContrast.DarkText).ConfigureAwait(false);
        if (PetDancePostGameClassifier.UniquePhrase(titleWords, ["DUELING", "DIEGO"], titleBand) is not { } title)
        {
            if (resultOnly) return null;
            var hud = await W101DuelingDiegoHud.ReadAsync(image, frame, ocr, token).ConfigureAwait(false);
            if (hud is null) return null;
            if (!hud.PlayfieldReadable) return new(hud.Frame, "Unknown", [], [], "diego-arena-low-visibility");
            var field = hud.Playfield;
            var boardClose = FindClose(field.Right + field.Width * .11f, field.Bottom + field.Width * .084f, field.Width * .288f);
            return new(hud.Frame, game.Board, boardClose is { } close ? [new(game.Close.ControlId, close)] : [], [], "diego-gameplay-hud");
        }

        var width = title.Width;
        var center = title.X + width / 2;
        var buttonRow = title.Bottom + width * 1.13f;
        var scoresBand = RectangleF.FromLTRB(center - width * .4f, title.Bottom + width * .085f,
            center + width * .46f, title.Bottom + width * .27f);
        var scoreWords = await ReadWords(scoresBand, PetDanceTextContrast.BlackInk).ConfigureAwait(false);
        var controls = new List<ModuleVisualControl>();
        if (FindClose(center + width * 1.12f, buttonRow, width * .52f) is { } menuClose)
            controls.Add(new(game.Close.ControlId, menuClose));
        if (PetDancePostGameClassifier.UniquePhrase(scoreWords, ["HIGH", "SCORES"], scoresBand) is not null)
            return new(frame, game.Scores, controls.ToArray(), [], "diego-title-and-high-scores");
        if (resultOnly) return null;

        var instructionsBand = RectangleF.FromLTRB(title.Left - width * .45f, title.Bottom + width * .075f,
            title.Left + width * .17f, title.Bottom + width * .61f);
        var instructions = await ReadWords(instructionsBand, PetDanceTextContrast.YellowText).ConfigureAwait(false);
        if (PetDancePostGameClassifier.UniquePhrase(instructions, ["CONTROLS"], instructionsBand) is not { } keys ||
            PetDancePostGameClassifier.UniquePhrase(instructions, ["BASIC", "RULES"], instructionsBand) is not { } rules ||
            keys.Bottom >= rules.Top) return null;

        var playBand = RectangleF.FromLTRB(center - width * .26f, buttonRow - width * .112f,
            center + width * .28f, buttonRow + width * .074f);
        var footerWords = await ReadWords(playBand, PetDanceTextContrast.Color).ConfigureAwait(false);
        if (PetDancePostGameClassifier.UniquePhrase(footerWords, ["PLAY"], playBand) is { } play &&
            W101ConjurationInstructions.HasPlayAppearance(image, play))
            controls.Add(new(game.Play.ControlId, play));
        return new(frame, game.Instructions, controls.ToArray(), [], "diego-title-controls-and-basic-rules");

        RectangleF? FindClose(float x, float y, float referenceWidth)
        {
            var region = Rectangle.Round(RectangleF.FromLTRB(x - referenceWidth * .31f, y - referenceWidth * .26f,
                x + referenceWidth * .31f, y + referenceWidth * .26f));
            return W101FairgroundsClose.FindInRegion(image, region, y, referenceWidth, shadedArtwork: true);
        }

        async Task<PetDanceMenuWord[]> ReadWords(RectangleF bounds, PetDanceTextContrast contrast)
        {
            var region = Rectangle.Round(bounds);
            if (!ModuleRecognition.ValidBounds(region, image.Size)) return [];
            var read = await ocr.ReadRegionAsync(image, region, 3, token, contrast).ConfigureAwait(false);
            _ = PetDancePostGameClassifier.Classify(new(image.Size, read), out var words);
            return words;
        }
    }

    internal static string? ResultControl(ModuleVisualRecognition? panel)
    {
        return W101MinigameResultReader.ResultControl(W101FairgroundsGame.DuelingDiego, panel,
            panel?.VisualFacts.Any(fact => fact is FinalScoreFact or SettledRewardsFact) == true);
    }

    internal static bool ResultConfirmed(ModuleVisualRecognition? prior, ModuleVisualRecognition? current) =>
        prior is not null && current is not null && prior.Scene == current.Scene &&
        ResultControl(prior) is { } id && ResultControl(current) == id &&
        W101FairgroundsRuntime.StableControl(prior, current, id);

    /// <summary>Checks a sparse view of the recorder's frames. This service cannot dispatch inputs.</summary>
    internal static async Task<ModuleVisualRecognition?> WaitForResultAsync(WorkspaceCapture capture, string folder, CancellationToken token)
    {
        using var hostResults = W101MinigameResultReader.ForClient(capture.Target, W101FairgroundsGame.DuelingDiego);
        using var subscription = capture.Views.Subscribe(CaptureView.Real, 1);
        using var encoded = new MemoryStream(checked(capture.Size.Width * capture.Size.Height * 4 + 1024));
        var ocr = new PetDanceMenuOcr();
        ModuleVisualRecognition? prior = null, confirmed = null;
        while (confirmed is null && await subscription.ReadAsync(async frame =>
        {
            var age = FrameTimeline.TimestampMs() - frame.Stamp.CapturedMs;
            if (age is < 0 or > 2000 || !W101ControlScope.TargetHasFocus(capture.Target) ||
                frame.Copy(CaptureView.Real) is not { } image)
            {
                prior = null;
                return;
            }
            using (image)
            {
                encoded.Position = 0;
                encoded.SetLength(0);
                image.Save(encoded, ImageFormat.Bmp);
                var bytes = encoded.GetBuffer().AsSpan(0, checked((int)encoded.Length));
                var evidence = new ModuleVisualFrame(Convert.ToHexString(SHA256.HashData(bytes)), frame.Stamp.CapturedMs,
                    image.Size, new(frame.Stamp.TargetId, $"capture-{image.Width}x{image.Height}", $"guided-{frame.Stamp.SessionId:N}"),
                    "local-windows-ocr");
                var current = await ReadAsync(image, evidence, ocr, token, expectRewards: true, resultOnly: true,
                    readNumericScore: false).ConfigureAwait(false);
                if (ResultConfirmed(prior, current) && FrameTimeline.TimestampMs() - evidence.CapturedMs <= 2000 &&
                    W101ControlScope.TargetHasFocus(capture.Target))
                {
                    using var file = new FileStream(Path.Combine(folder, "diego-result.bmp"), FileMode.CreateNew);
                    file.Write(encoded.GetBuffer().AsSpan(0, checked((int)encoded.Length)));
                    confirmed = current;
                }
                prior = current;
            }
        }, token).ConfigureAwait(false)) { }
        if (confirmed is not null)
        {
            try
            {
                GameExperiments.WriteAtomic(Path.Combine(folder, "minigame-host-result.json"), new
                {
                    game = W101FairgroundsGame.DuelingDiego.Id, source = "wizard101-client-host-log",
                    candidate = hostResults?.Read(), qualified = false
                });
            }
            catch (Exception error) when (error is IOException or UnauthorizedAccessException) { }
        }
        return confirmed;
    }

    internal static async Task<int?> ReadRewardScoreAsync(Bitmap image, PetDanceMenuOcr ocr, CancellationToken token)
    {
        // Preserve the archived strip and try the higher native layout when
        // that read fails. Keep the gold rail below the score outside the crop.
        foreach (var (top, bottom) in new[] { (270, 300), (260, 299) })
        {
            var strip = Rectangle.FromLTRB(image.Width * 47 / 100, image.Height * top / 1000,
                image.Width * 53 / 100, image.Height * bottom / 1000);
            if (!ModuleRecognition.ValidBounds(strip, image.Size) || strip.Width < 20 || strip.Height < 10) continue;
            var words = await ocr.ReadRegionAsync(image, strip, 2, token, PetDanceTextContrast.YellowText, whitePadding: 24)
                .ConfigureAwait(false);
            if (W101DuelingDiegoHud.ParseScoreRow(strip, words) is { } score) return score;
        }
        return null;
    }

    /// <summary>Confirms that the animated reward bar has displayed its yellow
    /// score glyphs even when their text cannot be decoded. Its gold rails and
    /// Continue label lie outside this inner score band.</summary>
    private static bool HasRenderedRewardScore(Bitmap image)
    {
        var band = Rectangle.FromLTRB(image.Width * 485 / 1000, image.Height * 26 / 100,
            image.Width * 515 / 1000, image.Height * 30 / 100);
        int pixels = 0, rows = 0;
        for (var y = band.Top; y < band.Bottom; y++)
        {
            var row = 0;
            for (var x = band.Left; x < band.Right; x++)
            {
                var color = image.GetPixel(x, y);
                if (color.R >= 210 && color.G >= 160 && color.G - color.B >= 105) row++;
            }
            pixels += row;
            if (row >= Math.Max(2, band.Width / 16)) rows++;
        }
        return rows >= Math.Max(4, band.Height / 5) && pixels >= Math.Max(8, band.Width * band.Height / 48);
    }
}
