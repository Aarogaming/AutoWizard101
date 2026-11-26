using System.Security.Cryptography;
using System.Text.Json;

namespace ProjectMaelstrom.Utilities;

/// <summary>Links one recorded Sorcery Stones selection to its verified instructions outcome.</summary>
internal static class FairgroundsTeacherReplay
{
    private const int MaximumReportBytes = 1024 * 1024;
    private const int MaximumBitmapBytes = 36 * 1024 * 1024;
    internal const double SelectionWindowMs = 15000;
    private const string VisitName = "fairgrounds-visit.json";
    private const string InspectVersion = "sorcery-stones-inspect-v1";
    private static readonly W101FairgroundsGame Game = W101FairgroundsGame.SorceryStones;

    private sealed record Scan(string Stage, ModuleObservation Observation, string ImageHash, double CheckedMs);
    private sealed record Selection(Scan Before, RoutineReceipt Receipt, Scan After, RoutineReceipt Close, Scan FinalIdle,
        double ConfirmedLoadingMs)
    {
        public TeacherActionReplay.LinkedAction Action => new(Before.Observation.Observation, Receipt,
            After.Observation.Observation with { TimeMs = After.Observation.Observation.TimeMs - ConfirmedLoadingMs },
            Game.Select, Receipt.ProposalId);
    }

    internal static void Export(string visitPath, string outputDirectory)
    {
        visitPath = Path.GetFullPath(visitPath);
        var directory = Path.GetDirectoryName(visitPath)!;
        var requestId = Path.GetFileName(directory);
        if (Path.GetFileName(visitPath) != VisitName || !Guid.TryParseExact(requestId, "N", out _))
            throw new InvalidDataException("Select the original Fairgrounds visit in its scheduler request directory.");

        var receiptPath = Path.Combine(directory, "receipt.json");
        var idlePath = Path.Combine(directory, "idle-finalizer-recheck", "idle-cycle.json");
        var visitBytes = ReadReport(visitPath);
        var receiptBytes = ReadReport(receiptPath);
        var idleBytes = ReadReport(idlePath);
        using var visit = Parse(visitBytes);
        using var receipt = Parse(receiptBytes);
        using var idle = Parse(idleBytes);
        var request = receipt.RootElement.GetProperty("Request");
        if (receipt.RootElement.GetProperty("SchemaVersion").GetInt32() != 1 ||
            receipt.RootElement.GetProperty("State").GetString() != "Completed" ||
            request.GetProperty("Id").GetString() != requestId ||
            request.GetProperty("Operation").GetString() != W101FairgroundsVisit.Id ||
            request.GetProperty("Version").GetString() != InspectVersion ||
            !request.GetProperty("WritesGame").GetBoolean() ||
            !ContainsArtifact(receipt.RootElement.GetProperty("Artifacts"), visitPath))
            throw new InvalidDataException("The scheduler did not complete this exact Sorcery Stones inspection.");

        var selection = ReadSelection(visit.RootElement, requestId, request.GetProperty("Target").GetString() ?? "");
        var idleOutcome = visit.RootElement.GetProperty("idle").GetProperty("Outcome");
        if (idleOutcome.GetProperty("State").GetString() != "Completed" ||
            !ContainsArtifact(idleOutcome.GetProperty("Artifacts"), idlePath))
            throw new InvalidDataException("The visit did not reference its independent Idle recheck.");
        VerifyIndependentIdle(idle.RootElement, selection);

        string[] beforeFrames = selection.Before.Stage == "after-open"
            ? ["selector-confirmation.bmp", "after-open.bmp"]
            : [selection.Before.Stage + "-selector-confirmation.bmp", selection.Before.Stage + ".bmp"];
        var beforeImage = VerifyFrame(directory, selection.Before, beforeFrames);
        var afterImage = VerifyFrame(directory, selection.After,
            [selection.After.Stage + "-instructions-confirmation.bmp", selection.After.Stage + ".bmp"]);
        var idleImage = VerifyFrame(directory, selection.FinalIdle, ["after-idle.bmp"]);

        TeacherActionReplay.ExportDraft(selection.Action, selection.Before.Observation.Observation.TimeMs,
            "fairgrounds-visit-qpc-minus-confirmed-loading", outputDirectory,
            "Verified Sorcery Stones tile selection from the Fairgrounds selector to its instructions. Offline replay only.",
            replayProposalId => new
            {
                visit = visitPath,
                sha256_visit = Digest(visitBytes),
                scheduler_receipt = receiptPath,
                sha256_scheduler_receipt = Digest(receiptBytes),
                idle_recheck = idlePath,
                sha256_idle_recheck = Digest(idleBytes),
                before_image = beforeImage,
                sha256_before_image = selection.Before.ImageHash,
                after_image = afterImage,
                sha256_after_image = selection.After.ImageHash,
                final_idle_image = idleImage,
                sha256_final_idle_image = selection.FinalIdle.ImageHash,
                source_proposal_id = selection.Receipt.ProposalId,
                replay_proposal_id = replayProposalId,
                source_outcome_time_ms = selection.After.Observation.Observation.TimeMs,
                confirmed_loading_ms = selection.ConfirmedLoadingMs,
                active_window_ms = SelectionWindowMs,
                input_source = "fairgrounds-scheduler-release-receipt",
                actor = "bounded-fairgrounds-inspection",
                live_qualified = false
            }, outcomeWindowMs: SelectionWindowMs);
    }

