using Emgu.CV;
using Emgu.CV.CvEnum;
using Emgu.CV.Structure;
using ProjectMaelstrom.Modules.ImageRecognition;
using ProjectMaelstrom.Utilities.Contracts;

namespace ProjectMaelstrom.Utilities;

internal enum W101RecordingScene { Unknown, Planning, Overworld }

/// <summary>Recognizes positive cues for starting or finishing a recording. These cues grant no input authority.</summary>
internal sealed class W101CombatRecordingCues : IDisposable
{
    private readonly Mat _spellbook = new(Path.Combine(AppContext.BaseDirectory,
        "Resources", "2256x1504", "Combat", "Utils", "spellbook.png"), ImreadModes.Color);

    internal async Task<W101RecordingScene> ReadAsync(Bitmap image, CancellationToken token)
    {
        if (image.Width < 900 || image.Height < 500) return W101RecordingScene.Unknown;
        bool hasRails = HasExperienceFrame(image);
        if (hasRails && HasSpellbook(image)) return W101RecordingScene.Overworld;
        token.ThrowIfCancellationRequested();
        if (await HasPlanningControlsAsync(image, token).ConfigureAwait(false)) return W101RecordingScene.Planning;

        // Quest dialogue can cover the progress bar at victory. The returning spellbook and
        // centered battle-result text are independent cues. This only closes a recording.
        if (!hasRails && HasSpellbook(image))
        {
            var region = Region(image.Size, .425, .108, .575, .19);
            var words = await MaelstromVision.ReadTextRegionAsync(image, region, 2, token, whitePadding: 8).ConfigureAwait(false);
            if (HasVictoryBanner(words, image.Size)) return W101RecordingScene.Overworld;
        }
        return W101RecordingScene.Unknown;
    }

    private static async Task<bool> HasPlanningControlsAsync(Bitmap image, CancellationToken token)
    {
        var pass = SavedFrameSearch.ProjectRegion(new NormalizedRect(.365, .561, .078, .076), image.Size);
        var flee = SavedFrameSearch.ProjectRegion(new NormalizedRect(.558, .561, .078, .076), image.Size);
        bool hasPass = HasWord(await MaelstromVision.ReadTextRegionAsync(image, pass, 2, token, pixels => PetDanceMenuOcrContrast.Apply(pixels, PetDanceTextContrast.YellowText), 8).ConfigureAwait(false), "PASS") ||
            HasWord(await MaelstromVision.ReadTextRegionAsync(image, pass, 2, token, whitePadding: 8).ConfigureAwait(false), "PASS");
        async Task<bool> HasFleeAsync() =>
            HasWord(await MaelstromVision.ReadTextRegionAsync(image, flee, 2, token, whitePadding: 8).ConfigureAwait(false), "FLEE") ||
            HasWord(await MaelstromVision.ReadTextRegionAsync(image, flee, 2, token, pixels => PetDanceMenuOcrContrast.Apply(pixels, PetDanceTextContrast.YellowText), 8).ConfigureAwait(false), "FLEE");
        if (hasPass && await HasFleeAsync().ConfigureAwait(false)) return true;
        using var band = W101CombatHandPlacement.RecordingControlBand(image);
        if (band is null) return false;
        var instruction = W101CombatHandAnchors.ReadRecordingInstruction(band);
        if (instruction == W101RecordingInstruction.None) return false;
        bool hasFooter = hasPass || await HasFleeAsync().ConfigureAwait(false);
        if (instruction == W101RecordingInstruction.Recognized && hasFooter) return true;
        if (instruction == W101RecordingInstruction.SelectionFragment && !hasFooter) return false;

        // The planning clock is separate from the round number. A preview can cover both
        // footer labels while enchantment targeting leaves the clock and instruction visible.
        var clock = new Rectangle(band.Width / 2 - 42, band.Height / 2 - 94, 84, 52);
        foreach (int scale in new[] { 1, 2 })
        {
            var words = await MaelstromVision.ReadTextRegionAsync(band, clock, scale, token, whitePadding: 8).ConfigureAwait(false);
            if (HasPlanningClock(words, band.Size)) return true;
        }
        return false;
    }

