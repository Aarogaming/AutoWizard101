using System.Drawing;
using System.Text.Json;
using System.Text.Json.Nodes;
using ProjectMaelstrom.Data;
using ProjectMaelstrom.Routing;

namespace ProjectMaelstrom.Utilities;

internal sealed record SkeletonSensorSpec(
    string FactId,
    string Kind,
    string RoiKey,
    string Orientation = "horizontal",
    double? MinConfidence = null);

/// <summary>
/// Declarative, pin-driven game adapter skeleton backed by <c>manifest.json</c>,
/// <c>hud-calib.json</c>, and optional <c>decks.json</c>. Allows Maelstrom to onboard
/// and extend new environments (such as Minecraft) by pinning ROIs, sensors, actions,
/// and starter decks to the skeleton without writing game-specific C# code.
/// </summary>
internal sealed class GameAdapterSkeleton
{
    private static readonly JsonSerializerOptions WriteJson = new() { WriteIndented = true };
    private static readonly HashSet<string> AllowedSensorKinds = new(StringComparer.Ordinal)
    {
        "ocr_region", "bar_gauge", "template_match", "audio_cue", "adapter_hook"
    };

    private readonly Dictionary<string, RectangleF> _rois = new(StringComparer.Ordinal);
    private readonly Dictionary<string, MaelstromRoiSpec> _roiSpecs = new(StringComparer.Ordinal);
    private readonly Dictionary<string, SkeletonSensorSpec> _sensors = new(StringComparer.Ordinal);
    private readonly Dictionary<string, SubDeckDefinition> _decks = new(StringComparer.Ordinal);
    private JsonObject _manifestJson;
    private JsonObject _hudCalibJson;

    internal string GameDirectory { get; }
    internal string GameId { get; }
    internal string PackRevision { get; }
    internal string? Archetype { get; }
    internal string? EngineCompat { get; }
    internal string? GameBuildFingerprint { get; }
    internal ReversibilityTier DefaultReversibility { get; }
    internal IReadOnlyList<string> KeepOutSemantics { get; }
    internal GameAdapterManifest Manifest { get; }
    internal IReadOnlyDictionary<string, RectangleF> Rois => _rois;
    internal IReadOnlyDictionary<string, MaelstromRoiSpec> RoiSpecs => _roiSpecs;
    internal IReadOnlyDictionary<string, SkeletonSensorSpec> Sensors => _sensors;
    internal IReadOnlyDictionary<string, SubDeckDefinition> Decks => _decks;

    private GameAdapterSkeleton(
        string gameDirectory,
        string gameId,
        string packRevision,
        string? archetype,
        string? engineCompat,
        string? gameBuildFingerprint,
        ReversibilityTier defaultReversibility,
        IReadOnlyList<string> keepOutSemantics,
        GameAdapterManifest manifest,
        JsonObject manifestJson,
        JsonObject hudCalibJson)
    {
        GameDirectory = gameDirectory;
        GameId = gameId;
        PackRevision = packRevision;
        Archetype = archetype;
        EngineCompat = engineCompat;
        GameBuildFingerprint = gameBuildFingerprint;
        DefaultReversibility = defaultReversibility;
        KeepOutSemantics = keepOutSemantics;
        Manifest = manifest;
        _manifestJson = manifestJson;
        _hudCalibJson = hudCalibJson;
    }

