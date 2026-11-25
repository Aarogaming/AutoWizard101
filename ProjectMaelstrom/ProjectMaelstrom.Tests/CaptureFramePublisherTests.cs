using System.Security.Cryptography;
using System.Text.Json;
using ProjectMaelstrom.Utilities;
using Xunit.Abstractions;

namespace ProjectMaelstrom.Tests;

public sealed class CaptureFramePublisherTests(ITestOutputHelper output)
{
    private static readonly Size SourceSize = new(64, 48);

    [Fact]
    public async Task EachSubscriberGetsItsOwnRateFromTheSameFrames()
    {
        await using var publisher = new CaptureFramePublisher("game", new Size(32, 32));
        using var real = publisher.Subscribe(CaptureView.Real, 60);
        using var reduced = publisher.Subscribe(CaptureView.Reduced, 20);
        using var both = publisher.Subscribe(CaptureView.Both, 5);
        using var source = new SharedLease<Bitmap>(CreateFrame());
        int reads = 0;
        for (var index = 0; index <= 12; index++)
        {
            var ordinal = index + 1;
            double stamp = index * (1000d / 60);
            Assert.True(publisher.Offer(ordinal, stamp, SourceSize, source, image =>
            {
                Interlocked.Increment(ref reads);
                return Clone(image);
            }));
            var master = await ReadStamp(real, CaptureView.Real, SourceSize);
            Assert.Equal((ordinal, stamp), (master.Sequence, master.CapturedMs));
            if (index % 3 == 0) Assert.Equal(master, await ReadStamp(reduced, CaptureView.Reduced, new(32, 24)));
            if (index % 12 == 0) Assert.Equal(master, await ReadStamp(both, CaptureView.Both, new(32, 24)));
        }
        Assert.Equal(13, reads);
        Assert.Equal(0, publisher.Skipped);
    }

    [Fact]
    public async Task SlowSubscriberKeepsOnlyTheNewestFrameAndCannotChangeItsPixels()
    {
        await using var publisher = new CaptureFramePublisher("game");
        using var fast = publisher.Subscribe(CaptureView.Real, 60);
        using var slow = publisher.Subscribe(CaptureView.Both, 60);
        using var source = new SharedLease<Bitmap>(CreateFrame());
        using var timeout = new CancellationTokenSource(TimeSpan.FromSeconds(5));
        for (int frame = 1; frame <= 6; frame++)
        {
            Assert.True(publisher.Offer(frame, frame * 20, SourceSize, source, Clone));
            Assert.True(await fast.ReadAsync(views =>
            {
                using var privateCopy = views.Copy(CaptureView.Real, new(8, 8, 16, 16));
                Assert.NotNull(privateCopy);
                privateCopy.SetPixel(8, 8, Color.Blue);
                return ValueTask.CompletedTask;
            }, timeout.Token));
        }
        await publisher.CompleteAsync();
        Assert.Equal(5, slow.Skipped);
        Assert.Equal(6, (await ReadStamp(slow, CaptureView.Both, SourceSize)).Sequence);
        Assert.False(await slow.ReadAsync(_ => throw new InvalidOperationException(), timeout.Token));
    }

    [Fact]
    public async Task CaptureStampAndGeometryMustAdvanceTogether()
    {
        await using var publisher = new CaptureFramePublisher("game");
        using var source = new SharedLease<Bitmap>(CreateFrame());
        Assert.False(publisher.Offer(1, 0, SourceSize, source, _ => throw new InvalidOperationException()));
        using var subscription = publisher.Subscribe(CaptureView.Real, 10);
        Assert.False(publisher.Offer(1, 100, SourceSize, source, Clone));
        Assert.False(publisher.Offer(2, 0, SourceSize, source, Clone));
        Assert.False(publisher.Offer(2, 100, new(32, 48), source, Clone));
        Assert.True(publisher.Offer(2, 100, SourceSize, source, Clone));
        Assert.Equal(2, (await ReadStamp(subscription, CaptureView.Real, SourceSize)).Sequence);
    }

