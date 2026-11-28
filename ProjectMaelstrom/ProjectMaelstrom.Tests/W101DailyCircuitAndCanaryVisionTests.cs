using System.Drawing;
using System.Text.Json;
using ProjectMaelstrom.Data;
using ProjectMaelstrom.Routing;
using ProjectMaelstrom.Utilities;

namespace ProjectMaelstrom.Tests;

public sealed class W101DailyCircuitAndCanaryVisionTests : IDisposable
{
    private readonly string _tempDir = Path.Combine(Path.GetTempPath(), "maelstrom-daily-circuit-" + Guid.NewGuid().ToString("N"));
    private readonly WizwalkerTarget _target;

    public W101DailyCircuitAndCanaryVisionTests()
    {
        Directory.CreateDirectory(_tempDir);
        string exe = Path.Combine(_tempDir, "WizardGraphicalClient.exe");
        File.WriteAllText(exe, "inert test binary");
        _target = new WizwalkerTarget(123, 77, 100, "WizardGraphicalClient", exe, GameExperiments.Digest(exe));
    }

    public void Dispose()
    {
        try
        {
            if (Directory.Exists(_tempDir))
                Directory.Delete(_tempDir, recursive: true);
        }
        catch
        {
        }
    }

    [Fact]
    public void CanaryVisionReadsExactProgressBarWiltingTintAndLowConfidenceObscuredFrame()
    {
        const int width = 200;
        const int height = 160;
        var roi = W101GardenCanaryVision.DefaultRoi;

        // 1. Clean 85% filled green bar + dark empty track + active need icon badge
        byte[] bgraClean = BuildSyntheticCanaryFrame(width, height, roi, fillRatio: 0.85, wilting: false, withNeedIcon: true, corruptMiddle: false);
        var cleanObs = W101GardenCanaryVision.InspectBgra(bgraClean, width, height, roi);
        Assert.InRange(cleanObs.ProgressToElder, 0.83, 0.87);
        Assert.True(cleanObs.Confidence >= 0.90, $"Expected confidence >= 0.90, got {cleanObs.Confidence}");
        Assert.True(cleanObs.HasActiveNeedsBadge);
        Assert.False(cleanObs.IsWiltingTintDetected);

        // 2. Wilting amber/orange bar tint
        byte[] bgraWilt = BuildSyntheticCanaryFrame(width, height, roi, fillRatio: 0.88, wilting: true, withNeedIcon: true, corruptMiddle: false);
        var wiltObs = W101GardenCanaryVision.InspectBgra(bgraWilt, width, height, roi);
        Assert.True(wiltObs.IsWiltingTintDetected);
        Assert.True(wiltObs.Confidence >= 0.90);

        // 3. Obscured/corrupted bar ROI -> Confidence drops below 0.90 safety gate
        byte[] bgraCorrupt = BuildSyntheticCanaryFrame(width, height, roi, fillRatio: 0.50, wilting: false, withNeedIcon: false, corruptMiddle: true);
        var corruptObs = W101GardenCanaryVision.InspectBgra(bgraCorrupt, width, height, roi);
        Assert.True(corruptObs.Confidence < 0.90, $"Expected blurry frame confidence < 0.90, got {corruptObs.Confidence}");
    }