    internal static GameAdapterSkeleton LoadFromDirectory(string gameDirectory)
    {
        ArgumentException.ThrowIfNullOrWhiteSpace(gameDirectory);
        string dir = Path.GetFullPath(gameDirectory);
        string manifestPath = Path.Combine(dir, "manifest.json");
        string calibPath = Path.Combine(dir, "hud-calib.json");
        if (!File.Exists(manifestPath))
            throw new FileNotFoundException("Adapter manifest.json not found.", manifestPath);
        if (!File.Exists(calibPath))
            throw new FileNotFoundException("Adapter hud-calib.json not found.", calibPath);

        var manifestJson = JsonNode.Parse(File.ReadAllText(manifestPath)) as JsonObject
            ?? throw new InvalidDataException("manifest.json must be a JSON object.");
        var hudCalibJson = JsonNode.Parse(File.ReadAllText(calibPath)) as JsonObject
            ?? throw new InvalidDataException("hud-calib.json must be a JSON object.");

        if (manifestJson["schema_version"]?.GetValue<int>() != 1)
            throw new InvalidDataException("manifest.json schema_version must be 1.");
        string gameId = manifestJson["game_id"]?.GetValue<string>()
            ?? throw new InvalidDataException("manifest.json missing game_id.");
        string packRev = manifestJson["pack_revision"]?.GetValue<string>()
            ?? throw new InvalidDataException("manifest.json missing pack_revision.");
        string? archetype = manifestJson["archetype"]?.GetValue<string>();
        if (archetype is not null && archetype is not ("3d-action" or "macro-ui" or "turn-based" or "desktop" or "browser-portal"))
            throw new InvalidDataException($"manifest.json unsupported archetype '{archetype}'.");
        string? engineCompat = manifestJson["engine_compat"]?.GetValue<string>();
        string? buildFingerprint = manifestJson["game_build_fingerprint"]?.GetValue<string>();
        ReversibilityTier defaultRev = ReversibilityTier.Reversible;
        if (manifestJson["default_reversibility"]?.GetValue<string>() is { } rawRev &&
            !Enum.TryParse(rawRev, ignoreCase: false, out defaultRev))
        {
            throw new InvalidDataException($"manifest.json invalid default_reversibility '{rawRev}'.");
        }
        var keepOuts = new List<string>();
        if (manifestJson["keep_out_semantics"] is JsonArray koArr)
        {
            foreach (var item in koArr)
            {
                if (item?.GetValue<string>() is { Length: > 0 } k)
                    keepOuts.Add(k);
            }
        }

        var skills = new List<string>();
        if (manifestJson["inherits_skills"] is JsonArray skillArr)
        {
            foreach (var item in skillArr)
            {
                if (item?.GetValue<string>() is { Length: > 0 } s)
                    skills.Add(s);
            }
        }

        var manifest = new GameAdapterManifest(
            gameId,
            skills,
            new Dictionary<string, Func<string>>(StringComparer.Ordinal));
        var skeleton = new GameAdapterSkeleton(
            dir,
            gameId,
            packRev,
            archetype,
            engineCompat,
            buildFingerprint,
            defaultRev,
            keepOuts,
            manifest,
            manifestJson,
            hudCalibJson);

        skeleton.ParseHudCalib(hudCalibJson);
        skeleton.ParseSensors(manifestJson);
        skeleton.ParseBindings(manifestJson);
        skeleton.LoadDecksIfPresent(Path.Combine(dir, "decks.json"));
        return skeleton;
    }

    internal void PinRoi(string roiKey, RectangleF normalizedBounds)
    {
        ArgumentException.ThrowIfNullOrWhiteSpace(roiKey);
        ValidateNormalizedRect(normalizedBounds, roiKey);
        _rois[roiKey] = normalizedBounds;
        _roiSpecs[roiKey] = new MaelstromRoiSpec(normalizedBounds);

        int dot = roiKey.IndexOf('.');
        JsonObject targetSection = _hudCalibJson;
        string leaf = roiKey;
        if (dot > 0 && dot < roiKey.Length - 1)
        {
            string sectionName = roiKey[..dot];
            leaf = roiKey[(dot + 1)..];
            if (_hudCalibJson[sectionName] is not JsonObject sec)
            {
                sec = new JsonObject();
                _hudCalibJson[sectionName] = sec;
            }
            targetSection = sec;
        }
        targetSection[leaf] = new JsonObject
        {
            ["x"] = Math.Round(normalizedBounds.X, 4),
            ["y"] = Math.Round(normalizedBounds.Y, 4),
            ["width"] = Math.Round(normalizedBounds.Width, 4),
            ["height"] = Math.Round(normalizedBounds.Height, 4),
        };
    }

