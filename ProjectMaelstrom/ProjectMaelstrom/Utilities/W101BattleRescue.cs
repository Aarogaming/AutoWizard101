using System.Text.Json;

namespace ProjectMaelstrom.Utilities;

/// <summary>Opt-in Battle card for handing an encounter already in progress to the existing turn runner.</summary>
internal static class W101BattleRescue
{
    internal sealed record Encounter(string Duel, string Wizard)
    {
        internal bool Contains(W101CombatSnapshot read) =>
            read.EncounterId == Duel && (read.PlayerSubjectId == Wizard ||
                read.PlayerSubjectId is null && read.Phase is W101CombatPhase.Resolving or W101CombatPhase.Submitted);
    }

    internal static bool Selected(JobCardSpec card) => card.Settings?.GetValueOrDefault("planMode") == "rescue";

    internal static Encounter? Bind(WizwalkerTarget target, W101UiTreeResult? reading, long now)
    {
        if (reading is null || !JobDeckHost.ObservationReady(target, reading, now) ||
            !W101UiTreeOperation.ValidCombatContext(reading, true, now) || reading.CombatContext is not { } context)
            return null;
        var subject = W101WizardFacts.AddObserved(new Dictionary<string, JsonElement>(), reading, now);
        return Match(context, subject?.VerifiedCharacterId);
    }

    internal static Encounter? Match(W101CombatUiContext context, string? characterKey)
    {
        var continuity = context.DuelContinuityCandidate;
        var duel = context.DuelCandidates ?? continuity?.Duel;
        if (duel is not { Status: "matched", DuelId: { Length: > 0 } id,
            Phase: "pre-planning" or "planning" or "pre-execution" or "execution" or "resolution" } ||
            duel.ParticipantOwnerIds is not { Length: > 0 and <= 8 } owners ||
            owners.Distinct(StringComparer.Ordinal).Count() != owners.Length)
            return null;
        var matches = owners.Where(owner => W101WizardBuildEvidence.MatchesCombatOwner(characterKey, owner)).ToArray();
        if (matches is not [var wizard]) return null;
        if (context.DuelCandidates is null)
            return continuity?.WizardOwnerId == wizard ? new(id, wizard) : null;
        return OwnsSoloHand(context, wizard) ? new(id, wizard) : null;
    }

    internal static bool OwnsSoloHand(W101CombatUiContext context, string wizard) =>
        context.DuelCandidates?.ParticipantOwnerIds is { Length: > 0 and <= 8 } owners &&
        context.FieldCandidates?.Participants is { Length: > 0 } members && members.Length == owners.Length &&
        owners.Distinct(StringComparer.Ordinal).Count() == owners.Length &&
        owners.ToHashSet(StringComparer.Ordinal).SetEquals(members.Select(member => member.OwnerId)) &&
        members.Where(member => member.IsPlayer).ToArray() is [{ HealthHidden: false, Health: > 0 } self] &&
        self.OwnerId == wizard && members.All(member => member.OwnerId == wizard || member.TeamId != self.TeamId);

    // A checked card belongs to the current player selection. Observing it can delay acquisition;
    // it cannot authorize a target click. A hover or clock reading alone carries no such evidence.
    internal static W101CombatPhase? PendingPhase(W101CombatUiContext context, Encounter rescue, long stamp)
    {
        var duel = context.DuelCandidates ?? context.DuelContinuityCandidate?.Duel;
        if (duel is not { Status: "matched" } || duel.DuelId != rescue.Duel ||
            !duel.ParticipantOwnerIds.Contains(rescue.Wizard, StringComparer.Ordinal) ||
            !W101CombatRuntime.ValidCandidates(context) || !W101CombatRuntime.ValidDuelContinuity(context, stamp) ||
            context.DuelContinuityCandidate is { } anchor && anchor.WizardOwnerId != rescue.Wizard)
            return null;
        if (duel.Phase is "pre-execution" or "execution" or "resolution") return W101CombatPhase.Resolving;
        return duel.Phase == "planning" && context is { HandVisible: true, PlanningVisible: true, FieldCandidates: { } fields } &&
            fields.Cards.Any(card => card.CheckedCandidate == true) ? W101CombatPhase.Targeting : null;
    }

