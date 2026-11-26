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
        return new(request, (context, token) => ReviewAsync(context, reviewer, bundle, token));

        string Resolve(string file)
        {
            var path = Path.GetFullPath(file, workspace);
            var relative = Path.GetRelativePath(workspace, path);
            if (relative == ".." || relative.StartsWith($"..{Path.DirectorySeparatorChar}", StringComparison.Ordinal) ||
                Path.IsPathRooted(relative))
                throw new InvalidDataException("Replay evidence must be inside the selected workspace.");
            return path;
        }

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

    private static async Task<OperationOutcome> ReviewAsync(OperationContext context, string reviewer, byte[] bundle,
        CancellationToken token)
    {
        var inputPath = Path.Combine(context.Directory, "saved-combat.json");
        await File.WriteAllBytesAsync(inputPath, bundle, token).ConfigureAwait(false);
        var start = new ProcessStartInfo(reviewer)
        {
            CreateNoWindow = true,
            UseShellExecute = false,
            RedirectStandardOutput = true,
            RedirectStandardError = true
        };
        start.ArgumentList.Add(inputPath);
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
            if (parsed.RootElement.GetProperty("dispatches").GetInt32() != 0 ||
                parsed.RootElement.GetProperty("liveQualified").GetBoolean())
                throw new InvalidDataException("Unexpected combat replay authority in report.");
            var path = Path.Combine(context.Directory, "combat-log.json");
            await File.WriteAllTextAsync(path, report, token).ConfigureAwait(false);
            return OperationOutcome.Completed("Saved combat log and opening-hand forecasts completed.", path);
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
