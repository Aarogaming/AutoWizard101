using ProjectMaelstrom.Utilities;

namespace ProjectMaelstrom.Tests;

public sealed class W101KnowledgeProviderTests
{
    [Fact]
    public void FactsIsExactlyJobFactCatalogAll()
    {
        IGameKnowledgeProvider provider = new W101KnowledgeProvider();
        Assert.Same(JobFactCatalog.All, provider.Facts);
    }

    [Fact]
    public void FactsCanBeLookedUpThroughTheSeamTheSameWayAsDirectly()
    {
        IGameKnowledgeProvider provider = new W101KnowledgeProvider();
        var viaSeam = provider.Facts.FirstOrDefault(f => f.Id == "nativeIdle");
        var direct = JobFactCatalog.Find("nativeIdle");
        Assert.NotNull(viaSeam);
        Assert.NotNull(direct);
        Assert.Equal(direct, viaSeam);
    }
}
