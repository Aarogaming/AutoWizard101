using Xunit;
using ProjectMaelstrom.Utilities;

namespace ProjectMaelstrom.Tests;

/// <summary>Saved world facts → DirectionInfluences → existing replay seam. No client,
/// capture, lease or input.</summary>
public class WorldInfluenceServiceTests
{
    private static WorldInfluenceInput Input() => new(
        [new("mob", 100, 0, -100, 0, 150, 1.0, "saved-detection")],
        [new AttractionTarget("reagent", 300, 0, 0.8, "saved-observation")],
        0, 0, 0, 0, 4000, 2.0, 1.0);

    [Fact]
    public void Build_CombinesAvoidanceAndAttraction()
    {
        var influences = WorldInfluenceService.Build(Input());
        Assert.Equal(2, influences.Count);
        Assert.Contains(influences, i => i.Source == "saved-detection");
        Assert.Contains(influences, i => i.Source == "saved-observation");
        Assert.All(influences, i => Assert.True(i.Confidence is >= 0 and <= 1));
    }

    [Fact]
    public void ReplaySeam_ConsumesBuiltInfluences()
    {
        var route = new List<PathPoint> { new(0, 0, 0, 25), new(100, 0, 0, 25) };
        var samples = new[]
        {
            new PathObservation(0, 0, 0, 0, 100, "zone", "context"),
            new PathObservation(50, 0, 0, 0, 200, "zone", "context"),
        };
        var contract = new NavigationArrivalContract(NavigationArrivalKind.Coordinate, "target",
            "zone", "epoch", "zone", DestinationPoint: new NavigationPoint(100, 0, 0));
        var arrival = new[]
        {
            new NavigationArrivalObservation(300, "target", "zone", "epoch", false, true, true,
                Position: new NavigationPoint(100, 0, 0), InputReleasedMs: 50),
            new NavigationArrivalObservation(500, "target", "zone", "epoch", false, true, true,
                Position: new NavigationPoint(100, 0, 0), InputReleasedMs: 50),
        };
        var result = NavigationReplayService.Run(new(
            route, new("zone", "context"), samples, contract, arrival, 0, 5000, 500,
            [WorldInfluenceService.Build(Input())]));
        Assert.Contains("offline", result.Receipt);
        Assert.Equal(2, result.Observations);
    }

    [Fact]
    public void UnqualifiedInputsFailClosed()
    {
        Assert.Throws<InvalidDataException>(() => WorldInfluenceService.Build(Input() with { HorizonMs = 0 }));
        Assert.Throws<InvalidDataException>(() => WorldInfluenceService.Build(Input() with
        {
            Attractions = [new AttractionTarget("x", 1, 1, -1, "bad")]
        }));
    }
}
