using ProjectMaelstrom.Utilities;

namespace ProjectMaelstrom.Tests;

public sealed class W101NamedNavigationTests
{
    [Theory]
    [InlineData("walk", true)]
    [InlineData("worldGate", false)]
    public void TravelCardKeepsExplicitMode(string mode, bool walk)
    {
        var card = new JobCardSpec("example", W101TravelCard.Id, "Travel",
            Settings: new() { ["destination"] = "Mini Game Sigil", ["travelMode"] = mode });
        Assert.Equal(walk, W101TravelCard.Options(card).LocalWalk);
    }
}