    internal void PinSensor(
        string factId,
        string kind,
        string roiKey,
        string orientation = "horizontal",
        double? minConfidence = null)
    {
        ArgumentException.ThrowIfNullOrWhiteSpace(factId);
        ArgumentException.ThrowIfNullOrWhiteSpace(roiKey);
        if (!AllowedSensorKinds.Contains(kind))
            throw new ArgumentException($"Unsupported sensor kind '{kind}'.", nameof(kind));
        if (!_rois.ContainsKey(roiKey))
            throw new InvalidDataException($"ROI '{roiKey}' must be pinned in hud-calib.json before pinning sensor '{factId}'.");
        if (kind == "template_match" && minConfidence is not (> 0.0 and <= 1.0))
            throw new ArgumentOutOfRangeException(nameof(minConfidence), "template_match requires minConfidence in (0, 1].");

        var spec = new SkeletonSensorSpec(factId, kind, roiKey, orientation, minConfidence);
        _sensors[factId] = spec;

        if (_manifestJson["provides_data"] is not JsonObject provides)
        {
            provides = new JsonObject();
            _manifestJson["provides_data"] = provides;
        }
        var node = new JsonObject
        {
            ["kind"] = kind,
            ["roi_key"] = roiKey,
        };
        if (kind == "bar_gauge")
            node["orientation"] = orientation;
        if (minConfidence is { } conf)
            node["min_confidence"] = Math.Round(conf, 4);
        provides[factId] = node;
    }

    internal int PinAction(
        string semanticAction,
        string inputKind,
        string inputToken,
        string provenance = "EmpiricalLiveObservation",
        bool verified = false,
        params string[] dependentCards)
    {
        ArgumentException.ThrowIfNullOrWhiteSpace(semanticAction);
        ArgumentException.ThrowIfNullOrWhiteSpace(inputKind);
        ArgumentException.ThrowIfNullOrWhiteSpace(inputToken);

        int rev = Manifest.ProposeBinding(semanticAction, inputKind, inputToken, provenance, dependentCards);
        if (verified)
            Manifest.PromoteBinding(semanticAction);

        WriteActionToManifest(semanticAction, inputKind, inputToken, rev, provenance, verified);
        return rev;
    }

    internal int PromoteAction(string semanticAction)
    {
        ArgumentException.ThrowIfNullOrWhiteSpace(semanticAction);
        if (!Manifest.Bindings.TryGetValue(semanticAction, out var slot))
            throw new KeyNotFoundException($"Action '{semanticAction}' is not pinned in '{GameId}'.");

        Manifest.PromoteBinding(semanticAction);
        var active = slot.Active;
        WriteActionToManifest(semanticAction, active.InputKind, active.InputToken, active.Revision, active.EvidenceNote, verified: true);
        return active.Revision;
    }

    private void WriteActionToManifest(
        string semanticAction,
        string inputKind,
        string inputToken,
        int rev,
        string provenance,
        bool verified)
    {
        var triggerNode = BuildTriggerNode(inputKind, inputToken);
        var depsArray = new JsonArray();
        foreach (var card in Manifest.Bindings[semanticAction].DependentCards.Order(StringComparer.Ordinal))
            depsArray.Add(card);

        if (verified)
        {
            if (_manifestJson["requires_functions"] is not JsonObject funcs)
            {
                funcs = new JsonObject();
                _manifestJson["requires_functions"] = funcs;
            }
            funcs[semanticAction] = new JsonObject
            {
                ["trigger"] = triggerNode,
                ["revision"] = rev,
                ["status"] = "Verified",
                ["provenance"] = provenance,
                ["dependent_cards"] = depsArray,
            };
            if (_manifestJson["skeleton_slots"] is JsonObject slots)
                slots.Remove(semanticAction);
        }
        else
        {
            if (_manifestJson["skeleton_slots"] is JsonObject slots)
            {
                slots[semanticAction] = new JsonObject
                {
                    ["slot_kind"] = "control_binding",
                    ["status"] = "Candidate",
                    ["active_revision"] = rev,
                    ["active_trigger"] = triggerNode,
                    ["provenance"] = provenance,
                    ["dependent_cards"] = depsArray,
                };
            }
            else
            {
                slots = new JsonObject
                {
                    [semanticAction] = new JsonObject
                    {
                        ["slot_kind"] = "control_binding",
                        ["status"] = "Candidate",
                        ["active_revision"] = rev,
                        ["active_trigger"] = triggerNode,
                        ["provenance"] = provenance,
                        ["dependent_cards"] = depsArray,
                    }
                };
                _manifestJson["skeleton_slots"] = slots;
            }
        }
    }

    internal void PinDeck(SubDeckDefinition deck)
    {
        ArgumentNullException.ThrowIfNull(deck);
        ArgumentException.ThrowIfNullOrWhiteSpace(deck.DeckId);
        _decks[deck.DeckId] = deck;
    }

