using ProjectMaelstrom.Utilities;

namespace ProjectMaelstrom.Tests;

[Collection("Windows OCR")]
public sealed class W101LiveBattleTargetVisualsTests
{
    [Fact]
    public async Task RecordedTwofaceHealthLabelSupportsAnExactEnemyTarget()
    {
        var path = Environment.GetEnvironmentVariable("MAELSTROM_TWO_FACES_HEALTH_TARGET_REPLAY");
        if (string.IsNullOrWhiteSpace(path)) return;
        var evidence = System.Text.Json.JsonSerializer.Deserialize<W101UiTreeResult>(
            File.ReadAllText(Path.Combine(path, "ui-result.json")), WizwalkerOperation.Json)!;
        var context = evidence.CombatContext!;
        var enemy = Assert.Single(context.FieldCandidates!.Participants, person => !person.IsPlayer);
        using var image = new Bitmap(Path.Combine(path, "targeting.png"));
        using var cancel = new CancellationTokenSource(TimeSpan.FromSeconds(15));
        var client = new Rectangle(1, 38, 2542, 1333);
        var ocr = new PetDanceMenuOcr();
        var point = await W101LiveBattleReading.ReadEnemyHealthTargetAsync(context, enemy, image, client, ocr, cancel.Token);
        Assert.NotNull(point);
        Assert.InRange(point.Value.X, 145, 285);
        Assert.InRange(point.Value.Y, 83, 110);
        Assert.Null(await W101LiveBattleReading.ReadEnemyHealthTargetAsync(context, enemy with { Health = 15830 }, image, client, ocr, cancel.Token));
        using (var graphics = Graphics.FromImage(image))
            graphics.FillRectangle(Brushes.DarkGray, 145, 81, 146, 35);
        Assert.Null(await W101LiveBattleReading.ReadEnemyHealthTargetAsync(context, enemy, image, client, ocr, cancel.Token));
    }

    [Fact]
    public void TargetCueRequiresTheCompleteTextInOneRow()
    {
        var region = new Rectangle(490, 280, 300, 50);
        PetDanceMenuWord[] words =
        [
            new("highlighted", new(553, 297, 67, 11)), new("players", new(624, 297, 38, 11)),
            new("to", new(665, 297, 10, 11)), new("select", new(679, 297, 28, 11)),
            new("target.", new(711, 297, 35, 11))
        ];
        Assert.True(W101LiveBattleTargetVisuals.HasTargetCue(words, region));
        Assert.False(W101LiveBattleTargetVisuals.HasTargetCue(words[2..], region));
        words[^1] = words[^1] with { Bounds = new(711, 316, 35, 11) };
        Assert.False(W101LiveBattleTargetVisuals.HasTargetCue(words, region));
    }

    [Fact]
    public async Task RecordedTargetModeDistinguishesTheSelectedCardAndSelfFromHover()
    {
        var directory = Environment.GetEnvironmentVariable("MAELSTROM_TWO_FACES_TARGET_REPLAY");
        if (string.IsNullOrWhiteSpace(directory)) return;
        var ocr = new PetDanceMenuOcr();
        using var limit = new CancellationTokenSource(TimeSpan.FromSeconds(15));
        using var targeting = new Bitmap(Path.Combine(directory, "replay-39350.jpg"));
        using var hover = new Bitmap(Path.Combine(directory, "replay-38500.jpg"));
        var client = new Rectangle(0, 20, 1280, 670);
        var selected = new Rectangle(577, 321, 42, 66);
        Rectangle[] peers = [new(621, 322, 34, 64), new(658, 322, 35, 64), new(696, 322, 39, 64)];
        var read = await W101LiveBattleTargetVisuals.ReadAsync(targeting, client, selected, ocr, limit.Token, peers);
        Assert.NotNull(read);
        Assert.Equal(selected, read.SelectedCard);
        Assert.NotNull(read.SelfBody);
        Assert.InRange(read.SelfBody.Value.X, 982, 1050);
        Assert.InRange(read.SelfBody.Value.Y, 407, 452);
        Assert.Null(read.EnemyBody);

        Assert.Null(await W101LiveBattleTargetVisuals.ReadAsync(targeting, client, peers[0], ocr, limit.Token));
        Assert.Null(await W101LiveBattleTargetVisuals.ReadAsync(hover, client, selected, ocr, limit.Token));

        using var bodyOccluded = new Bitmap(targeting);
        using (var graphics = Graphics.FromImage(bodyOccluded))
            graphics.FillRectangle(Brushes.DarkGray, 920, 362, 205, 125);
        var withoutBody = await W101LiveBattleTargetVisuals.ReadAsync(bodyOccluded, client, selected, ocr, limit.Token, peers);
        Assert.NotNull(withoutBody);
        Assert.Null(withoutBody.SelfBody);
    }

    [Fact]
    public async Task RecordedSingleEnemyTargetUsesTheLeftMagentaPrism()
    {
        var directory = Environment.GetEnvironmentVariable("MAELSTROM_TWO_FACES_ENEMY_TARGET_REPLAY");
        if (string.IsNullOrWhiteSpace(directory)) return;
        var ocr = new PetDanceMenuOcr();
        using var limit = new CancellationTokenSource(TimeSpan.FromSeconds(15));
        using var targeting = new Bitmap(Path.Combine(directory, "review-599.png"));
        using var planning = new Bitmap(Path.Combine(directory, "review-590.png"));
        var client = new Rectangle(0, 20, 1272, 666);
        var selected = new Rectangle(508, 322, 40, 61);
        Rectangle[] peers = [new(551, 322, 41, 61), new(595, 322, 39, 61), new(637, 322, 40, 61)];
        var read = await W101LiveBattleTargetVisuals.ReadAsync(targeting, client, selected, ocr, limit.Token, peers);
        Assert.NotNull(read);
        Assert.Null(read.SelfBody);
        Assert.NotNull(read.EnemyBody);
        Assert.InRange(read.EnemyBody.Value.X, 385, 435);
        Assert.InRange(read.EnemyBody.Value.Y, 183, 230);
        Assert.Null(await W101LiveBattleTargetVisuals.ReadAsync(planning, client, selected, ocr, limit.Token));
    }
}
