namespace ProjectMaelstrom.Utilities;

internal enum CaptureSectorProfile { WholeWindow, Navigation, Minigames, MenusAndTravel, Resources, Quests, Social }

/// <summary>A coarse region of interest in capture pixels. Sectors are numbered
/// left to right, top to bottom, from 1 through 9.</summary>
internal static class ScreenSearchGrid
{
    internal static int[]? Profile(CaptureSectorProfile profile) => profile switch
    {
        CaptureSectorProfile.WholeWindow => null,
        CaptureSectorProfile.Navigation => [2, 4, 5, 6, 8],
        CaptureSectorProfile.Minigames => [2, 5, 8],
        CaptureSectorProfile.MenusAndTravel => [2, 5, 8, 9],
        CaptureSectorProfile.Resources => [7],
        CaptureSectorProfile.Quests => [8],
        CaptureSectorProfile.Social => [3],
        _ => throw new ArgumentOutOfRangeException(nameof(profile))
    };

    internal static bool ValidSelection(IReadOnlyList<int>? sectors) => sectors is null ||
        sectors.Count is >= 1 and <= 9 && sectors.All(sector => sector is >= 1 and <= 9) &&
        sectors.Distinct().Count() == sectors.Count;

    internal static IReadOnlyList<Rectangle> Regions(Size image, IReadOnlyList<int>? sectors)
    {
        if (sectors is null) return [new(Point.Empty, image)];
        if (!ValidSelection(sectors)) throw new ArgumentOutOfRangeException(nameof(sectors));
        var regions = new List<Rectangle>();
        // Join whole edges so a word spanning adjacent selected sectors can
        // survive a seam. Every rectangular crop covers selected pixels only.
        for (var row = 0; row < 3; row++)
        {
            for (var column = 0; column < 3; column++)
            {
                var index = row * 3 + column + 1;
                if (!sectors.Contains(index)) continue;
                var band = Sector(image, index);
                while (column < 2 && sectors.Contains(index + 1))
                {
                    band = Rectangle.Union(band, Sector(image, ++index));
                    column++;
                }
                var previous = regions.FindIndex(r => r.Left == band.Left && r.Right == band.Right && r.Bottom == band.Top);
                if (previous >= 0) regions[previous] = Rectangle.Union(regions[previous], band);
                else regions.Add(band);
            }
        }
        return regions;
    }

    internal static Rectangle Sector(Size image, int sector)
    {
        if (sector is < 1 or > 9) throw new ArgumentOutOfRangeException(nameof(sector));
        if (!ModuleRecognition.ValidGeometry(image)) throw new ArgumentOutOfRangeException(nameof(image));
        var column = (sector - 1) % 3;
        var row = (sector - 1) / 3;
        return Rectangle.FromLTRB(image.Width * column / 3, image.Height * row / 3,
            image.Width * (column + 1) / 3, image.Height * (row + 1) / 3);
    }

    internal static bool ContainsCenter(Size image, int sector, RectangleF candidate) =>
        ModuleRecognition.ValidBounds(candidate, image) &&
        ((RectangleF)Sector(image, sector)).Contains(candidate.Left + candidate.Width / 2, candidate.Top + candidate.Height / 2);
}
