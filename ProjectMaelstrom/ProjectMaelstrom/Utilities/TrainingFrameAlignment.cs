using System.Text.Json;
using ProjectMaelstrom.Utilities.Contracts;

namespace ProjectMaelstrom.Utilities;

internal sealed record TrainingAnchor(string Id, NormalizedRect ReferenceArea, NormalizedRect? SearchArea = null);
internal sealed record TrainingAlignmentRequest(string Study, string Game, string ReferenceFrame, string CandidateFrame,
    TrainingAnchor[] Anchors, double[]? Scales = null, double ResidualLimitPixels = 4, string? ParentRevision = null);
internal sealed record AlignedAnchor(string Id, Rectangle Reference, string Status, FrameSearchMatch[] Matches);
internal sealed record FrameTransform(double ScaleX, double ScaleY, double OffsetX, double OffsetY);
internal sealed record TrainingAlignmentResult(string Status, FrameTransform? FittedTransform, double[] HeldOutResiduals);
internal sealed record AlignmentHypothesis(string Anchor, string Finding, string Status, double? ResidualPixels = null);

/// <summary>Compares immutable saved captures and records the evidence. It grants no playback authority.</summary>
internal static class TrainingFrameAlignment
{
    internal const string Shortcut = "--align-training-frames";

    internal static async Task<int> RunAsync(string[] args)
    {
        if (args.Length != 3) throw new ArgumentException($"Use {Shortcut} <study.json> <evidence-folder>.");
        var request = Path.GetFullPath(args[1]);
        var revision = await RecordAsync(request, Path.GetFullPath(args[2]), CancellationToken.None).ConfigureAwait(false);
        Console.WriteLine(revision.File);
        return revision.Status == "aligned" ? 0 : 2;
    }

    internal static async Task<(string File, string Status)> RecordAsync(string requestPath, string history, CancellationToken token)
    {
        var requestBytes = GameExperiments.BoundedBytes(requestPath, 16384);
        var request = JsonSerializer.Deserialize<TrainingAlignmentRequest>(requestBytes, JobDeckRules.Json)
            ?? throw new InvalidDataException("Missing training alignment study.");
        TeachingRecording.ValidateId(request.Study);
        TeachingRecording.ValidateId(request.Game);
        if (request.Anchors is not { Length: >= 3 and <= 8 } || request.Anchors.Any(anchor => anchor is null) ||
            request.Anchors.Select(anchor => anchor.Id).Distinct(StringComparer.Ordinal).Count() != request.Anchors.Length ||
            !double.IsFinite(request.ResidualLimitPixels) || request.ResidualLimitPixels is < .5 or > 16)
            throw new InvalidDataException("Use two fit anchors, one to six held-out anchors, and a residual limit of .5–16 pixels.");
        foreach (var anchor in request.Anchors) TeachingRecording.ValidateId(anchor.Id);
        var parent = request.ParentRevision?.ToLowerInvariant();
        string? previousAligned = null;
        if (parent is not null)
        {
            if (parent.Length != 64 || !parent.All(char.IsAsciiHexDigit)) throw new InvalidDataException("Invalid parent revision hash.");
            var prior = GameExperiments.BoundedBytes(Path.Combine(history, parent + ".json"), 1024 * 1024);
            using var document = JsonDocument.Parse(prior);
            if (!RoutineReplay.Digest(prior).Equals(parent, StringComparison.OrdinalIgnoreCase) ||
                document.RootElement.GetProperty("authority").GetString() != "saved-frame-alignment-evidence" ||
                document.RootElement.GetProperty("study").GetString() != request.Study ||
                document.RootElement.GetProperty("game").GetString() != request.Game)
                throw new InvalidDataException("The parent must be a verified revision from the same game and study.");
            previousAligned = document.RootElement.GetProperty("lastAlignedRevision").GetString();
            if (document.RootElement.GetProperty("result").GetProperty("status").GetString() == "aligned") previousAligned = parent;
        }

        var root = Path.GetDirectoryName(requestPath)!;
        var referenceBytes = GameExperiments.BoundedBytes(Path.GetFullPath(request.ReferenceFrame, root), 8 * 1024 * 1024);
        var candidateBytes = GameExperiments.BoundedBytes(Path.GetFullPath(request.CandidateFrame, root), 8 * 1024 * 1024);
        var referenceHash = RoutineReplay.Digest(referenceBytes);
        var candidateHash = RoutineReplay.Digest(candidateBytes);
        using var reference = PetDanceEntryImageReview.Decode(referenceBytes);
        using var candidate = PetDanceEntryImageReview.Decode(candidateBytes);
        var scales = request.Scales ?? new[] { 1d, Math.Clamp((double)candidate.Width / reference.Width, .5, 2) }.Distinct().ToArray();
        var areas = request.Anchors.Select(anchor => SavedFrameSearch.ProjectRegion(anchor.ReferenceArea, reference.Size)).ToArray();
        if (areas.Where((area, index) => areas.Take(index).Any(area.IntersectsWith)).Any())
            throw new InvalidDataException("Anchor templates must use separate reference areas.");
        using var budget = CancellationTokenSource.CreateLinkedTokenSource(token);
        budget.CancelAfter(TimeSpan.FromSeconds(30));
        var matches = new List<AlignedAnchor>();
        for (var i = 0; referenceHash != candidateHash && i < request.Anchors.Length; i++)
        {
            var anchor = request.Anchors[i];
            using var template = reference.Clone(areas[i], reference.PixelFormat);
            var found = await SavedFrameSearch.FindTemplateAsync(candidate, template, null, anchor.SearchArea, scales, .9, budget.Token).ConfigureAwait(false);
            matches.Add(new(anchor.Id, areas[i], found.Status, found.Matches));
        }
        TrainingAlignmentResult result = referenceHash == candidateHash ? new("duplicate-frame", null, []) : Fit(matches, reference.Size, request.ResidualLimitPixels);
        var hypotheses = matches.Where(anchor => anchor.Status != "found").Select(anchor => new AlignmentHypothesis(anchor.Id,
            anchor.Status == "missing" ? "anchor-may-be-absent" : "anchor-identity-ambiguous", "awaiting-comparable-evidence")).ToList();
        for (var index = 0; index < result.HeldOutResiduals.Length; index++)
        {
            var residual = result.HeldOutResiduals[index];
            if (residual > request.ResidualLimitPixels)
                hypotheses.Add(new(matches[index + 2].Id, "anchor-may-have-moved", "awaiting-comparable-evidence", residual));
        }
        var record = JsonSerializer.SerializeToUtf8Bytes(new
        {
            schemaVersion = 1, study = request.Study, game = request.Game, parentRevision = parent,
            reference = new { sha256 = referenceHash, size = reference.Size },
            candidate = new { sha256 = candidateHash, size = candidate.Size },
            requestHash = RoutineReplay.Digest(requestBytes), testedScales = scales, request.ResidualLimitPixels,
            fitAnchors = request.Anchors.Take(2).Select(anchor => anchor.Id).ToArray(),
            heldOutAnchors = request.Anchors.Skip(2).Select(anchor => anchor.Id).ToArray(),
            matchedAnchors = matches, result, lastAlignedRevision = previousAligned, hypotheses,
            authority = "saved-frame-alignment-evidence", inputsSent = 0
        }, JobDeckRules.Json);
        Directory.CreateDirectory(history);
        var digest = RoutineReplay.Digest(record).ToLowerInvariant();
        var output = Path.Combine(history, digest + ".json");
        if (File.Exists(output) && !GameExperiments.Digest(output).Equals(digest, StringComparison.OrdinalIgnoreCase))
            throw new InvalidDataException("The existing revision no longer matches its content hash.");
        if (!File.Exists(output))
        {
            var partial = output + "." + Guid.NewGuid().ToString("N") + ".pending";
            try
            {
                using (var stream = new FileStream(partial, FileMode.CreateNew, FileAccess.Write, FileShare.None))
                {
                    stream.Write(record);
                    stream.Flush(flushToDisk: true);
                }
                try { File.Move(partial, output); }
                catch (IOException) when (File.Exists(output) && GameExperiments.Digest(output).Equals(digest, StringComparison.OrdinalIgnoreCase)) { }
            }
            finally { if (File.Exists(partial)) File.Delete(partial); }
        }
        return (output, result.Status);
    }

