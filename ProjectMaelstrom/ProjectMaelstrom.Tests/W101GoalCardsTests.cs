using System.Drawing;
using System.Drawing.Imaging;
using ProjectMaelstrom.Utilities;

namespace ProjectMaelstrom.Tests;

public sealed class W101GoalCardsTests
{
    [Fact]
    public void GoalCollectionHasAllPlannerIntentsAndFitsTheDefaultDeck()
    {
        var routines = JobDeckRoutines.Create().ToDictionary(item => item.Info.Id);
        var deck = JobDeckRoutines.Initial(routines.Values);
        var goals = routines.Values.Where(routine => routine.Info.Id.StartsWith(W101GoalCards.Prefix, StringComparison.Ordinal)).ToArray();
        Assert.Equal(19, goals.Length);
        Assert.All(goals, goal =>
        {
            Assert.Equal("W101 Goals", goal.Info.Collection);
            Assert.False(goal.Info.WritesGame);
            Assert.Contains(goal.Info.Options, option => option is { Name: "profileFile", Required: true });
            Assert.False(Assert.Single(deck.Cards, card => card.RoutineId == goal.Info.Id).InDeck);
        });
        JobDeckRules.Validate(deck, routines);
    }

    [Fact]
    public void GoalDraftCanBeEditedWithoutDealingAndRequiresItsConfiguredTarget()
    {
        const string id = "w101.goal.boss-cheat";
        var routines = JobDeckRoutines.Create().ToDictionary(item => item.Info.Id);
        var draft = CardPrototype.Create(id, "wizard101", "Counter a Boss Cheat", routines);
        draft.Card.Settings!["profileFile"] = "profile.json";
        Assert.Throws<InvalidDataException>(() => JobDeckRules.Validate(new("Goals", "wizard101", [draft.Card with { InDeck = true }]), routines));

        draft.Card.Settings["parameter"] = "Razele";
        CardPrototype.Validate(draft, routines);
        var replayed = JobDeckRules.Copy(draft);
        Assert.Equal("Razele", replayed.Card.Settings!["parameter"]);
        Assert.False(replayed.Card.InDeck);
        JobDeckRules.Validate(new("Goals", "wizard101", [replayed.Card with { InDeck = true }]), routines);
    }

    [Fact]
    public void CustomArtworkIsStoredByContentAndDefaultGoalArtworkCanBeBlank()
    {
        const string routineId = "w101.goal.amber";
        var root = Path.Combine(Path.GetTempPath(), $"goal-art-{Guid.NewGuid():N}");
        Directory.CreateDirectory(root);
        try
        {
            var source = Path.Combine(root, "chosen.png");
            using (var image = new Bitmap(700, 400))
            {
                using var graphics = Graphics.FromImage(image);
                graphics.Clear(Color.DarkOrange);
                image.Save(source, ImageFormat.Png);
            }
            var art = W101CardArtwork.SaveCustomIllustration(root, source);
            Assert.True(W101CardArtwork.IsArtworkId(art));
            var card = JobDeckRules.Copy(new JobCardSpec(Guid.NewGuid().ToString("N"), routineId, "Amber", ArtworkId: art));
            Assert.Equal(art, card.ArtworkId);
            var routines = JobDeckRoutines.Create().ToDictionary(item => item.Info.Id);
            JobDeckRules.Validate(new("Goals", "wizard101", [card]), routines);
            Assert.Throws<InvalidDataException>(() => JobDeckRules.Validate(new("Goals", "wizard101",
                [card with { ArtworkId = "../chosen.png" }]), routines));

            File.Delete(source);
            using var imported = W101CardArtwork.LoadCardIllustration(card.RoutineId, card.ArtworkId, root);
            Assert.NotNull(imported);
            Assert.Equal(512, imported.Width);
            Assert.True(imported.GetPixel(100, 100).R > 220);
            Assert.Null(W101CardArtwork.LoadCardIllustration(card.RoutineId, null, root));
            File.WriteAllText(Path.Combine(root, "card-art", art + ".jpg"), "changed");
            Assert.Null(W101CardArtwork.LoadCardIllustration(card.RoutineId, art, root));
        }
        finally { Directory.Delete(root, true); }
    }

    [Fact]
    public void BlankCardEmblemUsesTheMagentaAppIcon()
    {
        using var bitmap = new Bitmap(128, 128);
        using var graphics = Graphics.FromImage(bitmap);
        W101CardArtwork.DrawIcon(graphics, new(0, 0, 128, 128), W101CardArtwork.DefaultEmblem, Color.Gold);
        var magentaPixels = 0;
        for (var y = 0; y < bitmap.Height; y++)
        {
            for (var x = 0; x < bitmap.Width; x++)
            {
                var pixel = bitmap.GetPixel(x, y);
                if (pixel.A > 128 && pixel.R > 170 && pixel.B > 110 && pixel.G < 75) magentaPixels++;
            }
        }
        Assert.InRange(magentaPixels, 500, 5000);
    }

    [Fact]
    public void BlankCardArtworkContinuesBeyondTheSquareIcon()
    {
        using var bitmap = new Bitmap(328, 128);
        using var graphics = Graphics.FromImage(bitmap);
        W101CardArtwork.DrawDefaultCardArtwork(graphics, new(0, 0, bitmap.Width, bitmap.Height));
        var left = Enumerable.Range(0, bitmap.Height).Count(y => bitmap.GetPixel(96, y).B > 65);
        var right = Enumerable.Range(0, bitmap.Height).Count(y => bitmap.GetPixel(232, y).B > 65);
        Assert.True(left > 10);
        Assert.True(right > 10);
        Assert.True(bitmap.GetPixel(0, 64).B < 30);
        Assert.DoesNotContain(Enumerable.Range(0, bitmap.Height), y =>
            Enumerable.Range(0, 95).Any(x => bitmap.GetPixel(x, y).R > 80 || bitmap.GetPixel(bitmap.Width - 1 - x, y).R > 80));
    }

    [Fact]
    public void GoalBindingAuditOnlyRecognizesExactCatalogIds()
    {
        JobRoutineInfo Routine(string id, bool available, bool writesGame) => new(id, id, "Fixture", "cards", "wizard101",
            "Fixture", available, writesGame, [], "Fixture.");
        var result = W101GoalCards.InspectBindings(["pet_pavilion_dance", "w101.pet.dance", "w101.pet.dance", "review.routine", "w101.battle"],
            [Routine("w101.pet.dance", true, true), Routine("review.routine", true, false), Routine("w101.battle", false, true)]);
        Assert.Equal(["missing", "adapter-listed", "offline-routine", "catalog-unavailable"], result.Select(binding => binding.Status));
        Assert.Null(result[0].Available);
    }
}
