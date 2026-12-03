using System.Drawing.Imaging;
using System.Runtime.InteropServices;
using System.Text.Json;
using ProjectMaelstrom.Data;

namespace ProjectMaelstrom.Utilities;

/// <summary>
/// Strict calibration model matching <c>games/w101/calib.json</c> (Python <c>perception_calibrator.py</c>)
/// paired with optional normalized UI ROIs from <c>games/w101/hud-calib.json</c>.
/// </summary>
internal sealed record W101ReaderCalib(
    string? LayoutId,
    int[]? HealthMax,
    double PoseGain,
    double PoseDeadband,
    double[]? YawDeg);

internal sealed record W101HudCalibration(
    RectangleF CharacterFooter,
    IReadOnlyList<RectangleF> CharacterSlots,
    RectangleF CharacterPlayButton,
    RectangleF FishingEnergyOrb,
    RectangleF FishingLureSlot0,
    RectangleF FishingPondArea,
    RectangleF FishingRewardDismiss,
    RectangleF SilverChestBoard,
    RectangleF SilverCatchPlayfield,
    RectangleF SilverRewardArea,
    RectangleF PetBoard,
    RectangleF PetSkipSnackButton,
    RectangleF PetFeedSnackButton,
    RectangleF FairgroundsBoard,
    RectangleF FairgroundsPromptBanner,
    RectangleF SpellbookGrid,
    RectangleF SpellbookArchmasteryStrip,
    RectangleF BackpackItemList,
    RectangleF BackpackEquipButton,
    RectangleF BackpackLockButton,
    RectangleF BackpackMoveToBankButton,
    RectangleF BackpackQuickSellButton,
    RectangleF BackpackBazaarSellButton,
    RectangleF BackpackGoldSinkBuyButton,
    GardenCanaryRoiSpec GardenCanaryRoi)
{
    internal static W101HudCalibration Default { get; } = new(
        CharacterFooter: new(0.20f, 0.90f, 0.40f, 0.10f),
        CharacterSlots:
        [
            new(0.12f, 0.22f, 0.14f, 0.10f),
            new(0.12f, 0.34f, 0.14f, 0.10f),
            new(0.12f, 0.46f, 0.14f, 0.10f),
            new(0.12f, 0.58f, 0.14f, 0.10f),
            new(0.12f, 0.70f, 0.14f, 0.10f),
            new(0.12f, 0.82f, 0.14f, 0.10f),
        ],
        CharacterPlayButton: new(0.45f, 0.91f, 0.10f, 0.07f),
        FishingEnergyOrb: new(0.06f, 0.82f, 0.06f, 0.12f),
        FishingLureSlot0: new(0.35f, 0.90f, 0.045f, 0.07f),
        FishingPondArea: new(0.20f, 0.25f, 0.60f, 0.50f),
        FishingRewardDismiss: new(0.44f, 0.78f, 0.12f, 0.07f),
        SilverChestBoard: new(0.30f, 0.22f, 0.40f, 0.56f),
        SilverCatchPlayfield: new(0.28f, 0.20f, 0.44f, 0.62f),
        SilverRewardArea: new(0.40f, 0.74f, 0.20f, 0.10f),
        PetBoard: new(0.26f, 0.18f, 0.48f, 0.64f),
        PetSkipSnackButton: new(0.40f, 0.80f, 0.08f, 0.05f),
        PetFeedSnackButton: new(0.60f, 0.80f, 0.08f, 0.05f),
        FairgroundsBoard: new(0.28f, 0.20f, 0.44f, 0.62f),
        FairgroundsPromptBanner: new(0.25f, 0.08f, 0.50f, 0.14f),
        SpellbookGrid: new(0.22f, 0.20f, 0.56f, 0.58f),
        SpellbookArchmasteryStrip: new(0.44f, 0.15f, 0.28f, 0.06f),
        BackpackItemList: new(0.22f, 0.22f, 0.34f, 0.55f),
        BackpackEquipButton: new(0.30f, 0.80f, 0.07f, 0.045f),
        BackpackLockButton: new(0.38f, 0.80f, 0.05f, 0.045f),
        BackpackMoveToBankButton: new(0.44f, 0.80f, 0.08f, 0.045f),
        BackpackQuickSellButton: new(0.53f, 0.80f, 0.08f, 0.045f),
        BackpackBazaarSellButton: new(0.62f, 0.80f, 0.08f, 0.045f),
        BackpackGoldSinkBuyButton: new(0.62f, 0.74f, 0.08f, 0.045f),
        GardenCanaryRoi: W101GardenCanaryVision.DefaultRoi);
}

internal sealed record W101CharacterSlotState(
    bool CharacterSelectVisible,
    int? ActiveSlotIndex,
    IReadOnlyList<RectangleF> SlotBounds,
    RectangleF PlayButtonBounds);

/// <summary>
/// Deterministic BGRA pixel + ROI observers translating raw client frames and
/// <c>games/&lt;id&gt;/calib.json</c> + <c>hud-calib.json</c> into bounded W101 domain snapshots
/// for Fishing, Silver Chests, Pet Games, Fairgrounds, Character Select, Spellbook Deck Apply,
/// and Inventory Cleanup.
/// </summary>
internal static class W101LiveFrameObservers
{
    private const int MaxCalibBytes = 65536;

    private static readonly HashSet<string> AllowedCalibKeys = new(StringComparer.Ordinal)
    {
        "layout_id", "health_max", "pose_gain", "pose_deadband", "yaw_deg",
    };

