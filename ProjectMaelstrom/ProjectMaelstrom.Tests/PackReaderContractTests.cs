using ProjectMaelstrom.Onboarding;
using ProjectMaelstrom.Routing;
using ProjectMaelstrom.Utilities;

namespace ProjectMaelstrom.Tests;

public sealed class PackReaderContractTests
{
    [Theory]
    [InlineData(1, true)]
    [InlineData(0, false)]
    [InlineData(2, false)]
    public void PackSchemaIsCheckedBeforeRestoringData(int version, bool supported)
    {
        var root = Directory.CreateTempSubdirectory();
        try
        {
            File.WriteAllText(Path.Combine(root.FullName, "pack.json"),
                $$"""{"schemaVersion":{{version}},"gameId":"audio","anchors":[],"routes":[],"capabilityNames":[]}""");
            using var anchors = new ContextAnchorRegistry();
            if (supported)
                Assert.Equal("audio", OnboardingRegistry.LoadPack(root.FullName, anchors)!.GameId);
            else
                Assert.Contains($"version {version}", Assert.Throws<InvalidDataException>(
                    () => OnboardingRegistry.LoadPack(root.FullName, anchors)).Message);
        }
        finally { root.Delete(true); }
    }

    [Fact]
    public void ReadersResolveAgainstTheSavedEnvironmentBeforeRestoringAnchors()
    {
        var root = Directory.CreateTempSubdirectory();
        try
        {
            var source = new MaelstromCapabilityRegistry();
            var loaded = new MaelstromCapabilityRegistry();
            static Task Read(string target, string[] keys, CancellationToken token) => Task.CompletedTask;
            source.RegisterFactReader("editor", "document", Read);
            source.RegisterFactReader("editor", "disk", Read);
            source.RegisterFactReader("audio", "waveform", Read);
            using var anchors = new ContextAnchorRegistry();
            using var restored = new ContextAnchorRegistry();
            using var frame = new System.Drawing.Bitmap(100, 100);
            OnboardingRegistry.AddAnchor("editor", "Save", new(100, 100), new(20, 30), anchors, frame);
            OnboardingRegistry.SavePack(root.FullName, "editor", anchors, source);
            loaded.RegisterFactReader("editor", "disk", Read);
            loaded.RegisterFactReader("audio", "document", Read);
            var error = Assert.Throws<InvalidDataException>(() => OnboardingRegistry.LoadPack(root.FullName, restored, capabilities: loaded));
            Assert.Contains("document", error.Message);
            Assert.Empty(restored.Snapshot());
            loaded.RegisterFactReader("editor", "document", Read);
            var manifest = OnboardingRegistry.LoadPack(root.FullName, restored, capabilities: loaded);
            Assert.Equal(new[] { "disk", "document" }, manifest!.FactReaders);
            Assert.Single(restored.Snapshot());
        }
        finally { root.Delete(true); }
    }
}
