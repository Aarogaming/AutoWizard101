using ProjectMaelstrom.Utilities;

namespace ProjectMaelstrom.Tests;

public sealed class CaptureCadenceReviewTests
{
    [Fact]
    public void ASharedBitmapReturnsItsCapturePixelsOnlyAfterDisposal()
    {
        byte[] source = [7, 11, 13, 255, 9, 15, 19, 255];
        var released = 0;
        var pixels = new CapturedWindowPixels(source, 2, 1, TimeSpan.FromMilliseconds(23), bytes =>
        {
            Assert.Same(source, bytes);
            released++;
        });
        using var bitmap = pixels.TransferToBitmap();
        pixels.Dispose();
        Assert.Throws<ObjectDisposedException>(() => pixels.TransferToBitmap());
        Assert.Equal((13, 11, 7), ((int)bitmap.Image.GetPixel(0, 0).R, (int)bitmap.Image.GetPixel(0, 0).G, (int)bitmap.Image.GetPixel(0, 0).B));
        Assert.Equal(TimeSpan.FromMilliseconds(23), bitmap.CaptureTime);
        Assert.Equal(0, released);
        bitmap.Dispose();
        bitmap.Dispose();
        Assert.Equal(1, released);
    }

    [Fact]
    public void ReviewsCaptureReadbackAndRecognitionAcrossASlowFrame()
    {
        Review("""
            {
              "status":"complete", "captured":4, "width":2544, "height":1372,
              "capture_timestamp_ms":[100,117,134,184],
              "pixel_ready_timestamp_ms":[104,124,141,197],
              "recognition_done_timestamp_ms":[109,129,146,203],
              "Saved":1, "Skipped":1
            }
            """, path =>
        {
            var report = CaptureCadenceReview.Read(path);
            var pipeline = Assert.IsType<CapturePipelineTiming>(report.Pipeline);
            Assert.Equal(50, report.SourceTiming.MaximumGapMs);
            Assert.Equal((4, 7d, 13d, 13d), (pipeline.CaptureToPixels.Samples, pipeline.CaptureToPixels.MedianMs,
                pipeline.CaptureToPixels.P95Ms, pipeline.CaptureToPixels.P99Ms));
            Assert.Equal(6, pipeline.PixelsToRecognition?.P99Ms);
            Assert.Equal(19, pipeline.CaptureToRecognition?.MaximumMs);
            Assert.Equal(((int?)1, (int?)1), (pipeline.SavedImages, pipeline.SkippedImages));
        });
    }

    [Fact]
    public void CaptureWithoutRecognitionReportsOnlyDeliveredPixelTiming()
    {
        Review("""
            {"status":"complete","captured":2,"capture_timestamp_ms":[10,27],
             "pixel_ready_timestamp_ms":[15,35],"recognition_done_timestamp_ms":null,"Saved":1,"Skipped":0}
            """, path =>
        {
            var pipeline = Assert.IsType<CapturePipelineTiming>(CaptureCadenceReview.Read(path).Pipeline);
            Assert.Equal(8, pipeline.CaptureToPixels.MaximumMs);
            Assert.Null(pipeline.PixelsToRecognition);
            Assert.Null(pipeline.CaptureToRecognition);
        });
    }

    [Theory]
    [InlineData("""{"recognition_done_timestamp_ms":[11,28]}""")]
    [InlineData("""{"pixel_ready_timestamp_ms":[11]}""")]
    [InlineData("""{"pixel_ready_timestamp_ms":[9,30]}""")]
    [InlineData("""{"pixel_ready_timestamp_ms":[20,32],"recognition_done_timestamp_ms":[19,34]}""")]
    [InlineData("""{"pixel_ready_timestamp_ms":[20,32],"Saved":2,"Skipped":1}""")]
    public void RejectsMisalignedOrInconsistentPipelineStages(string stages)
    {
        var json = """{"status":"complete","captured":2,"capture_timestamp_ms":[10,27],""" + stages[1..];
        Review(json, path => Assert.Throws<InvalidDataException>(() => CaptureCadenceReview.Read(path)));
    }

    [Theory]
    [InlineData(101, 100, 134, true)]
    [InlineData(100, 100, 134, false)]
    [InlineData(99, 100, 134, false)]
    [InlineData(140, 100, 134, false)]
    [InlineData(110, 100, 900, false)]
    public void ResponseReadsRequireFreshFramesAfterTheInputBoundary(double stamp, double boundary,
        double now, bool admitted)
    {
        Assert.Equal(admitted, W101ModuleObserver.FitsCaptureWindow(stamp, boundary, now));
    }

    [Fact]
    public void KeepsSourceCaptureCadenceSeparateFromEncodedPaceAndCountsRepeatedStamps()
    {
        Review("""
            {
              "status": "complete",
              "width": 1282,
              "height": 752,
              "capture_timestamp_ms": [100, 125, 125, 160],
              "captured": 4,
              "submitted": 5,
              "verified_video_frames": 6,
              "video_timestamp_ms": [0, 16, 32, 48, 64, 80],
              "source_frame_alignment": "unverified-rate-conversion",
              "synthetic_terminal_frame": true
            }
            """, path =>
        {
            var report = CaptureCadenceReview.Read(path, 1, 3);
            Assert.Equal("window-capture", report.Format);
            Assert.Equal(new Size(1282, 752), report.SourceSize);
            Assert.Equal(4, report.SourceRecords);
            Assert.Equal(1, report.RepeatedSourceTimestamps);
            Assert.Null(report.IdenticalAdjacentImages);
            Assert.Equal(3, report.SourceTiming.Frames);
            Assert.Equal(33.3333, report.SourceTiming.DeliveredFps!.Value, precision: 4);
            Assert.Equal(5, report.SubmittedFrames);
            Assert.Equal(62.5, report.EncodedPlaybackTiming?.DeliveredFps);
            Assert.True(report.SyntheticTerminalFrame);
            Assert.Equal(new CaptureFrameInterval(1, 3, 125, 160, 35), report.SelectedSourceInterval);
        });
    }

