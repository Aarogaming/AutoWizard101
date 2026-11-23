using ProjectMaelstrom.Utilities;

namespace ProjectMaelstrom.Tests;

public sealed class W101PatchHistoryTests : IDisposable
{
    private readonly string _root = Path.Combine(Path.GetTempPath(), "maelstrom-patch-test-" + Guid.NewGuid().ToString("N"));
    private string Install => Path.Combine(_root, "game");
    private string Data => Path.Combine(_root, "data");

    private void Put(string relative, string value)
    {
        var path = Path.Combine(Install, relative);
        Directory.CreateDirectory(Path.GetDirectoryName(path)!);
        File.WriteAllText(path, value);
    }

    [Fact]
    public void FirstScanSavesBaselineThenSeparatesChangedHashesFromArchiveMetadata()
    {
        Put("Bin/WizardGraphicalClient.exe", "first");
        Put("PatchInfo/CRC_Root.dat", "identity-a");
        Put("Data/GameData/Root.wad", "archive");
        var baseline = W101PatchHistory.Record(Install, Data);
        Assert.True(baseline.Baseline);
        Assert.Empty(baseline.Changes);
        File.SetLastWriteTimeUtc(Path.Combine(Install, "PatchInfo/CRC_Root.dat"), DateTime.UtcNow.AddDays(1));
        var unchanged = W101PatchHistory.Record(Install, Data);
        Assert.Empty(unchanged.Changes);
        Assert.Equal(baseline.SnapshotPath, unchanged.SnapshotPath);
        Put("Bin/WizardGraphicalClient.exe", "next");
        Put("Data/GameData/Root.wad", "new archive bytes");
        Put("PatchInfo/CRC_Another.dat", "new");
        File.Delete(Path.Combine(Install, "PatchInfo/CRC_Root.dat"));
        var changed = W101PatchHistory.Record(Install, Data);
        Assert.False(changed.Baseline);
        Assert.Contains(new("Bin/WizardGraphicalClient.exe", "Changed", "SHA-256"), changed.Changes);
        Assert.Contains(new("Data/GameData/Root.wad", "Changed", "File metadata"), changed.Changes);
        Assert.Contains(new("PatchInfo/CRC_Another.dat", "Added", "File presence"), changed.Changes);
        Assert.Contains(new("PatchInfo/CRC_Root.dat", "Removed", "File presence"), changed.Changes);
        Assert.Equal("next", File.ReadAllText(Path.Combine(Install, "Bin/WizardGraphicalClient.exe")));
    }

    [Fact]
    public void VideoSettingsAreAllowlistedAndChangesAreIndependentOfThePatch()
    {
        Put("Bin/WizardGraphicalClient.exe", "same");
        Put("Bin/config.xml", "<config><VideoSettings><RECORD><Resolution>1920x1080</Resolution><UISize>2</UISize><Password>ignore</Password></RECORD></VideoSettings><ServerAliases>ignore</ServerAliases></config>");
        _ = W101PatchHistory.Record(Install, Data);
        Put("Bin/config.xml", "<config><VideoSettings><RECORD><Resolution>2560x1440</Resolution><UISize>2</UISize><IsFullscreen>1</IsFullscreen><Brightness>invalid</Brightness></RECORD></VideoSettings></config>");
        var changed = W101PatchHistory.Record(Install, Data);
        Assert.True(changed.SettingsChanged);
        Assert.Empty(changed.Changes);
        Assert.Equal("2560x1440", changed.Snapshot.VideoSettings["Resolution"]);
        Assert.Equal("2", changed.Snapshot.VideoSettings["UISize"]);
        Assert.Equal("1", changed.Snapshot.VideoSettings["IsFullscreen"]);
        Assert.Equal(3, changed.Snapshot.VideoSettings.Count);
    }

    [Fact]
    public void RejectsInstalledOutputAndInvalidXmlBeforeSavingSnapshot()
    {
        Put("Bin/WizardGraphicalClient.exe", "same");
        Put("Bin/config.xml", "<!DOCTYPE config [<!ENTITY test SYSTEM 'file:///ignored'>]><config>&test;</config>");
        Assert.Throws<InvalidOperationException>(() => W101PatchHistory.Record(Install, Path.Combine(Install, "new")));
        Assert.False(Directory.Exists(Path.Combine(Install, "new")));
        Assert.Throws<System.Xml.XmlException>(() => W101PatchHistory.Record(Install, Data));
        Assert.Empty(Directory.GetFiles(Data, "*.json", SearchOption.AllDirectories));
    }

    [Fact]
    public void CancelledScanDoesNotPublishASnapshot()
    {
        Put("Bin/WizardGraphicalClient.exe", "same");
        Assert.Throws<OperationCanceledException>(() => W101PatchHistory.Record(Install, Data, new CancellationToken(true)));
        Assert.Empty(Directory.GetFiles(Data, "*.json", SearchOption.AllDirectories));
    }

    public void Dispose() { if (Directory.Exists(_root)) Directory.Delete(_root, true); }
}
