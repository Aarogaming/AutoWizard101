using System.Collections.Concurrent;
using System.Globalization;
using System.Text.Json;
using ProjectMaelstrom.Data;
using ProjectMaelstrom.Routing;
using ProjectMaelstrom.Utilities;

namespace ProjectMaelstrom.Onboarding;

internal sealed record RouteNode(
    string NodeId,
    string Zone,
    double X,
    double Y,
    double Z);

internal sealed record RouteBundle(
    string Source,
    IReadOnlyList<RouteNode> Nodes,
    IReadOnlyList<string> CandidateNodeNames);

internal sealed record CapabilityRegistration(
    string Name,
    string Group = "Custom",
    bool RequiresFreshBorrow = true,
    string Description = "",
    Func<CapabilityRequest, DataBorrow, CancellationToken, Task<CapabilityOutcome>>? AsyncHandler = null,
    Func<CapabilityRequest, DataBorrow, CapabilityOutcome>? SyncHandler = null);

internal sealed record OnboardedPackManifest(
    int SchemaVersion,
    string GameId,
    long SavedUtcTicks,
    IReadOnlyList<RouteBundle> Routes,
    IReadOnlyList<ContextAnchor> Anchors,
    IReadOnlyList<string> CapabilityNames,
    string? CombatKnowledgeFile = null,
    string? WorldTopologyFile = null,
    string? SynthesizedCardsFile = null,
    IReadOnlyList<string>? FactReaders = null);

/// <summary>
/// Flexible onboarding registry for importing routes, anchors, template directories,
/// and capabilities into <see cref="MaelstromDataHub"/>, <see cref="ContextAnchorRegistry"/>,
/// and <see cref="MaelstromCapabilityRegistry"/>.
/// </summary>
internal sealed class OnboardingRegistry
{
    private readonly ConcurrentDictionary<string, Func<string, string, RouteBundle>> _routeAdapters =
        new(StringComparer.OrdinalIgnoreCase);

    internal OnboardingRegistry()
    {
        AddRouteAdapter("json", ParseJsonWaypoints);
        AddRouteAdapter("csv", ParseDelimitedWaypoints);
    }

    internal void AddRouteAdapter(string format, Func<string, string, RouteBundle> adapter)
    {
        ArgumentException.ThrowIfNullOrWhiteSpace(format);
        ArgumentNullException.ThrowIfNull(adapter);
        _routeAdapters[format.Trim()] = adapter;
    }

    /// <summary>
    /// Imports a route from JSON, CSV/newline coordinates, or any registered adapter format.
    /// </summary>
    internal RouteBundle ImportRoute(string input, string format = "auto", string defaultZone = "World")
    {
        ArgumentException.ThrowIfNullOrWhiteSpace(input);
        string resolved = format.Equals("auto", StringComparison.OrdinalIgnoreCase)
            ? (input.TrimStart().StartsWith('[') ? "json" : "csv")
            : format.Trim();

        if (!_routeAdapters.TryGetValue(resolved, out var adapter))
            throw new ArgumentException($"No route adapter registered for format '{resolved}'.");

        return adapter(input, defaultZone);
    }

    /// <summary>
    /// Normalizes a fixed-resolution coordinate and optionally distills a scale-invariant
    /// Tier 2 template patch into <paramref name="registry"/>.
    /// </summary>
    internal static PointF AddAnchor(
        string context,
        string label,
        Size referenceResolution,
        Point referencePixelPoint,
        ContextAnchorRegistry registry,
        Bitmap? referenceFrame = null,
        long transitionEpoch = 1)
    {
        ArgumentException.ThrowIfNullOrWhiteSpace(context);
        ArgumentException.ThrowIfNullOrWhiteSpace(label);
        ArgumentNullException.ThrowIfNull(registry);
        if (referenceResolution.Width <= 0 || referenceResolution.Height <= 0)
            throw new ArgumentOutOfRangeException(nameof(referenceResolution));

        var normalized = new PointF(
            Math.Clamp(referencePixelPoint.X / (float)referenceResolution.Width, 0f, 1f),
            Math.Clamp(referencePixelPoint.Y / (float)referenceResolution.Height, 0f, 1f));

        if (referenceFrame is not null)
            registry.DistillPatchFromPoint(context, label, referenceFrame, normalized, transitionEpoch);

        return normalized;
    }

