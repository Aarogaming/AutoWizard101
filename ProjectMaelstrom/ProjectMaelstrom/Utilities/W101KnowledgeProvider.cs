namespace ProjectMaelstrom.Utilities;

/// <summary>The W101 knowledge provider: exposes the existing JobFactCatalog vocabulary
/// through the game-neutral IGameKnowledgeProvider seam. Changes no behavior -- JobFactCatalog
/// stays the single source of truth; this only lets a caller ask for the catalog without
/// naming JobFactCatalog directly, the second slice of the adapter-seam gap (G1).</summary>
internal sealed class W101KnowledgeProvider : IGameKnowledgeProvider
{
    public IReadOnlyList<JobFactDefinition> Facts => JobFactCatalog.All;
}
