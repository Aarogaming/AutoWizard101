using System.Text.Json;

namespace ProjectMaelstrom.Utilities;

internal sealed record W101FindSource(string Archive, string Member, string Sha256, string NavSha256,
    int ObjectOffset, double NearestDistance);
internal sealed record W101FindArea(string Name, string[] Aliases, string Zone, string? Detail,
    double[] Position, double[][] MapLines, W101FindSource Source)
{
    public override string ToString() => Name;
}
internal sealed record W101FindQuest(string Title, string Item, string[] Aliases, W101FindArea[] Areas);
internal sealed record W101FindMatch(W101FindQuest Quest, W101FindArea? Area);
internal sealed record W101FindObjective(W101FindMatch Match, W101FindProgress? Progress);

/// <summary>Matches names from the journal to versioned, static placement evidence.
/// A catalog match does not know whether a wizard has collected the item.</summary>
internal sealed record W101FindPointer(int SchemaVersion, W101FindQuest[] Quests)
{
    internal static W101FindPointer Load(Stream input)
    {
        var catalog = JsonSerializer.Deserialize<W101FindPointer>(input, new JsonSerializerOptions
        {
            PropertyNamingPolicy = JsonNamingPolicy.CamelCase
        });
        if (catalog is not { SchemaVersion: 1, Quests.Length: > 0 and <= 100 } ||
            catalog.Quests.Any(quest => quest is null || !Label(quest.Title) || !Label(quest.Item) ||
                quest.Aliases is null || !quest.Aliases.All(Label) ||
                quest.Areas is not { Length: > 0 and <= 100 } || !quest.Areas.All(ValidArea)))
            throw new InvalidDataException("Unsupported Find quest catalog.");
        return catalog;
    }

    internal static W101FindPointer Bundled()
    {
        using var stream = typeof(W101FindPointer).Assembly.GetManifestResourceStream("Maelstrom.W101FindPlacements.json")
            ?? throw new InvalidDataException("Find quest catalog is missing.");
        return Load(stream);
    }

    internal W101FindMatch? FromShownText(IEnumerable<string> lines)
    {
        var matches = lines.Select(MatchLine).OfType<W101FindMatch>().ToArray();
        var quests = matches.Select(match => match.Quest).Distinct().Take(2).ToArray();
        if (quests.Length != 1) return null;
        var areas = matches.Select(match => match.Area).OfType<W101FindArea>().Distinct().Take(2).ToArray();
        return new(quests[0], areas.Length == 1 ? areas[0] : null);
    }

    internal bool HasSingleHudArea(IEnumerable<string> lines) =>
        ReadHudObjectives(lines).Select(row => row.Match).Distinct().Take(2).Count() == 1;

    internal IEnumerable<W101FindObjective> ReadHudObjectives(IEnumerable<string> lines)
    {
        foreach (var line in lines)
        {
            var intent = W101QuestIntent.Parse(line);
            if (intent.Action != W101QuestIntentAction.Find || intent.Item is not { } item || intent.Area is not { } area)
                continue;
            if (item.StartsWith("the ", StringComparison.OrdinalIgnoreCase)) item = item[4..];
            var matches = Quests.SelectMany(quest => MatchAreas(quest, item, area)).Take(2).ToArray();
            if (matches.Length != 1) continue;
            var progress = intent.CurrentCount is { } current && intent.RequiredCount is { } total
                ? new W101FindProgress(current, total) : null;
            yield return new(matches[0], progress);
        }
    }

    // OCR is deliberately exact after whitespace, case and ending punctuation
    // normalization. A similar quest, incomplete text or an unknown area stays unknown.
    private W101FindMatch? MatchLine(string raw)
    {
        if (string.IsNullOrWhiteSpace(raw) || raw.Length > 256) return null;
        string text = Normalize(raw);
        var matches = new List<W101FindMatch>();
        foreach (var quest in Quests)
        {
            var names = quest.Aliases.Prepend(quest.Title).Append(quest.Item).ToArray();
            if (names.Take(names.Length - 1).Any(name => Same(text, name)))
            {
                matches.Add(new(quest, null));
                continue;
            }
            int separator = text.LastIndexOf(" in ", StringComparison.OrdinalIgnoreCase);
            if (separator < 1) continue;
            string item = text[..separator];
            if (!item.StartsWith("Find ", StringComparison.OrdinalIgnoreCase)) continue;
            item = item[5..];
            if (item.StartsWith("the ", StringComparison.OrdinalIgnoreCase)) item = item[4..];
            matches.AddRange(MatchAreas(quest, item, text[(separator + 4)..]));
        }
        return matches.Count == 1 ? matches[0] : null;
    }

    private static IEnumerable<W101FindMatch> MatchAreas(W101FindQuest quest, string item, string areaName) =>
        !Same(item, quest.Item) && !Same(item, quest.Title) ? [] : quest.Areas
            .Where(area => area.Aliases.Prepend(area.Name).Any(name => Same(name, areaName)))
            .Select(area => new W101FindMatch(quest, area));

    private static bool Same(string a, string b) => Normalize(a).Equals(Normalize(b), StringComparison.OrdinalIgnoreCase);
    private static string Normalize(string value) => string.Join(' ', value.Split((char[]?)null,
        StringSplitOptions.RemoveEmptyEntries)).TrimEnd('.', '!', ':');
    private static bool Label(string? value) => !string.IsNullOrWhiteSpace(value) &&
        value.Length <= 256 && !value.Any(char.IsControl);
    private static bool ValidArea(W101FindArea area) =>
        area is not null && Label(area.Name) && Label(area.Zone) &&
        (area.Detail is null || Label(area.Detail)) && area.Aliases is not null && area.Aliases.All(Label) &&
        area.Position is { Length: 3 } && area.Position.All(Coordinate) &&
        area.MapLines is { Length: <= 80 } &&
        area.MapLines.All(line => line is { Length: 4 } && line.All(Coordinate) &&
            Math.Abs(line[0] - area.Position[0]) <= 851 && Math.Abs(line[2] - area.Position[0]) <= 851 &&
            Math.Abs(line[1] - area.Position[1]) <= 851 && Math.Abs(line[3] - area.Position[1]) <= 851) &&
        area.Source is { ObjectOffset: >= 0, NearestDistance: >= 0 and <= 600 } &&
        Label(area.Source.Archive) && area.Source.Member == "gamedata.bin" &&
        Hash(area.Source.Sha256) && Hash(area.Source.NavSha256);
    private static bool Hash(string? value) => value is { Length: 64 } && value.All(Uri.IsHexDigit);
    private static bool Coordinate(double value) => double.IsFinite(value) && Math.Abs(value) < 1_000_000;
}