    /// <summary>
    /// Scans PNG template assets in <paramref name="assetDirectory"/> and registers any
    /// matched controls in <paramref name="frame"/> into <paramref name="registry"/>.
    /// </summary>
    internal static IReadOnlyList<ContextAnchor> AddTemplatesFromDirectory(
        string assetDirectory,
        string context,
        ContextAnchorRegistry registry,
        Bitmap frame,
        long transitionEpoch = 1,
        double minConfidence = 0.80)
    {
        ArgumentException.ThrowIfNullOrWhiteSpace(assetDirectory);
        ArgumentException.ThrowIfNullOrWhiteSpace(context);
        ArgumentNullException.ThrowIfNull(registry);
        ArgumentNullException.ThrowIfNull(frame);
        if (!Directory.Exists(assetDirectory)) return Array.Empty<ContextAnchor>();

        var anchored = new List<ContextAnchor>();
        foreach (var file in Directory.EnumerateFiles(assetDirectory, "*.png", SearchOption.TopDirectoryOnly))
        {
            string label = Path.GetFileNameWithoutExtension(file);
            if (string.IsNullOrWhiteSpace(label)) continue;
            using var tpl = new Bitmap(file);
            if (registry.ResolveOrFind(context, label, frame, tpl, transitionEpoch, minConfidence) is { } hit)
                anchored.Add(hit);
        }
        return anchored;
    }

    /// <summary>
    /// Registers a sync or async capability into <paramref name="registry"/> with
    /// configurable <see cref="DataBorrow"/> freshness gating.
    /// </summary>
    internal static void AddCapability(
        MaelstromCapabilityRegistry registry,
        CapabilityRegistration registration)
    {
        ArgumentNullException.ThrowIfNull(registry);
        ArgumentNullException.ThrowIfNull(registration);
        ArgumentException.ThrowIfNullOrWhiteSpace(registration.Name);

        Func<CapabilityRequest, DataBorrow, long, CancellationToken, Task<CapabilityOutcome>> handler;
        if (registration.AsyncHandler is { } asyncHandler)
        {
            handler = (req, borrow, _, ct) => asyncHandler(req, borrow, ct);
        }
        else if (registration.SyncHandler is { } syncHandler)
        {
            handler = (req, borrow, _, _) => Task.FromResult(syncHandler(req, borrow));
        }
        else
        {
            throw new ArgumentException("Provide either AsyncHandler or SyncHandler.");
        }

        registry.Register(
            new CapabilityDescriptor(registration.Name, registration.Group, registration.RequiresFreshBorrow, registration.Description),
            handler);
    }

    /// <summary>
    /// Persists onboarded routes, anchors, distilled template PNGs, and capability names
    /// to <paramref name="packDirectory"/> (<c>pack.json</c> + <c>templates/</c>) so game packs
    /// survive restarts.
    /// </summary>
    internal static OnboardedPackManifest SavePack(
        string packDirectory,
        string gameId,
        ContextAnchorRegistry anchors,
        MaelstromCapabilityRegistry? capabilities = null,
        IReadOnlyList<RouteBundle>? routes = null,
        string? combatKnowledgeJson = null,
        string? worldTopologyJson = null,
        string? synthesizedCardsJson = null)
    {
        ArgumentException.ThrowIfNullOrWhiteSpace(packDirectory);
        ArgumentException.ThrowIfNullOrWhiteSpace(gameId);
        ArgumentNullException.ThrowIfNull(anchors);

        string dir = Path.GetFullPath(packDirectory);
        string tplDir = Path.Combine(dir, "templates");
        Directory.CreateDirectory(tplDir);

        var anchorList = anchors.Snapshot();
        foreach (var anchor in anchorList)
        {
            if (anchors.TryGetDistilledTemplate(anchor.Context, anchor.Label, out var bmp) && bmp is not null)
            {
                string safeName = $"{anchor.Context}__{anchor.Label}.png";
                bmp.Save(Path.Combine(tplDir, safeName), System.Drawing.Imaging.ImageFormat.Png);
            }
        }

        string combatKnowledgePath = Path.Combine(dir, "combat_knowledge.json");
        if (!string.IsNullOrWhiteSpace(combatKnowledgeJson))
        {
            File.WriteAllText(combatKnowledgePath, combatKnowledgeJson);
        }
        string? knowledgeFile = File.Exists(combatKnowledgePath) ? "combat_knowledge.json" : null;

        string worldTopologyPath = Path.Combine(dir, "world_topology.json");
        if (!string.IsNullOrWhiteSpace(worldTopologyJson))
        {
            File.WriteAllText(worldTopologyPath, worldTopologyJson);
        }
        string? topologyFile = File.Exists(worldTopologyPath) ? "world_topology.json" : null;

        string synthesizedCardsPath = Path.Combine(dir, "synthesized_cards.json");
        if (!string.IsNullOrWhiteSpace(synthesizedCardsJson))
        {
            File.WriteAllText(synthesizedCardsPath, synthesizedCardsJson);
        }
        string? synthesizedCardsFile = File.Exists(synthesizedCardsPath) ? "synthesized_cards.json" : null;

        var manifest = new OnboardedPackManifest(
            SchemaVersion: 1,
            GameId: gameId,
            SavedUtcTicks: DateTime.UtcNow.Ticks,
            Routes: routes ?? Array.Empty<RouteBundle>(),
            Anchors: anchorList,
            CapabilityNames: capabilities?.List().Select(c => c.Name).ToList() ?? [],
            CombatKnowledgeFile: knowledgeFile,
            WorldTopologyFile: topologyFile,
            SynthesizedCardsFile: synthesizedCardsFile,
            FactReaders: capabilities?.FactReaderNames(gameId));

        File.WriteAllText(
            Path.Combine(dir, "pack.json"),
            JsonSerializer.Serialize(manifest, new JsonSerializerOptions(JsonSerializerDefaults.Web) { WriteIndented = true }));
        return manifest;
    }

