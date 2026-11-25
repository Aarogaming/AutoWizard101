using Xunit;
using ProjectMaelstrom.Utilities;

namespace ProjectMaelstrom.Tests;

/// <summary>G4: game-neutral identity service with injected rules. No game-specific names,
/// no real window queries and no live input — the adapter supplies every predicate.</summary>
public class GameIdentityServiceTests
{
    private const string Digest = "abc123def456abc123def456abc123def456abc123def456abc123def456abc1";
    private static GameWindow Window(string process = "AnyGame")
        => new(99, 1234, 555, process, "Any Game");

    private static GameIdentityRules Rules(bool accepted = true, bool fresh = true, string digest = Digest)
        => new(
            _ => accepted,
            _ => "C:/games/any.exe",
            _ => digest,
            identity => new((nint)identity.Handle, identity.ProcessId, identity.StartedUtcTicks,
                identity.ProcessName, "Any Game"),
            _ => fresh);

    [Fact]
    public void Resolve_UsesOnlyInjectedRules()
    {
        var identity = GameIdentityService.Resolve(Rules(), Window());
        Assert.Equal(1234, identity.ProcessId);
        Assert.Equal(Digest, identity.ImageSha256);
        Assert.Equal("C:/games/any.exe", identity.ImagePath);
    }

    [Fact]
    public void Resolve_FailsClosedOnForeignWindowOrBadDigest()
    {
        Assert.Throws<InvalidOperationException>(() => GameIdentityService.Resolve(Rules(accepted: false), Window()));
        Assert.Throws<InvalidDataException>(() => GameIdentityService.Resolve(Rules(digest: "not-a-digest"), Window()));
    }

    [Fact]
    public void IsCurrent_RequiresGamePredicateAndFreshness()
    {
        var identity = GameIdentityService.Resolve(Rules(), Window());
        Assert.True(GameIdentityService.IsCurrent(Rules(), identity));
        Assert.False(GameIdentityService.IsCurrent(Rules(accepted: false), identity));
        Assert.False(GameIdentityService.IsCurrent(Rules(fresh: false), identity));
    }

    [Fact]
    public void SignedChecksum_IsTheUnchangedDigestHelper()
    {
        var path = Path.GetTempFileName();
        try
        {
            File.WriteAllText(path, "identity-digest");
            Assert.Equal(GameExperiments.Digest(path), GameIdentityService.SignedChecksum(path));
        }
        finally { File.Delete(path); }
    }
}