    internal void Save()
    {
        Directory.CreateDirectory(GameDirectory);
        WriteAtomicText(Path.Combine(GameDirectory, "manifest.json"), _manifestJson.ToJsonString(WriteJson) + "\n");
        WriteAtomicText(Path.Combine(GameDirectory, "hud-calib.json"), _hudCalibJson.ToJsonString(WriteJson) + "\n");
        if (_decks.Count > 0)
        {
            var ordered = _decks.Values.OrderBy(d => d.DeckId, StringComparer.Ordinal).ToArray();
            WriteAtomicText(Path.Combine(GameDirectory, "decks.json"), JsonSerializer.Serialize(ordered, WriteJson) + "\n");
        }
    }

    internal DataBorrow EvaluateFrame(
        byte[] bgra,
        int width,
        int height,
        MaelstromDataHub hub,
        string subject,
        Func<string, byte[], int, int, RectangleF, double>? barGaugeReader = null,
        Func<string, byte[], int, int, RectangleF, string?>? ocrReader = null,
        Func<byte, byte, byte, bool>? defaultBarPredicate = null,
        Func<string, byte[], int, int, RectangleF, double, double?>? templateReader = null)
    {
        ArgumentNullException.ThrowIfNull(bgra);
        ArgumentNullException.ThrowIfNull(hub);
        var predicate = defaultBarPredicate ?? MaelstromDesktopSensors.IsRedChromaInvariant;
        var facts = new Dictionary<string, JsonElement>(StringComparer.OrdinalIgnoreCase);

        foreach (var sensor in _sensors.Values)
        {
            RectangleF roi;
            if (_roiSpecs.TryGetValue(sensor.RoiKey, out var spec))
                roi = spec.ToNormalizedRect(width, height);
            else if (!_rois.TryGetValue(sensor.RoiKey, out roi))
                continue;
            switch (sensor.Kind)
            {
                case "bar_gauge":
                {
                    double ratio = barGaugeReader is not null
                        ? barGaugeReader(sensor.FactId, bgra, width, height, roi)
                        : MaelstromDesktopSensors.ReadBarGaugeHorizontal(bgra, width, height, roi, predicate);
                    facts[sensor.FactId] = JsonSerializer.SerializeToElement(Math.Clamp(ratio, 0.0, 1.0));
                    break;
                }
                case "ocr_region":
                {
                    if (ocrReader?.Invoke(sensor.FactId, bgra, width, height, roi) is { } text)
                        facts[sensor.FactId] = JsonSerializer.SerializeToElement(text);
                    break;
                }
                case "template_match":
                {
                    double minConf = sensor.MinConfidence ?? 0.85;
                    if (templateReader?.Invoke(sensor.FactId, bgra, width, height, roi, minConf) is { } score)
                    {
                        facts[sensor.FactId] = JsonSerializer.SerializeToElement(score >= minConf);
                        facts[$"{sensor.FactId}.confidence"] = JsonSerializer.SerializeToElement(Math.Clamp(score, 0.0, 1.0));
                    }
                    break;
                }
            }
        }

        return hub.PublishFacts(new JobFacts(GameId, subject, DateTime.UtcNow, facts, "skeleton-sensors"));
    }

    internal void AttachToHost(
        MaelstromDataHub hub,
        MaelstromCapabilityRegistry registry,
        Func<(byte[] Bgra, int Width, int Height)?>? frameSource = null,
        Func<string, byte[], int, int, RectangleF, double>? barGaugeReader = null,
        Func<string, byte[], int, int, RectangleF, string?>? ocrReader = null,
        Func<byte, byte, byte, bool>? defaultBarPredicate = null)
    {
        ArgumentNullException.ThrowIfNull(hub);
        ArgumentNullException.ThrowIfNull(registry);

        registry.RegisterFactReader(GameId, "skeleton-sensors", (subject, _, token) =>
        {
            token.ThrowIfCancellationRequested();
            if (frameSource?.Invoke() is { } frame)
                EvaluateFrame(frame.Bgra, frame.Width, frame.Height, hub, subject, barGaugeReader, ocrReader, defaultBarPredicate);
            return Task.CompletedTask;
        });

        registry.Register(
            new CapabilityDescriptor(
                $"{GameId}.resolve-action",
                "Adapter",
                RequiresFreshBorrow: false,
                $"Resolves verified {GameId} skeleton control bindings."),
            (req, borrow, _, _) =>
            {
                string action = req.Label ?? req.Goal ?? string.Empty;
                var binding = Manifest.ResolveVerifiedBinding(action);
                return Task.FromResult(binding is not null
                    ? new CapabilityOutcome(true, req.Capability, $"Resolved '{action}'", borrow, binding)
                    : new CapabilityOutcome(false, req.Capability, $"Action '{action}' is not verified in {GameId}.", borrow));
            });
    }