    [Fact]
    public void StillImagesWithIdenticalDigestsCanHaveDifferentSourceTimestamps()
    {
        var hash = new string('a', 64);
        Review($$"""
            {
              "Version": 1,
              "Complete": true,
              "Frames": [
                {"Width": 1282, "Height": 752, "TimeMs": 10, "Sha256": "{{hash}}"},
                {"Width": 1282, "Height": 752, "TimeMs": 1010, "Sha256": "{{hash}}"}
              ]
            }
            """, path =>
        {
            var report = CaptureCadenceReview.Read(path, 0, 1);
            Assert.Equal("numbered-stills", report.Format);
            Assert.Equal(1, report.IdenticalAdjacentImages);
            Assert.Equal(0, report.RepeatedSourceTimestamps);
            Assert.Equal(1, report.SourceTiming.DeliveredFps);
            Assert.Null(report.EncodedPlaybackTiming);
            Assert.Equal(1000, report.SelectedSourceInterval?.IntervalMs);
        });
    }

    [Theory]
    [InlineData("""{"status":"complete","captured":2,"capture_timestamp_ms":[2,1]}""")]
    [InlineData("""{"status":"complete","captured":1,"capture_timestamp_ms":[1e999]}""")]
    [InlineData("""{"status":"complete","captured":1,"capture_timestamp_ms":[1],"capture_timestamp_ms":[2]}""")]
    [InlineData("""{"status":"failed","captured":2,"capture_timestamp_ms":[1,2]}""")]
    [InlineData("""{"status":"complete","captured":2,"capture_timestamp_ms":[0]}""")]
    [InlineData("""{"status":"complete","captured":1,"capture_timestamp_ms":[0],"verified_video_frames":2,"video_timestamp_ms":[0]}""")]
    [InlineData("""{"status":"complete","captured":1,"capture_timestamp_ms":[0],"Frames":[]}""")]
    [InlineData("""{"Version":1,"Complete":false,"Frames":[]}""")]
    public void RejectsAmbiguousMalformedOrIncompleteSources(string json) =>
        Review(json, path => Assert.Throws<InvalidDataException>(() => CaptureCadenceReview.Read(path)));

    [Fact]
    public void SelectsAnIntervalOnlyFromTheOriginalCaptureRecordIndices()
    {
        Review("""
            {"status":"complete","captured":2,"capture_timestamp_ms":[10,1010],
             "verified_video_frames":3,"video_timestamp_ms":[0,500,1000]}
            """, path =>
        {
            Assert.Throws<InvalidDataException>(() => CaptureCadenceReview.Read(path, 0, 2));
            Assert.Throws<InvalidDataException>(() => CaptureCadenceReview.Read(path, 1, 0));
            Assert.Throws<InvalidDataException>(() => CaptureCadenceReview.Read(path, 0));
            Assert.Equal(new CaptureFrameInterval(0, 1, 10, 1010, 1000), CaptureCadenceReview.Read(path, 0, 1).SelectedSourceInterval);
        });
    }

    [Fact]
    public void ReplaysCadenceOnTheOriginalDiegoRecordingWhenAvailable()
    {
        var folder = Environment.GetEnvironmentVariable("MAELSTROM_DIEGO_HUD_REPLAY");
        if (string.IsNullOrEmpty(folder)) return;
        var report = CaptureCadenceReview.Read(Path.Combine(folder, "recording.json"), 8, 9);
        Assert.Equal(116, report.SourceRecords);
        Assert.Equal(4, report.IdenticalAdjacentImages);
        Assert.Equal(0.9081, report.SourceTiming.DeliveredFps!.Value, precision: 4);
        Assert.Equal(1022.803, report.SelectedSourceInterval!.IntervalMs, precision: 3);
        Assert.Null(report.EncodedPlaybackTiming);
    }

    [Fact]
    public void ReplaysTheSavedRateConvertedVideoWithSourceTimingWhenAvailable()
    {
        var path = Environment.GetEnvironmentVariable("MAELSTROM_RATE_CONVERTED_CAPTURE_REPLAY");
        if (string.IsNullOrEmpty(path)) return;
        var report = CaptureCadenceReview.Read(path);
        Assert.Equal(7056, report.SourceRecords);
        Assert.Equal(54.2224, report.SourceTiming.DeliveredFps!.Value, precision: 4);
        Assert.Equal(7808, report.EncodedPlaybackTiming?.Frames);
        Assert.StartsWith("unverified-rate-conversion", report.SourceFrameAlignment);
    }

    private static void Review(string content, Action<string> inspect)
    {
        var path = Path.GetTempFileName();
        try
        {
            File.WriteAllText(path, content);
            inspect(path);
        }
        finally { File.Delete(path); }
    }
}