    internal static PreparedDeckJob Prepare(JobCardSpec card, WizwalkerSession session, WizwalkerLaunch launch,
        Encounter encounter, Func<string?> readKnowledge)
    {
        // Use the observer's own dependency pins and the same scheduler lease throughout the handoff.
        var admission = W101UiTreeOperation.PrepareObservation(session, launch, true, 3, includeCombatContext: true);
        var pins = new Dictionary<string, string>(admission.Pins, StringComparer.OrdinalIgnoreCase);
        var reviewer = File.Exists(W101CombatLogReplay.LocalReviewer) ? W101CombatLogReplay.LocalReviewer : null;
        if (reviewer is not null) pins[reviewer] = GameExperiments.Digest(reviewer);
        var settings = card.Settings ?? throw new InvalidDataException("Rescue card settings are missing.");
        var turns = int.Parse(settings.GetValueOrDefault("maxTurns", "6"), System.Globalization.CultureInfo.InvariantCulture);
        var seconds = int.Parse(settings.GetValueOrDefault("timeoutSeconds", "180"), System.Globalization.CultureInfo.InvariantCulture);
        var request = OperationRequestSnapshot.Freeze(admission with { Operation = "w101.battle-rescue", Version = "1",
            TimeoutSeconds = seconds + 10, WritesGame = true, PersistentFocusWait = true, Pins = pins });
        return new(request, async (owner, token) =>
        {
            var target = session.Target;
            var size = GameWindows.ClientSize(target.Window);
            await using var scope = await W101ControlScope.CreateAsync(owner, target.Window, size, token, resumable: true).ConfigureAwait(false);
            var geometry = $"{size.Width}x{size.Height}.client";
            var reader = new W101LiveBattleReading(target, launch, encounter.Wizard, geometry, size, scope.Ready, reviewer,
                new W101LiveCombatOptions(CombatKnowledgePackJson: readKnowledge(), UseDefaultW101Pack: false), rescue: encounter);
            var input = W101CombatInput.ForForegroundVisit(target, geometry, size, scope.Tag, FrameTimeline.TimestampMs);
            int resumes = 0;
            var runtime = CreateRuntime(reader, input, scope, token => scope.ResumeWithCountdownAsync(
                Path.Combine(owner.Directory, $"battle-resume-{++resumes:D2}"), token), allowEncounterRecovery: false);
            var battle = W101CombatBattleOperation.Prepare(target, true, runtime,
                new(MaximumTurns: turns, TimeoutSeconds: seconds, TurnLimits: new(TimeoutSeconds: Math.Min(90, seconds),
                    MaximumAgeMilliseconds: 2000)), pins, encounter.Contains);
            GameExperiments.WriteAtomic(Path.Combine(owner.Directory, "rescue-binding.json"),
                new { encounter.Duel, encounter.Wizard, initialRoundRequired = false });
            return await battle.Execute(owner, token).ConfigureAwait(false);
        });
    }

    internal static W101CombatTurnRuntime CreateRuntime(W101LiveBattleReading reader, W101CombatInput input,
        W101ControlScope scope, Func<CancellationToken, Task<bool>> resume, bool allowEncounterRecovery)
    {
        async Task<RoutineReceipt> Dispatch(W101CombatDispatch action, OperationContext owner, Func<bool> ready, CancellationToken token)
        {
            var receipt = await input.DispatchAsync(action, owner, ready, token).ConfigureAwait(false);
            reader.RecordDispatch(action, receipt);
            return receipt;
        }
        return new(candidate => candidate.IsCurrent(), () => 0, (_, _) => scope.Ready(),
            reader.ReadAsync, reader.PlanAsync, Dispatch, FrameTimeline.TimestampMs, () => DateTime.UtcNow.Ticks, Task.Delay,
            resume,
            allowEncounterRecovery ? read => reader.NeedsFlee(read) || reader.DiscardCandidate(read) is not null : null);
    }
}