    internal JobRoutine[] BuildJobRoutines(
        Func<SubDeckEntry, AdapterControlBinding, CancellationToken, Task<int>>? leafExecutor = null)
    {
        if (_decks.Count == 0)
            return [];

        var routines = new List<JobRoutine>(_decks.Count);
        foreach (var deck in _decks.Values.OrderBy(d => d.DeckId, StringComparer.Ordinal))
        {
            var requiredLeaves = CollectLeafActions(deck.DeckId, new HashSet<string>(StringComparer.Ordinal));
            bool allVerified = requiredLeaves.All(a => Manifest.ResolveVerifiedBinding(a) is not null);
            string availability = allVerified
                ? $"Ready ({GameId} skeleton)"
                : $"Requires verified bindings: {string.Join(", ", requiredLeaves.Where(a => Manifest.ResolveVerifiedBinding(a) is null))}";
            var info = new JobRoutineInfo(
                Id: deck.DeckId,
                Title: deck.Title,
                Collection: "Adapter Skeleton",
                Icon: "subdeck",
                GameId: GameId,
                Qualification: availability,
                Available: allVerified,
                WritesGame: leafExecutor is not null,
                Options: [],
                Description: deck.Title);

            var capturedDeckId = deck.DeckId;
            routines.Add(new JobRoutine(
                Info: info,
                Validate: _ =>
                {
                    foreach (var action in CollectLeafActions(capturedDeckId, new HashSet<string>(StringComparer.Ordinal)))
                    {
                        if (Manifest.ResolveVerifiedBinding(action) is null)
                            throw new InvalidOperationException($"Action '{action}' is not verified in '{GameId}'.");
                    }
                },
                Prepare: (card, _) =>
                {
                    string cp = Path.Combine(GameDirectory, ".checkpoints", $"{card.Id}.json");
                    return SubDeckOperation.Prepare(
                        capturedDeckId,
                        _decks,
                        (entry, _, ct) =>
                        {
                            var binding = Manifest.ResolveVerifiedBinding(entry.LeafActionId!)
                                ?? throw new InvalidOperationException($"Unverified action '{entry.LeafActionId}'.");
                            return leafExecutor is not null
                                ? leafExecutor(entry, binding, ct)
                                : Task.FromResult(entry.CostUnits);
                        },
                        cp,
                        target: GameId);
                }));
        }
        return routines.ToArray();
    }

    private IReadOnlyList<string> CollectLeafActions(string deckId, HashSet<string> visited)
    {
        if (!visited.Add(deckId) || !_decks.TryGetValue(deckId, out var deck))
            return [];
        var actions = new List<string>();
        foreach (var entry in deck.Entries)
        {
            if (!string.IsNullOrWhiteSpace(entry.LeafActionId))
                actions.Add(entry.LeafActionId);
            if (!string.IsNullOrWhiteSpace(entry.SubDeckId))
                actions.AddRange(CollectLeafActions(entry.SubDeckId, visited));
        }
        return actions;
    }

    private void ParseHudCalib(JsonObject root)
    {
        foreach (var prop in root)
        {
            if (prop.Key is "schemaVersion" or "gameId")
                continue;
            if (prop.Value is not JsonObject child)
                continue;
            if (TryReadRoiSpec(child, prop.Key, out var directSpec))
            {
                _roiSpecs[prop.Key] = directSpec;
                _rois[prop.Key] = directSpec.ToNormalizedRect(directSpec.ReferenceWidth, directSpec.ReferenceHeight);
                continue;
            }
            foreach (var nested in child)
            {
                if (nested.Value is JsonObject rectObj)
                {
                    string key = $"{prop.Key}.{nested.Key}";
                    if (TryReadRoiSpec(rectObj, key, out var nestedSpec))
                    {
                        _roiSpecs[key] = nestedSpec;
                        _rois[key] = nestedSpec.ToNormalizedRect(nestedSpec.ReferenceWidth, nestedSpec.ReferenceHeight);
                    }
                }
            }
        }
    }

