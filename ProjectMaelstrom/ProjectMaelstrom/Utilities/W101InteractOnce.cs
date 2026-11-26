namespace ProjectMaelstrom.Utilities;

/// <summary>One exact prompt and one addressed X pulse through the shared input owner.</summary>
internal static class W101InteractOnce
{
    internal static bool PromptMatches(WizwalkerTarget target, string runId, W101UiTreeResult reading, string title, long now) =>
        reading.Target == target && reading.RunId == runId && reading.SchemaVersion == 1 &&
        reading.Operation == W101UiTreeOperation.Version && reading.SourceSha256 == WizwalkerOperation.SourceSha256 &&
        reading.Status == "observed" && reading.CleanupConfirmed && reading.HookRestored &&
        reading.TreeSamples >= 2 && reading.States.GetValueOrDefault("dialogue") == false &&
        reading.States.GetValueOrDefault("menu") == false &&
        string.Equals(reading.StableInteractionTitle, title, StringComparison.OrdinalIgnoreCase) &&
        W101UiTreeOperation.ValidInteractionTitle(reading, now);

    internal static bool EffectObserved(W101UiTreeResult after, string title) =>
        after.Loading == true || after.Loading == false &&
        (after.States.GetValueOrDefault("interactionPrompt") == false &&
            after.StableStates.GetValueOrDefault("interactionPrompt") == false ||
            !string.IsNullOrWhiteSpace(after.StableInteractionTitle) &&
            !string.Equals(after.StableInteractionTitle, title, StringComparison.OrdinalIgnoreCase));

    internal static PreparedDeckJob Prepare(WizwalkerSession session, WizwalkerLaunch launch, bool enabled, string title)
    {
        if (!W101QuestStep.ValidText(title, 160, optional: false))
            throw new InvalidDataException("Supply one exact visible prompt title.");
        var parent = W101IdleCycleOperation.Prepare(session, launch, enabled).Request;
        var request = parent with { Operation = "w101.interact-once", Version = "exact-prompt-x-v1", TimeoutSeconds = 105 };
        return new(request, async (context, token) =>
        {
            var target = session.Target;
            await using var scope = await W101ControlScope.CreateAsync(context, target.Window,
                GameWindows.ClientSize(target.Window), token).ConfigureAwait(false);
            var before = await W101UiTreeOperation.ReadOwnedAsync(context, target, launch, 0, token).ConfigureAwait(false);
            bool Ready() => scope.Ready() && PromptMatches(target, request.Id, before, title, DateTime.UtcNow.Ticks);
            if (!Ready()) return new(OperationState.Failed, "Exact current prompt and control readiness were not verified. No X sent.", [context.Directory]);

            var action = new ModuleAction("game.interact", "keyboard-pulse", "X", 40, "w101.interaction");
            var proposal = new ModuleDecision("sigil", "interact-once", "exact-current-prompt",
                Guid.NewGuid().ToString("N"), action.ActionId, action);
            var sent = await W101ModuleInput.DispatchAsync(proposal, context, Ready,
                (key, up) => W101ModuleInput.Send(target, key, up), FrameTimeline.TimestampMs, token, scope.Ready)
                .ConfigureAwait(false);
            var path = Path.Combine(context.Directory, "sigil-interaction.json");
            GameExperiments.WriteAtomic(path, new { expectedPrompt = title, observedPrompt = before.StableInteractionTitle, dispatch = sent });
            if (!sent.InputReleased) return new(OperationState.CleanupFailed, "X release was not confirmed.", [path]);
            if (!sent.Accepted) return new(OperationState.Failed, "X delivery was not confirmed.", [path]);
            if (token.IsCancellationRequested || !scope.Ready())
                return new(OperationState.Interrupted, "X released. Further observation halted when control readiness changed.", [path]);

            var after = await W101UiTreeOperation.ReadOwnedAsync(context, target, launch, 1, token).ConfigureAwait(false);
            var changed = EffectObserved(after, title);
            var outcome = Path.Combine(context.Directory, "sigil-after.json");
            GameExperiments.WriteAtomic(outcome, new
            {
                loading = after.Loading, promptVisible = after.States.GetValueOrDefault("interactionPrompt"),
                postPulseUiChangeObserved = changed, arrivalVerified = false
            });
            return new(changed ? OperationState.Completed : OperationState.Failed,
                changed ? "X released and a changed UI was observed. Arrival remains unverified." : "X released, but no post-pulse UI change was confirmed.",
                [path, outcome]);
        });
    }
}
