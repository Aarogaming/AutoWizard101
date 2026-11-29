using System.Text.Json;

namespace ProjectMaelstrom.Utilities;

/// <summary>Advisory-only consumer of an owned UI-tree receipt. Has no actuator or deck dispatcher.</summary>
internal static class W101AdvisoryWatch
{
    internal static async Task<object> ReviewAsync(WizwalkerTarget target, W101UiTreeResult reading, string directory, CancellationToken token)
    {
        var now = DateTime.UtcNow.Ticks;
        const string source = "reviewed-w101-ui-tree";
        object State(string state) => new { state, source, reading.StatesObservedUtcTicks };
        if (!JobDeckHost.ObservationReady(target, reading, now)) return State("waiting-for-fresh-live-observation");
        if (reading.CombatContext is not { PlanningVisible: true, HandVisible: true } hand)
            return State("waiting-for-planning-hand");
        if (!W101UiTreeOperation.ValidCombatContext(reading, true, now) ||
            hand.DuelCandidates is not { Status: "matched", Phase: "planning", DuelId: { Length: > 0 } duel, Round: > 0 } turn ||
            hand.FieldCandidates is not { Cards.Length: > 0 } fields)
            return State("waiting-for-duel-and-card-evidence");
        var subject = W101WizardFacts.AddObserved(new(), reading, now);
        var selves = fields.Participants.Where(p => p.IsPlayer &&
            W101WizardBuildEvidence.MatchesCombatOwner(subject?.VerifiedCharacterId, p.OwnerId) &&
            turn.ParticipantOwnerIds.Contains(p.OwnerId)).ToArray();
        if (selves is not [var self]) return State("waiting-for-wizard-identity");
        var path = Path.Combine(directory, "coach-input.json");
        GameExperiments.WriteAtomic(path, new { reading.Target, ObservedUtcTicks = reading.StatesObservedUtcTicks,
            reading.CleanupConfirmed, CombatContext = hand, source });
        var forecast = await W101BattlePrediction.ReadAsync(W101CombatLogReplay.LocalReviewer, path, token);
        var play = forecast is JsonElement report ? W101CombatPrediction.DecodeObservedPlay(report, self.OwnerId, duel,
            turn.Round, reading.StatesObservedUtcTicks) : null;
        var card = play is { } suggestion ? fields.Cards.FirstOrDefault(c => c.SpellId == suggestion.Instance &&
            c.CastableCandidate && !c.GrayedCandidate && hand.Controls.Any(k => k.Index == c.ControlIndex && k.Visible == true && k.Enabled == true)) : null;
        var result = new { state = card == null ? "advice-withheld" : "observed-hand-advice", source, reading.StatesObservedUtcTicks,
            duel, turn.Round, wizard = self.OwnerId, spell = card?.TemplateName, instance = card?.SpellId,
            target = card == null ? null : play?.Target, dispatch = false };
        GameExperiments.WriteAtomic(Path.Combine(directory, "coach-report.json"), result);
        return result;
    }
}
