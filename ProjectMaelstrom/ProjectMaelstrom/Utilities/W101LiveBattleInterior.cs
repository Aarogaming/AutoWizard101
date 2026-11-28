using System.Text.Json;

namespace ProjectMaelstrom.Utilities;

/// <summary>Approach the visible combat ring from the verified interior arrival.
/// Each short pulse is followed by a combined pose and combat observation.</summary>
internal static class W101LiveBattleInterior
{
    internal const string Zone = "Khrysalis/Interiors/KR_Z00_TwoFaced";
    private const double LastProbeY = 2790;

    internal static async Task<(OperationOutcome Outcome, W101BattleRescue.Encounter? Duel)> ApproachAsync(
        OperationContext owner, WizwalkerTarget target, WizwalkerLaunch launch, W101ControlScope scope,
        W101DungeonEntryCard card, string expectedOwner, CancellationToken token)
    {
        var directory = Directory.CreateDirectory(Path.Combine(owner.Directory, "interior-approach")).FullName;
        var report = Path.Combine(directory, "approach.json");
        var movements = new List<object>();
        string? wizard = null;
        W101UiTreeResult? landing = null;
        W101BattleRescue.Encounter? duel = null;
        int resumes = 0;
        W101PosePoint? previous = null;
        bool observeOnly = false;
        using var fallbackBudget = owner.FocusBudget is null ? new OperationFocusBudget() : null;
        using var deadline = (owner.FocusBudget ?? fallbackBudget!).CreateDeadline(TimeSpan.FromSeconds(150), token);
        var bounded = deadline.Token;
        bool Ready() => !bounded.IsCancellationRequested && scope.Ready() && owner.Input is { CanDispatch: true } &&
            ReferenceEquals(owner.Input, GameInputLease.Current) && target.IsCurrent();
        (OperationOutcome, W101BattleRescue.Encounter?) Result(OperationState state, string reason)
        {
            if (owner.Input?.RecoveryRequired == true) state = OperationState.CleanupFailed;
            GameExperiments.WriteAtomic(report, new { state, reason, zone = card.Interior, verifiedWizard = wizard is not null, duel, movements });
            return (new(state, reason, [report]), state == OperationState.Completed ? duel : null);
        }

        try
        {
            for (int index = 0; index < 32; index++)
            {
                bounded.ThrowIfCancellationRequested();
                if (!Ready() && !await scope.ResumeWithCountdownAsync(Path.Combine(directory, $"resume-{++resumes:D2}"), bounded)
                    .ConfigureAwait(false)) return Result(OperationState.Interrupted, "interior-approach-ownership-changed");
                var child = owner with { Directory = directory };
                W101UiTreeResult read;
                try
                {
                    read = await W101UiTreeOperation.ReadOwnedAsync(child, target, launch, index, bounded,
                        includePoseContext: true, includeCombatContext: true).ConfigureAwait(false);
                }
                catch (W101UiObservationUnavailableException)
                {
                    landing = null;
                    await Task.Delay(250, bounded).ConfigureAwait(false);
                    continue;
                }
                if (read.Target != target || !read.CleanupConfirmed || !read.HookRestored || read.Loading != false)
                {
                    landing = null;
                    previous = null;
                    continue;
                }
                long now = DateTime.UtcNow.Ticks;
                if (read.PoseCandidate is { } observed)
                {
                    landing = null;
                    if (W101UiTreeOperation.ValidPose(observed, true, now) &&
                        CharacterInZone(observed, card.Interior) is { } identity)
                    {
                        if (wizard is not null && wizard != identity)
                            return Result(OperationState.Interrupted, "interior-approach-wizard-changed");
                        wizard = identity;
                        landing = read;
                    }
                }
                duel = card.MatchDuel(target, expectedOwner, read, landing, now);
                if (duel is not null) return Result(OperationState.Completed, "interior-owned-duel-verified");
                if (read.CombatContext is { } combat && (combat.PlanningVisible == true || combat.HandVisible == true ||
                    combat.DuelCandidates is { Status: "matched" } || combat.DuelContinuityCandidate is not null ||
                    combat.Controls.Any(control => control is { Kind: "combatant-container", Visible: true })))
                    continue;

                if (read.PoseCandidate is not { Position: { } pose, YawRadians: { } yaw } position ||
                    landing is null) continue;
                if (previous is { } before && (pose.Y <= before.Y + 2 || pose.Y - before.Y > 240 || Math.Abs(pose.X - before.X) > 45))
                    observeOnly = true;
                previous = null;
                if (observeOnly || pose.Y >= LastProbeY)
                    continue;
                var duration = ForwardMilliseconds(pose, yaw);
                if (duration == 0) return Result(OperationState.Unknown, "interior-lane-or-heading-unverified");

                bool Fresh() => Ready() && read.CombatContext is { PlanningVisible: false, HandVisible: false,
                        Controls.Length: 0, DuelCandidates: null, DuelContinuityCandidate: null } &&
                    read.States.GetValueOrDefault("dialogue") == false && read.StableStates.GetValueOrDefault("dialogue") == false &&
                    read.States.GetValueOrDefault("menu") == false && read.StableStates.GetValueOrDefault("menu") == false &&
                    DateTime.UtcNow.Ticks - read.StatesObservedUtcTicks is >= 0 and <= TimeSpan.TicksPerSecond * 2 &&
                    W101UiTreeOperation.ValidPose(position, true, DateTime.UtcNow.Ticks);
                if (!Fresh()) continue;
                var action = new ModuleAction("game.move-forward", "keyboard-pulse", "W", duration, "w101.navigation");
                var proposal = new ModuleDecision(W101LiveBattleVisit.Id, "interior-approach", "current-open-corridor",
                    Guid.NewGuid().ToString("N"), action.ActionId, action);
                var receipt = await W101NavigationInput.DispatchAsync(proposal, child, owner.Request.Target, Fresh,
                    (key, up) => W101NavigationInput.Send(target, key, up), FrameTimeline.TimestampMs, bounded, Ready).ConfigureAwait(false);
                movements.Add(new { pose, yaw, duration, receipt });
                if (!receipt.InputReleased) return Result(OperationState.CleanupFailed, "interior-approach-release-unconfirmed");
                if (!receipt.Accepted) return Result(OperationState.Unknown, "interior-approach-dispatch-unconfirmed");
                previous = pose;
            }
        }
        catch (OperationCanceledException) when (!token.IsCancellationRequested)
        { return Result(wizard is null ? OperationState.Failed : OperationState.Unknown, "interior-approach-observation-budget"); }
        return Result(wizard is null ? OperationState.Failed : OperationState.Unknown,
            wizard is null ? "named-interior-landing-unverified" : "interior-approach-watching-for-combat");
    }