    internal static TeacherActionReplay.LinkedAction Link(JsonElement visit, string requestId, string targetId) =>
        ReadSelection(visit, requestId, targetId).Action;

    private static Selection ReadSelection(JsonElement visit, string requestId, string targetId)
    {
        if (!Guid.TryParseExact(requestId, "N", out _) || !targetId.StartsWith("pid-", StringComparison.Ordinal) ||
            visit.GetProperty("game").GetString() != Game.Id || !visit.GetProperty("selectorVerified").GetBoolean() ||
            !visit.GetProperty("instructionsVerified").GetBoolean() || !visit.GetProperty("idleVerified").GetBoolean() ||
            visit.GetProperty("boardVerified").GetBoolean() || visit.GetProperty("captureCount").GetInt32() != 0)
            throw new InvalidDataException("A verified Sorcery Stones instructions-only visit is required.");

        var frames = visit.GetProperty("frames");
        var receipts = visit.GetProperty("receipts");
        if (frames.GetArrayLength() > 48 || receipts.GetArrayLength() != 3)
            throw new InvalidDataException("Inspect evidence must contain exactly an open, a selection and a close.");
        var actions = receipts.EnumerateArray().Select(value => value.Deserialize<RoutineReceipt>() ??
            throw new InvalidDataException("Missing Fairgrounds action receipt.")).ToArray();
        if (!actions.Select(action => action.ActionId).SequenceEqual(
                [W101FairgroundsVisit.Open.ActionId, Game.Select.ActionId, Game.Close.ActionId], StringComparer.Ordinal) ||
            actions.Any(action => !action.Accepted || !action.InputReleased ||
                !Guid.TryParseExact(action.ProposalId, "N", out _) || !double.IsFinite(action.TimeMs) || action.TimeMs < 0) ||
            actions.Select(action => action.ProposalId).Distinct(StringComparer.Ordinal).Count() != actions.Length)
            throw new InvalidDataException("Fairgrounds actions must be uniquely identified accepted and released receipts.");

        var before = FindScan(frames, "after-open", W101FairgroundsSelector.Scene);
        var after = FindScan(frames, "sorcery-stones-instructions", Game.Instructions);
        var outside = FindScan(frames, "after-sorcery-stones-close", "OutsideCandidate");
        var idle = FindScan(frames, "after-idle", "NativeIdle");
        var binding = before.Observation.Observation.Binding;
        var scans = new[] { before, after, outside, idle };
        if (binding.TargetId != targetId || binding.ContextId != W101FairgroundsVisit.Id + "." + requestId ||
            scans.Any(scan => scan.Observation.Observation.Binding != binding) ||
            scans.Select(scan => scan.ImageHash).Distinct(StringComparer.OrdinalIgnoreCase).Count() != scans.Length ||
            before.Observation.VerifiedControls?.Contains(Game.Select.ControlId, StringComparer.Ordinal) != true ||
            before.Observation.VerifiedControls?.Contains(W101FairgroundsVisit.CloseControl, StringComparer.Ordinal) != true ||
            before.Observation.VerifiedFacts?.Contains(W101FairgroundsSelector.VisibleFact, StringComparer.Ordinal) != true ||
            before.Observation.VerifiedFacts?.Contains(W101FairgroundsSelector.GameVisibleFact(Game.Id), StringComparer.Ordinal) != true ||
            after.Observation.VerifiedControls?.SequenceEqual([Game.Close.ControlId], StringComparer.Ordinal) != true ||
            outside.Observation.VerifiedFacts?.Contains(W101MenuRecognition.FairgroundsPromptFact, StringComparer.Ordinal) != true ||
            idle.Observation.VerifiedFacts?.Contains(W101MenuRecognition.FairgroundsPromptFact, StringComparer.Ordinal) != true ||
            !(actions[0].TimeMs < before.Observation.Observation.TimeMs && before.CheckedMs < actions[1].TimeMs &&
                actions[1].TimeMs < after.Observation.Observation.TimeMs && after.CheckedMs < actions[2].TimeMs &&
                actions[2].TimeMs < outside.Observation.Observation.TimeMs &&
                outside.CheckedMs < idle.Observation.Observation.TimeMs))
            throw new InvalidDataException("Fairgrounds selection, release and changed scene must be fresh and independently ordered.");
        var confirmedLoading = ConfirmedLoading(frames, binding, actions[1].TimeMs, after.Observation.Observation.TimeMs);
        if (after.Observation.Observation.TimeMs - before.Observation.Observation.TimeMs - confirmedLoading >= SelectionWindowMs)
            throw new InvalidDataException("The verified outcome exceeded the active selection window.");
        return new(before, actions[1], after, actions[2], idle, confirmedLoading);
    }