    internal static W101ReaderCalib? LoadReaderCalib(string repoRoot, string gameId = "w101")
    {
        if (string.IsNullOrWhiteSpace(repoRoot) || string.IsNullOrWhiteSpace(gameId))
            return null;

        string path = Path.Combine(repoRoot, "games", gameId, "calib.json");
        if (!File.Exists(path))
            return null;

        var info = new FileInfo(path);
        if (info.Length > MaxCalibBytes)
            throw new InvalidDataException("calib.json exceeds maximum allowed size.");

        using var doc = JsonDocument.Parse(File.ReadAllText(path));
        if (doc.RootElement.ValueKind != JsonValueKind.Object)
            throw new InvalidDataException("calib.json must be a JSON object.");

        foreach (var prop in doc.RootElement.EnumerateObject())
        {
            if (!AllowedCalibKeys.Contains(prop.Name))
                throw new InvalidDataException($"Unknown calibration key: {prop.Name}");
        }

        string? layoutId = doc.RootElement.TryGetProperty("layout_id", out var lid) && lid.ValueKind == JsonValueKind.String
            ? lid.GetString()
            : null;
        if (doc.RootElement.TryGetProperty("layout_id", out var lidRaw) && lidRaw.ValueKind is not (JsonValueKind.Null or JsonValueKind.String))
            throw new InvalidDataException("layout_id must be a string.");
        if (layoutId is not null && string.IsNullOrWhiteSpace(layoutId))
            throw new InvalidDataException("layout_id must not be blank.");

        int[]? healthMax = null;
        if (doc.RootElement.TryGetProperty("health_max", out var hm) && hm.ValueKind != JsonValueKind.Null)
        {
            if (hm.ValueKind != JsonValueKind.Array || hm.GetArrayLength() != 2)
                throw new InvalidDataException("health_max must be [min, max].");
            int lo = hm[0].GetInt32();
            int hi = hm[1].GetInt32();
            if (lo > hi)
                throw new InvalidDataException("health_max min exceeds max.");
            healthMax = [lo, hi];
        }

        double poseGain = 1.0;
        if (doc.RootElement.TryGetProperty("pose_gain", out var pg))
        {
            if (pg.ValueKind != JsonValueKind.Number)
                throw new InvalidDataException("pose_gain must be a number.");
            poseGain = pg.GetDouble();
            if (!double.IsFinite(poseGain) || poseGain <= 0)
                throw new InvalidDataException("pose_gain must be finite and > 0.");
        }

        double poseDeadband = 0.01;
        if (doc.RootElement.TryGetProperty("pose_deadband", out var pd))
        {
            if (pd.ValueKind != JsonValueKind.Number)
                throw new InvalidDataException("pose_deadband must be a number.");
            poseDeadband = pd.GetDouble();
            if (!double.IsFinite(poseDeadband) || poseDeadband < 0)
                throw new InvalidDataException("pose_deadband must be finite and >= 0.");
        }

        double[]? yawDeg = null;
        if (doc.RootElement.TryGetProperty("yaw_deg", out var yd) && yd.ValueKind != JsonValueKind.Null)
        {
            if (yd.ValueKind != JsonValueKind.Array || yd.GetArrayLength() != 2)
                throw new InvalidDataException("yaw_deg must be [min, max].");
            double yLo = yd[0].GetDouble();
            double yHi = yd[1].GetDouble();
            if (!double.IsFinite(yLo) || !double.IsFinite(yHi) || yLo > yHi)
                throw new InvalidDataException("yaw_deg range is invalid.");
            yawDeg = [yLo, yHi];
        }

        return new W101ReaderCalib(layoutId, healthMax, poseGain, poseDeadband, yawDeg);
    }

    internal static W101HudCalibration LoadHudCalibration(string? repoRoot, string gameId = "w101")
    {
        var def = W101HudCalibration.Default;
        if (string.IsNullOrWhiteSpace(repoRoot) || string.IsNullOrWhiteSpace(gameId))
            return def;

        string path = Path.Combine(repoRoot, "games", gameId, "hud-calib.json");
        if (!File.Exists(path))
            return def;

        try
        {
            using var doc = JsonDocument.Parse(File.ReadAllText(path));
            var root = doc.RootElement;
            if (root.ValueKind != JsonValueKind.Object)
                return def;

            RectangleF Rect(string section, string field, RectangleF fallback)
            {
                if (!root.TryGetProperty(section, out var sec) || sec.ValueKind != JsonValueKind.Object)
                    return fallback;
                if (!sec.TryGetProperty(field, out var r) || r.ValueKind != JsonValueKind.Object)
                    return fallback;
                if (r.TryGetProperty("x", out var x) && r.TryGetProperty("y", out var y) &&
                    r.TryGetProperty("width", out var w) && r.TryGetProperty("height", out var h))
                {
                    return new RectangleF((float)x.GetDouble(), (float)y.GetDouble(), (float)w.GetDouble(), (float)h.GetDouble());
                }
                return fallback;
            }

            IReadOnlyList<RectangleF> slots = def.CharacterSlots;
            if (root.TryGetProperty("characterSelect", out var cs) &&
                cs.TryGetProperty("slotCenters", out var scEl) &&
                scEl.ValueKind == JsonValueKind.Array &&
                scEl.GetArrayLength() > 0)
            {
                var parsedSlots = new List<RectangleF>();
                foreach (var item in scEl.EnumerateArray())
                {
                    if (item.TryGetProperty("x", out var x) && item.TryGetProperty("y", out var y) &&
                        item.TryGetProperty("width", out var w) && item.TryGetProperty("height", out var h))
                    {
                        parsedSlots.Add(new RectangleF((float)x.GetDouble(), (float)y.GetDouble(), (float)w.GetDouble(), (float)h.GetDouble()));
                    }
                }
                if (parsedSlots.Count > 0)
                    slots = parsedSlots;
            }

            return new W101HudCalibration(
                CharacterFooter: Rect("characterSelect", "footer", def.CharacterFooter),
                CharacterSlots: slots,
                CharacterPlayButton: Rect("characterSelect", "playButton", def.CharacterPlayButton),
                FishingEnergyOrb: Rect("fishing", "energyOrb", def.FishingEnergyOrb),
                FishingLureSlot0: Rect("fishing", "lureHotbarSlot0", def.FishingLureSlot0),
                FishingPondArea: Rect("fishing", "pondScanArea", def.FishingPondArea),
                FishingRewardDismiss: Rect("fishing", "rewardDismissArea", def.FishingRewardDismiss),
                SilverChestBoard: Rect("silverChest", "board", def.SilverChestBoard),
                SilverCatchPlayfield: Rect("silverChest", "catchPlayfield", def.SilverCatchPlayfield),
                SilverRewardArea: Rect("silverChest", "rewardArea", def.SilverRewardArea),
                PetBoard: Rect("petGames", "board", def.PetBoard),
                PetSkipSnackButton: Rect("petGames", "skipSnackButton", def.PetSkipSnackButton),
                PetFeedSnackButton: Rect("petGames", "feedSnackButton", def.PetFeedSnackButton),
                FairgroundsBoard: Rect("fairgrounds", "board", def.FairgroundsBoard),
                FairgroundsPromptBanner: Rect("fairgrounds", "promptBanner", def.FairgroundsPromptBanner),
                SpellbookGrid: Rect("spellbook", "deckGrid", def.SpellbookGrid),
                SpellbookArchmasteryStrip: Rect("spellbook", "archmasteryStrip", def.SpellbookArchmasteryStrip),
                BackpackItemList: Rect("backpack", "itemListArea", def.BackpackItemList),
                BackpackEquipButton: Rect("backpack", "equipButton", def.BackpackEquipButton),
                BackpackLockButton: Rect("backpack", "lockButton", def.BackpackLockButton),
                BackpackMoveToBankButton: Rect("backpack", "moveToBankButton", def.BackpackMoveToBankButton),
                BackpackQuickSellButton: Rect("backpack", "quickSellButton", def.BackpackQuickSellButton),
                BackpackBazaarSellButton: Rect("backpack", "bazaarSellButton", def.BackpackBazaarSellButton),
                BackpackGoldSinkBuyButton: Rect("backpack", "goldSinkBuyButton", def.BackpackGoldSinkBuyButton),
                GardenCanaryRoi: new GardenCanaryRoiSpec(
                    Rect("gardenCanary", "progressBarRoi", def.GardenCanaryRoi.ProgressBarRoi),
                    Rect("gardenCanary", "needBadgeStripRoi", def.GardenCanaryRoi.NeedBadgeStripRoi)));
        }
        catch
        {
            return def;
        }
    }

