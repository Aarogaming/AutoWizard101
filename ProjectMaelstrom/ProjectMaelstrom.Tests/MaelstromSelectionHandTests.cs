using System.Drawing;
using System.Text.Json;
using ProjectMaelstrom.Utilities;

namespace ProjectMaelstrom.Tests;

public sealed class MaelstromSelectionHandTests
{
    [Fact]
    public void GalaxyBackdropIsEmbeddedAndDecodesWithoutAFileLookup()
    {
        using var resource = typeof(MaelstromSelectionHand).Assembly.GetManifestResourceStream("Maelstrom.SelectionHand.Galaxy.jpg");
        Assert.NotNull(resource);
        using var image = Image.FromStream(resource);
        Assert.True(image.Width >= 940);
        Assert.True(image.Width > image.Height);
    }

    [Theory]
    [InlineData("w101.inspect-current-wizard")]
    [InlineData("w101.potions")]
    [InlineData("review.combat")]
    [InlineData("w101.pet.dance")]
    [InlineData("w101.auto-idle")]
    public void RoutineIllustrationsDecodeFromThePackagedResource(string routineId)
    {
        using var art = W101CardArtwork.LoadRoutineIllustration(routineId);
        Assert.NotNull(art);
        Assert.True(art.Width >= 480 && art.Width > art.Height);
    }

    [Fact]
    public void AnUnillustratedRoutineCanFallBackToItsCatalogIcon() =>
        Assert.Null(W101CardArtwork.LoadRoutineIllustration("review.routine"));

    [Theory]
    [InlineData("w101.inspect-current-wizard", "Inspect Current Wizard", "Inspection")]
    [InlineData("w101.inspect-current-wizard", "Check my Fire wizard", "Check my Fire wizard")]
    [InlineData("review.routine", "Inspect Current Wizard", "Inspect Current Wizard")]
    public void InspectionUsesAShortFaceTitleAndPreservesCustomNames(string routineId, string title, string faceTitle)
    {
        Assert.Equal(faceTitle, W101CardArtwork.DisplayTitle(new("sample", routineId, title)));
    }

    [Fact]
    public void CardDetailsUseTheCatalogAndActualConfiguredRequirements()
    {
        var info = JobDeckRoutines.Create().Single(routine => routine.Info.Id == "review.combat").Info;
        var card = JobDeckRoutines.NewCard(info) with
        {
            Conditions = [new("energy", "gte", JsonSerializer.SerializeToElement(8))],
            Filters = [new("area", ["The Commons", "Pet Pavilion"], ["Bazaar"])],
            Settings = new() { ["castFile"] = "cast.json" }
        };
        Assert.Equal("Offline Review", MaelstromSelectionHand.CardType(info));
        var summary = W101CardArtwork.RequirementSummary(card, info);
        Assert.Contains("energy ≥ 8", summary);
        Assert.Contains("area = (The Commons or Pet Pavilion)", summary);
        Assert.Contains("area ≠ Bazaar", summary);
        Assert.Contains("Evidence workspace folder", summary);
        Assert.DoesNotContain("Turn · cast evidence", summary);
    }

