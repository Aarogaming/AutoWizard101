using System.Drawing;
using System.Drawing.Imaging;
using System.Text.Json;
using ProjectMaelstrom.Utilities;
using ProjectMaelstrom.Utilities.Contracts;

namespace ProjectMaelstrom.Tests;

public sealed class TrainingFrameAlignmentTests
{
    [Fact]
    public async Task TwentyPixelHeldOutShiftIsRecordedWithoutReplacingPriorAlignment()
    {
        var root = Directory.CreateTempSubdirectory("maelstrom-frame-alignment-").FullName;
        try
        {
            var points = new[] { new Point(28, 25), new Point(180, 178), new Point(94, 117) };
            using var a = Pattern(101);
            using var b = Pattern(202);
            using var c = Pattern(303);
            Bitmap[] glyphs = [a, b, c];
            SaveFrame("reference.png", 0, 0, 0);
            SaveFrame("candidate.png", 11, 9, 0);
            SaveFrame("shifted.png", 11, 9, 20);
            void SaveFrame(string name, int x, int y, int shift)
            {
                using var frame = new Bitmap(256, 256);
                using (var paint = Graphics.FromImage(frame))
                {
                    paint.Clear(Color.Black);
                    for (var i = 0; i < points.Length; i++)
                        paint.DrawImageUnscaled(glyphs[i], points[i].X + x, points[i].Y + y + (i == 2 ? shift : 0));
                }
                frame.Save(Path.Combine(root, name), ImageFormat.Png);
            }

            var anchors = points.Select((point, index) => new TrainingAnchor("anchor-" + index,
                new NormalizedRect(point.X / 256d, point.Y / 256d, 16 / 256d, 16 / 256d))).ToArray();
            var request = new TrainingAlignmentRequest("menu-alignment", "test-game", "reference.png", "candidate.png", anchors);
            var requestPath = Path.Combine(root, "study.json");
            var history = Path.Combine(root, "evidence");
            void WriteRequest(TrainingAlignmentRequest value) => File.WriteAllBytes(requestPath, JsonSerializer.SerializeToUtf8Bytes(value, JobDeckRules.Json));
            WriteRequest(request);
            var baseline = await TrainingFrameAlignment.RecordAsync(requestPath, history, CancellationToken.None);
            Assert.Equal("aligned", baseline.Status);
            Assert.Equal(baseline, await TrainingFrameAlignment.RecordAsync(requestPath, history, CancellationToken.None));
            var baselineHash = Path.GetFileNameWithoutExtension(baseline.File);
            Assert.Equal(baselineHash, GameExperiments.Digest(baseline.File), ignoreCase: true);

            WriteRequest(request with { CandidateFrame = "shifted.png", ParentRevision = baselineHash });
            var failed = await TrainingFrameAlignment.RecordAsync(requestPath, history, CancellationToken.None);
            Assert.Equal("holdout-mismatch", failed.Status);
            Assert.NotEqual(failed.File, baseline.File);
            using var report = JsonDocument.Parse(File.ReadAllBytes(failed.File));
            Assert.Equal(baselineHash, report.RootElement.GetProperty("lastAlignedRevision").GetString());
            Assert.Equal(20, report.RootElement.GetProperty("result").GetProperty("heldOutResiduals")[0].GetDouble(), 4);
            var hypothesis = Assert.Single(report.RootElement.GetProperty("hypotheses").EnumerateArray());
            Assert.Equal("anchor-may-have-moved", hypothesis.GetProperty("finding").GetString());
            Assert.Equal("awaiting-comparable-evidence", hypothesis.GetProperty("status").GetString());
            Assert.Equal(baselineHash, GameExperiments.Digest(baseline.File), ignoreCase: true);
            Assert.Equal(2, Directory.GetFiles(history, "*.json").Length);

            WriteRequest(request with { CandidateFrame = "reference.png", ParentRevision = baselineHash });
            var duplicate = await TrainingFrameAlignment.RecordAsync(requestPath, history, CancellationToken.None);
            Assert.Equal("duplicate-frame", duplicate.Status);
            File.AppendAllText(baseline.File, " ");
            await Assert.ThrowsAsync<InvalidDataException>(() => TrainingFrameAlignment.RecordAsync(requestPath, history, CancellationToken.None));
        }
        finally { Directory.Delete(root, recursive: true); }
    }

    [Fact]
    public void ReportsIndependentXAndYScaleUsingHeldOutLandmark()
    {
        static AlignedAnchor Anchor(int x, int y) => new($"anchor-{x}", new(x, y, 12, 12), "found",
            [new(null, new((x + 6) * 1.25f + 10 - 6, (y + 6) * .75f - 5 - 6, 12, 12), new())]);
        var result = TrainingFrameAlignment.Fit([Anchor(20, 20), Anchor(170, 180), Anchor(65, 138)], new(250, 250), 4);
        Assert.Equal("aligned", result.Status);
        Assert.Equal(new FrameTransform(1.25, .75, 10, -5), result.FittedTransform);
        Assert.Equal(0, Assert.Single(result.HeldOutResiduals));
    }

    private static Bitmap Pattern(int seed)
    {
        var image = new Bitmap(16, 16);
        var random = new Random(seed);
        for (var y = 0; y < image.Height; y++)
            for (var x = 0; x < image.Width; x++)
                image.SetPixel(x, y, Color.FromArgb(random.Next(256), random.Next(256), random.Next(256)));
        return image;
    }
}