    private static double ConfirmedLoading(JsonElement frames, RoutineBinding binding, double releaseMs, double outcomeMs)
    {
        double? previous = null;
        var elapsed = 0d;
        var latest = releaseMs;
        foreach (var entry in frames.EnumerateArray())
        {
            if (!IsScanStage(entry.GetProperty("stage").GetString(), "sorcery-stones-instructions")) continue;
            if (!entry.TryGetProperty("Frame", out var rawFrame) ||
                entry.GetProperty("Scene").GetString() != "Loading" ||
                rawFrame.Deserialize<ModuleVisualFrame>() is not { TextOrigin: ModuleRecognition.LoadingVisionOrigin } frame ||
                frame.Binding != binding || binding.GeometryId != $"capture-{frame.Geometry.Width}x{frame.Geometry.Height}" ||
                !entry.GetProperty("fresh").GetBoolean() || !entry.GetProperty("ready").GetBoolean() ||
                !entry.GetProperty("newerThanReceipt").GetBoolean() ||
                !ModuleRecognition.AsObservation(new(frame, "Loading", [], [], "recorded-loading"), binding, frame.Geometry,
                    entry.GetProperty("checkedMs").GetDouble(), true, true, true).Observation.Fresh ||
                frame.CapturedMs <= releaseMs || frame.CapturedMs >= outcomeMs)
            {
                previous = null;
                continue;
            }
            if (frame.CapturedMs <= latest)
                throw new InvalidDataException("Loading observations were out of order.");
            if (previous is { } start) elapsed += frame.CapturedMs - start;
            previous = latest = frame.CapturedMs;
        }
        return elapsed;
    }

    private static Scan FindScan(JsonElement frames, string role, string scene)
    {
        var matches = frames.EnumerateArray().Where(value =>
            value.TryGetProperty("Scene", out var observed) && observed.GetString() == scene &&
            IsScanStage(value.GetProperty("stage").GetString(), role)).ToArray();
        if (matches.Length != 1)
            throw new InvalidDataException("Expected one Fairgrounds scan for " + role + ".");

        var entry = matches[0];
        var frame = entry.GetProperty("Frame").Deserialize<ModuleVisualFrame>() ??
            throw new InvalidDataException("Missing Fairgrounds scan frame.");
        var controls = entry.GetProperty("Controls").Deserialize<ModuleVisualControl[]>() ??
            throw new InvalidDataException("Missing Fairgrounds scan controls.");
        var facts = entry.GetProperty("VisualFacts").Deserialize<string[]>() ??
            throw new InvalidDataException("Missing Fairgrounds scene facts.");
        double checkedMs = entry.GetProperty("checkedMs").GetDouble();
        var recognition = new ModuleVisualRecognition(frame, scene, controls, facts, role);
        var observation = ModuleRecognition.AsObservation(recognition, frame.Binding, frame.Geometry, checkedMs,
            targetReady: entry.GetProperty("ready").GetBoolean(), contextVerified: true, inputOwned: true);
        if (!observation.Observation.Fresh || !observation.Observation.TargetReady ||
            !entry.GetProperty("fresh").GetBoolean() || !entry.GetProperty("newerThanReceipt").GetBoolean() ||
            frame.Binding.GeometryId != $"capture-{frame.Geometry.Width}x{frame.Geometry.Height}" ||
            frame.TextOrigin != "local-windows-ocr")
            throw new InvalidDataException("A Fairgrounds scan was stale, unready or misbound.");
        return new(entry.GetProperty("stage").GetString()!, observation, frame.ImageSha256, checkedMs);
    }

