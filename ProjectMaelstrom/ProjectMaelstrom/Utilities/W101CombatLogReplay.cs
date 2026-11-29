using System.Diagnostics;
using System.Security.Cryptography;
using System.Text.Json;

namespace ProjectMaelstrom.Utilities;

/// <summary>Packages saved evidence for a trusted offline Rust reviewer under the ordinary scheduler.</summary>
internal static class W101CombatLogReplay
{
    private const int MaximumJsonBytes = 1_000_000;
    private const string ReviewerFileName = "maelstrom-combat-log.exe";
    internal static string LocalReviewer => Path.Combine(AppContext.BaseDirectory, ReviewerFileName);

    internal static async Task<bool> RunAsync(string workspace, string castPath, string openingPath, string followupPath,
        string reviewer, string dataRoot)
    {
        var prepared = Prepare(workspace, castPath, openingPath, followupPath, reviewer);
        await using var scheduler = new OperationScheduler(dataRoot);
        var receipt = await scheduler.Submit(prepared.Request, prepared.Execute).Completion.ConfigureAwait(false);
        Console.WriteLine(Path.Combine(Path.GetFullPath(dataRoot), "operations", prepared.Request.Id, "receipt.json"));
        return receipt.State == OperationState.Completed;
    }

    internal static PreparedDeckJob Prepare(string workspace, string castPath, string openingPath, string followupPath,
        string reviewer)
    {
        workspace = Path.GetFullPath(workspace);
        reviewer = Path.GetFullPath(reviewer);
        if (!Path.GetFileName(reviewer).Equals(ReviewerFileName, StringComparison.OrdinalIgnoreCase))
            throw new ArgumentException("Expected the local maelstrom-combat-log executable.");

        var pins = new Dictionary<string, string>(StringComparer.OrdinalIgnoreCase)
        {
            [reviewer] = GameExperiments.Digest(reviewer)
        };
        var cast = ReadJson(castPath);
        var index = ReadJson(openingPath);
        var sources = cast.GetProperty("sources");
        var before = ReadReference(sources.GetProperty("before"), "path");
        var after = ReadReference(sources.GetProperty("after"), "path");
        var turnReference = sources.GetProperty("turn");
        var turn = ReadReference(turnReference, "path");
        var openingSnapshot = ReadOpeningSnapshot(turn, Resolve(turnReference.GetProperty("path").GetString()!));
        var attachments = sources.EnumerateObject().Where(source => source.Name is not ("before" or "after" or "turn"))
            .Take(17).ToArray();
        if (attachments.Length > 16) throw new InvalidDataException("Too many saved combat attachments.");
        foreach (var attachment in attachments)
        {
            var reference = attachment.Value;
            var path = Resolve(reference.GetProperty("path").GetString()!);
            if (new FileInfo(path).Length is <= 0 or > 64 * 1024 * 1024)
                throw new InvalidDataException("Saved combat image exceeds the replay budget.");
            Pin(path, GameExperiments.Digest(path), ReferenceDigest(reference));
        }

        var openings = index.GetProperty("earliestPerEncounter").EnumerateObject().Take(17).Select(entry =>
        {
            var references = entry.Value.GetProperty("sources");
            if (references.GetArrayLength() != 1) throw new InvalidDataException("Expected one opening observation per encounter.");
            var evidence = references[0];
            return new { duelId = entry.Name, read = ReadReference(evidence, "file"), evidence };
        }).ToArray();
        if (openings.Length is 0 or > 16) throw new InvalidDataException("Expected one to sixteen opening observations.");

        JsonElement? later = followupPath == "-" ? null : ReadJson(followupPath);
        var bundle = JsonSerializer.SerializeToUtf8Bytes(new { cast, turn, before, after, later, openings, sources, openingSnapshot });
        if (bundle.Length > 8 * 1024 * 1024) throw new InvalidDataException("Saved combat bundle exceeds the replay budget.");

        var request = new OperationRequest(Guid.NewGuid().ToString("N"), "w101.combat-log-replay", "1", 30,
            WritesGame: false, Target: "saved-combat", Pins: pins);
        return new(request, (context, token) => ReviewAsync(context, reviewer,
            [("saved-combat.json", bundle)], partyHand: false, token));

        string Resolve(string file) => ResolveEvidence(workspace, file);

        JsonElement ReadReference(JsonElement reference, string pathProperty) =>
            ReadJson(reference.GetProperty(pathProperty).GetString()!, ReferenceDigest(reference));

        JsonElement? ReadOpeningSnapshot(JsonElement receipt, string receiptPath)
        {
            if (!receipt.TryGetProperty("openingSnapshotId", out var snapshotId) || snapshotId.ValueKind != JsonValueKind.String)
                return null;
            var id = snapshotId.GetString();
            var matching = receipt.GetProperty("events").EnumerateArray().Where(item =>
                item.GetProperty("kind").GetString() == "observation" &&
                item.TryGetProperty("Id", out var eventId) && eventId.GetString() == id).Take(2).ToArray();
            if (matching.Length != 1) return null;
            var file = matching[0].GetProperty("file").GetString();
            if (string.IsNullOrWhiteSpace(file) || file is "." or ".." ||
                file.IndexOfAny(['/', '\\', ':']) >= 0)
                throw new InvalidDataException("Invalid saved opening observation filename.");
            return ReadJson(Path.Combine(Path.GetDirectoryName(receiptPath)!, file));
        }

        JsonElement ReadJson(string file, string? expected = null)
        {
            var path = Resolve(file);
            var bytes = GameExperiments.BoundedBytes(path, MaximumJsonBytes);
            Pin(path, Convert.ToHexString(SHA256.HashData(bytes)), expected);
            using var document = JsonDocument.Parse(bytes);
            return document.RootElement.Clone();
        }

        void Pin(string path, string hash, string? expected)
        {
            if ((expected is not null && !hash.Equals(expected, StringComparison.OrdinalIgnoreCase)) ||
                (pins.TryGetValue(path, out var recorded) && !hash.Equals(recorded, StringComparison.OrdinalIgnoreCase)))
                throw new InvalidDataException("Saved combat evidence does not match its digest.");
            pins[path] = hash;
        }
    }

