using System.Drawing;
using System.Drawing.Imaging;
using ProjectMaelstrom.Utilities;
using Xunit;

namespace ProjectMaelstrom.Tests;

public class MaelstromUnifiedHostTests
{
    [Fact]
    public void AppropriateCapture_ExtractsRequestedViewsAndGridPanesOnly()
    {
        using var realBmp = new Bitmap(90, 90, PixelFormat.Format32bppArgb);
        using var reducedBmp = new Bitmap(45, 45, PixelFormat.Format32bppArgb);
        using var frame = new CaptureFrameViews(
            new CaptureFrameStamp(Guid.NewGuid(), "test-window", 1, 10.0, 90, 90),
            new SharedLease<CaptureImage>(new CaptureImage(realBmp)),
            new SharedLease<CaptureImage>(new CaptureImage(reducedBmp)));

        var slices = MaelstromUnifiedHost.AppropriateCapture(
            frame,
            CaptureView.Both,
            [CaptureGridPane.Center, CaptureGridPane.BottomLeft]);

        try
        {
            Assert.Equal(4, slices.Count);
            var realCenter = slices.Single(s => s.View == CaptureView.Real && s.Pane == CaptureGridPane.Center);
            Assert.Equal(30, realCenter.Image.Width);
            Assert.Equal(30, realCenter.Image.Height);

            var redBottomLeft = slices.Single(s => s.View == CaptureView.Reduced && s.Pane == CaptureGridPane.BottomLeft);
            Assert.Equal(15, redBottomLeft.Image.Width);
            Assert.Equal(15, redBottomLeft.Image.Height);
        }
        finally
        {
            foreach (var slice in slices) slice.Dispose();
        }
    }

    [Fact]
    public void ValidateFreshRunMemoryAndDefragment_DetectsShiftsAndCompactsDeadBlocks()
    {
        var registry = new List<MemoryBlockSpec>
        {
            new("w101.ui_tree_root", "hook", 0x1000, 0x10, 64, "build-12fe6958", true, false, 10),
            new("w101.dead_pointer", "legacy", 0x2000, 0x20, 8, "build-12fe6958", true, false, 1),
            new("w101.combat_hand", "hybrid", 0x3000, 0x30, 128, "build-12fe6958", true, true, 8),
        };
        var clientSample = new Dictionary<string, (ulong Base, ulong Offset, bool Readable)>
        {
            ["w101.ui_tree_root"] = (0x1400, 0x28, true),
            ["w101.dead_pointer"] = (0x2000, 0x20, false),
        };

        var summary = MaelstromUnifiedHost.ValidateFreshRunMemoryAndDefragment(
            1,
            "build-12fe6958",
            "build-12fe6958",
            registry,
            clientSample);

        Assert.True(summary.BuildHashMatched);
        Assert.Single(summary.ShiftsDetected);
        Assert.Equal("w101.ui_tree_root", summary.ShiftsDetected[0].BlockId);
        Assert.Equal(0x18, summary.ShiftsDetected[0].OffsetDelta);
        Assert.Equal(1, summary.DefragmentedSlots);
        Assert.Equal(["w101.ui_tree_root"], summary.ActiveBlocks);
        Assert.Equal(["w101.combat_hand"], summary.DeducibleBlocks);
    }

    [Fact]
    public void RouteHereTo_FindsMultiHopGoogleMapsPathAndSharesFairgroundsLayout()
    {
        var route = MaelstromUnifiedHost.RouteHereTo("Ravenwood", "bazaar");
        Assert.True(route.Found);
        Assert.Equal("Ravenwood", route.Origin);
        Assert.Equal("OldeTown.Bazaar", route.Destination);
        Assert.Equal(3, route.Hops.Count);

        var buttons = MaelstromUnifiedHost.SharedFairgroundsButtonsNormalized();
        Assert.True(buttons.Play.Y > 0.7f);
    }

    [Fact]
    public async Task RunWithActiveRecoveryAsync_ReleasesInputsOnNonIdleStop()
    {
        var dir = Path.Combine(Path.GetTempPath(), "maelstrom-unified-rec-" + Guid.NewGuid().ToString("N"));
        Directory.CreateDirectory(dir);
        bool released = false;
        try
        {
            await Assert.ThrowsAsync<InvalidOperationException>(() =>
                MaelstromUnifiedHost.RunWithActiveRecoveryAsync(
                    dir,
                    _ => throw new InvalidOperationException("simulated mid-run fault"),
                    (c, _) => Task.FromResult(new InputRecoverySample(c.Id, Environment.TickCount64, 1, true, true, true, true)),
                    () => released = true,
                    CancellationToken.None));
            Assert.True(released);
        }
        finally
        {
            if (Directory.Exists(dir)) Directory.Delete(dir, true);
        }
    }

    [Fact]
    public void ExperienceLoop_EnforcesReceiptBeforeScoringAndQualifiesAbProfilesWithRollback()
    {
        var unverified = new MaelstromUnifiedHost.EpisodeRecord(
            "ep-bad", 1, "Ravenwood", "Fairegrounds", 100, 110, 0, 0, true, false,
            [new MaelstromUnifiedHost.EpisodeStepSample(10, 0, 0, 50, 10, true)]);
        Assert.Throws<InvalidOperationException>(() => MaelstromUnifiedHost.ScoreEpisode(unverified));

        var baselineEp = unverified with { EpisodeId = "ep-1", CleanupReceiptConfirmed = true, TraveledDistance = 130, RecoveryStops = 1 };
        var candidateEp = unverified with { EpisodeId = "ep-2", ProfileVersion = 2, CleanupReceiptConfirmed = true, TraveledDistance = 102, RecoveryStops = 0 };

        var store = new MaelstromUnifiedHost.ProfileVersionStore();
        store.Register(new(2, "tuned-v2", 1.2, 0.4, new DirectionFieldOptions(0.85, 0.55, 0.15)));
        var ab = store.QualifyAb(1, 2, [baselineEp], [candidateEp]);
        Assert.True(ab.Qualified);

        Assert.Throws<InvalidOperationException>(() => store.Adopt(2, ownerApproved: false));
        store.Adopt(2, ownerApproved: true);
        Assert.Equal(2, store.ActiveVersion);
        Assert.Equal(1, store.Rollback());
    }

    [Fact]
    public void SmoothSpeedProfile_MatchesSplineAndCurvatureDecelerationContract()
    {
        var profile = MaelstromUnifiedHost.SmoothSpeedProfile(
            [(0, 0), (80, 0), (80, 80)],
            samplesPerSegment: 8);
        Assert.Equal(17, profile.Count);
        Assert.Equal(0.0, profile[^1].TargetVelocity);
        Assert.Equal(0.0, profile[^1].SpeedScale);
        Assert.True(profile[4].LookaheadDistance >= profile[8].LookaheadDistance - 1e-6);

        // Verify native Rust FFI DLL parity when compiled & copied beside test host
        string ffiJson = MaelstromRustBridge.SmoothSpeedProfile("[[0,0],[80,0],[80,80]]", 8);
        Assert.Contains("\"target_velocity\":0.0", ffiJson);
    }
}
