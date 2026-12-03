using System.Security.Cryptography;
using System.Text.Json;
using System.Text.Json.Nodes;
using ProjectMaelstrom.Data;

namespace ProjectMaelstrom.Utilities;

/// <summary>Summary returned after publishing a verified PROP-RECORDING-ENV-01 manifest to <see cref="MaelstromDataHub"/>.</summary>
internal sealed record RecordedReplaySummary(
    string ReplayNamespace,
    string SessionId,
    int PublishedFrames,
    int TotalFrames,
    long LastVirtualTimeMs,
    bool PhysicalDispatchAllowed);

/// <summary>Replay the Battle card through the bundled Rust hand predictor without acquiring an input lease.</summary>
internal static class W101BattleCardReplay
{
    internal static bool Selected(JobCardSpec card) => card.Settings?.GetValueOrDefault("planMode") == "rust-replay";

    internal static string? Block(JobCardSpec card) =>
        !Directory.Exists(card.Settings?.GetValueOrDefault("recording")) ? "Choose a saved recording folder." :
        !File.Exists(Path.Combine(card.Settings!["recording"], "combat-turn.json")) &&
        !File.Exists(Path.Combine(card.Settings!["recording"], "recording-manifest.json")) &&
        !File.Exists(W101CombatLogReplay.LocalReviewer) ? "The bundled Rust combat reviewer is missing." : null;