    private static bool IsScanStage(string? stage, string role) => stage == role ||
        stage is not null && stage.StartsWith(role + "-", StringComparison.Ordinal) &&
        stage.Length - role.Length is >= 2 and <= 3 && stage[(role.Length + 1)..].All(char.IsAsciiDigit);

    private static void VerifyIndependentIdle(JsonElement idle, Selection selection)
    {
        var expected = selection.FinalIdle.Observation.Observation;
        var binding = idle.GetProperty("binding").Deserialize<RoutineBinding>();
        var events = idle.GetProperty("events");
        if (idle.GetProperty("schemaVersion").GetInt32() != 1 || idle.GetProperty("mode").GetString() != "idle" ||
            idle.GetProperty("state").GetString() != "Completed" || !idle.GetProperty("finalIdleVerified").GetBoolean() ||
            binding is null || binding.TargetId != expected.Binding.TargetId ||
            binding.GeometryId != expected.Binding.GeometryId ||
            !binding.ContextId.StartsWith("w101-idle-cycle.visit.", StringComparison.Ordinal) ||
            !Guid.TryParseExact(binding.ContextId["w101-idle-cycle.visit.".Length..], "N", out _) ||
            events.GetArrayLength() > 256 || !events.EnumerateArray().Any(value =>
                value.TryGetProperty("observed", out var observed) &&
                observed.Deserialize<RoutineObservation>() is { Scene: "NativeIdle", Fresh: true, TargetReady: true,
                    ContextVerified: true, InputOwned: true, UserActive: false, Cancelled: false } independent &&
                independent.Binding == binding && independent.TimeMs > selection.Close.TimeMs &&
                independent.TimeMs < expected.TimeMs))
            throw new InvalidDataException("The recorded Idle recheck did not verify the same client after the close.");
    }

    private static string VerifyFrame(string directory, Scan scan, string[] names)
    {
        foreach (var name in names)
        {
            var path = Path.Combine(directory, name);
            if (!File.Exists(path)) continue;
            using var input = File.OpenRead(path);
            if (input.Length <= MaximumBitmapBytes &&
                Convert.ToHexString(SHA256.HashData(input)).Equals(scan.ImageHash, StringComparison.OrdinalIgnoreCase))
                return path;
        }
        throw new InvalidDataException("No retained bitmap matches the recorded " + scan.Stage + " scan.");
    }

    private static bool ContainsArtifact(JsonElement artifacts, string path) =>
        artifacts.GetArrayLength() <= 16 && artifacts.EnumerateArray().Any(value =>
            value.GetString()?.Equals(path, StringComparison.OrdinalIgnoreCase) == true);

    private static byte[] ReadReport(string path)
    {
        using var input = File.OpenRead(path);
        if (input.Length is < 2 or > MaximumReportBytes)
            throw new InvalidDataException("Fairgrounds source report exceeds its evidence budget.");
        var bytes = new byte[(int)input.Length];
        input.ReadExactly(bytes);
        return bytes;
    }

    private static JsonDocument Parse(byte[] bytes)
    {
        var json = JsonDocument.Parse(bytes, new JsonDocumentOptions { MaxDepth = 64 });
        try
        {
            RoutineGraphs.CheckProperties(json.RootElement);
            return json;
        }
        catch
        {
            json.Dispose();
            throw;
        }
    }

    private static string Digest(byte[] bytes) => Convert.ToHexString(SHA256.HashData(bytes)).ToLowerInvariant();
}