    internal static (byte[] Bgra, int Width, int Height) ExtractBgra(Bitmap frame)
    {
        ArgumentNullException.ThrowIfNull(frame);
        var locked = frame.LockBits(
            new Rectangle(Point.Empty, frame.Size),
            ImageLockMode.ReadOnly,
            PixelFormat.Format32bppArgb);
        try
        {
            int rowBytes = frame.Width * 4;
            byte[] bgra = new byte[rowBytes * frame.Height];
            for (int y = 0; y < frame.Height; y++)
                Marshal.Copy(IntPtr.Add(locked.Scan0, y * locked.Stride), bgra, y * rowBytes, rowBytes);
            return (bgra, frame.Width, frame.Height);
        }
        finally
        {
            frame.UnlockBits(locked);
        }
    }

    internal static W101CharacterSlotState InspectCharacterSelectBgra(
        byte[] bgra,
        int width,
        int height,
        W101HudCalibration? calib = null,
        PetDanceMenuWord[]? footerWords = null)
    {
        var hud = calib ?? W101HudCalibration.Default;
        bool visible = footerWords is not null &&
            W101CharacterSelectionVision.IsVisible(new Size(width, height), footerWords);

        // Identify the active slot card by highest gold/amber selection border saturation across configured slots.
        int? activeIdx = null;
        double bestGoldScore = 0.08;
        for (int i = 0; i < hud.CharacterSlots.Count; i++)
        {
            double goldFraction = MeasureColorFraction(
                bgra, width, height, hud.CharacterSlots[i],
                (b, g, r) => r >= 180 && g >= 145 && b <= 95);
            if (goldFraction > bestGoldScore)
            {
                bestGoldScore = goldFraction;
                activeIdx = i;
            }
        }

        return new W101CharacterSlotState(visible, activeIdx, hud.CharacterSlots, hud.CharacterPlayButton);
    }

