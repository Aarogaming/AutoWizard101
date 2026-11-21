using System.Globalization;
using System.Text.Json;
using ProjectMaelstrom.Utilities;

namespace ProjectMaelstrom.Tests;

/// <summary>Fact-admission parity with the Rust mission conductor: <see cref="JobDeckRules.FactBlock"/> and
/// <c>maelstrom_core::mission::admission</c> must return the same verdict on the shared synthetic corpus. This is a rule
/// check on invented frames, not a game outcome and not input authority.</summary>
public sealed class RustMissionParityTests
{
    private static readonly DateTime Epoch = new(2026, 11, 20, 12, 0, 0, DateTimeKind.Utc);

    private static JsonElement Value(string token)
    {
        var split = token.IndexOf(':');
        var (kind, raw) = (token[..split], token[(split + 1)..]);
        return kind switch
        {
            "b" => JsonSerializer.SerializeToElement(bool.Parse(raw)),
            "n" => JsonSerializer.SerializeToElement(double.Parse(raw, CultureInfo.InvariantCulture)),
            "s" => JsonSerializer.SerializeToElement(raw),
            _ => throw new InvalidDataException("Unknown value kind: " + kind)
        };
    }

    private static JobCondition[] Conditions(string column) => column == "-" ? [] :
        column.Split(';').Select(part =>
        {
            var pieces = part.Split(' ', 3);
            return new JobCondition(pieces[0], pieces[1], Value(pieces[2]));
        }).ToArray();

    private static string Verdict(string? reason) => reason switch
    {
        null => "ready",
        _ when reason.StartsWith("Waiting for fresh observations", StringComparison.Ordinal) => "stale",
        _ when reason.StartsWith("Waiting for a fresh observation taken after", StringComparison.Ordinal) => "after-release",
        _ when reason.StartsWith("Unknown:", StringComparison.Ordinal) => "unknown",
        _ when reason.StartsWith("Condition unmet:", StringComparison.Ordinal) => "unmet",
        _ => throw new InvalidDataException("Unclassified block reason: " + reason)
    };

    [Fact]
    public void SharedAdmissionContractMatchesNative()
    {
        var lines = File.ReadAllLines(Path.Combine(AppContext.BaseDirectory, "TestData", "RustParity", "mission-admission-v1.tsv"));
        Assert.Equal("# maelstrom-mission-admission-v1", lines[0]);
        var ids = new HashSet<string>(StringComparer.Ordinal);
        var verdicts = new HashSet<string>(StringComparer.Ordinal);
        foreach (var (line, index) in lines.Select((line, index) => (line, index)))
        {
            if (line.Length == 0 || line.StartsWith('#')) continue;
            var row = line.Split('\t');
            Assert.Equal("case", row[0]);
            Assert.Equal(12, row.Length);
            Assert.True(ids.Add(row[1]), $"Duplicate case: {row[1]}");
            var game = row[2];
            var writes = bool.Parse(row[3]);
            var now = Epoch.AddMilliseconds(long.Parse(row[4], CultureInfo.InvariantCulture));
            DateTime? floor = row[5] == "-" ? null : Epoch.AddMilliseconds(long.Parse(row[5], CultureInfo.InvariantCulture));
            JobFacts? facts = null;
            if (row[6] != "@none")
            {
                var values = new Dictionary<string, JsonElement>(StringComparer.Ordinal);
                if (row[9] != "-")
                    foreach (var pair in row[9].Split(';'))
                    {
                        var equals = pair.IndexOf('=');
                        values[pair[..equals]] = Value(pair[(equals + 1)..]);
                    }
                facts = new JobFacts(row[6] == "-" ? "" : row[6], row[7] == "-" ? "" : row[7],
                    Epoch.AddMilliseconds(long.Parse(row[8], CultureInfo.InvariantCulture)), values, "parity");
            }
            var card = new JobCardSpec(Guid.NewGuid().ToString("N"), "parity.routine", "Parity", Conditions: Conditions(row[10]));
            var actual = Verdict(JobDeckRules.FactBlock(card, game, facts, now, writes, null, floor));
            Assert.True(actual == row[11], $"Case {row[1]} (line {index + 1}): host says {actual}, corpus says {row[11]}");
            verdicts.Add(row[11]);
        }
        Assert.True(ids.Count >= 30, $"Corpus too small: {ids.Count}");
        Assert.Equal(new[] { "after-release", "ready", "stale", "unknown", "unmet" }, verdicts.Order().ToArray());
    }
}