    [Fact]
    public async Task DailyCircuitRouterAndExecutorRunsWiltReviveEnergyGearSwapAndForgeThroughRustFfi()
    {
        using var hub = new MaelstromDataHub();
        var router = new MaelstromCapabilityRouter(hub);

        // Verify capability registration
        var routeCheck = await router.DispatchAsync(new CapabilityRequest("data.borrow"));
        Assert.True(routeCheck.Executed);
        Assert.Contains("daily.plan-circuit", router.Registry.List().Select(d => d.Name));

        var reqPayload = JsonSerializer.Serialize(new
        {
            wizards = new object[]
            {
                new
                {
                    slot_index = 0,
                    wizard_name = "Caleb FireBlade",
                    is_active_slot = true,
                    current_energy = 145,
                    max_energy = 145,
                    has_energy_gear_set = true,
                    is_energy_gear_equipped = false,
                    has_gardening_house = true,
                    garden_strategy = "WiltReviveInfiniteMature",
                    min_full_garden_energy = 40,
                    canary_progress_to_elder = 0.85,
                    canary_confidence = 0.97,
                    mature_count = 68,
                    has_pending_needs = true,
                    has_blacksmiths_fjord = true,
                    forge_ready = true,
                    current_amber = 20,
                },
            },
        });

        // Verify Rust FFI plan payload via router
        var planOutcome = await router.DispatchAsync(new CapabilityRequest("daily.plan-circuit", CombatTurnRequestJson: reqPayload));
        Assert.True(planOutcome.Executed);
        string planJson = Assert.IsType<string>(planOutcome.Payload);
        Assert.Contains("HarvestMatureKeepNeeds", planJson);
        Assert.Contains("CollectBlacksmithsFjordForge", planJson);
        Assert.Contains("DepositToSharedBank", planJson);
        Assert.Contains("EquipEnergyGearBeforeLogout", planJson);

        var sentKeys = new List<string>();
        var clickedRects = new List<RectangleF>();
        double clock = 5000;

        var harvestRect = new RectangleF(0.32f, 0.82f, 0.06f, 0.05f);
        var tendRect = new RectangleF(0.40f, 0.82f, 0.06f, 0.05f);
        var forgeRect = new RectangleF(0.50f, 0.48f, 0.05f, 0.06f);
        var bankRect = new RectangleF(0.68f, 0.72f, 0.08f, 0.05f);
        var energyGearRect = new RectangleF(0.24f, 0.30f, 0.08f, 0.05f);
        var commonsExitRect = new RectangleF(0.78f, 0.88f, 0.06f, 0.05f);

        using var cleanCanaryBmp = BuildCanaryBitmap(200, 160, W101GardenCanaryVision.DefaultRoi, 0.85);
        var runtime = new W101DailyCircuitRuntime(
            _ => true,
            () => 1u,
            (_, _) => true,
            () => hub.Borrow(),
            (_, key, _, _) => { sentKeys.Add(key); return Task.FromResult(new RoutineReceipt("k-" + key, key, clock += 15, true, true)); },
            (_, rect, _, _) => { clickedRects.Add(rect); return Task.FromResult(new RoutineReceipt("c", "click", clock += 15, true, true)); },
            () => clock,
            (_, _) => Task.CompletedTask,
            Router: router,
            CaptureTooltipFrame: () => new Bitmap(cleanCanaryBmp),
            HarvestAllButtonBounds: harvestRect,
            TendNeedsSpellBounds: tendRect,
            ForgeInteractBounds: forgeRect,
            SharedBankButtonBounds: bankRect,
            EnergyGearSetButtonBounds: energyGearRect,
            SafeExitCommonsBounds: commonsExitRect);

        await using var scheduler = new OperationScheduler(_tempDir, Path.Combine(_tempDir, "locks-circuit"));
        var job = W101DailyCircuitOperation.Prepare(_target, enableActions: true, runtime, reqPayload);
        var outcome = await scheduler.Submit(job.Request, job.Execute).Completion;

        Assert.Equal(OperationState.Completed, outcome.State);
        Assert.Equal("daily-circuit-completed", outcome.Message);
        Assert.Contains("HOME", sentKeys);
        Assert.Contains(harvestRect, clickedRects);
        Assert.DoesNotContain(tendRect, clickedRects); // Wilt-Revive >= 80% withholds needs
        Assert.Contains(forgeRect, clickedRects);
        Assert.Contains(bankRect, clickedRects);
        Assert.Contains(energyGearRect, clickedRects);
        Assert.Contains(commonsExitRect, clickedRects);
    }

