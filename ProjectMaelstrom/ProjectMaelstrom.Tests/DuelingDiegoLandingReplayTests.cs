using ProjectMaelstrom.Utilities;

namespace ProjectMaelstrom.Tests;

public sealed class DuelingDiegoLandingReplayTests
{
    private static readonly DiegoLandingCalibration Calibration = new(135, 4, 10, 40);
    private static ModuleVisualFrame Frame(double stamp, char digest, string visit = "diego") =>
        new(new(digest, 64), stamp, new(406, 342), new("target", "crop", visit), "manual-annotation");

    private static DiegoPoseRead[] Observations() =>
        [new(Frame(116, 'b'), 119), new(Frame(132, 'c'), 132),
            new(Frame(148, 'd'), 135), new(Frame(164, 'e'), 136)];

    [Fact]
    public void VerifiesThreeDistinctFloorSamplesAfterAirborneEvidence()
    {
        var result = Assert.IsType<DiegoLandingEvidence>(DuelingDiegoLandingReplay.Verify(
            Frame(100, 'a'), 105, Observations(), Calibration, 168));
        Assert.Equal(132, result.FirstGroundFrame.CapturedMs);
        Assert.Equal(164, result.ConfirmedGroundFrame.CapturedMs);
        Assert.Equal(59, result.JumpToConfirmationMs);
    }

    [Theory]
    [InlineData("already-standing")]
    [InlineData("two-floor-frames")]
    [InlineData("hidden-marker")]
    [InlineData("duplicate-frame")]
    [InlineData("different-visit")]
    [InlineData("gap")]
    [InlineData("future-frame")]
    [InlineData("stale")]
    public void WithholdsUnqualifiedLanding(string fault)
    {
        var observations = Observations();
        double now = 168;
        switch (fault)
        {
            case "already-standing": observations[0] = observations[0] with { MarkerY = 134 }; break;
            case "two-floor-frames": observations = observations[..3]; break;
            case "hidden-marker": observations[2] = observations[2] with { MarkerY = null }; break;
            case "duplicate-frame": observations[2] = observations[2] with { Frame = Frame(148, 'c') }; break;
            case "different-visit": observations[3] = observations[3] with { Frame = Frame(164, 'e', "other") }; break;
            case "gap":
                observations[2] = observations[2] with { Frame = Frame(176, 'd') };
                observations[3] = observations[3] with { Frame = Frame(192, 'e') };
                now = 192;
                break;
            case "future-frame": now = 163; break;
            case "stale": now = 465; break;
        }
        Assert.Null(DuelingDiegoLandingReplay.Verify(Frame(100, 'a'), 105, observations, Calibration, now));
    }
}
