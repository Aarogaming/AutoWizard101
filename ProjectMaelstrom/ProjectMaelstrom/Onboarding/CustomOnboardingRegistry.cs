using System.Collections.Concurrent;
using System.Globalization;
using System.Text.Json;
using ProjectMaelstrom.Data;
using ProjectMaelstrom.Routing;
using ProjectMaelstrom.Utilities;

namespace ProjectMaelstrom.Onboarding;

internal sealed record NativeRouteNode(
    string NodeId,
    string Zone,
    double X,
    double Y,
    double Z);

internal sealed record ConvertedRouteBundle(
    string Source,
    IReadOnlyList<NativeRouteNode> Nodes,
    IReadOnlyList<string> CandidateNodeNames);

internal sealed record CustomCapabilityRegistration(
    string Name,
    string Group = "Custom",
    bool RequiresFreshBorrow = true,
    string Description = "",
    Func<CapabilityRequest, DataBorrow, CancellationToken, Task<CapabilityOutcome>>? AsyncHandler = null,
    Func<CapabilityRequest, DataBorrow, CapabilityOutcome>? SyncHandler = null);

/// <summary>
/// Flexible custom onboarding registry for converting external or legacy routes,
/// fixed-resolution coordinates, PNG template directories, and custom capabilities into
/// <see cref="MaelstromDataHub"/>, <see cref="ContextAnchorRegistry"/>, and
/// <see cref="MaelstromCapabilityRegistry"/>.
/// </summary>
internal sealed class CustomOnboardingRegistry
{
    private readonly ConcurrentDictionary<string, Func<string, string, ConvertedRouteBundle>> _routeAdapters =
        new(StringComparer.OrdinalIgnoreCase);

    internal CustomOnboardingRegistry()
    {
        RegisterRouteAdapter("json", ParseFlexibleJsonWaypoints);
        RegisterRouteAdapter("csv", ParseDelimitedWaypoints);
    }

    internal void RegisterRouteAdapter(string format, Func<string, string, ConvertedRouteBundle> adapter)
    {
        ArgumentException.ThrowIfNullOrWhiteSpace(format);
        ArgumentNullException.ThrowIfNull(adapter);
        _routeAdapters[format.Trim()] = adapter;
    }

    /// <summary>
    /// Converts custom route input (JSON array with flexible field aliases, CSV/newline coordinates,
    /// or any registered custom adapter format) into native <see cref="ConvertedRouteBundle"/>.
    /// </summary>
    internal ConvertedRouteBundle ImportCustomRoute(string input, string format = "auto", string defaultZone = "World")
    {
        ArgumentException.ThrowIfNullOrWhiteSpace(input);
        string resolved = format.Equals("auto", StringComparison.OrdinalIgnoreCase)
            ? (input.TrimStart().StartsWith('[') ? "json" : "csv")
            : format.Trim();

        if (!_routeAdapters.TryGetValue(resolved, out var adapter))
            throw new ArgumentException($"No custom route adapter registered for format '{resolved}'.");

        return adapter(input, defaultZone);
    }

    /// <summary>
    /// Registers a custom fixed-resolution coordinate as a normalized anchor and optionally
    /// distills a scale-invariant Tier 2 template patch into <paramref name="registry"/>.
    /// </summary>
    internal static PointF RegisterCustomAnchor(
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
    internal static IReadOnlyList<ContextAnchor> RegisterCustomTemplatesFromDirectory(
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
    /// Registers a custom sync or async capability into <paramref name="registry"/> with
    /// configurable <see cref="DataBorrow"/> freshness gating.
    /// </summary>
    internal static void RegisterCustomCapability(
        MaelstromCapabilityRegistry registry,
        CustomCapabilityRegistration registration)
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

    private static ConvertedRouteBundle ParseFlexibleJsonWaypoints(string json, string defaultZone)
    {
        using var doc = JsonDocument.Parse(json);
        if (doc.RootElement.ValueKind != JsonValueKind.Array)
            throw new InvalidDataException("Custom route JSON must be an array.");

        var nodes = new List<NativeRouteNode>();
        int idx = 0;
        foreach (var item in doc.RootElement.EnumerateArray())
        {
            idx++;
            if (item.ValueKind == JsonValueKind.Array && item.GetArrayLength() >= 2 &&
                item[0].TryGetDouble(out double ax) && item[1].TryGetDouble(out double ay))
            {
                double az = item.GetArrayLength() >= 3 && item[2].TryGetDouble(out double zv) ? zv : 0.0;
                nodes.Add(new NativeRouteNode($"{defaultZone}/wp-{idx}", defaultZone, ax, ay, az));
                continue;
            }
            if (item.ValueKind == JsonValueKind.Object)
            {
                double x = ReadDoubleAlias(item, "x", "posX", "px") ?? 0.0;
                double y = ReadDoubleAlias(item, "y", "posY", "py") ?? 0.0;
                double z = ReadDoubleAlias(item, "z", "posZ", "pz") ?? 0.0;
                string zone = ReadStringAlias(item, "zone", "area", "map") ?? defaultZone;
                string label = ReadStringAlias(item, "label", "name", "id") ?? $"wp-{idx}";
                nodes.Add(new NativeRouteNode($"{zone}/{label}", zone, x, y, z));
            }
        }
        return new ConvertedRouteBundle("custom-json", nodes, nodes.Select(n => n.NodeId).Distinct(StringComparer.OrdinalIgnoreCase).ToList());
    }

    private static ConvertedRouteBundle ParseDelimitedWaypoints(string text, string defaultZone)
    {
        var nodes = new List<NativeRouteNode>();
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
            nodes.Add(new NativeRouteNode($"{defaultZone}/{label}", defaultZone, x, y, z));
        }
        return new ConvertedRouteBundle("custom-csv", nodes, nodes.Select(n => n.NodeId).Distinct(StringComparer.OrdinalIgnoreCase).ToList());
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