    [Fact]
    public async Task OnDemandSubscriptionCopiesOnlyAfterARequest()
    {
        await using var publisher = new CaptureFramePublisher("game");
        using var watch = publisher.Subscribe(CaptureView.Reduced);
        using var source = new SharedLease<Bitmap>(CreateFrame());
        Assert.False(publisher.Offer(1, 0, SourceSize, source, _ => throw new InvalidOperationException()));

        var waiting = ReadStamp(watch, CaptureView.Reduced, SourceSize);
        Assert.True(publisher.Offer(2, 20, SourceSize, source, Clone));
        Assert.Equal(2, (await waiting).Sequence);
        Assert.False(publisher.Offer(3, 40, SourceSize, source, _ => throw new InvalidOperationException()));
    }

    [Fact]
    public async Task FailedReadbackReleasesTheSourceAndLetsLaterFramesThrough()
    {
        await using var publisher = new CaptureFramePublisher("game");
        using var watch = publisher.Subscribe(CaptureView.Both, 60);
        var released = new TaskCompletionSource(TaskCreationOptions.RunContinuationsAsynchronously);
        using (var source = new SharedLease<TrackedFrame>(new(released)))
            Assert.True(publisher.Offer(1, 0, SourceSize, source, _ => throw new IOException("Synthetic failure")));
        await released.Task.WaitAsync(TimeSpan.FromSeconds(5));
        using var healthy = new SharedLease<Bitmap>(CreateFrame());
        Assert.True(publisher.Offer(2, 20, SourceSize, healthy, Clone));
        Assert.Equal(2, (await ReadStamp(watch, CaptureView.Both, SourceSize)).Sequence);
        Assert.Equal("IOException", publisher.ReadbackError);
    }

    [Fact]
    public async Task AStalledReadbackDoesNotBlockTheCaptureOwner()
    {
        await using var publisher = new CaptureFramePublisher("game");
        using var watch = publisher.Subscribe(CaptureView.Both, 60);
        using var source = new SharedLease<Bitmap>(CreateFrame());
        var entered = new TaskCompletionSource(TaskCreationOptions.RunContinuationsAsynchronously);
        var release = new TaskCompletionSource(TaskCreationOptions.RunContinuationsAsynchronously);
        try
        {
            Assert.True(publisher.Offer(1, 0, SourceSize, source, async image =>
            {
                entered.SetResult();
                await release.Task;
                return new Bitmap(image);
            }));
            await entered.Task.WaitAsync(TimeSpan.FromSeconds(5));
            Assert.True(publisher.Offer(2, 20, SourceSize, source, Clone));
            Assert.False(publisher.Offer(3, 40, SourceSize, source, _ => throw new InvalidOperationException()));
            Assert.Equal(1, publisher.Skipped);
        }
        finally { release.TrySetResult(); }

        await publisher.CompleteAsync();
        Assert.Equal(2, (await ReadStamp(watch, CaptureView.Both, SourceSize)).Sequence);
    }

    [Theory]
    [InlineData(false, "REDUCED")]
    [InlineData(true, "REAL")]
    public async Task LocalOcrSnapshotUsesTheSampledViewAndClearsOnStop(bool emptyReduced, string observedView)
    {
        await using var publisher = new CaptureFramePublisher("game", new Size(32, 32));
        using var timeout = new CancellationTokenSource(TimeSpan.FromSeconds(5));
        var path = Path.Combine(Path.GetTempPath(), $"maelstrom-ocr-{Guid.NewGuid():N}.json");
        try
        {
            var feed = CaptureOcrFeed.RunAsync(publisher, new(2, CaptureView.Reduced), path, timeout.Token,
                (image, _) =>
                {
                    if (image.Size == new Size(32, 24) && emptyReduced)
                        return Task.FromResult<IReadOnlyList<PetDanceMenuWord>>([]);
                    Assert.Equal(emptyReduced ? SourceSize : new Size(32, 24), image.Size);
                    return Task.FromResult<IReadOnlyList<PetDanceMenuWord>>([new("TEST", new(1, 1, 4, 4))]);
                });
            using var source = new SharedLease<Bitmap>(CreateFrame());
            Assert.True(publisher.Offer(15, 500, SourceSize, source, Clone));
            var observed = await WaitForOcrAsync(path, feed, timeout.Token);
            var frame = observed.GetProperty("frame");
            Assert.Equal(15, frame.GetProperty("Sequence").GetInt64());
            Assert.Equal(500, frame.GetProperty("CapturedMs").GetDouble());
            Assert.Equal(2000, observed.GetProperty("validUntilCaptureMs").GetDouble());
            Assert.Equal("REDUCED", observed.GetProperty("requestedView").GetString());
            Assert.Equal(observedView, observed.GetProperty("view").GetString());
            await publisher.CompleteAsync();
            Assert.Equal(new(1, 0, null), await feed.WaitAsync(timeout.Token));
            using var stopped = JsonDocument.Parse(await File.ReadAllTextAsync(path, timeout.Token));
            Assert.Equal("stopped", stopped.RootElement.GetProperty("status").GetString());
            Assert.Empty(stopped.RootElement.GetProperty("words").EnumerateArray());
        }
        finally { File.Delete(path); }
    }

