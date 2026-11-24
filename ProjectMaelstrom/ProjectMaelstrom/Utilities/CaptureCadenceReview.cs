using System.Security.Cryptography;
using System.Text.Json;

namespace ProjectMaelstrom.Utilities;

internal sealed record CaptureFrameInterval(int FirstSourceIndex, int LastSourceIndex, double FirstCaptureMs,
    double LastCaptureMs, double IntervalMs);
internal sealed record CapturePipelineTiming(TimingDistribution CaptureToPixels, TimingDistribution? PixelsToRecognition,
    TimingDistribution? CaptureToRecognition, int? SavedImages, int? SkippedImages);

internal sealed record CaptureCadenceReport(string Format, string SourceSha256, Size? SourceSize,
    int SourceRecords, int RepeatedSourceTimestamps, int? IdenticalAdjacentImages,
    VideoTimingSummary SourceTiming, int? SubmittedFrames, VideoTimingSummary? EncodedPlaybackTiming,
    string? SourceFrameAlignment, bool? SyntheticTerminalFrame, CaptureFrameInterval? SelectedSourceInterval,
    CapturePipelineTiming? Pipeline = null);

/// <summary>Reviews stored compositor timestamps without substituting encoded
/// playback timestamps or attributing an interval to an input action.</summary>
internal static class CaptureCadenceReview
{
    private const int MaximumBytes = 8_000_000;
    private const int MaximumFrames = 100_000;

    internal static CaptureCadenceReport Read(string input, int? firstSourceIndex = null, int? lastSourceIndex = null)
    {
        var bytes = GameExperiments.BoundedBytes(input, MaximumBytes);
        using var document = JsonDocument.Parse(bytes, new JsonDocumentOptions { MaxDepth = 24 });
        var root = document.RootElement;
        if (root.ValueKind != JsonValueKind.Object) throw new InvalidDataException("Expected a saved capture report.");
        RoutineGraphs.CheckProperties(root);
        var hasStills = root.TryGetProperty("Frames", out var stills);
        var hasCapture = root.TryGetProperty("capture_timestamp_ms", out var gpu);
        if (hasStills == hasCapture) throw new InvalidDataException("Choose one source timestamp format.");

        var (timestamps, size, identical) = hasStills ? ReadStills(root, stills) : (ReadTimes(gpu), ReadSize(root, "width", "height"), null);
        var sourceClock = timestamps.Distinct().ToArray();
        var sourceTiming = VideoTimingSummary.Create(sourceClock);
        var interval = SelectInterval(timestamps, firstSourceIndex, lastSourceIndex);
        var digest = Convert.ToHexString(SHA256.HashData(bytes)).ToLowerInvariant();
        if (hasStills)
            return new("numbered-stills", digest, size, timestamps.Length, timestamps.Length - sourceClock.Length, identical,
                sourceTiming, null, null, null, null, interval);

        if (!root.TryGetProperty("status", out var status) || status.ValueKind != JsonValueKind.String || status.GetString() != "complete" ||
            ReadCount(root, "captured") != timestamps.Length) throw new InvalidDataException("The saved capture is incomplete or its frame count differs.");
        var submitted = ReadCount(root, "submitted");
        var playback = root.TryGetProperty("video_timestamp_ms", out var encoded) && encoded.ValueKind != JsonValueKind.Null
            ? VideoTimingSummary.Create(ReadTimes(encoded)) : null;
        var verified = ReadCount(root, "verified_video_frames");
        if (playback is not null && verified is not null && playback.Frames != verified)
            throw new InvalidDataException("Encoded timestamps and verified frame count differ.");
        var alignment = root.TryGetProperty("source_frame_alignment", out var flag) && flag.ValueKind == JsonValueKind.String
            ? flag.GetString() : null;
        bool? terminal = root.TryGetProperty("synthetic_terminal_frame", out var extra) &&
            extra.ValueKind is JsonValueKind.True or JsonValueKind.False ? extra.GetBoolean() : null;
        var pipeline = ReadPipeline(root, timestamps);
        return new("window-capture", digest, size, timestamps.Length, timestamps.Length - sourceClock.Length, null,
            sourceTiming, submitted, playback, alignment, terminal, interval, pipeline);
    }

