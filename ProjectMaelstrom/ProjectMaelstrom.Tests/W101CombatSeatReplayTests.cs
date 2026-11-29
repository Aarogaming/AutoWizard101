using System.Text.Json;
using ProjectMaelstrom.Utilities;

namespace ProjectMaelstrom.Tests;

public class W101CombatSeatReplayTests
{
    private const string Wizard = "Luke SkyWalker";
    private static readonly Rectangle Client = new(0, 38, 2544, 1334);

    [Fact]
    public void SeatIdentitySurvivesReusedIndicesAndDuplicateNames()
    {
        var before = W101CombatSeatReplay.Bind(Tree(63, 5073), "encounter", Wizard, Client, 23000, 23100, Seats(5073));
        var after = W101CombatSeatReplay.Bind(Tree(61, 4427), "encounter", Wizard, Client, 74000, 74100,
            Seats(4427).Reverse().ToArray());

        Assert.NotNull(before);
        Assert.NotNull(after);
        Assert.Equal(before.Select(seat => seat.SubjectId), after.Reverse().Select(seat => seat.SubjectId));
        Assert.Equal(63, before.Single(seat => seat.SubjectId == "encounter/upper-purple").SnapshotControlIndex);
        Assert.Equal(61, after.Single(seat => seat.SubjectId == "encounter/upper-purple").SnapshotControlIndex);
        Assert.Equal(63, after.Single(seat => seat.Role == W101CombatControlRole.Self).SnapshotControlIndex);
        Assert.Equal(4427, after.Single(seat => seat.Role == W101CombatControlRole.Self).Health);
    }

    [Fact]
    public void SeatSubjectsAreScopedToTheEncounter()
    {
        var tree = Tree(63, 5073);
        var first = W101CombatSeatReplay.Bind(tree, "first", Wizard, Client, 200, 200, Seats(5073));
        var second = W101CombatSeatReplay.Bind(tree, "second", Wizard, Client, 200, 200, Seats(5073));
        Assert.NotNull(first);
        Assert.NotNull(second);
        Assert.Empty(first.Select(seat => seat.SubjectId).Intersect(second.Select(seat => seat.SubjectId)));
    }

    [Theory]
    [InlineData("late-frame")]
    [InlineData("wrong-wizard")]
    [InlineData("missing-seat")]
    [InlineData("duplicate-seat")]
    [InlineData("same-anchor")]
    [InlineData("display-disagrees")]
    [InlineData("overlap")]
    [InlineData("unbound-health")]
    public void RejectsIncompleteOrAmbiguousPairs(string fault)
    {
        var tree = Tree(63, 5073);
        var seats = Seats(5073);
        string wizard = Wizard;
        double treeMs = 200;
        switch (fault)
        {
            case "late-frame": treeMs = 651; break;
            case "wrong-wizard": wizard = "Another Wizard"; break;
            case "missing-seat": seats = [seats[0], seats[2]]; break;
            case "duplicate-seat": seats[1] = seats[1] with { SeatId = seats[0].SeatId }; break;
            case "same-anchor": seats[1] = seats[1] with { Anchor = seats[0].Anchor }; break;
            case "display-disagrees": seats[2] = seats[2] with { Health = 5072 }; break;
            case "overlap": tree.Controls[2] = tree.Controls[2] with { RawRectangle = tree.Controls[1].RawRectangle }; break;
            case "unbound-health": tree.Controls[^1] = tree.Controls[^1] with { CombatantIndex = null }; break;
        }
        Assert.Null(W101CombatSeatReplay.Bind(tree, "encounter", wizard, Client, 150, treeMs, seats));
    }

    [Theory]
    [InlineData(23, 63, 64, 65, 5073)]
    [InlineData(25, 61, 62, 63, 5073)]
    [InlineData(74, 63, 64, 65, 4427)]
    public void ReplaysPairedFramesFromCompleteBattle(int videoSecond, int firstEnemy, int secondEnemy, int self, int health)
    {
        string? directory = Environment.GetEnvironmentVariable("MAELSTROM_COMBAT_SEAT_REPLAY");
        if (string.IsNullOrWhiteSpace(directory)) return;
        var paired = NearestHand(directory, videoSecond);
        var bound = W101CombatSeatReplay.Bind(paired.Tree, "albino-lasher-encounter", Wizard, Client,
            videoSecond * 1000, paired.TimeMs, Seats(health));
        Assert.NotNull(bound);
        Assert.Equal(new[] { firstEnemy, secondEnemy, self }, bound.Select(seat => seat.SnapshotControlIndex));
        Assert.Equal(new[] { "albino-lasher-encounter/upper-purple", "albino-lasher-encounter/upper-red", "albino-lasher-encounter/lower-green" },
            bound.Select(seat => seat.SubjectId));
    }