    [Theory]
    [InlineData((int)CaptureView.Real, 21, 48, 22)]
    [InlineData((int)CaptureView.Reduced, 11, 24, 11)]
    public async Task SectorSubscriberMapsAJoinedCropBackToItsOwnView(int rawView, int width, int height, int globalX)
    {
        await using var publisher = new CaptureFramePublisher("game", new Size(32, 32));
        using var timeout = new CancellationTokenSource(TimeSpan.FromSeconds(5));
        var path = Path.Combine(Path.GetTempPath(), $"maelstrom-sector-ocr-{Guid.NewGuid():N}.json");
        try
        {
            var feed = CaptureOcrFeed.RunAsync(publisher, new(2, (CaptureView)rawView, [2, 5, 8]), path, timeout.Token,
                (image, _) =>
                {
                    Assert.Equal(new Size(width, height), image.Size);
                    return Task.FromResult<IReadOnlyList<PetDanceMenuWord>>([new("TEST", new(1, 8, 3, 5))]);
                });
            using var source = new SharedLease<Bitmap>(CreateFrame());
            Assert.True(publisher.Offer(15, 500, SourceSize, source, Clone));
            var observed = await WaitForOcrAsync(path, feed, timeout.Token);
            Assert.Equal(new[] { 2, 5, 8 }, observed.GetProperty("sectors").EnumerateArray().Select(sector => sector.GetInt32()));
            Assert.Equal(15, observed.GetProperty("frame").GetProperty("Sequence").GetInt64());
            var word = Assert.Single(observed.GetProperty("words").EnumerateArray());
            Assert.Equal(globalX, word.GetProperty("Bounds").GetProperty("X").GetSingle());
            Assert.Equal(8, word.GetProperty("Bounds").GetProperty("Y").GetSingle());
            await publisher.CompleteAsync();
            Assert.Equal(new(1, 0, null), await feed.WaitAsync(timeout.Token));
        }
        finally { File.Delete(path); }
    }

    [Fact]
    public void SectorProfilesCropOnlyTheSelectedPartsAtOddResolutions()
    {
        var size = new Size(1283, 721);
        var sectors = ScreenSearchGrid.Profile(CaptureSectorProfile.Navigation)!;
        var regions = ScreenSearchGrid.Regions(size, sectors);
        Assert.Equal(new[] { 2, 4, 5, 6, 8 }, sectors);
        Assert.Equal(sectors.Sum(n => ScreenSearchGrid.Sector(size, n).Width * ScreenSearchGrid.Sector(size, n).Height),
            regions.Sum(bounds => bounds.Width * bounds.Height));
        Assert.All(new[] { 1, 3, 7, 9 }, sector =>
            Assert.DoesNotContain(regions, region => region.IntersectsWith(ScreenSearchGrid.Sector(size, sector))));
        Assert.Equal(new[] { 7 }, ScreenSearchGrid.Profile(CaptureSectorProfile.Resources));
        Assert.Equal(new[] { 8 }, ScreenSearchGrid.Profile(CaptureSectorProfile.Quests));
        Assert.Equal(new[] { 3 }, ScreenSearchGrid.Profile(CaptureSectorProfile.Social));
        Assert.Equal(new[] { 2, 5, 8, 9 }, ScreenSearchGrid.Profile(CaptureSectorProfile.MenusAndTravel));
    }