    private static string ReferenceDigest(JsonElement reference) =>
        reference.GetProperty("sha256").GetString() ?? throw new InvalidDataException("Saved combat evidence has no digest.");

    private static string ResolveEvidence(string workspace, string file)
    {
        var path = Path.GetFullPath(file, workspace);
        var relative = Path.GetRelativePath(workspace, path);
        if (relative == ".." || relative.StartsWith($"..{Path.DirectorySeparatorChar}", StringComparison.Ordinal) ||
            Path.IsPathRooted(relative))
            throw new InvalidDataException("Replay evidence must be inside the selected workspace.");
        return path;
    }

    internal static PreparedDeckJob PrepareParty(string workspace, string handFile, string bindingFile, string globeFile)
    {
        workspace = Path.GetFullPath(workspace);
        var reviewer = LocalReviewer;
        var pins = new Dictionary<string, string>(StringComparer.OrdinalIgnoreCase)
        {
            [reviewer] = GameExperiments.Digest(reviewer)
        };
        var snapshots = new[]
        {
            Snapshot(handFile, "hand.json", 8 * 1024 * 1024),
            Snapshot(bindingFile, "binding.json", 256 * 1024),
            Snapshot(globeFile, "globe.json", 64 * 1024)
        };
        var request = new OperationRequest(Guid.NewGuid().ToString("N"), "w101.party-hand-replay", "1", 30,
            WritesGame: false, Target: "saved-party-hand", Pins: pins);
        return new(request, (context, token) => ReviewAsync(context, reviewer, snapshots, partyHand: true, token));

        (string Name, byte[] Bytes) Snapshot(string source, string name, int limit)
        {
            var path = ResolveEvidence(workspace, source);
            var bytes = GameExperiments.BoundedBytes(path, limit);
            if (!pins.TryAdd(path, Convert.ToHexString(SHA256.HashData(bytes))))
                throw new InvalidDataException("Choose separate evidence files for the hand, binding and globe.");
            return (name, bytes);
        }
    }

