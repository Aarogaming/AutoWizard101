using System.Text.Json;
using ProjectMaelstrom.Data;

namespace ProjectMaelstrom.Utilities;

internal sealed record W101PotionsObservation(W101PotionSnapshot Flask, W101ResourcePair Health,
    W101ResourcePair Mana, long StatesObservedUtcTicks);

/// <summary>Checks the outcome of one released potion click against the owned resource reader.</summary>
internal static class W101PotionsEvidence
{
    internal const string ActionId = "game.click-potion-flask";
    internal const string ObservationFact = "potions.recovery_observation";
    private const string ResourceSource = "qualified-resource-reader";
    private const long MaximumAgeTicks = 2 * TimeSpan.TicksPerSecond;
    // The HUD exposes charge as a binary32 value with a capacity of at most 100.
    private const double ChargeTolerance = .00001;

    internal static W101PotionsObservation? ReadObservation(W101UiTreeResult reading, WizwalkerTarget target,
        string visitId, long nowUtcTicks)
    {
        if (string.IsNullOrWhiteSpace(visitId) || reading.RunId != visitId || reading.TreeSamples is < 2 or > 120 ||
            !Recent(reading.StatesObservedUtcTicks, reading.ObservedUtcTicks) || reading.ObservedUtcTicks > nowUtcTicks ||
            W101ConjurationRefill.ReadSnapshot(reading, target, nowUtcTicks) is not { } flask ||
            reading.Resources?.Values is not { } resources || !resources.TryGetValue("health", out var health) ||
            !resources.TryGetValue("mana", out var mana)) return null;

        var observation = new W101PotionsObservation(flask with { VisitId = visitId }, health, mana, reading.StatesObservedUtcTicks);
        return Valid(observation, nowUtcTicks) ? observation : null;
    }

    internal static bool Verify(W101PotionsObservation? before, W101PotionsObservation? after,
        RoutineDecision proposal, RoutineReceipt receipt, long dispatchStartedUtcTicks, long releasedUtcTicks, long nowUtcTicks)
    {
        if (before is null || after is null || proposal.ActionId != ActionId || string.IsNullOrWhiteSpace(proposal.ProposalId) ||
            proposal.Completed || proposal.Stopped || receipt.ProposalId != proposal.ProposalId || receipt.ActionId != ActionId ||
            !receipt.Accepted || !receipt.InputReleased || !double.IsFinite(receipt.TimeMs) || receipt.TimeMs < 0)
            return false;

        return Recovered(before, after, dispatchStartedUtcTicks, releasedUtcTicks, nowUtcTicks) &&
            before.Flask.VisitId == after.Flask.VisitId;
    }

    /// <summary>Read the qualified UI sample belonging to this client and wizard from the current data-service epoch.</summary>
    internal static W101PotionsObservation? ReadBorrow(DataBorrow borrow, WizwalkerTarget target, long now)
    {
        if (!W101ProgressionConductorOperation.FreshTargetFacts(borrow, W101QuestStep.TargetBinding(target), 0, now) ||
            borrow.InCombat || borrow.ContextDomain?.DialogueOpen == true ||
            borrow.LatestFacts is not { Source: W101FactsMapper.UiProducer, WizardSubject.VerifiedCharacterId: { } id } facts ||
            !facts.Values.TryGetValue("dialogue", out var dialogue) || dialogue.ValueKind != JsonValueKind.False ||
            !facts.Values.TryGetValue("menu", out var menu) || menu.ValueKind != JsonValueKind.False ||
            !facts.Values.TryGetValue(ObservationFact, out var value) || value.ValueKind != JsonValueKind.Object)
            return null;
        try
        {
            var read = value.Deserialize<W101PotionsObservation>();
            return read is not null && Valid(read, now) && read.Flask.Target == target &&
                read.StatesObservedUtcTicks == facts.ObservedUtc.Ticks && read.Flask.WizardId == id ? read : null;
        }
        catch (JsonException) { return null; }
    }

    // Independently acquired UI reads can have distinct run IDs within one scheduler step.
    internal static bool Recovered(W101PotionsObservation before, W101PotionsObservation after,
        long dispatchStartedUtcTicks, long releasedUtcTicks, long nowUtcTicks) =>
            releasedUtcTicks >= dispatchStartedUtcTicks && releasedUtcTicks <= nowUtcTicks &&
            Valid(before, dispatchStartedUtcTicks) && Valid(after, nowUtcTicks) &&
            after.StatesObservedUtcTicks > releasedUtcTicks && before.Flask.Target == after.Flask.Target &&
            StringComparer.OrdinalIgnoreCase.Equals(before.Flask.WizardId, after.Flask.WizardId) && before.Flask.Capacity == after.Flask.Capacity &&
            before.Flask.Usable == after.Flask.Usable + 1 && Math.Abs(before.Flask.Charge - after.Flask.Charge - 1) <= ChargeTolerance &&
            before.Health.Current > 0 && (before.Health.Current < before.Health.Maximum || before.Mana.Current < before.Mana.Maximum) &&
            before.Health.Maximum == after.Health.Maximum && before.Mana.Maximum == after.Mana.Maximum &&
            after.Health.Current == after.Health.Maximum && after.Mana.Current == after.Mana.Maximum;

    private static bool Valid(W101PotionsObservation observation, long nowUtcTicks) =>
        Recent(observation.StatesObservedUtcTicks, nowUtcTicks) &&
        observation.Flask is { Exact: true, Source: ResourceSource, Capacity: >= 1 and <= 100 } flask &&
        flask.Target is { Handle: > 0, ProcessId: > 0, StartedUtcTicks: > 0, ProcessName: "WizardGraphicalClient" } &&
        flask.ObservedUtcTicks >= observation.StatesObservedUtcTicks && flask.ObservedUtcTicks <= nowUtcTicks &&
        !string.IsNullOrWhiteSpace(flask.VisitId) && flask.WizardId is { Length: 64 } wizard && wizard.All(Uri.IsHexDigit) &&
        double.IsFinite(flask.Charge) && flask.Charge >= 0 && flask.Charge <= flask.Capacity &&
        ValidVital(observation.Health) && ValidVital(observation.Mana);

    private static bool Recent(long observedUtcTicks, long nowUtcTicks) => observedUtcTicks > 0 &&
        nowUtcTicks <= DateTime.MaxValue.Ticks && observedUtcTicks <= nowUtcTicks && nowUtcTicks - observedUtcTicks <= MaximumAgeTicks;

    private static bool ValidVital(W101ResourcePair? pair) => pair is { Current: >= 0, Maximum: > 0 and <= 100000 } &&
        pair.Current <= pair.Maximum && pair.Current == Math.Truncate(pair.Current) && pair.Maximum == Math.Truncate(pair.Maximum);
}