    [Theory]
    [InlineData((int)CaptureView.Real, "REAL")]
    [InlineData((int)CaptureView.Reduced, "REDUCED")]
    public async Task NativeOcrPublishesWordsFromTheChosenBattleView(int rawView, string requestedView)
    {
        var directory = Environment.GetEnvironmentVariable("MAELSTROM_CAPTURE_BATTLE_REPLAY");
        if (string.IsNullOrWhiteSpace(directory)) return;
        await using var publisher = new CaptureFramePublisher("albino");
        using var timeout = new CancellationTokenSource(TimeSpan.FromSeconds(15));
        var path = Path.Combine(Path.GetTempPath(), $"maelstrom-ocr-{Guid.NewGuid():N}.json");
        try
        {
            var feed = CaptureOcrFeed.RunAsync(publisher, new(2, (CaptureView)rawView), path, timeout.Token);
            using var source = new SharedLease<Bitmap>(new(Path.Combine(directory, "albino-25.png")));
            Assert.True(publisher.Offer(1426, 25012.2, source.Resource.Size, source, Clone));
            var observed = await WaitForOcrAsync(path, feed, timeout.Token);
            Assert.Equal(requestedView, observed.GetProperty("requestedView").GetString());
            var actualView = observed.GetProperty("view").GetString();
            Assert.Equal(actualView == "REAL" ? 2544 : 1280, observed.GetProperty("width").GetInt32());
            if (requestedView == "REAL") Assert.Equal("REAL", actualView);
            Assert.Equal(1426, observed.GetProperty("frame").GetProperty("Sequence").GetInt64());
            var words = observed.GetProperty("words").EnumerateArray().Select(word => word.GetProperty("Text").GetString()).ToArray();
            Assert.NotEmpty(words);
            output.WriteLine($"{requestedView} requested, {actualView} produced {words.Length} OCR words on source frame 1426.");
            await publisher.CompleteAsync();
            Assert.Null((await feed.WaitAsync(timeout.Token)).Error);
        }
        finally { File.Delete(path); }
    }

    [Theory]
    [InlineData("albino", 6609)]
    [InlineData("rentenius", 32704)]
    public async Task ReplaysDecodedBattleFramesAndTheirOriginalCaptureTimeline(string encounter, int expectedFrames)
    {
        var directory = Environment.GetEnvironmentVariable("MAELSTROM_CAPTURE_BATTLE_REPLAY");
        if (string.IsNullOrWhiteSpace(directory)) return;
        var frames = JsonSerializer.Deserialize<ReplayFrame[]>(File.ReadAllText(Path.Combine(directory, "frames.json")), WizwalkerOperation.Json)!
            .Where(frame => frame.Encounter == encounter).OrderBy(frame => frame.SourceSequence).ToArray();
        Assert.NotEmpty(frames);
        using var timing = JsonDocument.Parse(File.ReadAllText(Path.Combine(frames[0].SourceDirectory, "video", "source-timestamps.json")));
        var captured = timing.RootElement.GetProperty("captured").EnumerateArray().Select(stamp => stamp.GetDouble()).ToArray();
        var encoded = timing.RootElement.GetProperty("decoded").EnumerateArray().Select(stamp => stamp.GetDouble()).ToArray();
        var submitted = timing.RootElement.GetProperty("submitted").EnumerateArray().Select(stamp => stamp.GetDouble()).ToArray();
        Assert.Equal(expectedFrames, captured.Length);
        Assert.Equal(captured, submitted);
        Assert.Equal(captured.Length, encoded.Length);

        var rates = new[] { 2, 12, 30, 60 };
        var counts = rates.Select(rate =>
        {
            var sampler = new CaptureFrameRate(rate);
            return captured.Count(sampler.Take);
        }).ToArray();
        Assert.Equal(counts.Order(), counts);
        var duration = (captured[^1] - captured[0]) / 1000;
        for (int index = 0; index < rates.Length; index++)
            Assert.InRange(counts[index], (int)(duration * rates[index] * .6), (int)Math.Floor(duration * rates[index]) + 1);
        output.WriteLine($"{encounter} {captured.Length} source frames: {string.Join(", ", rates.Zip(counts, (rate, count) => $"{rate} Hz => {count}"))}");

        await using var publisher = new CaptureFramePublisher(encounter);
        using var real = publisher.Subscribe(CaptureView.Real, 60);
        using var reduced = publisher.Subscribe(CaptureView.Reduced, 12);
        using var paired = publisher.Subscribe(CaptureView.Both, 2);
        foreach (var frame in frames)
        {
            Assert.Equal(frame.VideoMs, encoded[frame.SourceSequence - 1]);
            Assert.Equal(frame.CapturedMs, captured[frame.SourceSequence - 1]);
            var path = Path.Combine(directory, frame.File);
            Assert.Equal(frame.Sha256, Convert.ToHexStringLower(SHA256.HashData(File.ReadAllBytes(path))));
            using var source = new SharedLease<Bitmap>(new(path));
            Assert.True(publisher.Offer(frame.SourceSequence, frame.CapturedMs, source.Resource.Size, source, Clone));
            var stamp = await ReadStamp(real, CaptureView.Real, new(2544, 1372), checkColor: false);
            Assert.Equal(frame.SourceSequence, stamp.Sequence);
            Assert.Equal(frame.CapturedMs, stamp.CapturedMs);
            Assert.Equal(stamp, await ReadStamp(reduced, CaptureView.Reduced, new(1280, 690), checkColor: false));
            Assert.Equal(stamp, await ReadStamp(paired, CaptureView.Both, new(1280, 690), checkColor: false));
        }
    }