    internal static PreparedDeckJob Prepare(JobCardSpec card)
    {
        if (Block(card) is { } reason) throw new InvalidOperationException(reason);
        var root = Path.GetFullPath(card.Settings!["recording"]);
        if (File.Exists(Path.Combine(root, "combat-turn.json"))) return W101RecordedBattleTurn.Prepare(root);
        var manifestFile = Path.Combine(root, "recording-manifest.json");
        if (File.Exists(manifestFile))
        {
            var manifestPins = new Dictionary<string, string> { [manifestFile] = GameExperiments.Digest(manifestFile) };
            return new(
                new(Guid.NewGuid().ToString("N"), "w101.battle-replay", "1", 600, false, "saved-combat-manifest", manifestPins),
                (owner, _) =>
                {
                    using var replayHub = new MaelstromDataHub();
                    var summary = PublishRecordingManifestToDataHub(manifestFile, root, replayHub);
                    var outPath = Path.Combine(owner.Directory, "battle-coach-replay.json");
                    GameExperiments.WriteAtomic(outPath, new
                    {
                        summary.ReplayNamespace,
                        summary.SessionId,
                        summary.PublishedFrames,
                        summary.TotalFrames,
                        summary.LastVirtualTimeMs,
                        dispatches = 0,
                        liveQualified = false,
                        physicalDispatchAllowed = false,
                    });
                    return Task.FromResult(OperationOutcome.Completed("Finished publishing hash-pinned recording manifest.", outPath));
                });
        }
        var reviewer = W101CombatLogReplay.LocalReviewer;
        var pins = new Dictionary<string, string> { [reviewer] = GameExperiments.Digest(reviewer) };
        var windows = new List<string>();
        if (File.Exists(Path.Combine(root, "encounter.json")))
        {
            var manifest = Path.Combine(root, "encounter.json");
            pins.Add(manifest, GameExperiments.Digest(manifest));
            using var doc = JsonDocument.Parse(GameExperiments.BoundedBytes(manifest, 2_000_000));
            foreach (var window in doc.RootElement.GetProperty("observerWindows").EnumerateArray())
            {
                var id = window.GetProperty("Receipt").GetProperty("Request").GetProperty("Id").GetString();
                if (!Guid.TryParseExact(id, "N", out _)) throw new InvalidDataException("Invalid observer window ID.");
                windows.Add(Path.Combine(root, "backend", "operations", id!));
            }
        }
        else windows.Add(root);
        if (windows.Count is < 1 or > 15) throw new InvalidDataException("Expected one to fifteen observer windows.");
        foreach (var window in windows)
            foreach (var file in new[] { "ui-result.json", "ui-observations.jsonl" })
            {
                var path = Path.Combine(window, file);
                if (new FileInfo(path).Length > 64_000_000) throw new InvalidDataException("Observer window exceeds replay budget.");
                pins.Add(path, GameExperiments.Digest(path));
            }
        return new(new(Guid.NewGuid().ToString("N"), "w101.battle-replay", "1", 600, false, "saved-combat", pins),
            async (owner, token) =>
            {
                var decisions = new List<object>();
                int trees = 0, hands = 0, missingRound = 0, missingCleanup = 0;
                var input = Path.Combine(owner.Directory, "last-planning-read.json");
                foreach (var window in windows)
                {
                    using var result = JsonDocument.Parse(GameExperiments.BoundedBytes(Path.Combine(window, "ui-result.json"), 2_000_000));
                    var receipt = result.RootElement;
                    var restored = receipt.GetProperty("CleanupConfirmed").GetBoolean() && receipt.GetProperty("HookRestored").GetBoolean();
                    var lineNumber = 0;
                    await foreach (var line in File.ReadLinesAsync(Path.Combine(window, "ui-observations.jsonl"), token))
                    {
                        lineNumber++;
                        using var row = JsonDocument.Parse(line);
                        var r = row.RootElement;
                        if (r.GetProperty("kind").GetString() != "tree") continue;
                        trees++;
                        if (!r.TryGetProperty("combatContext", out var ctx) || ctx.ValueKind != JsonValueKind.Object ||
                            ctx.GetProperty("handVisible").ValueKind != JsonValueKind.True ||
                            ctx.GetProperty("planningVisible").ValueKind != JsonValueKind.True) continue;
                        hands++;
                        if (!restored || r.GetProperty("complete").ValueKind != JsonValueKind.True) { missingCleanup++; continue; }
                        var ticks = r.GetProperty("observedUtcTicks").GetInt64();
                        ctx.TryGetProperty("duelCandidates", out var duel);
                        bool validRound = TryReadRound(duel, out var number);
                        if (!number.HasValue) missingRound++;
                        var (wizard, bindingIssue) = ReadSoloOwner(ctx);
                        string? encounter = duel.ValueKind == JsonValueKind.Object &&
                            duel.TryGetProperty("duelId", out var id) && id.ValueKind == JsonValueKind.String
                            ? id.GetString() : null;
                        if (wizard is null || string.IsNullOrWhiteSpace(encounter))
                        {
                            decisions.Add(new { window = Path.GetFileName(window), lineNumber, ticks, round = number,
                                status = "player-or-encounter-unbound", reason = bindingIssue ?? "duel-id-missing", proposal = (object?)null });
                            continue;
                        }
                        if (!validRound)
                        {
                            decisions.Add(new { window = Path.GetFileName(window), lineNumber, ticks, round = number,
                                status = "invalid-observed-round", proposal = (object?)null });
                            continue;
                        }
                        GameExperiments.WriteAtomic(input, new { Target = receipt.GetProperty("Target"), ObservedUtcTicks = ticks,
                            CleanupConfirmed = restored, CombatContext = NativeKeys(ctx) });
                        var forecast = await W101BattlePrediction.ReadAsync(reviewer, input, token).ConfigureAwait(false);
                        string? advisory = forecast is { } prediction ? BindSavedForecast(prediction, ctx, wizard, encounter, number, ticks) : null;
                        var reason = WithheldReason(forecast, advisory);
                        var duplicate = reason == "no-supported-observed-castable-play" && forecast is { } abstention
                            ? ReviewDuplicate(abstention, ctx, wizard, encounter, number, ticks) : null;
                        decisions.Add(new { window = Path.GetFileName(window), lineNumber, ticks, round = number,
                            status = advisory ?? "no-bound-forecast",
                            reason, handManagement = duplicate is null ? null : new { action = "discard-duplicate",
                                instanceId = duplicate.SpellId, name = duplicate.TemplateName, dispatchAuthorized = false },
                            proposal = advisory is null ? null : forecast?.GetProperty("proposal"), basis = forecast?.GetProperty("basis"),
                            preparation = forecast is { } report && report.TryGetProperty("preparation", out var preparation)
                                ? (JsonElement?)preparation : null });
                    }
                }
                var path = Path.Combine(owner.Directory, "battle-coach-replay.json");
                GameExperiments.WriteAtomic(path, new { trees, hands, missingRound, missingCleanup, decisions,
                    dispatches = 0, liveQualified = false, battleOutcome = (string?)null });
                return OperationOutcome.Completed("Finished reviewing saved Battle observations.", path);
            });
    }

