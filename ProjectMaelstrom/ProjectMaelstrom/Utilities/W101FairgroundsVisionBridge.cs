namespace ProjectMaelstrom.Utilities;

/// <summary>
/// Adapts reviewed C# Fairgrounds board vision outputs (<see cref="PotionMotionBoard"/>,
/// <see cref="SorceryStonesGridObservation"/>, and Conjuration memory slots) into canonical
/// <see cref="W101FairgroundsMinigameSnapshot"/> frames for <see cref="W101FairgroundsMinigameOperation"/>
/// (<c>minigame.evaluate</c>).
/// </summary>
internal static class W101FairgroundsVisionBridge
{
    private static readonly Dictionary<string, byte> PotionLabelToCell = new(StringComparer.OrdinalIgnoreCase)
    {
        ["red"] = 1,
        ["orange"] = 2,
        ["yellow"] = 3,
        ["clover"] = 4,
        ["green"] = 5,
        ["cyan"] = 6,
        ["blue"] = 7,
        ["purple"] = 8,
        ["pink"] = 9,
        ["ring"] = 10,
    };

    internal static W101FairgroundsMinigameSnapshot FromPotionMotionLabels(
        string snapshotId,
        long observedUtcTicks,
        string[][] labels,
        bool cleanupConfirmed = true,
        bool rewardDialogOpen = false,
        string? activePromptText = null)
    {
        ArgumentNullException.ThrowIfNull(labels);
        int rows = labels.Length;
        int cols = rows > 0 ? labels[0].Length : 0;
        byte[] cells = new byte[rows * cols];
        for (int r = 0; r < rows; r++)
        {
            for (int c = 0; c < cols; c++)
            {
                string label = c < labels[r].Length ? labels[r][c] : string.Empty;
                cells[r * cols + c] = PotionLabelToCell.TryGetValue(label, out byte code) ? code : (byte)0;
            }
        }

        return new W101FairgroundsMinigameSnapshot(
            SnapshotId: snapshotId,
            ObservedUtcTicks: observedUtcTicks,
            CleanupConfirmed: cleanupConfirmed,
            Game: "PotionMotion",
            RewardDialogOpen: rewardDialogOpen,
            ActivePromptText: activePromptText,
            GridRows: Math.Max(1, rows),
            GridCols: Math.Max(1, cols),
            GridCells: cells);
    }

    internal static W101FairgroundsMinigameSnapshot FromSorceryStonesObservation(
        string snapshotId,
        long observedUtcTicks,
        SorceryStonesGridObservation observation,
        bool cleanupConfirmed = true,
        bool rewardDialogOpen = false,
        string? activePromptText = null)
    {
        ArgumentNullException.ThrowIfNull(observation);
        var stones = observation.Stones;
        int rows = stones.Length;
        int cols = rows > 0 ? stones[0].Length : 0;
        byte[] cells = new byte[rows * cols];

        for (int r = 0; r < rows; r++)
        {
            for (int c = 0; c < cols; c++)
            {
                if (c < stones[r].Length && stones[r][c] is { State: SorceryStoneState.Ordinary, Color: > 0 } stone)
                {
                    cells[r * cols + c] = (byte)Math.Clamp(stone.Color, 1, 250);
                }
            }
        }

        return new W101FairgroundsMinigameSnapshot(
            SnapshotId: snapshotId,
            ObservedUtcTicks: observedUtcTicks,
            CleanupConfirmed: cleanupConfirmed,
            Game: "SorceryStones",
            RewardDialogOpen: rewardDialogOpen,
            ActivePromptText: activePromptText,
            GridRows: Math.Max(1, rows),
            GridCols: Math.Max(1, cols),
            GridCells: cells);
    }

    internal static W101FairgroundsMinigameSnapshot FromConjurationSlots(
        string snapshotId,
        long observedUtcTicks,
        IReadOnlyList<(int SlotIndex, int? RevealedSymbol, bool Matched)> slots,
        bool cleanupConfirmed = true,
        bool rewardDialogOpen = false,
        string? activePromptText = null)
    {
        ArgumentNullException.ThrowIfNull(slots);
        object[] encoded = slots
            .Select(s => (object)new
            {
                slot_index = s.SlotIndex,
                revealed_symbol = s.RevealedSymbol,
                matched = s.Matched,
            })
            .ToArray();

        return new W101FairgroundsMinigameSnapshot(
            SnapshotId: snapshotId,
            ObservedUtcTicks: observedUtcTicks,
            CleanupConfirmed: cleanupConfirmed,
            Game: "Conjuration",
            RewardDialogOpen: rewardDialogOpen,
            ActivePromptText: activePromptText,
            MemorySlots: encoded);
    }
}