    internal static bool HasPlanningClock(IReadOnlyList<PetDanceMenuWord> words, Size size)
    {
        if (words.Count != 1) return false;
        var word = words[0];
        float unit = size.Width / 1280f;
        return word.Text.Length is 1 or 2 && word.Text.All(char.IsAsciiDigit) &&
            int.TryParse(word.Text, out var seconds) && seconds is >= 0 and <= 30 &&
            Math.Abs(word.Bounds.Left + word.Bounds.Width / 2 - size.Width / 2f) <= 6 * unit &&
            Math.Abs(word.Bounds.Top + word.Bounds.Height / 2 - (size.Height / 2f - 68 * unit)) <= 7 * unit &&
            word.Bounds.Height >= 24 * unit && word.Bounds.Height <= 39 * unit;
    }

    internal static bool HasVictoryBanner(IReadOnlyList<PetDanceMenuWord> words, Size size) =>
        words.Count == 1 && words[0].Text.Trim().TrimEnd('!').Equals("Victory", StringComparison.OrdinalIgnoreCase) &&
        words[0].Bounds.Height >= size.Height * .016 && words[0].Bounds.Height <= size.Height * .055 &&
        Math.Abs(words[0].Bounds.Left + words[0].Bounds.Width / 2 - size.Width / 2d) <= size.Width * .025;

    private bool HasSpellbook(Bitmap image)
    {
        var region = Region(image.Size, .87, .83, 1, 1);
        using var crop = image.Clone(region, image.PixelFormat);
        using var color = crop.ToImage<Bgr, byte>();
        foreach (var adjustment in new[] { 1d, .90, 1.10, .80, 1.22 })
        {
            double scale = .75 * image.Height / 1372 * adjustment;
            var size = new Size((int)Math.Round(_spellbook.Width * scale), (int)Math.Round(_spellbook.Height * scale));
            using var template = new Mat();
            CvInvoke.Resize(_spellbook, template, size, 0, 0, Inter.Area);
            if (TemplateMatcher.FindDistinctMatches(color.Mat, template, new(Point.Empty, color.Size), .77).Length == 1)
                return true;
        }
        return false;
    }

    private static bool HasExperienceFrame(Bitmap image)
    {
        var region = Region(image.Size, .39, .946, .61, .998);
        // The ordinary world HUD has two long gold rails around the progress bar.
        // Looking for both rails makes a single highlight line insufficient.
        var minimumGap = image.Height * .010;
        var maximumGap = image.Height * .025;
        int topRail = -1, topStrength = 0;
        for (int y = region.Top + 1; y < region.Bottom - 1; y++)
        {
            int gold = 0;
            for (int i = 0; i < 40; i++)
            {
                int x = region.Left + i * region.Width / 40;
                if (IsGold(image.GetPixel(x, y)) || IsGold(image.GetPixel(x, y - 1)) || IsGold(image.GetPixel(x, y + 1))) gold++;
            }
            if (gold < 22) continue;
            if (topRail < 0 || y - topRail > maximumGap) { topRail = y; topStrength = gold; }
            else if (y - topRail < minimumGap) topStrength = Math.Max(topStrength, gold);
            else if (Math.Max(topStrength, gold) >= 32) return true;
        }
        return false;
    }

    private static bool IsGold(Color color) => color.R > 165 && color.G > 105 && color.B < 105 && color.R - color.G < 125;

    private static bool HasWord(IReadOnlyList<PetDanceMenuWord> words, string target) =>
        words.Count(word => word.Text.Trim(' ', '.', ':', ',').Equals(target, StringComparison.OrdinalIgnoreCase)) == 1;

    private static Rectangle Region(Size size, double x1, double y1, double x2, double y2) =>
        Rectangle.FromLTRB((int)(x1 * size.Width), (int)(y1 * size.Height), (int)(x2 * size.Width), (int)(y2 * size.Height));

    public void Dispose() => _spellbook.Dispose();
}