    private static ValueTask<Bitmap> Clone(Bitmap source) => ValueTask.FromResult(new Bitmap(source));

    private static async Task<JsonElement> WaitForOcrAsync(string path, Task<CaptureOcrStatus> feed, CancellationToken token)
    {
        while (true)
        {
            if (feed.IsCompleted) Assert.Fail($"OCR feed stopped before publishing: {await feed}");
            // Share deletes so the writer can atomically replace the snapshot.
            using (var file = new FileStream(path, FileMode.Open, FileAccess.Read, FileShare.ReadWrite | FileShare.Delete))
            using (var data = JsonDocument.Parse(file))
                if (data.RootElement.GetProperty("status").GetString() == "observed") return data.RootElement.Clone();
            await Task.Delay(15, token);
        }
    }

    private static Bitmap CreateFrame()
    {
        var image = new Bitmap(SourceSize.Width, SourceSize.Height);
        using var graphics = Graphics.FromImage(image);
        graphics.Clear(Color.Red);
        return image;
    }

    private static async Task<CaptureFrameStamp> ReadStamp(CaptureFrameSubscription subscription,
        CaptureView expected, Size size, bool checkColor = true)
    {
        using var timeout = new CancellationTokenSource(TimeSpan.FromSeconds(5));
        CaptureFrameStamp? stamp = null;
        Assert.True(await subscription.ReadAsync(views =>
        {
            stamp = views.Stamp;
            Check(CaptureView.Real, expected == CaptureView.Both ? new(stamp.Width, stamp.Height) : size);
            Check(CaptureView.Reduced, size);
            return ValueTask.CompletedTask;

            void Check(CaptureView view, Size expectedSize)
            {
                Assert.Equal(expected.HasFlag(view) ? expectedSize : null, views.Size(view));
                using var image = views.Copy(view);
                if (image is not null && checkColor)
                    Assert.Equal(Color.Red.ToArgb(), image.GetPixel(image.Width / 2, image.Height / 2).ToArgb());
            }
        }, timeout.Token));
        return Assert.IsType<CaptureFrameStamp>(stamp);
    }

    private sealed class TrackedFrame(TaskCompletionSource released) : IDisposable
    {
        public void Dispose() => released.TrySetResult();
    }

    private sealed record ReplayFrame(string Encounter, string SourceDirectory, string File, int SourceSequence, double VideoMs,
        double CapturedMs, string Sha256);
}
