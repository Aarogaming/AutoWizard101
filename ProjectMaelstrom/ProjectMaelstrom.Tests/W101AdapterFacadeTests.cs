using Xunit;
using ProjectMaelstrom.Utilities;

namespace ProjectMaelstrom.Tests;

/// <summary>G4 facade tests: W101Adapter exposes the attached target and a fail-closed
/// freshness re-check over W101IdentityService. Offline: unattached adapters must report
/// no target and not-current; Attach itself needs a live client window (out of offline scope).
/// </summary>
public class W101AdapterFacadeTests
{
    [Fact]
    public void UnattachedAdapter_HasNoTarget_AndIsNotCurrent()
    {
        var root = Path.Combine(Path.GetTempPath(), "maelstrom-adapter-facade-" + Guid.NewGuid().ToString("N"));
        try
        {
            var adapter = new W101Adapter(workspace: root, dataRoot: root);
            Assert.Null(adapter.Target);
            Assert.False(adapter.IsTargetCurrent);
        }
        finally { if (Directory.Exists(root)) Directory.Delete(root, true); }
    }

    [Fact]
    public void IdentityFacade_DelegatesToService_ForStaleIdentity()
    {
        var root = Path.Combine(Path.GetTempPath(), "maelstrom-adapter-facade-" + Guid.NewGuid().ToString("N"));
        try
        {
            var adapter = new W101Adapter(workspace: root, dataRoot: root);
            // A fabricated identity (no such live window) must fail closed through the facade.
            var stale = new GameTargetIdentity(12345, 65432, TimeSpan.TicksPerSecond, "WizardGraphicalClient",
                "C:/client/WizardGraphicalClient.exe",
                "818dbe66037bcb6913a87ab4c2b5f77b0c4fad8d2d10bed921c9fe36ef7d1114");
            Assert.False(adapter.Identity.IsCurrent(stale));
            Assert.Equal(W101IdentityService.IsCurrent(stale), adapter.Identity.IsCurrent(stale));
        }
        finally { if (Directory.Exists(root)) Directory.Delete(root, true); }
    }
}