    [Theory]
    [InlineData(18, 62, 63, 64, 19320, 3875, 5034)]
    [InlineData(250, 62, 63, 64, 17318, 822, 3153)]
    [InlineData(300, 63, null, 64, 15442, 0, 3111)]
    [InlineData(590, 61, null, 62, 12306, 0, 2603)]
    public void ReplaysBossRoundsAcrossAnEmptyEnemySeat(int videoSecond, int bossIndex, int? crawlerIndex, int selfIndex,
        int bossHealth, int crawlerHealth, int selfHealth)
    {
        string? directory = Environment.GetEnvironmentVariable("MAELSTROM_COMBAT_BOSS_REPLAY");
        if (string.IsNullOrWhiteSpace(directory)) return;
        var paired = NearestHand(directory, videoSecond);
        var seats = new List<W101CombatVisualSeat>
        {
            new("upper-purple", W101CombatControlRole.Enemy, "Interrogator Rentenius", new(205, 97), bossHealth, 19320),
            new("lower-green", W101CombatControlRole.Self, Wizard, new(2055, 1320), selfHealth, 5034)
        };
        if (crawlerIndex.HasValue)
            seats.Add(new("upper-red", W101CombatControlRole.Enemy, "Cave Crawler", new(789, 97), crawlerHealth, 3875));

        var bound = W101CombatSeatReplay.Bind(paired.Tree, "rentenius-encounter", Wizard, Client,
            videoSecond * 1000, paired.TimeMs, seats);
        Assert.NotNull(bound);
        Assert.Equal(bossIndex, bound.Single(seat => seat.SubjectId == "rentenius-encounter/upper-purple").SnapshotControlIndex);
        Assert.Equal(selfIndex, bound.Single(seat => seat.SubjectId == "rentenius-encounter/lower-green").SnapshotControlIndex);
        Assert.Equal(crawlerIndex, bound.SingleOrDefault(seat => seat.SubjectId == "rentenius-encounter/upper-red")?.SnapshotControlIndex);
    }

    private static (W101CombatUiContext Tree, double TimeMs) NearestHand(string directory, int videoSecond)
    {
        using var ready = JsonDocument.Parse(File.ReadAllText(Path.Combine(directory, "recording-ready.json")));
        long origin = ready.RootElement.GetProperty("frame").GetProperty("Utc").GetDateTimeOffset().UtcTicks;
        return Directory.EnumerateFiles(Path.Combine(directory, "backend", "operations"), "ui-observations.jsonl", SearchOption.AllDirectories)
            .SelectMany(File.ReadLines)
            .Select(line => JsonSerializer.Deserialize<ReplayLine>(line, WizwalkerOperation.Json)!)
            .Where(line => line is { Kind: "tree", Complete: true, CombatContext.HandVisible: true })
            .Select(line => (Tree: line.CombatContext!, TimeMs: (line.ObservedUtcTicks - origin) / 10000d))
            .OrderBy(line => Math.Abs(line.TimeMs - videoSecond * 1000)).First();
    }

    private static W101CombatVisualSeat[] Seats(int health) =>
    [
        new("upper-purple", W101CombatControlRole.Enemy, "Albino Lasher", new(205, 97), 2585, 2585),
        new("upper-red", W101CombatControlRole.Enemy, "Albino Lasher", new(789, 97), 2585, 2585),
        new("lower-green", W101CombatControlRole.Self, Wizard, new(2055, 1320), health, 5073)
    ];

    private static W101CombatUiContext Tree(int first, int health) => new(1, "structural-unqualified", "raw-layout-unqualified",
        false, false, true, true,
        [
            new(8, 1, "PlanningPhase", "planning-container", [0, 0, 1969, 1032], true, true),
            new(first, 57, "CombatantControl", "combatant-container", [66, 0, 233, 115], true, true),
            new(first + 1, 58, "CombatantControl", "combatant-container", [519, 0, 686, 115], true, true),
            new(first + 2, 59, "CombatantControl", "combatant-container", [1491, 907, 1653, 1022], true, true),
            new(113, 74, "Health", "combatant-label", [17, 38, 133, 54], true, true, first, "2,585/2,585"),
            new(128, 84, "Health", "combatant-label", [17, 38, 133, 54], true, true, first + 1, "2,585/2,585"),
            new(143, 94, "Health", "combatant-label", [19, 39, 135, 55], true, true, first + 2, $"{health}/5,073")
        ]);

    private sealed record ReplayLine(string Kind, long ObservedUtcTicks, bool Complete, W101CombatUiContext? CombatContext);
}
