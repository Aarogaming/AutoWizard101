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
    private readonly DesktopInputActuator _actuator;
    private volatile GameTargetIdentity? _target;
    private readonly Lazy<W101PerceptionProvider> _perception;
    private readonly Lazy<W101ActionProvider> _actions;

    internal W101Adapter(string workspace, string dataRoot)
    {
        _workspace = workspace;
        _dataRoot = dataRoot;
        _actuator = DesktopInputActuator.CreateSimulation(out var _simEvents);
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

    /// <summary>The attached target identity, or null before Attach (G4 facade over the identity service).</summary>
    internal GameTargetIdentity? Target => _target;

    /// <summary>Fail-closed freshness re-check of the attached target via the identity service;
    /// false when unattached or stale. Hosts re-verify this before resume/dispatch.</summary>
    internal bool IsTargetCurrent => _target is { } target && Identity.IsCurrent(target);

    internal sealed record QuestTravelFrame(
        double TimeMs,
        string Wizard,
        string Area,
        string? Prompt,
        string Journal,
        bool DialogueOpen = false);

    internal sealed record QuestTravelReplayResult(
        JobCardSpec Card,
        bool Arrived,
        bool Complete);

    /// <summary>
    /// Offline replay helper for verb-specific quest travel completion (<c>Go To</c> vs. <c>Talk To</c>)
    /// using the shared <see cref="W101TravelCard"/> card definition without attaching a live target.
    /// </summary>
    internal QuestTravelReplayResult ReplayQuestTravel(
        string objective,
        string wizard,
        string? successorObjective,
        IReadOnlyList<QuestTravelFrame> frames)
    {
        ArgumentException.ThrowIfNullOrWhiteSpace(objective);
        ArgumentException.ThrowIfNullOrWhiteSpace(wizard);
        ArgumentNullException.ThrowIfNull(frames);

        bool isTalk = objective.StartsWith("Talk To ", StringComparison.OrdinalIgnoreCase);
        bool isGo = objective.StartsWith("Go To ", StringComparison.OrdinalIgnoreCase);
        string body = isTalk ? objective[8..] : isGo ? objective[6..] : objective;
        int inIdx = body.LastIndexOf(" in ", StringComparison.OrdinalIgnoreCase);
        string targetName = (inIdx > 0 ? body[..inIdx] : body).Trim();
        string destination = (inIdx > 0 ? body[(inIdx + 4)..] : "Wizard City").Trim();

        var card = new JobCardSpec(
            Id: "quest-travel-replay",
            RoutineId: W101TravelCard.Id,
            Title: objective,
            Settings: new Dictionary<string, string>(StringComparer.Ordinal)
            {
                ["destination"] = destination,
                ["travelMode"] = "walk",
                ["returnHome"] = "false",
            });

        bool arrived = false;
        bool dialogueSeen = false;
        bool complete = false;
        string normalizedTarget = W101TravelCard.Normalize(targetName);

        foreach (var frame in frames)
        {
            if (!string.Equals(frame.Wizard, wizard, StringComparison.Ordinal))
                continue;

            if (!arrived && !string.IsNullOrWhiteSpace(frame.Prompt) &&
                string.Equals(W101TravelCard.Normalize(frame.Prompt), normalizedTarget, StringComparison.Ordinal))
            {
                arrived = true;
                if (isGo)
                {
                    complete = true;
                    break;
                }
            }

            if (isTalk && arrived)
            {
                if (frame.DialogueOpen)
                {
                    dialogueSeen = true;
                }
                else if (dialogueSeen &&
                    !string.IsNullOrWhiteSpace(successorObjective) &&
                    string.Equals(frame.Journal, successorObjective, StringComparison.Ordinal))
                {
                    complete = true;
                    break;
                }
            }
        }

        return new QuestTravelReplayResult(card, arrived, complete);
    }

    private GameTargetIdentity RequireTarget()
    {
        var identity = _target ?? throw new InvalidOperationException(
            "The W101 adapter has no attached target; call Attach(window) first.");
        return identity;
    }
}