    internal static W101FishingSnapshot InspectFishingBgra(
        byte[] bgra,
        int width,
        int height,
        string snapshotId,
        long observedUtcTicks,
        W101AcousticSplashListener? acoustic = null,
        W101HudCalibration? calib = null,
        string? activePromptText = null,
        double nowMs = 0)
    {
        var hud = calib ?? W101HudCalibration.Default;

        // 1. Estimate fishing energy from emerald/cyan orb fill height.
        double orbFill = MeasureVerticalFillFraction(
            bgra, width, height, hud.FishingEnergyOrb,
            (b, g, r) => g >= 110 && (b >= 70 || r <= 120));
        int estEnergy = Math.Clamp((int)Math.Round(orbFill * 100.0), 0, 130);

        // 2. Detect bright gold outline/fill on hotbar lure slot 0 -> lureArmed.
        double lureGold = MeasureColorFraction(
            bgra, width, height, hud.FishingLureSlot0,
            (b, g, r) => r >= 185 && g >= 150 && b <= 95);
        bool lureArmed = lureGold >= 0.14;

        // 3. Scan pond ROI for bright glowing fish silhouettes or ripples and reward banner.
        var fishCandidates = FindCentroidsInGrid(
            bgra, width, height, hud.FishingPondArea, cols: 6, rows: 4,
            (b, g, r) => (r >= 175 && g >= 175 && b >= 140) || (b >= 190 && g >= 175 && r <= 120),
            minFraction: 0.08, maxCount: 6);

        double rewardGold = MeasureColorFraction(
            bgra, width, height, hud.FishingRewardDismiss,
            (b, g, r) => r >= 170 && g >= 140 && b <= 90);
        bool rewardOpen = rewardGold >= 0.22;

        double? splashTs = acoustic?.ConsumeSplashIfRecent(nowMs > 0 ? nowMs : Environment.TickCount64, maxAgeMs: 250);
        bool waiting = lureArmed && splashTs is null && !rewardOpen;

        using var pondDoc = JsonDocument.Parse(JsonSerializer.Serialize(new
        {
            center_x = 0.0,
            center_y = 0.0,
            center_z = 0.0,
            radius = 250.0,
            observed_area = hud.FishingPondArea,
        }));
        using var fishDoc = JsonDocument.Parse(JsonSerializer.Serialize(
            fishCandidates.Select((pt, idx) => new
            {
                fish_id = $"vis-fish-{idx}",
                school = "Balance",
                x = (pt.Nx - 0.5) * 320.0,
                y = (0.5 - pt.Ny) * 240.0,
                z = 0.0,
                heading_rad = 0.0,
                speed = 20.0,
            })));

        return new W101FishingSnapshot(
            SnapshotId: snapshotId,
            ObservedUtcTicks: observedUtcTicks,
            CleanupConfirmed: true,
            CurrentEnergy: estEnergy,
            LureArmed: lureArmed,
            WaitingForBite: waiting,
            SplashCueTimestampMs: splashTs,
            RewardDialogOpen: rewardOpen,
            ActivePromptText: activePromptText,
            PondJson: pondDoc.RootElement.Clone(),
            ObservedFishJson: fishDoc.RootElement.Clone(),
            ProjectCastToViewport: pos =>
            {
                float nx = Math.Clamp((float)(pos.X / 320.0 + 0.5), hud.FishingPondArea.Left, hud.FishingPondArea.Right);
                float ny = Math.Clamp((float)(0.5 - pos.Y / 240.0), hud.FishingPondArea.Top, hud.FishingPondArea.Bottom);
                return new RectangleF(Math.Max(0.05f, nx - 0.02f), Math.Max(0.05f, ny - 0.02f), 0.04f, 0.04f);
            });
    }

    internal static W101SilverChestSnapshot InspectSilverChestBgra(
        byte[] bgra,
        int width,
        int height,
        string snapshotId,
        long observedUtcTicks,
        string puzzleType = "ShockALock",
        int failuresSoFar = 0,
        W101HudCalibration? calib = null,
        string? activePromptText = null)
    {
        var hud = calib ?? W101HudCalibration.Default;
        bool rewardOpen = MeasureColorFraction(
            bgra, width, height, hud.SilverRewardArea,
            (b, g, r) => r >= 180 && g >= 150 && b <= 90) >= 0.25;

        if (string.Equals(puzzleType, "CatchAKey", StringComparison.OrdinalIgnoreCase))
        {
            // Bottom band -> basket X; upper band -> gold keys (kind="Key") & dark crimson bombs (kind="Bomb").
            var bottomBand = new RectangleF(hud.SilverCatchPlayfield.Left, hud.SilverCatchPlayfield.Bottom - 0.08f, hud.SilverCatchPlayfield.Width, 0.08f);
            var basketPts = FindCentroidsInGrid(bgra, width, height, bottomBand, 8, 1,
                (b, g, r) => r >= 150 && g >= 110 && b <= 110, 0.12, 1);
            double basketX = basketPts.Count > 0 ? basketPts[0].Nx : 0.5;

            var upperBand = new RectangleF(hud.SilverCatchPlayfield.Left, hud.SilverCatchPlayfield.Top, hud.SilverCatchPlayfield.Width, hud.SilverCatchPlayfield.Height * 0.78f);
            var keyPts = FindCentroidsInGrid(bgra, width, height, upperBand, 8, 6,
                (b, g, r) => r >= 180 && g >= 155 && b <= 95, 0.10, 4);
            var bombPts = FindCentroidsInGrid(bgra, width, height, upperBand, 8, 6,
                (b, g, r) => r >= 135 && g <= 65 && b <= 65, 0.10, 4);

            var falling = keyPts.Select(p => (object)new { kind = "Key", x = p.Nx, y = p.Ny })
                .Concat(bombPts.Select(p => (object)new { kind = "Bomb", x = p.Nx, y = p.Ny }))
                .ToArray();
            using var fallingDoc = JsonDocument.Parse(JsonSerializer.Serialize(falling));
            return new W101SilverChestSnapshot(
                SnapshotId: snapshotId,
                ObservedUtcTicks: observedUtcTicks,
                CleanupConfirmed: true,
                ChestUiOpen: true,
                RewardDialogOpen: rewardOpen,
                PuzzleType: "CatchAKey",
                FailuresSoFar: failuresSoFar,
                ActivePromptText: activePromptText,
                BasketX: basketX,
                FallingItemsJson: fallingDoc.RootElement.Clone());
        }

        // ShockALock 6x6 conduit board classification
        const int rows = 6, cols = 6;
        var tiles = new List<object>(rows * cols);
        var bounds = new Dictionary<(int Row, int Col), RectangleF>();
        float cw = hud.SilverChestBoard.Width / cols;
        float ch = hud.SilverChestBoard.Height / rows;

        for (int r = 0; r < rows; r++)
        {
            for (int c = 0; c < cols; c++)
            {
                var cellRect = new RectangleF(hud.SilverChestBoard.Left + c * cw, hud.SilverChestBoard.Top + r * ch, cw, ch);
                bounds[(r, c)] = cellRect;
                double cyanLit = MeasureColorFraction(bgra, width, height, cellRect, (b, g, red) => b >= 165 && g >= 155 && red <= 125);
                double goldEnd = MeasureColorFraction(bgra, width, height, cellRect, (b, g, red) => red >= 180 && g >= 150 && b <= 90);
                double darkBlocked = MeasureColorFraction(bgra, width, height, cellRect, (b, g, red) => red <= 40 && g <= 40 && b <= 45);

                string tileKind = goldEnd >= 0.18
                    ? (c == 0 ? "Source" : "Sink")
                    : darkBlocked >= 0.72
                        ? "Blocked"
                        : cyanLit >= 0.12
                            ? "Powered"
                            : "Rotatable";

                tiles.Add(new { row = r, col = c, kind = tileKind });
            }
        }

        using var gridDoc = JsonDocument.Parse(JsonSerializer.Serialize(new { rows, cols, tiles }));
        return new W101SilverChestSnapshot(
            SnapshotId: snapshotId,
            ObservedUtcTicks: observedUtcTicks,
            CleanupConfirmed: true,
            ChestUiOpen: true,
            RewardDialogOpen: rewardOpen,
            PuzzleType: "ShockALock",
            FailuresSoFar: failuresSoFar,
            ActivePromptText: activePromptText,
            ShockALockGridJson: gridDoc.RootElement.Clone(),
            TileBounds: bounds);
    }