    internal static string PartyResultMessage(JsonElement report)
    {
        if (!report.TryGetProperty("dispatchAuthorized", out var authority) || authority.ValueKind != JsonValueKind.False)
            throw new InvalidDataException("Unexpected party replay authority in report.");
        var support = report.GetProperty("support").GetString();
        var proposal = report.GetProperty("proposal");
        if (support == "waiting" && proposal.ValueKind == JsonValueKind.Null &&
            report.TryGetProperty("reason", out var reason) && reason.ValueKind == JsonValueKind.String &&
            !string.IsNullOrWhiteSpace(reason.GetString()))
            return $"Party hand reviewed. Coach withheld advice: {reason.GetString()}";
        if (support == "party-replay-advisory" && proposal.ValueKind == JsonValueKind.Object &&
            proposal.TryGetProperty("instanceId", out var id) && id.ValueKind == JsonValueKind.Number &&
            proposal.TryGetProperty("target", out var target) && target.ValueKind == JsonValueKind.Object &&
            proposal.TryGetProperty("name", out var name) && name.ValueKind == JsonValueKind.String &&
            !string.IsNullOrWhiteSpace(name.GetString()))
            return $"Party hand reviewed. Coach suggests {name.GetString()}.";
        throw new InvalidDataException("Inconsistent party replay recommendation.");
    }

    private static async Task<OperationOutcome> ReviewAsync(OperationContext context, string reviewer,
        (string Name, byte[] Bytes)[] snapshots, bool partyHand, CancellationToken token)
    {
        var start = new ProcessStartInfo(reviewer)
        {
            CreateNoWindow = true,
            UseShellExecute = false,
            RedirectStandardOutput = true,
            RedirectStandardError = true
        };
        if (partyHand) start.ArgumentList.Add("--review-party-hand");
        foreach (var (name, bytes) in snapshots)
        {
            var inputPath = Path.Combine(context.Directory, name);
            await File.WriteAllBytesAsync(inputPath, bytes, token).ConfigureAwait(false);
            start.ArgumentList.Add(inputPath);
        }
        using var process = Process.Start(start) ?? throw new InvalidOperationException("Combat replay reviewer could not start.");
        var output = process.StandardOutput.ReadToEndAsync(token);
        var errors = process.StandardError.ReadToEndAsync(token);
        try
        {
            await process.WaitForExitAsync(token).ConfigureAwait(false);
            var report = await output.ConfigureAwait(false);
            var diagnostics = await errors.ConfigureAwait(false);
            if (process.ExitCode != 0)
                return new(OperationState.Failed, $"Saved combat replay rejected: {diagnostics[..Math.Min(diagnostics.Length, 500)]}", []);

            using var parsed = JsonDocument.Parse(report);
            var message = partyHand ? PartyResultMessage(parsed.RootElement) : "Saved combat log and opening-hand forecasts completed.";
            if (!partyHand && (parsed.RootElement.GetProperty("dispatches").GetInt32() != 0 ||
                parsed.RootElement.GetProperty("liveQualified").GetBoolean()))
                throw new InvalidDataException("Unexpected combat replay authority in report.");
            var path = Path.Combine(context.Directory, partyHand ? "party-hand.json" : "combat-log.json");
            await File.WriteAllTextAsync(path, report, token).ConfigureAwait(false);
            return OperationOutcome.Completed(message, path);
        }
        catch (OperationCanceledException)
        {
            try { process.Kill(); }
            catch (InvalidOperationException) when (process.HasExited) { }
            await process.WaitForExitAsync().ConfigureAwait(false);
            try { await Task.WhenAll(output, errors).ConfigureAwait(false); }
            catch (OperationCanceledException) { }
            throw;
        }
    }
}
