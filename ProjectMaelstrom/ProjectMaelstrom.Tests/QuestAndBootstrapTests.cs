using System;
using System.Drawing;
using System.Text.Json;
using ProjectMaelstrom.Utilities;
using Xunit;

namespace ProjectMaelstrom.Tests;

public class QuestAndBootstrapTests
{
    private const string FireglobeInterior = "WizardCity/WC_Streets/Interiors/WC_Firecat_Theatre";

    [Fact]
    public void QuestExecutionEngine_ResolvesTransit_WhenInDifferentZone()
    {
        var rawObjective = "Defeat Skeletal Pirates in Unicorn Way (1 of 3)";
        var intent = W101QuestIntent.Parse(rawObjective);

        Assert.True(intent.IsRecognized);
        Assert.Equal(W101QuestIntentAction.Defeat, intent.Action);
        Assert.Equal("Skeletal Pirates", intent.Target);
        Assert.Equal("Unicorn Way", intent.Area);
        Assert.Equal(1, intent.CurrentCount);
        Assert.Equal(3, intent.RequiredCount);

        // Wizard currently standing in The Commons (Unicorn Way gate connects directly to Commons)
        var resolution = QuestExecutionEngine.ResolveQuestStep("COMMONS", intent);

        Assert.False(resolution.IsInTargetZone);
        Assert.Equal("UNICORN_WAY", resolution.TargetZoneCode);
        Assert.Equal(["COMMONS", "UNICORN_WAY"], resolution.ZonePath);
        Assert.Equal("UNICORN_WAY", resolution.NextTransitZone);
        Assert.Equal("TransitToZone:UNICORN_WAY", resolution.ImmediateAction);
        Assert.Equal(CardExecutionMode.ContainedLoop, resolution.RecommendedMode);

        // Multi-hop path test: Commons to Bazaar (Commons -> Shopping District -> Olde Town -> Bazaar)
        var bazaarIntent = W101QuestIntent.Parse("Explore Olde Town in Bazaar");
        var multiHopResolution = QuestExecutionEngine.ResolveQuestStep("COMMONS", bazaarIntent);
        Assert.False(multiHopResolution.IsInTargetZone);
        Assert.Equal("BAZAAR", multiHopResolution.TargetZoneCode);
        Assert.Equal(["COMMONS", "SHOPPING_DISTRICT", "OLDE_TOWN", "BAZAAR"], multiHopResolution.ZonePath);
        Assert.Equal("SHOPPING_DISTRICT", multiHopResolution.NextTransitZone);
    }

    [Theory]
    [InlineData("COMMONS", "Go To Gate in Hypothetical Ward", "HYPOTHETICAL_WARD")]
    [InlineData("HYPOTHETICAL_WARD", "Go To Gate in Hypothetical Ward", "HYPOTHETICAL_WARD")]
    [InlineData("HYPOTHETICAL_WARD", "Go To Gate in Firecat Alley", "FIRECAT_ALLEY")]
    [InlineData("OLDE_TOWN", "Unsupported objective", "UNKNOWN")]
    public void QuestResolutionWithholdsActionWithoutARecognizedObjectiveAndKnownZones(
        string source, string raw, string expectedZone)
    {
        var resolution = QuestExecutionEngine.ResolveQuestStep(source, W101QuestIntent.Parse(raw));
        Assert.Equal(expectedZone, resolution.TargetZoneCode);
        Assert.False(resolution.IsInTargetZone);
        Assert.Empty(resolution.ZonePath);
        Assert.Null(resolution.NextTransitZone);
        Assert.Null(resolution.ImmediateAction);
        Assert.Null(resolution.RecommendedMode);
    }

    [Fact]
    public void SavedQuinnObjectiveRoutesFromTheArchiveZoneIdViaOldeTown()
    {
        using var saved = JsonDocument.Parse(File.ReadAllText(Path.Combine(AppContext.BaseDirectory,
            "TestData", "QuestConversation", "quinn-offer.json")));
        var final = saved.RootElement.GetProperty("events").EnumerateArray().Last(entry =>
            entry.GetProperty("kind").GetString() == "observation");
        var raw = final.GetProperty("context").GetProperty("objectiveText").GetString();
        var resolution = QuestExecutionEngine.ResolveQuestStep("WizardCity/WC_Hub", W101QuestIntent.Parse(raw));
        Assert.Equal(FireglobeInterior, resolution.TargetZoneCode);
        Assert.Equal(["COMMONS", "SHOPPING_DISTRICT", "OLDE_TOWN", "FIRECAT_ALLEY", FireglobeInterior], resolution.ZonePath);
        Assert.Equal("SHOPPING_DISTRICT", resolution.NextTransitZone);
        Assert.Equal("TransitToZone:SHOPPING_DISTRICT", resolution.ImmediateAction);
    }