    internal static W101PetGameSnapshot InspectPetGameBgra(
        byte[] bgra,
        int width,
        int height,
        string game,
        int currentEnergy,
        string snapshotId,
        long observedUtcTicks,
        W101HudCalibration? calib = null,
        string? activePromptText = null)
    {
        var hud = calib ?? W101HudCalibration.Default;
        bool rewardOpen = MeasureColorFraction(
            bgra, width, height, hud.PetSkipSnackButton,
            (b, g, r) => r >= 165 && g >= 135 && b <= 95) >= 0.18;

        if (string.Equals(game, "GobblerDrop", StringComparison.OrdinalIgnoreCase))
        {
            var basketBand = new RectangleF(hud.PetBoard.Left, hud.PetBoard.Bottom - 0.10f, hud.PetBoard.Width, 0.10f);
            var basket = FindCentroidsInGrid(bgra, width, height, basketBand, 8, 1,
                (b, g, r) => b >= 145 && g >= 110, 0.10, 1);
            var upperBand = new RectangleF(hud.PetBoard.Left, hud.PetBoard.Top, hud.PetBoard.Width, hud.PetBoard.Height * 0.78f);
            var snacks = FindCentroidsInGrid(bgra, width, height, upperBand, 8, 6,
                (b, g, r) => (g >= 150 && r >= 130 && b <= 110) || (r >= 180 && g >= 140 && b <= 90), 0.08, 6);
            var hazards = FindCentroidsInGrid(bgra, width, height, upperBand, 8, 6,
                (b, g, r) => r >= 145 && g <= 65 && b <= 65, 0.08, 4);

            var falling = snacks.Select(p => (object)new { kind = "Snack", x = p.Nx, y = p.Ny })
                .Concat(hazards.Select(p => (object)new { kind = "Anvil", x = p.Nx, y = p.Ny }))
                .ToArray();

            return new W101PetGameSnapshot(
                SnapshotId: snapshotId,
                ObservedUtcTicks: observedUtcTicks,
                CleanupConfirmed: true,
                Game: "GobblerDrop",
                CurrentEnergy: currentEnergy,
                RewardDialogOpen: rewardOpen,
                ActivePromptText: activePromptText,
                BasketX: basket.Count > 0 ? basket[0].Nx : 0.5,
                FallingItems: falling);
        }

        if (string.Equals(game, "CannonGame", StringComparison.OrdinalIgnoreCase))
        {
            var targets = FindCentroidsInGrid(bgra, width, height, hud.PetBoard, 8, 6,
                (b, g, r) => r >= 170 && g >= 70 && b <= 90, 0.09, 3);
            double[]? firstTarget = targets.Count > 0 ? [targets[0].Nx, targets[0].Ny] : null;
            return new W101PetGameSnapshot(
                SnapshotId: snapshotId,
                ObservedUtcTicks: observedUtcTicks,
                CleanupConfirmed: true,
                Game: "CannonGame",
                CurrentEnergy: currentEnergy,
                RewardDialogOpen: rewardOpen,
                ActivePromptText: activePromptText,
                CannonOrigin: [hud.PetBoard.Left + 0.06, hud.PetBoard.Bottom - 0.06],
                CannonTarget: firstTarget,
                CannonTargetsRemaining: targets.Count);
        }

        // Default MazeGame 9x9 grid classification
        const int mazeW = 9, mazeH = 9;
        var walls = new List<int[]>();
        var snacksGrid = new List<int[]>();
        var ghosts = new List<int[]>();
        int[] player = [4, 4];
        double bestPlayer = 0.08;
        float cw = hud.PetBoard.Width / mazeW;
        float ch = hud.PetBoard.Height / mazeH;

        for (int r = 0; r < mazeH; r++)
        {
            for (int c = 0; c < mazeW; c++)
            {
                var cell = new RectangleF(hud.PetBoard.Left + c * cw, hud.PetBoard.Top + r * ch, cw, ch);
                double wallFrac = MeasureColorFraction(bgra, width, height, cell, (b, g, red) => red <= 65 && g >= 70 && b <= 75);
                double playerFrac = MeasureColorFraction(bgra, width, height, cell, (b, g, red) => b >= 170 && g >= 140 && red <= 120);
                double ghostFrac = MeasureColorFraction(bgra, width, height, cell, (b, g, red) => red >= 160 && g <= 80 && b >= 120);
                double snackFrac = MeasureColorFraction(bgra, width, height, cell, (b, g, red) => red >= 185 && g >= 165 && b <= 90);

                if (playerFrac > bestPlayer)
                {
                    bestPlayer = playerFrac;
                    player = [c, r];
                }
                else if (wallFrac >= 0.45)
                {
                    walls.Add([c, r]);
                }
                else if (ghostFrac >= 0.14)
                {
                    ghosts.Add([c, r]);
                }
                else if (snackFrac >= 0.14)
                {
                    snacksGrid.Add([c, r]);
                }
            }
        }

        return new W101PetGameSnapshot(
            SnapshotId: snapshotId,
            ObservedUtcTicks: observedUtcTicks,
            CleanupConfirmed: true,
            Game: string.IsNullOrWhiteSpace(game) ? "MazeGame" : game,
            CurrentEnergy: currentEnergy,
            RewardDialogOpen: rewardOpen,
            ActivePromptText: activePromptText,
            MazeWidth: mazeW,
            MazeHeight: mazeH,
            MazePlayer: player,
            MazeGhosts: ghosts,
            MazeSnacks: snacksGrid,
            MazeWalls: walls);
    }