    internal static int ForwardMilliseconds(W101PosePoint pose, double yaw)
    {
        if (!double.IsFinite(yaw) || !double.IsFinite(pose.X) || !double.IsFinite(pose.Y) || !double.IsFinite(pose.Z) ||
            pose.X is < -55 or > 75 || pose.Z is < -10 or > 10 || pose.Y is < 480 or >= LastProbeY ||
            Math.Abs(HeadingFeedback.Wrap(yaw - Math.PI)) > .055) return 0;
        return (int)Math.Clamp(Math.Floor((LastProbeY - pose.Y) / 1.15), 12, 220);
    }

    internal static string? CharacterInZone(W101PoseCandidate pose, string exactZone)
    {
        if (pose.ZoneCandidate is not { ValueKind: JsonValueKind.Object } zone ||
            !zone.TryGetProperty("zoneName", out var name) || name.ValueKind != JsonValueKind.String || name.GetString() != exactZone ||
            !zone.TryGetProperty("ownerBinding", out var binding) || binding.ValueKind != JsonValueKind.String ||
            binding.GetString() != "registry-owner-endpoints-matched" ||
            !zone.TryGetProperty("wizardOwnership", out var wizard) || wizard.ValueKind != JsonValueKind.Object ||
            !wizard.TryGetProperty("ownerMatched", out var matched) || matched.ValueKind != JsonValueKind.True ||
            !wizard.TryGetProperty("characterKey", out var identity) || identity.ValueKind != JsonValueKind.String)
            return null;
        var key = identity.GetString();
        return key is { Length: 64 } && key.All(Uri.IsHexDigit) ? key : null;
    }
}
