using System.Text.Json;
using ProjectMaelstrom.Data;
using ProjectMaelstrom.Routing;
using ProjectMaelstrom.Utilities;

namespace ProjectMaelstrom.Legacy;

internal sealed record NativeRouteNode(
    string NodeId,
    string Zone,
    double X,
    double Y,
    double Z);

internal sealed record ConvertedRouteBundle(
    string SourceFamily,
    IReadOnlyList<NativeRouteNode> Nodes,
    IReadOnlyList<string> CandidateNodeNames);

/// <summary>
/// Converts and nativizes legacy project artifacts (Deimos/Automatus waypoints,
/// wizSDK/wizAPI fixed-resolution coordinates, extracted WAD/PNG assets, and legacy
/// farming/gardening routines) into <see cref="MaelstromDataHub"/>,
/// <see cref="ContextAnchorRegistry"/>, and <see cref="MaelstromCapabilityRegistry"/>.
/// </summary>
internal static class LegacyOnboardingPipeline
{
    /// <summary>
    /// Converts legacy Deimos/Automatus waypoint JSON (either object records with x/y/z/zone/label
    /// or numeric [x, y] pairs) into native route nodes and candidate names for <c>nav.propose</c>.
    /// </summary>
    internal static ConvertedRouteBundle ConvertWaypointsJson(string json, string sourceFamily = "deimos", string defaultZone = "WizardCity")
    {
        ArgumentException.ThrowIfNullOrWhiteSpace(json);
        using var doc = JsonDocument.Parse(json);
        if (doc.RootElement.ValueKind != JsonValueKind.Array)
            throw new InvalidDataException("Legacy waypoint JSON must be an array.");

        var nodes = new List<NativeRouteNode>();
        int idx = 0;
        foreach (var item in doc.RootElement.EnumerateArray())
        {
            idx++;
            if (item.ValueKind == JsonValueKind.Array && item.GetArrayLength() >= 2 &&
                item[0].TryGetDouble(out double ax) && item[1].TryGetDouble(out double ay))
            {
                double az = item.GetArrayLength() >= 3 && item[2].TryGetDouble(out double zVal) ? zVal : 0.0;
                nodes.Add(new NativeRouteNode($"{defaultZone}/wp-{idx}", defaultZone, ax, ay, az));
                continue;
            }
            if (item.ValueKind == JsonValueKind.Object)
            {
                double x = item.TryGetProperty("x", out var xEl) && xEl.TryGetDouble(out var xv) ? xv : 0.0;
                double y = item.TryGetProperty("y", out var yEl) && yEl.TryGetDouble(out var yv) ? yv : 0.0;
                double z = item.TryGetProperty("z", out var zEl) && zEl.TryGetDouble(out var zv) ? zv : 0.0;
                string zone = item.TryGetProperty("zone", out var znEl) && znEl.ValueKind == JsonValueKind.String && !string.IsNullOrWhiteSpace(znEl.GetString())
                    ? znEl.GetString()!.Trim()
                    : defaultZone;
                string label = item.TryGetProperty("label", out var lEl) && lEl.ValueKind == JsonValueKind.String && !string.IsNullOrWhiteSpace(lEl.GetString())
                    ? lEl.GetString()!.Trim()
                    : $"wp-{idx}";
                nodes.Add(new NativeRouteNode($"{zone}/{label}", zone, x, y, z));
            }
        }

        var names = nodes.Select(n => n.NodeId).Distinct(StringComparer.OrdinalIgnoreCase).ToList();
        return new ConvertedRouteBundle(sourceFamily, nodes, names);
    }

    /// <summary>
    /// Converts a hardcoded legacy pixel coordinate (e.g. wizSDK 800x600) into a normalized
    /// coordinate and, when <paramref name="referenceFrame"/> is supplied, distills a scale-invariant
    /// Tier 2 template patch into <paramref name="registry"/>.
    /// </summary>
    internal static PointF ConvertFixedCoordinateToAnchor(
        string context,
        string label,
        Size legacyResolution,
        Point legacyPixelPoint,
        ContextAnchorRegistry registry,
        Bitmap? referenceFrame = null,
        long transitionEpoch = 1)
    {
        ArgumentException.ThrowIfNullOrWhiteSpace(context);
        ArgumentException.ThrowIfNullOrWhiteSpace(label);
        ArgumentNullException.ThrowIfNull(registry);
        if (legacyResolution.Width <= 0 || legacyResolution.Height <= 0)
            throw new ArgumentOutOfRangeException(nameof(legacyResolution));

        var normalized = new PointF(
            Math.Clamp(legacyPixelPoint.X / (float)legacyResolution.Width, 0f, 1f),
            Math.Clamp(legacyPixelPoint.Y / (float)legacyResolution.Height, 0f, 1f));

        if (referenceFrame is not null)
            registry.DistillPatchFromPoint(context, label, referenceFrame, normalized, transitionEpoch);

        return normalized;
    }

    /// <summary>
    /// Scans extracted WAD/PNG template assets in <paramref name="assetDirectory"/> and resolves
    /// any visible controls in <paramref name="frame"/> into <paramref name="registry"/>.
    /// </summary>
    internal static IReadOnlyList<ContextAnchor> OnboardTemplatesFromDirectory(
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
    /// Registers a legacy routine (e.g. Bazaar, Gardening, Farming) into <see cref="MaelstromCapabilityRegistry"/>
    /// behind the mandatory <see cref="DataBorrow"/> freshness gate.
    /// </summary>
    internal static void RegisterLegacyCapability(
        MaelstromCapabilityRegistry registry,
        string capabilityName,
        string group,
        string description,
        Func<CapabilityRequest, DataBorrow, CapabilityOutcome> handler)
    {
        ArgumentNullException.ThrowIfNull(registry);
        ArgumentException.ThrowIfNullOrWhiteSpace(capabilityName);
        ArgumentException.ThrowIfNullOrWhiteSpace(group);
        ArgumentNullException.ThrowIfNull(handler);

        registry.Register(
            new CapabilityDescriptor(capabilityName, group, RequiresFreshBorrow: true, description),
            (req, borrow, _, _) => Task.FromResult(handler(req, borrow)));
    }
}