    internal static W101CombatCardCandidate? ReviewDuplicate(JsonElement forecast, JsonElement source, string wizard,
        string encounter, int? round, long ticks)
    {
        static bool TextEquals(JsonElement row, string key, string expected) => row.TryGetProperty(key, out var value) &&
            value.ValueKind == JsonValueKind.String && value.ValueEquals(expected);
        if (round is not > 0 || ticks <= 0 || forecast.ValueKind != JsonValueKind.Object ||
            !TextEquals(forecast, "support", "waiting") ||
            !forecast.TryGetProperty("proposal", out var proposal) || proposal.ValueKind != JsonValueKind.Null ||
            !TextEquals(forecast, "reason", "no-supported-observed-castable-play") ||
            !forecast.TryGetProperty("dispatchAuthorized", out var auth) || auth.ValueKind != JsonValueKind.False ||
            !forecast.TryGetProperty("basis", out var basis) || basis.ValueKind != JsonValueKind.Object ||
            !TextEquals(basis, "wizard", wizard) || !TextEquals(basis, "duelId", encounter) ||
            !basis.TryGetProperty("round", out var turn) || turn.ValueKind != JsonValueKind.Number || !turn.TryGetInt32(out var n) || n != round ||
            !TextEquals(basis, "observedUtcTicks", FormattableString.Invariant($"{ticks}")) ||
            source.ValueKind != JsonValueKind.Object || ReadSoloOwner(source).Owner != wizard ||
            !source.TryGetProperty("fieldCandidates", out var fields) ||
            fields.ValueKind != JsonValueKind.Object || !fields.TryGetProperty("cards", out var cards) || cards.ValueKind != JsonValueKind.Array ||
            cards.EnumerateArray().Any(c => c.ValueKind != JsonValueKind.Object ||
                !c.TryGetProperty("treasure", out var treasure) || treasure.ValueKind is not (JsonValueKind.False or JsonValueKind.True) ||
                !c.TryGetProperty("enchantmentId", out var enchant) || enchant.ValueKind != JsonValueKind.Number ||
                !c.TryGetProperty("grayedCandidate", out var gray) || gray.ValueKind is not (JsonValueKind.False or JsonValueKind.True)))
            return null;
        W101CombatUiContext? hand;
        try { hand = source.Deserialize<W101CombatUiContext>(WizwalkerOperation.Json); }
        catch (JsonException) { return null; }
        return hand?.DuelCandidates is { } observed && observed.DuelId == encounter && observed.Round == round
            ? W101LiveBattlePlanning.DuplicateUtility(hand, wizard) : null;
    }

    internal static string? WithheldReason(JsonElement? forecast, string? advisory)
    {
        if (advisory is not null) return null;
        if (forecast is not { ValueKind: JsonValueKind.Object } report) return "reviewer-unavailable";
        if (report.TryGetProperty("support", out var support) && support.ValueKind == JsonValueKind.String &&
            support.GetString() == "waiting" && report.TryGetProperty("reason", out var reason) &&
            reason.ValueKind == JsonValueKind.String && reason.GetString() is { Length: > 0 } explanation)
            return explanation;
        return "forecast-binding-unconfirmed";
    }

    internal static bool TryReadRound(JsonElement duel, out int? number)
    {
        number = null;
        if (duel.ValueKind != JsonValueKind.Object) return false;
        if (!duel.TryGetProperty("round", out var round) || round.ValueKind == JsonValueKind.Null) return true;
        if (round.ValueKind != JsonValueKind.Number || !round.TryGetInt32(out var observed) || observed < 1) return false;
        number = observed;
        return true;
    }

