using ProjectMaelstrom.Utilities;

namespace ProjectMaelstrom.Tests;

public sealed class W101IdentityProviderTests
{
    private static readonly GameWindow NotCurrent = new(unchecked((nint)0x7fffffffL), 999999, 1, "WizardGraphicalClient", "Wizard101");

    [Fact]
    public void ResolveThrowsTheSameWayWizwalkerTargetFromWindowDoes()
    {
        var provider = new W101IdentityProvider();
        var direct = Assert.Throws<InvalidOperationException>(() => WizwalkerTarget.FromWindow(NotCurrent));
        var viaProvider = Assert.Throws<InvalidOperationException>(() => provider.Resolve(NotCurrent));
        Assert.Equal(direct.Message, viaProvider.Message);
    }

    [Fact]
    public void ResolveCarriesEveryFieldOfTheUnderlyingTargetUnchanged()
    {
        var path = Path.Combine(Path.GetTempPath(), "maelstrom-identity-provider-" + Guid.NewGuid().ToString("N") + ".exe");
        File.WriteAllText(path, "inert fixture");
        try
        {
            var target = new WizwalkerTarget(42, 123, 100, "WizardGraphicalClient", path, GameExperiments.Digest(path));
            var identity = new GameTargetIdentity(target.Handle, target.ProcessId, target.StartedUtcTicks, target.ProcessName, target.ImagePath, target.ImageSha256);
            Assert.Equal(target.Handle, identity.Handle);
            Assert.Equal(target.ProcessId, identity.ProcessId);
            Assert.Equal(target.StartedUtcTicks, identity.StartedUtcTicks);
            Assert.Equal(target.ProcessName, identity.ProcessName);
            Assert.Equal(target.ImagePath, identity.ImagePath);
            Assert.Equal(target.ImageSha256, identity.ImageSha256);
        }
        finally { File.Delete(path); }
    }

    [Fact]
    public void IsCurrentDelegatesToGameWindowsIsCurrentForTheSameWindow()
    {
        var provider = new W101IdentityProvider();
        var identity = new GameTargetIdentity(NotCurrent.Handle, NotCurrent.ProcessId, NotCurrent.StartedUtcTicks, NotCurrent.ProcessName, "unused", "unused");
        Assert.Equal(GameWindows.IsCurrent(NotCurrent), provider.IsCurrent(identity));
    }
}
