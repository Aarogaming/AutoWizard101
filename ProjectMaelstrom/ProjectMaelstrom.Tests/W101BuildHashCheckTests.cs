using ProjectMaelstrom.Utilities;
using Xunit;

namespace ProjectMaelstrom.Tests;

public class W101BuildHashCheckTests
{
    [Theory]
    [InlineData("544ab726ef7b920a5ccb67aa3d06b245db7e0012317d2fe7856d58c17c31cf7e", "r13-current")]
    [InlineData("818dbe66037bcb6913a87ab4c2b5f77b0c4fad8d2d10bed921c9fe36ef7d1114", "r13-current")]
    [InlineData("d410a2463e7ff0e221d6d11ca10fa53de265abd17cacfba211f9eeca8ec8511a", "r15-archived")]
    public void KnownReviewedHashesAreReviewed(string hash, string profile)
    {
        var result = W101BuildHashCheck.Check(hash);
        Assert.True(result.Reviewed);
        Assert.Equal(profile, result.Profile);
        Assert.Equal(hash, result.ImageSha256);
        Assert.Contains("Reviewed build", result.Message);
    }

    [Fact]
    public void HashCheckIsCaseInsensitive()
    {
        var upper = W101BuildHashCheck.Check(
            "818dbe66037bcb6913a87ab4c2b5f77b0c4fad8d2d10bed921c9fe36ef7d1114".ToUpperInvariant());
        Assert.True(upper.Reviewed);
        Assert.Equal("r13-current", upper.Profile);
    }

    [Fact]
    public void UnknownHashIsUnreviewedNotAnException()
    {
        var result = W101BuildHashCheck.Check("0000000000000000000000000000000000000000000000000000000000000000");
        Assert.False(result.Reviewed);
        Assert.Null(result.Profile);
        Assert.Contains("Unreviewed build", result.Message);
        Assert.Contains("fail closed", result.Message);
    }

    [Theory]
    [InlineData("")]
    [InlineData("   ")]
    [InlineData(null)]
    public void BlankHashIsRejected(string? hash)
    {
        Assert.Throws<ArgumentException>(() => W101BuildHashCheck.Check(hash!));
    }

    [Fact]
    public void ReviewedBuildsHaveNoDuplicateHashes()
    {
        var hashes = W101BuildHashCheck.ReviewedBuilds.Select(b => b.ImageSha256.ToLowerInvariant());
        Assert.Equal(hashes.Distinct().Count(), W101BuildHashCheck.ReviewedBuilds.Count);
    }

    private const string OwnerAcceptedHash = "12fe6958c6b4b993856bdadca1a631263666d57c561d373c748360e43c92b960";

    [Fact]
    public void OwnerAcceptedBuild_IsNeverReported_AsReviewed()
    {
        var result = W101BuildHashCheck.Check(OwnerAcceptedHash);
        Assert.False(result.Reviewed);
        Assert.True(result.OwnerAccepted);
        Assert.Equal("r13-current", result.Profile);
        Assert.Contains("NOT reviewed", result.Message);
        Assert.DoesNotContain(W101BuildHashCheck.ReviewedBuilds, b => b.ImageSha256 == OwnerAcceptedHash);
    }

    [Fact]
    public void OwnerAcceptedBuild_KeepsMemoryTelemetryOff_InTheFallbackLadder()
    {
        var controller = new W101FallbackController();
        var decision = controller.Evaluate(new W101FallbackSignals(
            W101BuildHashCheck.Check(OwnerAcceptedHash), true, true,
            new ClientSettingsResult(true, true, 1, 1, 1, "ok"), new UiVerificationResult(true, 1, null, "ok")));
        Assert.Equal(W101FallbackTier.Degraded, decision.Tier);
        Assert.False(decision.MemoryTelemetryAllowed);
        Assert.True(decision.DispatchAllowed);
    }

    [Fact]
    public void UiTreeOperation_AdmitsTheOwnerAcceptedImage_ButStillRejectsUnknownOnes()
    {
        Assert.True(W101UiTreeOperation.SupportsClientImage(OwnerAcceptedHash));
        Assert.False(W101UiTreeOperation.SupportsClientImage(new string('0', 64)));
    }
}