    /// <summary>
    /// Reads optional softcoded <c>combat_knowledge.json</c> from a saved pack directory.
    /// </summary>
    internal static string? LoadCombatKnowledgeJson(string packDirectory)
    {
        ArgumentException.ThrowIfNullOrWhiteSpace(packDirectory);
        string knowledgePath = Path.Combine(Path.GetFullPath(packDirectory), "combat_knowledge.json");
        return File.Exists(knowledgePath) ? File.ReadAllText(knowledgePath) : null;
    }

    /// <summary>
    /// Reads optional softcoded <c>world_topology.json</c> from a saved pack directory.
    /// </summary>
    internal static string? LoadWorldTopologyJson(string packDirectory)
    {
        ArgumentException.ThrowIfNullOrWhiteSpace(packDirectory);
        string topologyPath = Path.Combine(Path.GetFullPath(packDirectory), "world_topology.json");
        return File.Exists(topologyPath) ? File.ReadAllText(topologyPath) : null;
    }

    /// <summary>
    /// Reads optional distilled <c>synthesized_cards.json</c> from a saved pack directory.
    /// </summary>
    internal static string? LoadSynthesizedCardsJson(string packDirectory)
    {
        ArgumentException.ThrowIfNullOrWhiteSpace(packDirectory);
        string cardsPath = Path.Combine(Path.GetFullPath(packDirectory), "synthesized_cards.json");
        return File.Exists(cardsPath) ? File.ReadAllText(cardsPath) : null;
    }