    [Fact]
    public void OverlayCardControlPaintsTheIllustrationAndRulesOnItsFront()
    {
        Exception? failure = null;
        var thread = new Thread(() =>
        {
            try
            {
                var info = JobDeckRoutines.Create().Single(routine => routine.Info.Id == "w101.potions").Info;
                var card = JobDeckRoutines.NewCard(info) with
                {
                    Conditions = [new("potions", "lte", JsonSerializer.SerializeToElement(1))]
                };

                Bitmap Render(JobRoutineInfo catalog, JobCardSpec entry)
                {
                    using var view = new JobCardView(entry, catalog, _ => { }, () => { });
                    var bitmap = new Bitmap(view.Width, view.Height);
                    view.DrawToBitmap(bitmap, view.ClientRectangle);
                    return bitmap;
                }

                using var illustrated = Render(info, card);
                using var noArt = Render(info with { Id = "review.routine" }, card);
                using var noDescription = Render(info with { Description = "" }, card);
                using var noRequirement = Render(info, card with { Conditions = [] });
                static bool Differs(Bitmap first, Bitmap second, int yStart, int yEnd) =>
                    Enumerable.Range(yStart, yEnd - yStart).Any(y => Enumerable.Range(30, 270)
                        .Any(x => first.GetPixel(x, y) != second.GetPixel(x, y)));
                Assert.True(Differs(illustrated, noArt, 54, 209));
                Assert.True(Differs(illustrated, noDescription, 255, 331));
                Assert.True(Differs(illustrated, noRequirement, 337, 397));
            }
            catch (Exception error) { failure = error; }
        })
        { IsBackground = true };
        thread.SetApartmentState(ApartmentState.STA);
        thread.Start();
        Assert.True(thread.Join(TimeSpan.FromSeconds(10)));
        Assert.Null(failure);
    }

    [Fact]
    public void GearHitBoxFollowsTheCardAsItExpands()
    {
        var resting = new RectangleF(100, 120, 132, 174);
        var expanded = new RectangleF(70, 89, 192, 236);
        var before = SelectionHandLayout.SettingsBounds(resting);
        var after = SelectionHandLayout.SettingsBounds(expanded);
        Assert.True(resting.Contains(before));
        Assert.True(expanded.Contains(after));
        Assert.True(after.Left > before.Left);
        Assert.True(after.Top < before.Top);
        Assert.Equal((before.Left - resting.Left) / resting.Width, (after.Left - expanded.Left) / expanded.Width, 5);
        Assert.Equal((before.Top - resting.Top) / resting.Height, (after.Top - expanded.Top) / expanded.Height, 5);
        Assert.Equal(before.Width / resting.Width, after.Width / expanded.Width, 5);
        Assert.Equal(before.Height / resting.Height, after.Height / expanded.Height, 5);
    }

    [Fact]
    public void PositionsChangeWhileBothCardIdentitiesStayInOrder()
    {
        var lane = new RectangleF(10, 20, 700, 240);
        var resting = new SizeF(100, 130);
        var expanded = new SizeF(160, 200);
        var original = SelectionHandLayout.Place(lane, [new("left", 0), new("middle", 0), new("right", 0)], resting, expanded, 10);
        var moving = SelectionHandLayout.Place(lane, [new("left", .5f), new("middle", .6f), new("right", 0)], resting, expanded, 10);
        Assert.Equal(original.Select(slot => slot.Id), moving.Select(slot => slot.Id));
        Assert.Equal(130, moving[0].Bounds.Width);
        Assert.Equal(136, moving[1].Bounds.Width);
        Assert.True(moving[0].Bounds.Left < original[0].Bounds.Left);
        Assert.True(moving[2].Bounds.Left > original[2].Bounds.Left);
        Assert.Equal(10, moving[1].Bounds.Left - moving[0].Bounds.Right);
        Assert.All(moving, slot => Assert.Equal(lane.Top + lane.Height / 2, slot.Bounds.Top + slot.Bounds.Height / 2));
    }

    [Fact]
    public void ACardGrowsAroundItsOwnCenterAndPushesNeighborsOutward()
    {
        var lane = new RectangleF(10, 20, 700, 240);
        var resting = new SizeF(100, 130);
        var expanded = new SizeF(160, 200);
        var before = SelectionHandLayout.Place(lane, [new("a", 0), new("b", 0), new("c", 0)], resting, expanded, 10);
        var after = SelectionHandLayout.Place(lane, [new("a", 0), new("b", 1), new("c", 0)], resting, expanded, 10);
        Assert.Equal(before[1].Bounds.X + before[1].Bounds.Width / 2, after[1].Bounds.X + after[1].Bounds.Width / 2);
        Assert.Equal(before[1].Bounds.Y + before[1].Bounds.Height / 2, after[1].Bounds.Y + after[1].Bounds.Height / 2);
        Assert.Equal(35, before[1].Bounds.Top - after[1].Bounds.Top);
        Assert.Equal(35, after[1].Bounds.Bottom - before[1].Bounds.Bottom);
        Assert.Equal(30, before[0].Bounds.Left - after[0].Bounds.Left);
        Assert.Equal(30, after[2].Bounds.Right - before[2].Bounds.Right);
    }