    internal static string? BindSavedForecast(JsonElement prediction, JsonElement source, string wizard, string encounter,
        int? round, long ticks)
    {
        var play = W101CombatPrediction.DecodeObservedPlay(prediction, wizard, encounter, round, ticks);
        if (play is not { } bound) return null;
        if (round.HasValue) return "base-model-advisory";

        // Check the proposed instance and destination in this very tree. No turn, geometry or dispatch
        // identity is constructed from a replay that lacks a round number.
        W101CombatUiContext? hand;
        try { hand = source.Deserialize<W101CombatUiContext>(WizwalkerOperation.Json); }
        catch (JsonException) { return null; }
        if (hand is not { PlanningVisible: true, HandVisible: true, Controls.Length: > 0 and <= 64,
                DuelCandidates: { Status: "matched", Phase: "planning", Round: null } duel,
                FieldCandidates: { Cards.Length: > 0 and <= 16, Rejected.Length: 0, Participants.Length: >= 2 and <= 8 } fields } ||
            duel.DuelId != encounter || ReadSoloOwner(source).Owner != wizard ||
            fields.Cards.Any(card => card is null || card.CheckedCandidate != false) ||
            fields.Cards.Where(card => card.SpellId == bound.Instance).ToArray() is not [{ CastableCandidate: true, GrayedCandidate: false } selected] ||
            fields.Cards.Count(card => card.ControlIndex == selected.ControlIndex) != 1 ||
            hand.Controls.Where(c => c?.Index == selected.ControlIndex).ToArray() is not [{ Kind: "hand-descendant", Visible: true, Enabled: true }])
            return null;
        var roster = fields.Participants;
        if (roster.Any(p => p is null || string.IsNullOrWhiteSpace(p.OwnerId)) ||
            duel.ParticipantOwnerIds?.Length != roster.Length ||
            roster.Select(p => p.OwnerId).Distinct(StringComparer.Ordinal).Count() != roster.Length ||
            !roster.Select(p => p.OwnerId).ToHashSet(StringComparer.Ordinal).SetEquals(duel.ParticipantOwnerIds) ||
            roster.Where(p => p.IsPlayer).ToArray() is not [{ HealthHidden: false, Health: > 0 } self])
            return null;
        var enemies = roster.Where(p => p.TeamId != self.TeamId && !p.HealthHidden && p.Health > 0)
            .Select(p => p.OwnerId).ToHashSet(StringComparer.Ordinal);
        bool targetObserved = bound.Target.Kind switch
        {
            "caster" => bound.Target.SubjectId == self.OwnerId,
            "enemy" => bound.Target.SubjectId is { } target && enemies.Contains(target),
            "all_enemies" => enemies.SetEquals(prediction.GetProperty("proposal").GetProperty("target")
                .GetProperty("subjects").EnumerateArray().Select(id => id.GetString()!)),
            _ => false
        };
        return targetObserved ? "unnumbered-hand-advisory" : null;
    }

    // A single observed player can bind a solo hand only if every roster entry has a known player flag.
    internal static (string? Owner, string? Issue) ReadSoloOwner(JsonElement context)
    {
        if (!context.TryGetProperty("fieldCandidates", out var fields) || fields.ValueKind != JsonValueKind.Object ||
            !fields.TryGetProperty("participants", out var roster) || roster.ValueKind != JsonValueKind.Array)
            return (null, "roster-missing");

        string? owner = null;
        int players = 0;
        foreach (var member in roster.EnumerateArray())
        {
            if (member.ValueKind != JsonValueKind.Object || !member.TryGetProperty("isPlayer", out var flag) ||
                flag.ValueKind is not (JsonValueKind.True or JsonValueKind.False))
                return (null, "player-flag-unknown");
            if (!flag.GetBoolean()) continue;
            players++;
            owner = member.TryGetProperty("ownerId", out var id) && id.ValueKind == JsonValueKind.String ? id.GetString() : null;
        }
        if (players == 0) return (null, "no-player-observed");
        if (players > 1) return (null, "multiple-players-without-local-binding");
        return string.IsNullOrWhiteSpace(owner) ? (null, "player-owner-id-missing") : (owner, null);
    }

    // Worker JSON uses lower camel case. Preserve absent/null fields during conversion to the native read schema.
    private static JsonNode? NativeKeys(JsonElement element) => element.ValueKind switch
    {
        JsonValueKind.Object => new JsonObject(element.EnumerateObject().Select(p =>
            KeyValuePair.Create(char.ToUpperInvariant(p.Name[0]) + p.Name[1..], NativeKeys(p.Value)))),
        JsonValueKind.Array => new JsonArray(element.EnumerateArray().Select(NativeKeys).ToArray()),
        _ => JsonNode.Parse(element.GetRawText())
    };

