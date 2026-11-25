namespace ProjectMaelstrom.Utilities;

/// <summary>
/// Concrete IGameAdapter for the registered W101 build: composes the four provider
/// interfaces (Identity / Knowledge / Perception / Actions). The adoption point for the
/// generic engine: a game adapter = these four seams on one identity-resolved target.
/// </summary>
internal sealed class W101Adapter : IGameAdapter
{
    private readonly string _workspace;
    private readonly string _dataRoot;
    private readonly DesktopInputActuator _actuator = DesktopInputActuator.CreateSimulation(out var _simEvents);
    private readonly Lazy<W101PerceptionProvider> _perception;
    private readonly Lazy<W101ActionProvider> _actions;
    private volatile GameTargetIdentity? _target;

    internal W101Adapter(string workspace, string dataRoot)
    {
        _workspace = workspace;
        _dataRoot = dataRoot;
        _actuator = new Lazy<DesktopInputActuator>(DesktopInputActuator.CreateSimulation);
        Identity = new W101IdentityProvider();
        Knowledge = new W101KnowledgeProvider();
        _perception = new Lazy<W101PerceptionProvider>(
            () => new W101PerceptionProvider(RequireTarget(), _workspace, _dataRoot));
        _actions = new Lazy<W101ActionProvider>(
            () => new W101ActionProvider(RequireTarget(), _actuator));
    }

    public IGameIdentityProvider Identity { get; }
    public IGameKnowledgeProvider Knowledge { get; }
    public IGamePerceptionProvider Perception => _perception.Value;
    public IGameActionProvider Actions => _actions.Value;

    /// <summary>Resolve and pin the adapter's target; called by the host (scheduler entry).</summary>
    internal GameTargetIdentity Attach(GameWindow window)
    {
        var identity = Identity.Resolve(window);
        _target = identity;
        return identity;
    }

    private GameTargetIdentity RequireTarget()
    {
        var identity = _target ?? throw new InvalidOperationException(
            "The W101 adapter has no attached target; call Attach(window) first.");
        return identity;
    }
}
