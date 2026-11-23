using ProjectMaelstrom.Utilities;

namespace ProjectMaelstrom.Tests;

public sealed class W101PotionsPolicyTests
{
    [Theory]
    [InlineData("50", true, 50)]
    [InlineData(null, true, 50)]
    [InlineData("0", true, 0)]
    [InlineData("100", true, 100)]
    [InlineData("100.5", false, 50)]
    [InlineData("-1", false, 50)]
    [InlineData("abc", false, 50)]
    public void ParsesAndBoundsTheThreshold(string? text, bool expectedValid, double expectedValue)
    {
        var valid = W101PotionsPolicy.TryThreshold(text, out var value);
        Assert.Equal(expectedValid, valid);
        if (expectedValid) Assert.Equal(expectedValue, value);
    }

    [Fact]
    public void BlocksDuringLoadingDialogueOrCombatRegardlessOfVitals()
    {
        Assert.Equal("Waiting for the loading screen to clear.",
            W101PotionsPolicy.ShouldBlock(10, 10, 2, 50, 50, loading: true, dialogue: false, inCombat: false));
        Assert.Equal("Potions are not dispatched during dialogue.",
            W101PotionsPolicy.ShouldBlock(10, 10, 2, 50, 50, loading: false, dialogue: true, inCombat: false));
        Assert.Equal("Potions are not dispatched during combat.",
            W101PotionsPolicy.ShouldBlock(10, 10, 2, 50, 50, loading: false, dialogue: false, inCombat: true));
    }

    [Theory]
    [InlineData(null)]
    [InlineData(0.5)]
    public void BlocksWithoutAtLeastOneFullPotion(double? potions)
    {
        Assert.Equal("No full potion is available to use.",
            W101PotionsPolicy.ShouldBlock(10, 10, potions, 50, 50, false, false, false));
    }

    [Fact]
    public void BlocksWhenNeitherHealthNorManaTelemetryIsAvailable() =>
        Assert.Equal("No verified health or mana telemetry is available.",
            W101PotionsPolicy.ShouldBlock(null, null, 2, 50, 50, false, false, false));

    [Theory]
    [InlineData(80, 80, 50, 50, false)]  // both above threshold: blocked
    [InlineData(40, 80, 50, 50, true)]   // health below threshold: triggers
    [InlineData(80, 40, 50, 50, true)]   // mana below threshold: triggers
    [InlineData(40, 40, 50, 50, true)]   // both below: triggers
    public void TriggersExactlyWhenEitherVitalIsBelowItsThreshold(double health, double mana,
        double healthThreshold, double manaThreshold, bool expectReady)
    {
        var reason = W101PotionsPolicy.ShouldBlock(health, mana, 2, healthThreshold, manaThreshold, false, false, false);
        Assert.Equal(expectReady, reason is null);
    }

    [Fact]
    public void MissingOneVitalStillTriggersFromTheOtherAloneBeingLow()
    {
        Assert.Null(W101PotionsPolicy.ShouldBlock(null, 10, 2, 50, 50, false, false, false));
        Assert.Null(W101PotionsPolicy.ShouldBlock(10, null, 2, 50, 50, false, false, false));
        Assert.NotNull(W101PotionsPolicy.ShouldBlock(null, 90, 2, 50, 50, false, false, false));
        Assert.NotNull(W101PotionsPolicy.ShouldBlock(90, null, 2, 50, 50, false, false, false));
    }
}
