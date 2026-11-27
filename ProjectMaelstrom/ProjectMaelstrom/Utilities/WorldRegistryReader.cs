using System.Text.Json;

namespace ProjectMaelstrom.Utilities;

/// <summary>Reads already-saved `world.*` backend entries into native navigation destinations.
/// Candidate prompts are carried with `PromptVerified=false`: only an owned live observation may
/// set that flag. No process, capture, lease or input here — the host supplies the registry file.</summary>
internal static class WorldRegistryReader
{
    internal sealed record WorldView(string BuildSha256, int Entries,
        IReadOnlyList<NavigationDestination> Destinations, IReadOnlyList<string> Reasons);

    internal static WorldView Read(string path, string expectedBuild, NavigationIdentity identity)
    {
        if (string.IsNullOrWhiteSpace(path) || string.IsNullOrWhiteSpace(expectedBuild) || identity is null)
            throw new InvalidDataException("registry path, build and navigation identity are required");
        using var document = JsonDocument.Parse(File.ReadAllBytes(path));
        var entries = document.RootElement.GetProperty("entries");
        var build = document.RootElement.TryGetProperty("buildSha256", out var rootBuild)
            ? rootBuild.GetString() : null;
        var reasons = new List<string>();
        if (!string.Equals(build, expectedBuild, StringComparison.OrdinalIgnoreCase))
            reasons.Add("registry-build-mismatch");

        var prompts = new Dictionary<string, (string Text, string Zone, string AliasKey)>();
        var aliases = new Dictionary<string, string>(StringComparer.OrdinalIgnoreCase);
        var count = 0;
        foreach (var property in entries.EnumerateObject())
        {
            var key = property.Name;
            var entry = property.Value;
            count++;
            if (!entry.TryGetProperty("buildSha256", out var entryBuild) ||
                !string.Equals(entryBuild.GetString(), expectedBuild, StringComparison.OrdinalIgnoreCase))
                continue;
            if (!entry.TryGetProperty("qualification", out var qualification) ||
                qualification.GetString() is not ("candidate" or "observed"))
                continue;
            var value = entry.GetProperty("value");
            if (key.StartsWith("world.alias.", StringComparison.OrdinalIgnoreCase))
            {
                var alias = value.TryGetProperty("alias", out var a) ? a.GetString() : null;
                var zone = value.TryGetProperty("zone", out var z) ? z.GetString() : null;
                if (!string.IsNullOrWhiteSpace(alias) && !string.IsNullOrWhiteSpace(zone))
                    aliases[alias] = zone;
            }
            else if (key.StartsWith("world.prompt.", StringComparison.OrdinalIgnoreCase))
            {
                var id = key["world.prompt.".Length..];
                var text = value.TryGetProperty("text", out var t) ? t.GetString() : null;
                var zone = value.TryGetProperty("destinationZone", out var dz) ? dz.GetString() : null;
                if (!string.IsNullOrWhiteSpace(id) && !string.IsNullOrWhiteSpace(text) && !string.IsNullOrWhiteSpace(zone))
                    prompts[id] = (text, zone, id);
            }
        }
        var destinations = prompts.Select(pair => new NavigationDestination(
            pair.Key, pair.Value.Text,
            aliases.Where(a => string.Equals(a.Value, pair.Value.Zone, StringComparison.OrdinalIgnoreCase))
                   .Select(a => a.Key).ToArray(),
            identity, null, pair.Value.Text, PromptVerified: false,
            DestinationZone: pair.Value.Zone)).ToArray();
        return new(build ?? "", count, destinations, reasons);
    }
}