    internal static TrainingAlignmentResult Fit(IReadOnlyList<AlignedAnchor> anchors, Size reference, double residualLimit)
    {
        if (anchors.Count < 3 || anchors.Any(anchor => anchor.Status != "found" || anchor.Matches.Length != 1))
            return new("unresolved-anchor", null, []);
        static PointF Center(RectangleF box) => new(box.Left + box.Width / 2, box.Top + box.Height / 2);
        var from = anchors.Select(anchor => Center(anchor.Reference)).ToArray();
        var to = anchors.Select(anchor => Center(anchor.Matches[0].Pixels)).ToArray();
        var dx = from[1].X - from[0].X;
        var dy = from[1].Y - from[0].Y;
        if (Math.Abs(dx) < reference.Width * .1 || Math.Abs(dy) < reference.Height * .1) return new("poor-anchor-span", null, []);
        var sx = (double)(to[1].X - to[0].X) / dx;
        var sy = (double)(to[1].Y - to[0].Y) / dy;
        if (!double.IsFinite(sx) || !double.IsFinite(sy) || sx is < .25 or > 4 || sy is < .25 or > 4)
            return new("unsupported-transform", null, []);
        var offsetX = to[0].X - sx * from[0].X;
        var offsetY = to[0].Y - sy * from[0].Y;
        var transform = new FrameTransform(sx, sy, offsetX, offsetY);
        var residuals = Enumerable.Range(2, anchors.Count - 2).Select(index => Math.Sqrt(
            Math.Pow(to[index].X - (from[index].X * sx + offsetX), 2) +
            Math.Pow(to[index].Y - (from[index].Y * sy + offsetY), 2))).ToArray();
        return new(residuals.All(value => double.IsFinite(value) && value <= residualLimit) ? "aligned" : "holdout-mismatch", transform, residuals);
    }
}