    /// <summary>
    /// Verifies a hash-pinned <c>PROP-RECORDING-ENV-01</c> manifest on disk and publishes synchronized
    /// observations up to <paramref name="decisionTimeMs"/> through <paramref name="hub"/> under an
    /// explicit <c>replay::*</c> namespace with <c>MayDispatch = false</c> and <c>scorer_truth</c> stripped.
    /// Fails closed on empty timelines, path traversal, corrupt SHA-256 digests, stale session IDs,
    /// cross-window leakage, or non-monotonic virtual times.
    /// </summary>
    internal static RecordedReplaySummary PublishRecordingManifestToDataHub(
        string manifestPath,
        string recordingDir,
        MaelstromDataHub hub,
        long? decisionTimeMs = null)
    {
        ArgumentNullException.ThrowIfNull(hub);
        if (string.IsNullOrWhiteSpace(manifestPath) || !File.Exists(manifestPath))
        {
            throw new FileNotFoundException("Recording manifest not found.", manifestPath);
        }

        if (string.IsNullOrWhiteSpace(recordingDir) || !Directory.Exists(recordingDir))
        {
            throw new DirectoryNotFoundException($"Recording directory not found: '{recordingDir}'.");
        }

        byte[] manifestBytes = GameExperiments.BoundedBytes(manifestPath, 16_000_000);
        using var doc = JsonDocument.Parse(manifestBytes);
        var root = doc.RootElement;
        if (root.ValueKind != JsonValueKind.Object)
        {
            throw new InvalidDataException("Recording manifest root must be a JSON object.");
        }

        string sessionId = root.TryGetProperty("session_id", out var sessEl) && sessEl.ValueKind == JsonValueKind.String
            ? sessEl.GetString() ?? string.Empty
            : string.Empty;
        string targetWindowId = root.TryGetProperty("target_window_id", out var winEl) && winEl.ValueKind == JsonValueKind.String
            ? winEl.GetString() ?? string.Empty
            : string.Empty;
        if (string.IsNullOrWhiteSpace(sessionId) || sessionId.Contains('/') || sessionId.Contains('\\'))
        {
            throw new InvalidDataException("Recording manifest session_id must be non-empty and free of path separators.");
        }

        if (string.IsNullOrWhiteSpace(targetWindowId))
        {
            throw new InvalidDataException("Recording manifest target_window_id must be non-empty.");
        }

        string canonicalRoot = Path.GetFullPath(recordingDir);
        string rootWithSep = canonicalRoot.EndsWith(Path.DirectorySeparatorChar)
            ? canonicalRoot
            : canonicalRoot + Path.DirectorySeparatorChar;

        var declaredAssets = new HashSet<string>(StringComparer.Ordinal);
        if (root.TryGetProperty("assets", out var assetsEl) && assetsEl.ValueKind == JsonValueKind.Array)
        {
            foreach (var asset in assetsEl.EnumerateArray())
            {
                string assetId = asset.GetProperty("asset_id").GetString() ?? string.Empty;
                string relPath = asset.GetProperty("relative_path").GetString() ?? string.Empty;
                string expectedSha = asset.GetProperty("sha256").GetString() ?? string.Empty;
                if (string.IsNullOrWhiteSpace(assetId) || string.IsNullOrWhiteSpace(relPath) ||
                    expectedSha.Length != 64 || !expectedSha.All(Uri.IsHexDigit))
                {
                    throw new InvalidDataException($"Asset '{assetId}' has invalid metadata or SHA-256 digest.");
                }

                if (Path.IsPathRooted(relPath))
                {
                    throw new InvalidDataException($"Asset '{assetId}' path '{relPath}' must be relative.");
                }

                string fullAssetPath = Path.GetFullPath(Path.Combine(canonicalRoot, relPath));
                if (!fullAssetPath.StartsWith(rootWithSep, StringComparison.OrdinalIgnoreCase))
                {
                    throw new InvalidDataException($"Asset '{assetId}' path '{relPath}' escapes recording directory.");
                }

                if (!File.Exists(fullAssetPath))
                {
                    throw new FileNotFoundException($"Referenced asset '{assetId}' is missing.", fullAssetPath);
                }

                byte[] assetBytes = File.ReadAllBytes(fullAssetPath);
                string actualSha = Convert.ToHexString(SHA256.HashData(assetBytes));
                if (!string.Equals(actualSha, expectedSha, StringComparison.OrdinalIgnoreCase))
                {
                    throw new InvalidDataException($"Corrupt SHA-256 for asset '{assetId}': expected {expectedSha}, actual {actualSha}.");
                }

                declaredAssets.Add(assetId);
            }
        }

        if (!root.TryGetProperty("frames", out var framesEl) || framesEl.ValueKind != JsonValueKind.Array || framesEl.GetArrayLength() == 0)
        {
            throw new InvalidDataException("Recording manifest contains zero frames.");
        }

        string replayNamespace = $"replay::{sessionId}";
        long? previousTime = null;
        int totalFrames = framesEl.GetArrayLength();
        int publishedFrames = 0;
        long lastVirtualTime = 0;

        foreach (var frame in framesEl.EnumerateArray())
        {
            long vt = frame.GetProperty("clock").GetProperty("virtual_time_ms").GetInt64();
            if (previousTime.HasValue && vt < previousTime.Value)
            {
                throw new InvalidDataException($"Non-monotonic virtual_time_ms: {vt} < {previousTime.Value}.");
            }

            previousTime = vt;

            var binding = frame.GetProperty("binding");
            string frameSession = binding.GetProperty("target_session_id").GetString() ?? string.Empty;
            string frameWindow = binding.GetProperty("target_window_id").GetString() ?? string.Empty;
            if (!string.Equals(frameSession, sessionId, StringComparison.Ordinal))
            {
                throw new InvalidDataException($"Stale session identity in frame: expected '{sessionId}', got '{frameSession}'.");
            }

            if (!string.Equals(frameWindow, targetWindowId, StringComparison.Ordinal))
            {
                throw new InvalidDataException($"Cross-window leakage in frame: expected '{targetWindowId}', got '{frameWindow}'.");
            }

            if (frame.TryGetProperty("asset_ids", out var frameAssets) && frameAssets.ValueKind == JsonValueKind.Array)
            {
                foreach (var aidEl in frameAssets.EnumerateArray())
                {
                    string aid = aidEl.GetString() ?? string.Empty;
                    if (!declaredAssets.Contains(aid))
                    {
                        throw new InvalidDataException($"Frame references undeclared asset '{aid}'.");
                    }
                }
            }

            // Causal barrier: do not reveal frames after decisionTimeMs.
            if (decisionTimeMs.HasValue && vt > decisionTimeMs.Value)
            {
                continue;
            }

            // Strip out-of-band scorer_truth before publishing into DataHub.
            var sanitized = new JsonObject
            {
                ["replay_namespace"] = replayNamespace,
                ["frame_id"] = frame.GetProperty("frame_id").GetString(),
                ["virtual_time_ms"] = vt,
                ["binding"] = JsonNode.Parse(binding.GetRawText()),
                ["pixel_observation"] = frame.TryGetProperty("pixel_observation", out var pix) && pix.ValueKind != JsonValueKind.Null
                    ? JsonNode.Parse(pix.GetRawText()) : null,
                ["ui_tree_observation"] = frame.TryGetProperty("ui_tree_observation", out var tree) && tree.ValueKind != JsonValueKind.Null
                    ? JsonNode.Parse(tree.GetRawText()) : null,
                ["telemetry_observation"] = frame.TryGetProperty("telemetry_observation", out var tel) && tel.ValueKind != JsonValueKind.Null
                    ? JsonNode.Parse(tel.GetRawText()) : null,
            };

            bool inCombat =
                (frame.TryGetProperty("telemetry_observation", out var tObs) && tObs.ValueKind == JsonValueKind.Object &&
                 tObs.TryGetProperty("in_combat", out var tc) && tc.ValueKind == JsonValueKind.True) ||
                (frame.TryGetProperty("pixel_observation", out var pObs) && pObs.ValueKind == JsonValueKind.Object &&
                 pObs.TryGetProperty("in_combat", out var pc) && pc.ValueKind == JsonValueKind.True);

            hub.PublishRecordedObservation(replayNamespace, vt, inCombat, sanitized.ToJsonString());
            publishedFrames++;
            lastVirtualTime = vt;
        }

        if (publishedFrames == 0)
        {
            throw new InvalidDataException($"No frames eligible at or before decisionTimeMs={decisionTimeMs}.");
        }

        return new RecordedReplaySummary(
            replayNamespace,
            sessionId,
            publishedFrames,
            totalFrames,
            lastVirtualTime,
            PhysicalDispatchAllowed: false);
    }
}
