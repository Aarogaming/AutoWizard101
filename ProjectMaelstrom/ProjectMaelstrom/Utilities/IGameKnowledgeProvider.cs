namespace ProjectMaelstrom.Utilities;

/// <summary>The knowledge facet of the adapter seam (G1 in GAME-AGNOSTIC-GAP-AUDIT-01.md):
/// the trusted fact vocabulary a game adapter exposes. A provider supplies the catalog;
/// it grants neither observations nor game input, matching JobFactCatalog's own contract.</summary>
internal interface IGameKnowledgeProvider
{
    IReadOnlyList<JobFactDefinition> Facts { get; }
}