    internal static W101FairgroundsMinigameSnapshot InspectFairgroundsBgra(
        byte[] bgra,
        int width,
        int height,
        string game,
        string snapshotId,
        long observedUtcTicks,
        W101HudCalibration? calib = null,
        string? activePromptText = null)
    {
        var hud = calib ?? W101HudCalibration.Default;
        bool rewardOpen = MeasureColorFraction(
            bgra, width, height, new RectangleF(hud.FairgroundsBoard.Left + 0.10f, hud.FairgroundsBoard.Bottom - 0.10f, 0.24f, 0.08f),
            (b, g, r) => r >= 180 && g >= 150 && b <= 95) >= 0.25;

        if (string.Equals(game, "DuelingDiego", StringComparison.OrdinalIgnoreCase))
        {
            var laneRect = new RectangleF(hud.FairgroundsBoard.Left + 0.12f, hud.FairgroundsBoard.Top + 0.22f, hud.FairgroundsBoard.Width - 0.14f, hud.FairgroundsBoard.Height * 0.48f);
            var barrelsLow = FindCentroidsInGrid(bgra, width, height,
                new RectangleF(laneRect.Left, laneRect.Top + laneRect.Height * 0.55f, laneRect.Width, laneRect.Height * 0.45f),
                10, 2, (b, g, r) => r >= 145 && g >= 95 && b <= 75, 0.10, 2);
            var guards = FindCentroidsInGrid(bgra, width, height, laneRect, 10, 3,
                (b, g, r) => r >= 165 && g <= 75 && b <= 75, 0.10, 2);

            double? hazardDist = barrelsLow.Count > 0 ? Math.Max(0.0, barrelsLow[0].Nx - laneRect.Left) : null;
            bool enemyBlocking = guards.Count > 0 && guards[0].Nx - laneRect.Left < 0.22;
            return new W101FairgroundsMinigameSnapshot(
                SnapshotId: snapshotId,
                ObservedUtcTicks: observedUtcTicks,
                CleanupConfirmed: true,
                Game: "DuelingDiego",
                RewardDialogOpen: rewardOpen,
                ActivePromptText: activePromptText,
                DiegoHazardDist: hazardDist,
                DiegoHazardIsLow: barrelsLow.Count > 0,
                DiegoEnemyBlocking: enemyBlocking);
        }

        if (string.Equals(game, "SkullRiders", StringComparison.OrdinalIgnoreCase))
        {
            var leftBand = new RectangleF(hud.FairgroundsBoard.Left, hud.FairgroundsBoard.Top, 0.10f, hud.FairgroundsBoard.Height);
            var rider = FindCentroidsInGrid(bgra, width, height, leftBand, 1, 8, (b, g, r) => b >= 160 && g >= 140 && r <= 120, 0.08, 1);
            var rightBand = new RectangleF(hud.FairgroundsBoard.Left + 0.12f, hud.FairgroundsBoard.Top, hud.FairgroundsBoard.Width - 0.12f, hud.FairgroundsBoard.Height);
            var skulls = FindCentroidsInGrid(bgra, width, height, rightBand, 6, 8, (b, g, r) => r >= 185 && g >= 185 && b >= 175, 0.08, 2);
            var spikes = FindCentroidsInGrid(bgra, width, height, rightBand, 6, 8, (b, g, r) => r >= 160 && g <= 70 && b <= 70, 0.08, 2);

            return new W101FairgroundsMinigameSnapshot(
                SnapshotId: snapshotId,
                ObservedUtcTicks: observedUtcTicks,
                CleanupConfirmed: true,
                Game: "SkullRiders",
                RewardDialogOpen: rewardOpen,
                ActivePromptText: activePromptText,
                RiderY: rider.Count > 0 ? rider[0].Ny : 0.5,
                RiderTargetY: skulls.Count > 0 ? skulls[0].Ny : null,
                RiderObstacleY: spikes.Count > 0 ? spikes[0].Ny : null,
                RiderFireReady: true);
        }

        if (string.Equals(game, "Conjuration", StringComparison.OrdinalIgnoreCase))
        {
            const int rows = 3, cols = 4;
            float cw = hud.FairgroundsBoard.Width / cols;
            float ch = hud.FairgroundsBoard.Height / rows;
            var slots = new List<(int SlotIndex, int? RevealedSymbol, bool Matched)>(rows * cols);
            for (int r = 0; r < rows; r++)
            {
                for (int c = 0; c < cols; c++)
                {
                    int idx = r * cols + c;
                    var cell = new RectangleF(hud.FairgroundsBoard.Left + c * cw, hud.FairgroundsBoard.Top + r * ch, cw, ch);
                    int? sig = ClassifyDominantPaletteSymbol(bgra, width, height, cell);
                    bool matched = MeasureColorFraction(bgra, width, height, cell, (b, g, red) => red <= 45 && g <= 45 && b <= 55) >= 0.78;
                    slots.Add((idx, matched ? null : sig, matched));
                }
            }

            return W101FairgroundsVisionBridge.FromConjurationSlots(
                snapshotId, observedUtcTicks, slots, true, rewardOpen, activePromptText);
        }

        // Generic quantized 8x8 color board (PotionMotion / SorceryStones / DoodleDug / ChooChooZoo / HotShots)
        const int gRows = 8, gCols = 8;
        var cells = new byte[gRows * gCols];
        float bw = hud.FairgroundsBoard.Width / gCols;
        float bh = hud.FairgroundsBoard.Height / gRows;
        var gems = new List<int[]>();
        var hazards = new List<int[]>();
        var walls = new List<int[]>();
        int[] player = [4, 4];

        for (int r = 0; r < gRows; r++)
        {
            for (int c = 0; c < gCols; c++)
            {
                var cell = new RectangleF(hud.FairgroundsBoard.Left + c * bw, hud.FairgroundsBoard.Top + r * bh, bw, bh);
                int sym = ClassifyDominantPaletteSymbol(bgra, width, height, cell) ?? 0;
                cells[r * gCols + c] = (byte)sym;
                if (sym == 1) hazards.Add([c, r]);
                else if (sym == 2) walls.Add([c, r]);
                else if (sym == 3) player = [c, r];
                else if (sym >= 4) gems.Add([c, r]);
            }
        }

        if (string.Equals(game, "DoodleDug", StringComparison.OrdinalIgnoreCase))
        {
            return new W101FairgroundsMinigameSnapshot(
                SnapshotId: snapshotId,
                ObservedUtcTicks: observedUtcTicks,
                CleanupConfirmed: true,
                Game: "DoodleDug",
                RewardDialogOpen: rewardOpen,
                ActivePromptText: activePromptText,
                DoodlePlayer: player,
                DoodleGems: gems,
                DoodleHazards: hazards,
                DoodleWalls: walls);
        }

        if (string.Equals(game, "HotShots", StringComparison.OrdinalIgnoreCase))
        {
            var targets = FindCentroidsInGrid(bgra, width, height, hud.FairgroundsBoard, 8, 6,
                (b, g, r) => r >= 180 && g >= 115 && b <= 90, 0.08, 3);
            return new W101FairgroundsMinigameSnapshot(
                SnapshotId: snapshotId,
                ObservedUtcTicks: observedUtcTicks,
                CleanupConfirmed: true,
                Game: "HotShots",
                RewardDialogOpen: rewardOpen,
                ActivePromptText: activePromptText,
                HotShotsOrigin: [0.5, 0.85],
                HotShotsTargets: targets.Select(t => (object)new { x = t.Nx, y = t.Ny }).ToArray());
        }

        if (string.Equals(game, "ChooChooZoo", StringComparison.OrdinalIgnoreCase))
        {
            var gap = gems.FirstOrDefault() ?? [3, 3];
            return new W101FairgroundsMinigameSnapshot(
                SnapshotId: snapshotId,
                ObservedUtcTicks: observedUtcTicks,
                CleanupConfirmed: true,
                Game: "ChooChooZoo",
                RewardDialogOpen: rewardOpen,
                ActivePromptText: activePromptText,
                ChooTargetTile: gap,
                ChooPathClear: true);
        }

        return new W101FairgroundsMinigameSnapshot(
            SnapshotId: snapshotId,
            ObservedUtcTicks: observedUtcTicks,
            CleanupConfirmed: true,
            Game: string.IsNullOrWhiteSpace(game) ? "PotionMotion" : game,
            RewardDialogOpen: rewardOpen,
            ActivePromptText: activePromptText,
            GridRows: gRows,
            GridCols: gCols,
            GridCells: cells);
    }

