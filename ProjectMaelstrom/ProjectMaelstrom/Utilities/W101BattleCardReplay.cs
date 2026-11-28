using System.Text.Json;
using System.Text.Json.Nodes;

namespace ProjectMaelstrom.Utilities;

/// <summary>Replay the Battle card through the bundled Rust hand predictor without acquiring an input lease.</summary>
internal static class W101BattleCardReplay
{
    internal static bool Selected(JobCardSpec card) => card.Settings?.GetValueOrDefault("planMode") == "rust-replay";

    internal static string? Block(JobCardSpec card) =>
        !Directory.Exists(card.Settings?.GetValueOrDefault("recording")) ? "Choose a saved recording folder." :
        !File.Exists(W101CombatLogReplay.LocalReviewer) ? "The bundled Rust combat reviewer is missing." : null;

    internal static PreparedDeckJob Prepare(JobCardSpec card)
    {
        if (Block(card) is { } reason) throw new InvalidOperationException(reason);
        var root = Path.GetFullPath(card.Settings!["recording"]);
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
                        if (!ctx.TryGetProperty("duelCandidates", out var duel) || duel.ValueKind != JsonValueKind.Object ||
                            !duel.TryGetProperty("round", out var round) || round.ValueKind != JsonValueKind.Number || !round.TryGetInt32(out var number) || number < 1)
                        { missingRound++; continue; }
                        var ticks = r.GetProperty("observedUtcTicks").GetInt64();
                        var (wizard, bindingIssue) = ReadSoloOwner(ctx);
                        string? encounter = duel.TryGetProperty("duelId", out var id) && id.ValueKind == JsonValueKind.String
                            ? id.GetString() : null;
                        if (wizard is null || string.IsNullOrWhiteSpace(encounter))
                        {
                            decisions.Add(new { window = Path.GetFileName(window), lineNumber, ticks, round = number,
                                status = "player-or-encounter-unbound", reason = bindingIssue ?? "duel-id-missing", proposal = (object?)null });
                            continue;
                        }
                        GameExperiments.WriteAtomic(input, new { Target = receipt.GetProperty("Target"), ObservedUtcTicks = ticks,
                            CleanupConfirmed = restored, CombatContext = NativeKeys(ctx) });
                        var forecast = await W101BattlePrediction.ReadAsync(reviewer, input, token).ConfigureAwait(false);
                        var expected = new W101CoachContext($"{encounter}-{ticks}", wizard, encounter, number, ticks / TimeSpan.TicksPerMillisecond);
                        var advice = forecast is { } prediction ? W101CombatPrediction.Decode(prediction, expected, ticks) : null;
                        decisions.Add(new { window = Path.GetFileName(window), lineNumber, ticks, round = number,
                            status = advice?.Suggestion is null ? "no-bound-forecast" : "base-model-advisory",
                            proposal = advice?.Suggestion is null ? null : forecast?.GetProperty("proposal"), basis = forecast?.GetProperty("basis") });
                    }
                }
                var path = Path.Combine(owner.Directory, "battle-coach-replay.json");
                GameExperiments.WriteAtomic(path, new { trees, hands, missingRound, missingCleanup, decisions,
                    dispatches = 0, liveQualified = false, battleOutcome = (string?)null });
                return OperationOutcome.Completed("Finished reviewing saved Battle observations.", path);
            });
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
}