    /// <summary>
    /// Restores a saved pack manifest, persisted template PNGs into <paramref name="anchors"/>,
    /// and any softcoded <c>combat_knowledge.json</c> / <c>world_topology.json</c> / <c>synthesized_cards.json</c>
    /// into <paramref name="hub"/>.
    /// </summary>
    internal static OnboardedPackManifest? LoadPack(
        string packDirectory,
        ContextAnchorRegistry anchors,
        MaelstromDataHub? hub = null,
        MaelstromCapabilityRegistry? capabilities = null,
        Action<OnboardedPackManifest>? validateManifest = null)
    {
        ArgumentException.ThrowIfNullOrWhiteSpace(packDirectory);
        ArgumentNullException.ThrowIfNull(anchors);
        string fullDir = Path.GetFullPath(packDirectory);
        string path = Path.Combine(fullDir, "pack.json");
        if (!File.Exists(path)) return null;

        var manifest = JsonSerializer.Deserialize<OnboardedPackManifest>(
            File.ReadAllText(path),
            new JsonSerializerOptions(JsonSerializerDefaults.Web));
        if (manifest is null) return null;
        if (manifest.SchemaVersion != 1)
            throw new InvalidDataException($"Unsupported pack schema version {manifest.SchemaVersion}. Expected version 1.");
        if (manifest.FactReaders is { Count: > 0 } required)
        {
            var missing = required.Except(capabilities?.FactReaderNames(manifest.GameId) ?? [], StringComparer.Ordinal).ToArray();
            if (missing.Length > 0)
                throw new InvalidDataException($"Missing fact readers for {manifest.GameId}: {string.Join(", ", missing)}.");
        }

        validateManifest?.Invoke(manifest);

        string tplDir = Path.Combine(fullDir, "templates");
        foreach (var anchor in manifest.Anchors)
        {
            string tplPath = Path.Combine(tplDir, $"{anchor.Context}__{anchor.Label}.png");
            using var tpl = File.Exists(tplPath) ? new Bitmap(tplPath) : null;
            anchors.RestoreAnchor(anchor, tpl);
        }

        if (hub is not null)
        {
            string? knowledgeJson = LoadCombatKnowledgeJson(fullDir);
            if (!string.IsNullOrWhiteSpace(knowledgeJson))
                hub.PublishCombatKnowledgePack(knowledgeJson);

            string? topologyJson = LoadWorldTopologyJson(fullDir);
            if (!string.IsNullOrWhiteSpace(topologyJson))
                hub.PublishWorldTopologyPack(topologyJson);

            string? cardsJson = LoadSynthesizedCardsJson(fullDir);
            if (!string.IsNullOrWhiteSpace(cardsJson))
                hub.PublishSynthesizedCards(cardsJson);
        }
        return manifest;
    }

    /// <summary>
    /// Imports a v1 <c>games/&lt;game&gt;/manifest.json</c> document into a live
    /// <see cref="GameAdapterManifest"/> with verified/candidate bindings and typed data providers.
    /// </summary>
    internal static GameAdapterManifest ImportAdapterManifest(
        string json,
        Func<string, string>? dataReader = null)
    {
        ArgumentException.ThrowIfNullOrWhiteSpace(json);
        using var doc = JsonDocument.Parse(json);
        var root = doc.RootElement;
        if (!root.TryGetProperty("schema_version", out var verEl) || verEl.GetInt32() != 1)
            throw new InvalidDataException("Adapter manifest requires schema_version == 1.");

        string gameId = root.GetProperty("game_id").GetString()
            ?? throw new InvalidDataException("Adapter manifest requires game_id.");

        var skills = root.TryGetProperty("inherits_skills", out var skillsEl) && skillsEl.ValueKind == JsonValueKind.Array
            ? skillsEl.EnumerateArray().Select(s => s.GetString()).Where(s => !string.IsNullOrWhiteSpace(s)).Cast<string>().ToArray()
            : [];

        var dataProviders = new Dictionary<string, Func<string>>(StringComparer.Ordinal);
        if (root.TryGetProperty("provides_data", out var dataEl) && dataEl.ValueKind == JsonValueKind.Object)
        {
            foreach (var prop in dataEl.EnumerateObject())
            {
                string key = prop.Name;
                dataProviders[key] = dataReader is not null ? () => dataReader(key) : () => string.Empty;
            }
        }

        var manifest = new GameAdapterManifest(gameId, skills, dataProviders);

        static void RegisterSlot(GameAdapterManifest target, string action, JsonElement spec, bool isSkeleton)
        {
            var trigEl = isSkeleton ? spec.GetProperty("active_trigger") : spec.GetProperty("trigger");
            (string kind, string token) = trigEl.TryGetProperty("Key", out var kEl)
                ? ("key", kEl.GetInt32().ToString(CultureInfo.InvariantCulture))
                : trigEl.TryGetProperty("MouseButton", out var mEl)
                    ? ("mouse", mEl.GetInt32().ToString(CultureInfo.InvariantCulture))
                    : ("unknown", "0");
            string status = spec.TryGetProperty("status", out var sEl) ? (sEl.GetString() ?? "Candidate") : "Candidate";
            string provenance = spec.TryGetProperty("provenance", out var pEl) ? (pEl.GetString() ?? "ManualSeed") : "ManualSeed";
            string[] deps = spec.TryGetProperty("dependent_cards", out var dEl) && dEl.ValueKind == JsonValueKind.Array
                ? dEl.EnumerateArray().Select(x => x.GetString()).Where(x => !string.IsNullOrWhiteSpace(x)).Cast<string>().ToArray()
                : [];
            target.ProposeBinding(action, kind, token, provenance, deps);
            if (string.Equals(status, "Verified", StringComparison.OrdinalIgnoreCase))
                target.PromoteBinding(action);
        }

        if (root.TryGetProperty("requires_functions", out var reqEl) && reqEl.ValueKind == JsonValueKind.Object)
            foreach (var prop in reqEl.EnumerateObject())
                RegisterSlot(manifest, prop.Name, prop.Value, isSkeleton: false);

        if (root.TryGetProperty("skeleton_slots", out var skelEl) && skelEl.ValueKind == JsonValueKind.Object)
            foreach (var prop in skelEl.EnumerateObject())
                RegisterSlot(manifest, prop.Name, prop.Value, isSkeleton: true);

        return manifest;
    }