    private static CapturePipelineTiming? ReadPipeline(JsonElement root, double[] captured)
    {
        var hasRecognition = root.TryGetProperty("recognition_done_timestamp_ms", out var recognizedNode) &&
            recognizedNode.ValueKind != JsonValueKind.Null;
        if (!root.TryGetProperty("pixel_ready_timestamp_ms", out var pixelNode))
            return hasRecognition ? throw new InvalidDataException("Recognition timing requires pixel-ready timestamps.") : null;

        var pixels = ReadTimes(pixelNode);
        var recognized = hasRecognition ? ReadTimes(recognizedNode) : null;
        var saved = ReadCount(root, "Saved");
        var skipped = ReadCount(root, "Skipped");
        if (saved.GetValueOrDefault() + skipped.GetValueOrDefault() > captured.Length)
            throw new InvalidDataException("The image writer has more dispositions than captured frames.");
        return new(Between(captured, pixels), recognized is null ? null : Between(pixels, recognized),
            recognized is null ? null : Between(captured, recognized), saved, skipped);

        static TimingDistribution Between(double[] start, double[] end)
        {
            if (start.Length != end.Length || start.Where((time, index) => time > end[index]).Any())
                throw new InvalidDataException("Pipeline stage timestamps must match capture records and follow the prior stage.");
            return TimingDistribution.Create(end.Select((time, index) => time - start[index]).ToArray())!;
        }
    }

    private static (double[] Timestamps, Size? Size, int? Identical) ReadStills(JsonElement root, JsonElement frames)
    {
        if (ReadCount(root, "Version") != 1 || !root.TryGetProperty("Complete", out var complete) ||
            complete.ValueKind != JsonValueKind.True) throw new InvalidDataException("Expected a completed version-one still recording.");
        var times = new double[FrameCount(frames)];
        Size? original = null;
        var uniformSize = true;
        var identical = 0;
        var index = 0;
        string? priorHash = null;
        foreach (var frame in frames.EnumerateArray())
        {
            if (frame.ValueKind != JsonValueKind.Object || !frame.TryGetProperty("TimeMs", out var stamp) ||
                !frame.TryGetProperty("Sha256", out var digest) || digest.ValueKind != JsonValueKind.String ||
                digest.GetString() is not { Length: 64 } hash || !hash.All(char.IsAsciiHexDigit))
                throw new InvalidDataException("A still frame needs a capture timestamp and image digest.");
            var size = ReadSize(frame, "Width", "Height") ?? throw new InvalidDataException("A still frame needs its image geometry.");
            original ??= size;
            uniformSize &= original == size;
            if (string.Equals(hash, priorHash, StringComparison.OrdinalIgnoreCase)) identical++;
            priorHash = hash;
            times[index] = ReadStamp(stamp, index == 0 ? 0 : times[index - 1]);
            index++;
        }
        return (times, uniformSize ? original : null, identical);
    }

    private static double[] ReadTimes(JsonElement array)
    {
        var times = new double[FrameCount(array)];
        var index = 0;
        foreach (var time in array.EnumerateArray())
        {
            times[index] = ReadStamp(time, index == 0 ? 0 : times[index - 1]);
            index++;
        }
        return times;
    }

    private static double ReadStamp(JsonElement element, double previous)
    {
        if (element.ValueKind != JsonValueKind.Number || !element.TryGetDouble(out double value) || !double.IsFinite(value) || value < previous)
            throw new InvalidDataException("Capture timestamps must be finite and ordered.");
        return value;
    }

    private static int FrameCount(JsonElement element)
    {
        if (element.ValueKind != JsonValueKind.Array || element.GetArrayLength() is < 1 or > MaximumFrames)
            throw new InvalidDataException("Expected a bounded, nonempty frame timestamp list.");
        return element.GetArrayLength();
    }

    private static int? ReadCount(JsonElement node, string name) =>
        !node.TryGetProperty(name, out var value) || value.ValueKind == JsonValueKind.Null ? null :
        value.ValueKind == JsonValueKind.Number && value.TryGetInt32(out var count) && count is >= 0 and <= MaximumFrames
            ? count : throw new InvalidDataException($"Invalid saved value for {name}.");

    private static Size? ReadSize(JsonElement node, string widthKey, string heightKey)
    {
        var width = ReadCount(node, widthKey);
        var height = ReadCount(node, heightKey);
        if (width is null && height is null) return null;
        var size = new Size(width.GetValueOrDefault(), height.GetValueOrDefault());
        return ModuleRecognition.ValidGeometry(size) ? size : throw new InvalidDataException("Invalid recorded image geometry.");
    }

    private static CaptureFrameInterval? SelectInterval(double[] source, int? first, int? last)
    {
        if (first is null && last is null) return null;
        if (first is not (>= 0) || last is null || first >= last || last >= source.Length)
            throw new InvalidDataException("Select two increasing zero-based source frame indices within the recording.");
        return new(first.Value, last.Value, source[first.Value], source[last.Value], source[last.Value] - source[first.Value]);
    }
}
