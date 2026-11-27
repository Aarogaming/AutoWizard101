using System.Runtime.InteropServices;

namespace ProjectMaelstrom.Utilities;

/// <summary>Guarded P/Invoke access to the MaelstromNavigation Rust core. Returns null when
/// the native bridge is unavailable, so existing managed checks remain the fallback.</summary>
internal static class NativeNavigationBridge
{
    private const string Library = "maelstrom_navigation";

    [DllImport(Library, EntryPoint = "mn_route_validate", CallingConvention = CallingConvention.Cdecl)]
    private static extern int RouteValidate(nuint count, double[] xs, double[] ys, double[] zs, double[] clearances);

    [DllImport(Library, EntryPoint = "mn_direction_heading", CallingConvention = CallingConvention.Cdecl)]
    private static extern double DirectionHeading(double goal, nuint count, double[] headings,
        double[] weights, double[] confidences, double previous, int hasPrevious);

    internal static bool? ValidateWaypoints(IReadOnlyList<PathPoint> points)
    {
        if (points is null || points.Count is 0 or > 4096) return false;
        try
        {
            var xs = new double[points.Count];
            var ys = new double[points.Count];
            var zs = new double[points.Count];
            var clearances = new double[points.Count];
            for (var index = 0; index < points.Count; index++)
            {
                xs[index] = points[index].X;
                ys[index] = points[index].Y;
                zs[index] = points[index].Z;
                clearances[index] = points[index].Clearance;
            }
            return RouteValidate((nuint)points.Count, xs, ys, zs, clearances) == 1;
        }
        catch (DllNotFoundException) { return null; }
        catch (EntryPointNotFoundException) { return null; }
    }

    internal static double? ResolveHeading(double goal, IReadOnlyList<DirectionInfluence> influences,
        double? previous = null)
    {
        if (influences is null || influences.Count > 4096) return null;
        try
        {
            var headings = influences.Select(item => item.Heading).ToArray();
            var weights = influences.Select(item => item.Weight).ToArray();
            var confidences = influences.Select(item => item.Confidence).ToArray();
            var result = DirectionHeading(goal, (nuint)influences.Count, headings, weights,
                confidences, previous ?? 0.0, previous is null ? 0 : 1);
            return double.IsNaN(result) ? null : result;
        }
        catch (DllNotFoundException) { return null; }
        catch (EntryPointNotFoundException) { return null; }
    }
}