    private static RouteBundle ParseJsonWaypoints(string json, string defaultZone)
    {
        using var doc = JsonDocument.Parse(json);
        if (doc.RootElement.ValueKind != JsonValueKind.Array)
            throw new InvalidDataException("Route JSON must be an array.");

        var nodes = new List<RouteNode>();
        int idx = 0;
        foreach (var item in doc.RootElement.EnumerateArray())
        {
            idx++;
            if (item.ValueKind == JsonValueKind.Array && item.GetArrayLength() >= 2 &&
                item[0].TryGetDouble(out double ax) && item[1].TryGetDouble(out double ay))
            {
                double az = item.GetArrayLength() >= 3 && item[2].TryGetDouble(out double zv) ? zv : 0.0;
                nodes.Add(new RouteNode($"{defaultZone}/wp-{idx}", defaultZone, ax, ay, az));
                continue;
            }
            if (item.ValueKind == JsonValueKind.Object)
            {
                double x = ReadDoubleAlias(item, "x", "posX", "px") ?? 0.0;
                double y = ReadDoubleAlias(item, "y", "posY", "py") ?? 0.0;
                double z = ReadDoubleAlias(item, "z", "posZ", "pz") ?? 0.0;
                string zone = ReadStringAlias(item, "zone", "area", "map") ?? defaultZone;
                string label = ReadStringAlias(item, "label", "name", "id") ?? $"wp-{idx}";
                nodes.Add(new RouteNode($"{zone}/{label}", zone, x, y, z));
            }
        }
        return new RouteBundle("json", nodes, nodes.Select(n => n.NodeId).Distinct(StringComparer.OrdinalIgnoreCase).ToList());
    }

    private static RouteBundle ParseDelimitedWaypoints(string text, string defaultZone)
    {
        var nodes = new List<RouteNode>();
        int idx = 0;
        foreach (var raw in text.Split('\n'))
        {
            var line = raw.Trim();
            if (line.Length == 0 || line.StartsWith('#')) continue;
            var parts = line.Split(',', StringSplitOptions.TrimEntries);
            if (parts.Length < 2 ||
                !double.TryParse(parts[0], NumberStyles.Float, CultureInfo.InvariantCulture, out double x) ||
                !double.TryParse(parts[1], NumberStyles.Float, CultureInfo.InvariantCulture, out double y))
                continue;
            idx++;
            double z = parts.Length >= 3 && double.TryParse(parts[2], NumberStyles.Float, CultureInfo.InvariantCulture, out double zv) ? zv : 0.0;
            string label = parts.Length >= 4 && !string.IsNullOrWhiteSpace(parts[3]) ? parts[3] : $"wp-{idx}";
            nodes.Add(new RouteNode($"{defaultZone}/{label}", defaultZone, x, y, z));
        }
        return new RouteBundle("csv", nodes, nodes.Select(n => n.NodeId).Distinct(StringComparer.OrdinalIgnoreCase).ToList());
    }

    private static double? ReadDoubleAlias(JsonElement obj, params string[] names)
    {
        foreach (var name in names)
            if (obj.TryGetProperty(name, out var el) && el.TryGetDouble(out var v)) return v;
        return null;
    }

    private static string? ReadStringAlias(JsonElement obj, params string[] names)
    {
        foreach (var name in names)
            if (obj.TryGetProperty(name, out var el) && el.ValueKind == JsonValueKind.String && !string.IsNullOrWhiteSpace(el.GetString()))
                return el.GetString()!.Trim();
        return null;
    }
}