    private static bool TryReadRoiSpec(JsonObject obj, string key, out MaelstromRoiSpec spec)
    {
        if (obj["anchor"] is JsonValue anchorVal && anchorVal.TryGetValue<string>(out var anchor) &&
            !string.IsNullOrWhiteSpace(anchor) &&
            obj["dx"] is JsonValue dxv && dxv.TryGetValue<double>(out double dx) &&
            obj["dy"] is JsonValue dyv && dyv.TryGetValue<double>(out double dy) &&
            obj["dw"] is JsonValue dwv && dwv.TryGetValue<double>(out double dw) &&
            obj["dh"] is JsonValue dhv && dhv.TryGetValue<double>(out double dh))
        {
            if (dw <= 0 || dh <= 0)
                throw new InvalidDataException($"Anchored ROI '{key}' must have positive dw and dh.");
            string scaleMode = obj["scaleMode"]?.GetValue<string>() ?? "proportional";
            int refW = obj["referenceWidth"] is JsonValue rwv && rwv.TryGetValue<int>(out int rw) ? rw : 1280;
            int refH = obj["referenceHeight"] is JsonValue rhv && rhv.TryGetValue<int>(out int rh) ? rh : 720;
            int? uiScale = obj["uiScale"] is JsonValue usv && usv.TryGetValue<int>(out int us) ? us : null;
            spec = new MaelstromRoiSpec(default, anchor, dx, dy, dw, dh, scaleMode, refW, refH, uiScale);
            spec = spec with { Normalized = spec.ToNormalizedRect(refW, refH) };
            return true;
        }

        if (TryReadRect(obj, out var rect))
        {
            ValidateNormalizedRect(rect, key);
            spec = new MaelstromRoiSpec(rect);
            return true;
        }

        spec = default!;
        return false;
    }

    private void ParseSensors(JsonObject root)
    {
        if (root["provides_data"] is not JsonObject provides)
            return;
        foreach (var prop in provides)
        {
            if (prop.Value is not JsonObject spec)
                continue;
            string kind = spec["kind"]?.GetValue<string>()
                ?? throw new InvalidDataException($"provides_data '{prop.Key}' missing kind.");
            if (!AllowedSensorKinds.Contains(kind))
                throw new InvalidDataException($"Unsupported sensor kind '{kind}' for '{prop.Key}'.");
            string roiKey = spec["roi_key"]?.GetValue<string>()
                ?? throw new InvalidDataException($"provides_data '{prop.Key}' missing roi_key.");
            if (!_rois.ContainsKey(roiKey))
                throw new InvalidDataException($"provides_data '{prop.Key}' references unknown ROI '{roiKey}' not present in hud-calib.json.");
            string orientation = spec["orientation"]?.GetValue<string>() ?? "horizontal";
            double? minConf = spec["min_confidence"] is JsonValue v && v.TryGetValue<double>(out var d) ? d : null;
            _sensors[prop.Key] = new SkeletonSensorSpec(prop.Key, kind, roiKey, orientation, minConf);
        }
    }

    private void ParseBindings(JsonObject root)
    {
        if (root["requires_functions"] is JsonObject funcs)
        {
            foreach (var prop in funcs)
            {
                if (prop.Value is not JsonObject entry) continue;
                var (kind, token) = ParseTrigger(entry["trigger"] as JsonObject, prop.Key);
                string provenance = entry["provenance"]?.GetValue<string>() ?? "ManualSeed";
                string status = entry["status"]?.GetValue<string>() ?? "Candidate";
                var deps = ReadStringArray(entry["dependent_cards"] as JsonArray);
                Manifest.ProposeBinding(prop.Key, kind, token, provenance, deps);
                if (status == "Verified")
                    Manifest.PromoteBinding(prop.Key);
            }
        }
        if (root["skeleton_slots"] is JsonObject slots)
        {
            foreach (var prop in slots)
            {
                if (prop.Value is not JsonObject entry) continue;
                if (entry["active_trigger"] is not JsonObject trig) continue;
                var (kind, token) = ParseTrigger(trig, prop.Key);
                string provenance = entry["provenance"]?.GetValue<string>() ?? "EmpiricalLiveObservation";
                string status = entry["status"]?.GetValue<string>() ?? "Candidate";
                var deps = ReadStringArray(entry["dependent_cards"] as JsonArray);
                Manifest.ProposeBinding(prop.Key, kind, token, provenance, deps);
                if (status == "Verified")
                    Manifest.PromoteBinding(prop.Key);
            }
        }
    }

