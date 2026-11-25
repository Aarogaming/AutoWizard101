namespace ProjectMaelstrom.Utilities;

/// <summary>
/// Umbrella seam for the generic game adapter. Composes the four provider interfaces the
/// generic engine asks of a specific game, so Maelstrom defines games as adapters rather
/// than being defined by Wizard101. W101 supplies the implementations today (W101IdentityProvider,
/// W101KnowledgeProvider, the w101_ui_tree readers, DesktopInputActuator). No generic engine
/// currently consumes this seam (G10): adopt one provider pair first.
/// </summary>
internal interface IGameAdapter
{
    IGameIdentityProvider Identity { get; }
    IGameKnowledgeProvider Knowledge { get; }
    IGamePerceptionProvider Perception { get; }
    IGameActionProvider Actions { get; }
}
