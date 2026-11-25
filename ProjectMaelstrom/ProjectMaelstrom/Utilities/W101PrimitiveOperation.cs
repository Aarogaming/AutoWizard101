namespace ProjectMaelstrom.Utilities;

/// <summary>Runs one catalog primitive through the shared input owner: an owned UI reading, the primitive's
/// required states, one addressed 40 ms key pulse, a fresh reading, and the primitive's expected change.
/// The catalog selects data only; ownership, countdown, takeover, release and observation are this trusted code.</summary>
internal static class W101PrimitiveOperation
{
    internal const string Id = "w101.primitive";
    internal const string Version = "w101-primitive-v1";

    internal static ModuleAction ToAction(W101Primitive primitive) =>
        new(primitive.Id, "keyboard-pulse", primitive.Key, 40, "w101.primitive." + primitive.Id);

    /// <summary>The only shape <see cref="W101ModuleInput"/> admits for this operation.</summary>
    internal static bool IsCatalogAction(ModuleAction action) =>
        action.Kind == "keyboard-pulse" && action.DurationMs == 40 && action.Key is not null &&
        W101PrimitiveCatalog.Keys.Contains(action.Key) && action.ControlId == "w101.primitive." + action.ActionId;

    internal static Dictionary<string, bool?> StateOf(W101UiTreeResult reading)
    {
        var states = new Dictionary<string, bool?>(StringComparer.Ordinal);
        foreach (var name in W101PrimitiveCatalog.States)
            states[name] = name == "loading" ? reading.Loading
                : reading.StableStates.GetValueOrDefault(name) ?? reading.States.GetValueOrDefault(name);
        return states;
    }

    internal static bool RequirementsMet(W101Primitive primitive, IReadOnlyDictionary<string, bool?> before) =>
        primitive.Requires.All(pair => before.GetValueOrDefault(pair.Key) == pair.Value);

    internal static bool EffectObserved(W101Primitive primitive, IReadOnlyDictionary<string, bool?> before,
        IReadOnlyDictionary<string, bool?> after) =>
        primitive.ExpectChanged.Any(name => after.GetValueOrDefault(name) is { } value && value != before.GetValueOrDefault(name));

    internal static bool ReadingUsable(WizwalkerTarget target, string runId, W101UiTreeResult reading) =>
        reading.Target == target && reading.RunId == runId && reading.SchemaVersion == 1 &&
        reading.Operation == W101UiTreeOperation.Version && reading.SourceSha256 == WizwalkerOperation.SourceSha256 &&
        reading.Status == "observed" && reading.CleanupConfirmed && reading.HookRestored && reading.TreeSamples >= 2;

    internal static PreparedDeckJob Prepare(WizwalkerSession session, WizwalkerLaunch launch, bool enabled, W101Primitive primitive)
    {
        var parent = W101IdleCycleOperation.Prepare(session, launch, enabled).Request;
        var request = parent with { Operation = Id, Version = Version, TimeoutSeconds = 105 };
        var action = ToAction(primitive);
        return new(request, async (context, token) =>
        {
            var target = session.Target;
            await using var scope = await W101ControlScope.CreateAsync(context, target.Window,
                GameWindows.ClientSize(target.Window), token).ConfigureAwait(false);
            var before = await W101UiTreeOperation.ReadOwnedAsync(context, target, launch, 0, token).ConfigureAwait(false);
            var beforeStates = StateOf(before);
            bool Ready() => scope.Ready() && ReadingUsable(target, request.Id, before) && RequirementsMet(primitive, beforeStates);
            var precondition = Path.Combine(context.Directory, "primitive-before.json");
            GameExperiments.WriteAtomic(precondition, new { primitive = primitive.Id, primitive.Key, requires = primitive.Requires, observed = beforeStates });
            if (!Ready())
                return new(OperationState.Failed, $"Required states for {primitive.Id} or control readiness were not verified. Nothing sent.", [precondition]);

            var proposal = new ModuleDecision("primitive", primitive.Id, "catalog-primitive", Guid.NewGuid().ToString("N"), action.ActionId, action);
            var sent = await W101ModuleInput.DispatchAsync(proposal, context, Ready,
                (key, up) => W101ModuleInput.Send(target, key, up), FrameTimeline.TimestampMs, token, scope.Ready).ConfigureAwait(false);
            var dispatch = Path.Combine(context.Directory, "primitive-dispatch.json");
            GameExperiments.WriteAtomic(dispatch, new { primitive = primitive.Id, primitive.Key, dispatch = sent });
            if (!sent.InputReleased) return new(OperationState.CleanupFailed, $"{primitive.Key} release was not confirmed.", [precondition, dispatch]);
            if (!sent.Accepted) return new(OperationState.Failed, $"{primitive.Key} delivery was not confirmed.", [precondition, dispatch]);
            if (token.IsCancellationRequested || !scope.Ready())
                return new(OperationState.Interrupted, $"{primitive.Key} released. Observation halted when control readiness changed.", [precondition, dispatch]);

            var after = await W101UiTreeOperation.ReadOwnedAsync(context, target, launch, 1, token).ConfigureAwait(false);
            var afterStates = StateOf(after);
            var usable = ReadingUsable(target, request.Id, after);
            var changed = usable && EffectObserved(primitive, beforeStates, afterStates);
            var outcome = Path.Combine(context.Directory, "primitive-after.json");
            GameExperiments.WriteAtomic(outcome, new { primitive = primitive.Id, expectChanged = primitive.ExpectChanged, before = beforeStates, after = afterStates, readingUsable = usable, effectObserved = changed });
            return new(changed ? OperationState.Completed : OperationState.Failed,
                changed ? $"{primitive.Key} released and an expected state change was observed." : $"{primitive.Key} released, but no expected state change was confirmed.",
                [precondition, dispatch, outcome]);
        });
    }
}