    [Fact]
    public async Task DailyCircuitExecutorAbortsOnObscuredCanaryAndBlocksCrownShopPrompts()
    {
        using var hub = new MaelstromDataHub();
        var router = new MaelstromCapabilityRouter(hub);
        var sentKeys = new List<string>();
        var clickedRects = new List<RectangleF>();
        double clock = 9000;

        var harvestRect = new RectangleF(0.32f, 0.82f, 0.06f, 0.05f);
        var commonsExitRect = new RectangleF(0.78f, 0.88f, 0.06f, 0.05f);

        using var corruptBmp = BuildCorruptCanaryBitmap(200, 160, W101GardenCanaryVision.DefaultRoi);
        var runtime = new W101DailyCircuitRuntime(
            _ => true,
            () => 1u,
            (_, _) => true,
            () => hub.Borrow(),
            (_, key, _, _) => { sentKeys.Add(key); return Task.FromResult(new RoutineReceipt("k-" + key, key, clock += 15, true, true)); },
            (_, rect, _, _) => { clickedRects.Add(rect); return Task.FromResult(new RoutineReceipt("c", "click", clock += 15, true, true)); },
            () => clock,
            (_, _) => Task.CompletedTask,
            Router: router,
            CaptureTooltipFrame: () => new Bitmap(corruptBmp),
            HarvestAllButtonBounds: harvestRect,
            SafeExitCommonsBounds: commonsExitRect);

        await using var scheduler = new OperationScheduler(_tempDir, Path.Combine(_tempDir, "locks-safety"));

        // 1. Live obscure canary capture -> aborts before touching harvest or needs
        var normalReq = JsonSerializer.Serialize(new
        {
            wizards = new object[]
            {
                new
                {
                    slot_index = 0,
                    wizard_name = "SafetyWizard",
                    is_active_slot = true,
                    current_energy = 120,
                    has_gardening_house = true,
                    garden_strategy = "WiltReviveInfiniteMature",
                    canary_progress_to_elder = 0.85,
                    canary_confidence = 0.97,
                    mature_count = 68,
                },
            },
        });
        var abortJob = W101DailyCircuitOperation.Prepare(_target, enableActions: true, runtime, normalReq);
        var abortOut = await scheduler.Submit(abortJob.Request, abortJob.Execute).Completion;
        Assert.Equal(OperationState.Completed, abortOut.State);
        Assert.NotNull(abortOut.Message);
        Assert.StartsWith("daily-circuit-live-canary-aborted:", abortOut.Message!);
        Assert.DoesNotContain(harvestRect, clickedRects);
        Assert.Contains(commonsExitRect, clickedRects);

        // 2. Crown prompt -> immediate ESCAPE & governance counter increment
        sentKeys.Clear();
        var crownReq = JsonSerializer.Serialize(new
        {
            active_ui_prompt_text = "Buy Major Energy Elixir for 250 Crowns?",
            wizards = Array.Empty<object>(),
        });
        var crownJob = W101DailyCircuitOperation.Prepare(_target, enableActions: true, runtime, crownReq);
        var crownOut = await scheduler.Submit(crownJob.Request, crownJob.Execute).Completion;
        Assert.Equal(OperationState.Completed, crownOut.State);
        Assert.NotNull(crownOut.Message);
        Assert.StartsWith("daily-circuit-crown-blocked:", crownOut.Message!);
        Assert.Contains("ESCAPE", sentKeys);
        var gov = hub.Borrow().GovernanceDomain;
        Assert.NotNull(gov);
        Assert.Equal(1, gov!.CrownPromptsBlocked);
    }

    private static Bitmap BuildCanaryBitmap(int w, int h, GardenCanaryRoiSpec roi, double fillRatio)
    {
        byte[] bgra = BuildSyntheticCanaryFrame(w, h, roi, fillRatio, wilting: false, withNeedIcon: true, corruptMiddle: false);
        return BitmapFromBgra(bgra, w, h);
    }

    private static Bitmap BuildCorruptCanaryBitmap(int w, int h, GardenCanaryRoiSpec roi)
    {
        byte[] bgra = BuildSyntheticCanaryFrame(w, h, roi, 0.50, wilting: false, withNeedIcon: false, corruptMiddle: true);
        return BitmapFromBgra(bgra, w, h);
    }

