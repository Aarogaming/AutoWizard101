using System.Text.Json;
using ProjectMaelstrom.Utilities;

namespace ProjectMaelstrom.Tests;

public sealed class WorkspaceCaptureTests
{
    [Theory]
    [InlineData("albino", 2)]
    [InlineData("rentenius", 4)]
    public async Task ObserveSamplerAndTimelineShareTheArchivedSource(string encounter, int count)
    {
        var directory = Environment.GetEnvironmentVariable("MAELSTROM_CAPTURE_BATTLE_REPLAY");
        if (string.IsNullOrWhiteSpace(directory)) return;
        var frames = JsonSerializer.Deserialize<ReplayFrame[]>(File.ReadAllText(Path.Combine(directory, "frames.json")), WizwalkerOperation.Json)!
            .Where(frame => frame.Encounter == encounter).OrderBy(frame => frame.SourceSequence).ToArray();
        Assert.Equal(count, frames.Length);
        var readbacks = 0;
        await using var source = new WorkspaceFrameSource<Bitmap>(encounter, new(2544, 1372), image =>
        {
            Interlocked.Increment(ref readbacks);
            return ValueTask.FromResult(new Bitmap(image));
        });
        using var observe = source.Views.Subscribe(CaptureView.Reduced, 4);
        using var sampler = source.Views.Subscribe(CaptureView.Real, 1);
        using var timeout = new CancellationTokenSource(TimeSpan.FromSeconds(10));
        var destination = Path.Combine(Path.GetTempPath(), "maelstrom-workspace-" + Guid.NewGuid().ToString("N"));
        var stills = TeachingRecording.Start(destination, encounter, "WizardGraphicalClient");
        try
        {
            var timelineTimes = new List<double>();
            using var writer = source.AttachVideo((lease, stamp) =>
            {
                Assert.Equal(new Size(2544, 1372), lease.Resource.Size);
                timelineTimes.Add(stamp);
            }, error => throw error);
            Assert.Throws<InvalidOperationException>(() => source.AttachVideo((_, _) => { }, _ => { }));

            foreach (var frame in frames)
            {
                source.Receive(new Bitmap(Path.Combine(directory, frame.File)), frame.CapturedMs);
                CaptureFrameStamp? previewStamp = null, stillStamp = null;
                Assert.True(await observe.ReadAsync(views =>
                {
                    previewStamp = views.Stamp;
                    Assert.Equal(new Size(1280, 690), views.Size(CaptureView.Reduced));
                    Assert.Null(views.Size(CaptureView.Real));
                    return ValueTask.CompletedTask;
                }, timeout.Token));
                Assert.True(await sampler.ReadAsync(views =>
                {
                    stillStamp = views.Stamp;
                    using var image = views.Copy(CaptureView.Real);
                    Assert.NotNull(image);
                    Assert.True(stills.AddImportedFrame(image, views.Stamp.CapturedMs - frames[0].CapturedMs));
                    return ValueTask.CompletedTask;
                }, timeout.Token));
                Assert.Equal(previewStamp, stillStamp);
                Assert.Equal(frame.CapturedMs, Assert.IsType<CaptureFrameStamp>(stillStamp).CapturedMs);
            }
            stills.Finish();
            Assert.Equal(count, readbacks);
            Assert.Equal(frames.Select(frame => frame.CapturedMs), timelineTimes);
            var reopened = TeachingRecording.Open(Path.Combine(stills.DirectoryPath, "recording.json"));
            Assert.True(reopened.Complete);
            Assert.Equal(timelineTimes.Select(stamp => stamp - timelineTimes[0]), reopened.Frames.Select(frame => frame.TimeMs));
            Assert.All(reopened.Frames, frame => Assert.Equal((2544, 1372), (frame.Width, frame.Height)));

            // Next Timeline chunk can borrow a writer while the existing preview keeps its source.
            writer.Dispose();
            using var nextChunk = source.AttachVideo((_, stamp) => timelineTimes.Add(stamp), error => throw error);
            var nextTime = timelineTimes[^1] + 1500;
            source.Receive(new Bitmap(Path.Combine(directory, frames[^1].File)), nextTime);
            Assert.Equal(nextTime, timelineTimes[^1]);
            Assert.True(await observe.ReadAsync(views =>
            {
                Assert.Equal(source.Views.SessionId, views.Stamp.SessionId);
                Assert.Equal(nextTime, views.Stamp.CapturedMs);
                return ValueTask.CompletedTask;
            }, timeout.Token));
        }
        finally { Directory.Delete(destination, recursive: true); }
    }

    [Fact]
    public async Task ASourceFaultReachesTheTimelineWriterWithoutAcceptingLateFrames()
    {
        await using var source = new WorkspaceFrameSource<Bitmap>("window", new(32, 24), image => ValueTask.FromResult(new Bitmap(image)));
        using var view = source.Views.Subscribe(CaptureView.Real, 4);
        Exception? reported = null;
        var count = 0;
        using var writer = source.AttachVideo((_, _) => count++, error => reported = error);
        var changed = new InvalidOperationException("Window resized");
        source.Fail(changed);
        source.Receive(new Bitmap(32, 24), 50);
        Assert.Same(changed, reported);
        Assert.Same(changed, source.Error);
        Assert.Equal(0, count);
    }

    [Fact]
    public async Task DecisionReaderRejectsFramesFromBeforeTheAction()
    {
        await using var source = new WorkspaceFrameSource<Bitmap>("window", new(32, 24), image => ValueTask.FromResult(new Bitmap(image)));
        using var stream = source.Views.Subscribe(CaptureView.Real, 60);
        using var timeout = new CancellationTokenSource(TimeSpan.FromSeconds(3));
        source.Receive(new Bitmap(32, 24), 100);
        Assert.Null(await WorkspaceCapture.ReadAsync(stream, CaptureView.Real, 1000, timeout.Token, stamp => stamp > 100));
        source.Receive(new Bitmap(32, 24), 125);
        using var fresh = await WorkspaceCapture.ReadAsync(stream, CaptureView.Real, 1000, timeout.Token, stamp => stamp > 100);
        Assert.NotNull(fresh);
        Assert.Equal(TimeSpan.FromMilliseconds(125), fresh.CaptureTime);
        Assert.Equal(new Size(32, 24), fresh.Image.Size);
    }

    private sealed record ReplayFrame(string Encounter, string File, int SourceSequence, double CapturedMs);
}