    internal static W101DeckUiSnapshot InspectDeckUiBgra(
        byte[] bgra,
        int width,
        int height,
        string snapshotId,
        long observedUtcTicks,
        W101HudCalibration? calib = null,
        IReadOnlyList<W101DeckUiCardSlot>? knownSlots = null)
    {
        var hud = calib ?? W101HudCalibration.Default;
        double parchmentFrac = MeasureColorFraction(
            bgra, width, height, hud.SpellbookGrid,
            (b, g, r) => r >= 170 && g >= 145 && b >= 100);
        bool spellbookOpen = parchmentFrac >= 0.15;

        string[] schools = ["Fire", "Ice", "Storm", "Myth", "Life", "Death", "Balance"];
        var pipButtons = new Dictionary<string, RectangleF>(StringComparer.OrdinalIgnoreCase);
        float pw = hud.SpellbookArchmasteryStrip.Width / schools.Length;
        for (int i = 0; i < schools.Length; i++)
        {
            pipButtons[schools[i]] = new RectangleF(
                hud.SpellbookArchmasteryStrip.Left + i * pw,
                hud.SpellbookArchmasteryStrip.Top,
                pw,
                hud.SpellbookArchmasteryStrip.Height);
        }

        return new W101DeckUiSnapshot(
            Id: snapshotId,
            ObservedUtcTicks: observedUtcTicks,
            CleanupConfirmed: true,
            SpellbookOpen: spellbookOpen,
            ActiveArchmasterySchool: null,
            Cards: knownSlots ?? [],
            ArchmasteryPipButtons: pipButtons);
    }