    [Theory]
    [InlineData("Go To Fireglobe Theatre in Firecat Alley")]
    [InlineData("Go To Fire Globe Theater in Firecat Alley")]
    public void FireglobeZoneEntryRemainsAdvisoryAtTheStreetBoundary(string raw)
    {
        var intent = W101QuestIntent.Parse(raw);
        var outside = QuestExecutionEngine.ResolveQuestStep("WizardCity/WC_Streets/WC_Firecat", intent);
        Assert.Equal(FireglobeInterior, outside.TargetZoneCode);
        Assert.False(outside.IsInTargetZone);
        Assert.Equal(["FIRECAT_ALLEY", FireglobeInterior], outside.ZonePath);
        Assert.Null(outside.NextTransitZone);
        Assert.Null(outside.ImmediateAction);
        Assert.Null(outside.RecommendedMode);

        var inside = QuestExecutionEngine.ResolveQuestStep(FireglobeInterior.ToUpperInvariant(), intent);
        Assert.True(inside.IsInTargetZone);
        Assert.Equal([FireglobeInterior], inside.ZonePath);
        Assert.Null(inside.NextTransitZone);
        Assert.Null(inside.ImmediateAction);
        Assert.Null(inside.RecommendedMode);
    }

    [Fact]
    public void NamedZoneEntryDoesNotOverrideADifferentAreaOrVerb()
    {
        var otherArea = QuestExecutionEngine.ResolveQuestStep("COMMONS", W101QuestIntent.Parse("Go To Fireglobe Theatre in Commons"));
        Assert.Equal("COMMONS", otherArea.TargetZoneCode);
        Assert.Equal("ExploreLandmark:Fireglobe Theatre", otherArea.ImmediateAction);
        var otherVerb = QuestExecutionEngine.ResolveQuestStep("FIRECAT_ALLEY", W101QuestIntent.Parse("Talk To Fireglobe Theatre in Firecat Alley"));
        Assert.Equal("FIRECAT_ALLEY", otherVerb.TargetZoneCode);
        Assert.Equal("ApproachAndTalk:Fireglobe Theatre", otherVerb.ImmediateAction);
    }

    [Theory]
    [InlineData("FIRECAT_ALLEY", "Defeat Any Fire Elf and Collect Arrows in Firecat Alley (3 of 3)", true)]
    [InlineData("COMMONS", "Defeat Any Fire Elf and Collect Arrows in Firecat Alley (3 of 3)", false)]
    [InlineData("UNICORN_WAY", "Defeat Skeletal Pirates in Unicorn Way (3 of 3)", true)]
    [InlineData("GOLEM_COURT", "Collect Golem Cog in Golem Court (1 of 1)", true)]
    public void FullObjectiveCountWithholdsFurtherActions(string zone, string raw, bool isInArea)
    {
        var intent = W101QuestIntent.Parse(raw);
        Assert.True(intent.IsRecognized);
        var resolution = QuestExecutionEngine.ResolveQuestStep(zone, intent);
        Assert.Equal(isInArea, resolution.IsInTargetZone);
        Assert.Empty(resolution.ZonePath);
        Assert.Null(resolution.NextTransitZone);
        Assert.Null(resolution.ImmediateAction);
        Assert.Null(resolution.RecommendedMode);
        Assert.Contains("fresh objective", resolution.Summary);
    }

    [Fact]
    public void ObservedUnfinishedFireElfCountStillSuppliesRouteAdvice()
    {
        var intent = W101QuestIntent.Parse("Defeat Any Fire Elf and Collect Arrows in Firecat Alley (1 of 3)");
        var outside = QuestExecutionEngine.ResolveQuestStep("OLDE_TOWN", intent);
        var inside = QuestExecutionEngine.ResolveQuestStep("FIRECAT_ALLEY", intent);
        Assert.Equal("TransitToZone:FIRECAT_ALLEY", outside.ImmediateAction);
        Assert.Equal("SeekAndDefeat:Any Fire Elf", inside.ImmediateAction);
    }