    private static Bitmap BitmapFromBgra(byte[] bgra, int w, int h)
    {
        var bmp = new Bitmap(w, h, System.Drawing.Imaging.PixelFormat.Format32bppArgb);
        var data = bmp.LockBits(new Rectangle(0, 0, w, h), System.Drawing.Imaging.ImageLockMode.WriteOnly, bmp.PixelFormat);
        try
        {
            int rowBytes = w * 4;
            for (int y = 0; y < h; y++)
            {
                System.Runtime.InteropServices.Marshal.Copy(bgra, y * rowBytes, IntPtr.Add(data.Scan0, y * data.Stride), rowBytes);
            }
        }
        finally
        {
            bmp.UnlockBits(data);
        }
        return bmp;
    }

    private static byte[] BuildSyntheticCanaryFrame(
        int width,
        int height,
        GardenCanaryRoiSpec roi,
        double fillRatio,
        bool wilting,
        bool withNeedIcon,
        bool corruptMiddle)
    {
        byte[] bgra = new byte[width * height * 4];
        for (int i = 0; i < bgra.Length; i += 4)
        {
            bgra[i + 0] = 35;
            bgra[i + 1] = 35;
            bgra[i + 2] = 40;
            bgra[i + 3] = 255;
        }

        int barLeft = (int)Math.Round(roi.ProgressBarRoi.X * width);
        int barTop = (int)Math.Round(roi.ProgressBarRoi.Y * height);
        int barRight = (int)Math.Round((roi.ProgressBarRoi.X + roi.ProgressBarRoi.Width) * width);
        int barBottom = (int)Math.Round((roi.ProgressBarRoi.Y + roi.ProgressBarRoi.Height) * height);
        int barW = Math.Max(1, barRight - barLeft);
        int fillEnd = barLeft + (int)Math.Round(barW * fillRatio);

        for (int y = barTop; y < barBottom; y++)
        {
            for (int x = barLeft; x < barRight; x++)
            {
                int idx = (y * width + x) * 4;
                if (corruptMiddle)
                {
                    // Mid-gray noisy occlusion breaks structural coherence (< 0.90 confidence)
                    bgra[idx + 0] = 128;
                    bgra[idx + 1] = 128;
                    bgra[idx + 2] = 128;
                }
                else if (x < fillEnd)
                {
                    if (wilting)
                    {
                        bgra[idx + 0] = 25;
                        bgra[idx + 1] = 115;
                        bgra[idx + 2] = 225; // Orange/amber wilting bar
                    }
                    else
                    {
                        bgra[idx + 0] = 30;
                        bgra[idx + 1] = 205; // Green healthy progress bar
                        bgra[idx + 2] = 45;
                    }
                }
                else
                {
                    bgra[idx + 0] = 24;
                    bgra[idx + 1] = 24;
                    bgra[idx + 2] = 28; // Dark unfilled track
                }
            }
        }

        if (withNeedIcon)
        {
            int stripLeft = (int)Math.Round(roi.NeedBadgeStripRoi.X * width);
            int stripTop = (int)Math.Round(roi.NeedBadgeStripRoi.Y * height);
            int stripRight = (int)Math.Round((roi.NeedBadgeStripRoi.X + roi.NeedBadgeStripRoi.Width) * width);
            int stripBottom = (int)Math.Round((roi.NeedBadgeStripRoi.Y + roi.NeedBadgeStripRoi.Height) * height);
            for (int y = stripTop; y < stripBottom; y++)
            {
                for (int x = stripLeft; x < stripLeft + (stripRight - stripLeft) / 4; x++)
                {
                    int idx = (y * width + x) * 4;
                    bgra[idx + 0] = 235;
                    bgra[idx + 1] = 175;
                    bgra[idx + 2] = 25; // Saturated cyan/blue Water need badge
                }
            }
        }

        return bgra;
    }
}