    internal static W101InventoryUiSnapshot InspectInventoryUiBgra(
        byte[] bgra,
        int width,
        int height,
        string snapshotId,
        long observedUtcTicks,
        int currentGold,
        int maxGold,
        int backpackCapacity,
        bool bazaarAccessible,
        IReadOnlyList<W101InventoryUiItem> items,
        W101HudCalibration? calib = null,
        bool goldObservedFromScreen = false)
    {
        var hud = calib ?? W101HudCalibration.Default;
        bool backpackOpen = MeasureColorFraction(
            bgra, width, height, hud.BackpackItemList,
            (b, g, r) => r >= 120 && g >= 95 && b >= 65) >= 0.15;

        var rawSnapshot = new W101InventoryUiSnapshot(
            Id: snapshotId,
            ObservedUtcTicks: observedUtcTicks,
            CleanupConfirmed: true,
            BackpackOpen: backpackOpen,
            CurrentGold: currentGold,
            MaxGold: maxGold,
            BackpackCapacity: backpackCapacity,
            BazaarAccessible: bazaarAccessible,
            Items: items,
            FrameBgra: bgra,
            FrameWidth: width,
            FrameHeight: height,
            EquipButtonBounds: hud.BackpackEquipButton,
            LockButtonBounds: hud.BackpackLockButton,
            MoveToBankButtonBounds: hud.BackpackMoveToBankButton,
            QuickSellButtonBounds: hud.BackpackQuickSellButton,
            BazaarSellButtonBounds: hud.BackpackBazaarSellButton,
            GoldSinkBuyButtonBounds: hud.BackpackGoldSinkBuyButton,
            GoldObservedFromScreen: goldObservedFromScreen);

        var corroborated = W101InventoryCleanupOperation.CorroborateLocksWithVision(rawSnapshot);
        return rawSnapshot with { Items = corroborated };
    }

    private static double MeasureColorFraction(
        byte[] bgra,
        int width,
        int height,
        RectangleF normRect,
        Func<byte, byte, byte, bool> predicate)
    {
        var px = ToPixelRect(normRect, width, height);
        if (px.Width <= 0 || px.Height <= 0)
            return 0.0;

        int total = 0, hits = 0;
        for (int y = px.Top; y < px.Bottom; y += 2)
        {
            for (int x = px.Left; x < px.Right; x += 2)
            {
                int idx = (y * width + x) * 4;
                if (idx + 2 >= bgra.Length)
                    continue;
                total++;
                if (predicate(bgra[idx], bgra[idx + 1], bgra[idx + 2]))
                    hits++;
            }
        }
        return total == 0 ? 0.0 : (double)hits / total;
    }

    private static double MeasureVerticalFillFraction(
        byte[] bgra,
        int width,
        int height,
        RectangleF normRect,
        Func<byte, byte, byte, bool> predicate)
    {
        var px = ToPixelRect(normRect, width, height);
        if (px.Width <= 0 || px.Height <= 0)
            return 0.0;

        int filledRows = 0, totalRows = 0;
        for (int y = px.Top; y < px.Bottom; y += 2)
        {
            totalRows++;
            int rowHits = 0, rowCols = 0;
            for (int x = px.Left; x < px.Right; x += 2)
            {
                int idx = (y * width + x) * 4;
                if (idx + 2 >= bgra.Length)
                    continue;
                rowCols++;
                if (predicate(bgra[idx], bgra[idx + 1], bgra[idx + 2]))
                    rowHits++;
            }
            if (rowCols > 0 && rowHits * 3 >= rowCols)
                filledRows++;
        }
        return totalRows == 0 ? 0.0 : (double)filledRows / totalRows;
    }

    private static List<(double Nx, double Ny)> FindCentroidsInGrid(
        byte[] bgra,
        int width,
        int height,
        RectangleF normArea,
        int cols,
        int rows,
        Func<byte, byte, byte, bool> predicate,
        double minFraction,
        int maxCount)
    {
        var result = new List<(double Nx, double Ny)>();
        float cw = normArea.Width / Math.Max(1, cols);
        float ch = normArea.Height / Math.Max(1, rows);
        for (int r = 0; r < rows; r++)
        {
            for (int c = 0; c < cols; c++)
            {
                var cell = new RectangleF(normArea.Left + c * cw, normArea.Top + r * ch, cw, ch);
                if (MeasureColorFraction(bgra, width, height, cell, predicate) >= minFraction)
                {
                    result.Add((cell.Left + cw * 0.5, cell.Top + ch * 0.5));
                    if (result.Count >= maxCount)
                        return result;
                }
            }
        }
        return result;
    }

    private static int? ClassifyDominantPaletteSymbol(byte[] bgra, int width, int height, RectangleF cell)
    {
        var px = ToPixelRect(cell, width, height);
        if (px.Width <= 0 || px.Height <= 0)
            return null;

        long sumR = 0, sumG = 0, sumB = 0;
        int count = 0;
        for (int y = px.Top; y < px.Bottom; y += 2)
        {
            for (int x = px.Left; x < px.Right; x += 2)
            {
                int idx = (y * width + x) * 4;
                if (idx + 2 >= bgra.Length)
                    continue;
                sumB += bgra[idx];
                sumG += bgra[idx + 1];
                sumR += bgra[idx + 2];
                count++;
            }
        }
        if (count == 0)
            return null;

        byte r = (byte)(sumR / count);
        byte g = (byte)(sumG / count);
        byte b = (byte)(sumB / count);
        if (r < 45 && g < 45 && b < 45) return null;
        if (r > g + 45 && r > b + 45) return 1; // Red
        if (g > r + 35 && g > b + 35) return 5; // Green
        if (b > r + 35 && b > g + 20) return 7; // Blue
        if (r >= 175 && g >= 165 && b < 110) return 3; // Yellow/Gold
        if (r >= 150 && b >= 145 && g < 120) return 8; // Purple
        if (b >= 165 && g >= 165 && r < 110) return 6; // Cyan
        return 2;
    }

    private static Rectangle ToPixelRect(RectangleF norm, int width, int height)
    {
        int x1 = Math.Clamp((int)Math.Floor(norm.Left * width), 0, Math.Max(0, width - 1));
        int y1 = Math.Clamp((int)Math.Floor(norm.Top * height), 0, Math.Max(0, height - 1));
        int x2 = Math.Clamp((int)Math.Ceiling(norm.Right * width), x1, width);
        int y2 = Math.Clamp((int)Math.Ceiling(norm.Bottom * height), y1, height);
        return Rectangle.FromLTRB(x1, y1, x2, y2);
    }
}