    [Fact]
    public void CrowdedHandFitsWithoutOverlaps()
    {
        var lane = new RectangleF(25, 20, 390, 150);
        var slots = SelectionHandLayout.Place(lane, Enumerable.Range(1, 12).Select(i => new SelectionHandCard($"card-{i}", .5f)).ToArray(),
            new(132, 162), new(194, 226), 12);
        Assert.Equal(12, slots.Length);
        Assert.All(slots, slot =>
        {
            Assert.InRange(slot.Bounds.Left, lane.Left - .01f, lane.Right);
            Assert.InRange(slot.Bounds.Right, lane.Left, lane.Right + .01f);
            Assert.True(slot.Bounds.Top >= lane.Top);
        });
        Assert.All(slots.Zip(slots.Skip(1)), pair => Assert.True(pair.First.Bounds.Right < pair.Second.Bounds.Left));
    }

    [Fact]
    public void PointerSweepVisitsEveryCardAndIgnoresSmallSeamJitter()
    {
        var lane = new RectangleF(0, 0, 600, 230);
        var slots = SelectionHandLayout.Place(lane, [new("a", 0), new("b", 0), new("c", 0)],
            new(110, 150), new(165, 210), 12);
        var visited = new List<int>();
        var current = -1;
        for (var x = (int)Math.Ceiling(slots[0].Bounds.Left); x < slots[^1].Bounds.Right; x++)
        {
            var next = SelectionHandLayout.HoverIndex(lane, slots, new(x, 100), current);
            if (next != current) visited.Add(next);
            current = next;
        }
        Assert.Equal([0, 1, 2], visited);
        visited.Clear();
        for (var x = (int)Math.Ceiling(slots[^1].Bounds.Right) - 1; x >= slots[0].Bounds.Left; x--)
        {
            var next = SelectionHandLayout.HoverIndex(lane, slots, new(x, 100), current);
            if (next != current) visited.Add(next);
            current = next;
        }
        Assert.Equal([1, 0], visited);
        var seam = (slots[0].Bounds.Right + slots[1].Bounds.Left) / 2;
        Assert.Equal(0, SelectionHandLayout.HoverIndex(lane, slots, new(seam + 2, 100), 0));
        Assert.Equal(1, SelectionHandLayout.HoverIndex(lane, slots, new(seam - 2, 100), 1));
    }

    [Fact]
    public void HoverTransferIsContinuousDuringRapidRetargetingAndIndependentOfTickRate()
    {
        var motion = new SelectionHandMotion(3);
        var irregular = new SelectionHandMotion(3);
        float[] Current(SelectionHandMotion model) => [model[0], model[1], model[2]];
        motion.Retarget(0);
        irregular.Retarget(0);
        motion.Advance(145);
        irregular.Advance(145);
        for (int focus = 1; focus <= 2; focus++)
        {
            var before = Current(motion);
            motion.Retarget(focus);
            irregular.Retarget(focus);
            Assert.Equal(before, Current(motion));
            motion.Advance(45);
            irregular.Advance(12);
            irregular.Advance(33);
            Assert.Equal(Current(motion), Current(irregular));
            Assert.InRange(Current(motion).Sum(), .9999f, 1.0001f);
        }
        motion.Advance(100);
        Assert.Equal([0f, 0f, 1f], Current(motion));
        Assert.False(motion.Moving);
    }
}