    private void LoadDecksIfPresent(string decksPath)
    {
        if (!File.Exists(decksPath))
            return;
        var parsed = JsonSerializer.Deserialize<SubDeckDefinition[]>(File.ReadAllText(decksPath));
        if (parsed is null)
            return;
        foreach (var deck in parsed)
        {
            if (!string.IsNullOrWhiteSpace(deck.DeckId))
                _decks[deck.DeckId] = deck;
        }
    }

    private static (string Kind, string Token) ParseTrigger(JsonObject? trigger, string action)
    {
        if (trigger is null)
            throw new InvalidDataException($"Binding '{action}' missing trigger.");
        if (trigger["Key"] is JsonValue kv && kv.TryGetValue<int>(out int vk))
            return ("key", ((System.Windows.Forms.Keys)vk).ToString().ToUpperInvariant());
        if (trigger["MouseButton"] is JsonValue mv && mv.TryGetValue<int>(out int mb))
            return ("mouse", mb switch { 2 => "MOUSE_RIGHT", 3 => "MOUSE_MIDDLE", _ => "MOUSE_LEFT" });
        if (trigger["InputKind"]?.GetValue<string>() is { } k && trigger["InputToken"]?.GetValue<string>() is { } t)
            return (k, t);
        throw new InvalidDataException($"Binding '{action}' has unsupported trigger format.");
    }

    private static JsonObject BuildTriggerNode(string inputKind, string inputToken)
    {
        if (inputKind.Equals("key", StringComparison.OrdinalIgnoreCase) &&
            Enum.TryParse<System.Windows.Forms.Keys>(inputToken, ignoreCase: true, out var key))
        {
            return new JsonObject { ["Key"] = (int)key };
        }
        if (inputKind.Equals("mouse", StringComparison.OrdinalIgnoreCase))
        {
            int btn = inputToken.ToUpperInvariant() switch
            {
                "MOUSE_RIGHT" or "RIGHT" => 2,
                "MOUSE_MIDDLE" or "MIDDLE" => 3,
                _ => 1,
            };
            return new JsonObject { ["MouseButton"] = btn };
        }
        return new JsonObject { ["InputKind"] = inputKind, ["InputToken"] = inputToken };
    }

    private static string[] ReadStringArray(JsonArray? arr)
    {
        if (arr is null) return [];
        var list = new List<string>();
        foreach (var item in arr)
            if (item?.GetValue<string>() is { Length: > 0 } s) list.Add(s);
        return list.ToArray();
    }

    private static bool TryReadRect(JsonObject obj, out RectangleF rect)
    {
        rect = default;
        if (obj["x"] is JsonValue xv && xv.TryGetValue<float>(out float x) &&
            obj["y"] is JsonValue yv && yv.TryGetValue<float>(out float y) &&
            obj["width"] is JsonValue wv && wv.TryGetValue<float>(out float w) &&
            obj["height"] is JsonValue hv && hv.TryGetValue<float>(out float h))
        {
            rect = new RectangleF(x, y, w, h);
            return true;
        }
        return false;
    }

    private static void ValidateNormalizedRect(RectangleF r, string key)
    {
        if (!float.IsFinite(r.X) || !float.IsFinite(r.Y) || !float.IsFinite(r.Width) || !float.IsFinite(r.Height) ||
            r.X < 0f || r.Y < 0f || r.Width <= 0f || r.Height <= 0f ||
            r.X + r.Width > 1.001f || r.Y + r.Height > 1.001f)
        {
            throw new InvalidDataException($"ROI '{key}' must be normalized within [0, 1].");
        }
    }

    private static void WriteAtomicText(string path, string content)
    {
        string tmp = path + ".tmp." + Guid.NewGuid().ToString("N");
        File.WriteAllText(tmp, content);
        File.Move(tmp, path, overwrite: true);
    }
}