    [Fact]
    public void QuestExecutionEngine_ResolvesCombat_WhenInSameZone()
    {
        var rawObjective = "Defeat Skeletal Pirates in Unicorn Way (2 of 3)";
        var intent = W101QuestIntent.Parse(rawObjective);

        // Wizard is already in Unicorn Way
        var resolution = QuestExecutionEngine.ResolveQuestStep("UNICORN_WAY", intent);

        Assert.True(resolution.IsInTargetZone);
        Assert.Equal("UNICORN_WAY", resolution.TargetZoneCode);
        Assert.Equal("SeekAndDefeat:Skeletal Pirates", resolution.ImmediateAction);
        Assert.Equal(CardExecutionMode.ContainedLoop, resolution.RecommendedMode);
        Assert.Contains("(2/3)", resolution.Summary);
    }

    [Fact]
    public void QuestExecutionEngine_ResolvesTalk_WhenInSameZone()
    {
        var rawObjective = "Talk To Headmaster Ambrose in Ravenwood";
        var intent = W101QuestIntent.Parse(rawObjective);

        Assert.True(intent.IsRecognized);
        Assert.Equal(W101QuestIntentAction.Talk, intent.Action);

        var resolution = QuestExecutionEngine.ResolveQuestStep("RAVENWOOD", intent);

        Assert.True(resolution.IsInTargetZone);
        Assert.Equal("RAVENWOOD", resolution.TargetZoneCode);
        Assert.Equal("ApproachAndTalk:Headmaster Ambrose", resolution.ImmediateAction);
        Assert.Equal(CardExecutionMode.ContainedLoop, resolution.RecommendedMode);
    }

    [Fact]
    public void QuestExecutionEngine_ResolvesCollect_AsOneShot_WhenInSameZone()
    {
        var rawObjective = "Collect Golem Cog in Golem Court";
        var intent = W101QuestIntent.Parse(rawObjective);

        Assert.True(intent.IsRecognized);
        Assert.Equal(W101QuestIntentAction.Collect, intent.Action);

        var resolution = QuestExecutionEngine.ResolveQuestStep("GOLEM_COURT", intent);

        Assert.True(resolution.IsInTargetZone);
        Assert.Equal("GOLEM_COURT", resolution.TargetZoneCode);
        Assert.Equal("CollectItem:Golem Cog", resolution.ImmediateAction);
        Assert.Equal(CardExecutionMode.OneShot, resolution.RecommendedMode);
    }

    [Theory]
    [InlineData("THE_HIVE", true)]
    [InlineData("COMMONS", false)]
    public void FindIntentNeverProposesTransitOrPickup(string zone, bool isInTarget)
    {
        var intent = W101QuestIntent.Parse("Find Iron Butterfly in The Hive");
        var resolution = QuestExecutionEngine.ResolveQuestStep(zone, intent);
        Assert.Equal(isInTarget, resolution.IsInTargetZone);
        Assert.Equal("THE_HIVE", resolution.TargetZoneCode);
        Assert.Empty(resolution.ZonePath);
        Assert.Null(resolution.NextTransitZone);
        Assert.Null(resolution.ImmediateAction);
        Assert.Null(resolution.RecommendedMode);
    }

    [Fact]
    public void W101BootstrapHandler_CalculatesCharacterSlotCoordinates()
    {
        for (int slot = 1; slot <= 6; slot++)
        {
            var coord = W101BootstrapHandler.GetCharacterSlotCoordinate(slot);
            Assert.True(coord.X > 0 && coord.Y > 0);
        }

        Assert.Throws<ArgumentOutOfRangeException>(() => W101BootstrapHandler.GetCharacterSlotCoordinate(0));
        Assert.Throws<ArgumentOutOfRangeException>(() => W101BootstrapHandler.GetCharacterSlotCoordinate(7));
    }

    [Fact]
    public void W101BootstrapHandler_PlansCharacterSelectionSequence()
    {
        var plan = W101BootstrapHandler.PlanCharacterSelection(targetSlot: 2);

        Assert.Equal(2, plan.TargetCharacterSlot);
        Assert.Equal(BootstrapStage.CharacterSelect, plan.InitialStage);
        Assert.Equal(2, plan.RequiredClicks.Count);

        // Click 1: Character slot 2 pedestal
        Assert.Equal(new Point(340, 420), plan.RequiredClicks[0].Coordinate);
        Assert.Contains("Slot 2", plan.RequiredClicks[0].Description);

        // Click 2: Play button
        Assert.Equal(W101BootstrapHandler.PlayButtonCoord, plan.RequiredClicks[1].Coordinate);
        Assert.Contains("Play", plan.RequiredClicks[1].Description);
    }
}
