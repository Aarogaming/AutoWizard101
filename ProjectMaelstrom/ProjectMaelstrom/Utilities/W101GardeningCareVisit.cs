namespace ProjectMaelstrom.Utilities;

internal sealed record W101GardeningObservation(RoutineObservation Frame, string? PlantId, string? NeedId,
    bool? NeedPresent, string? SelectedSpellId = null, int? ObservedCost = null, int? Energy = null,
    bool? CooldownActive = null, bool Loading = false);

/// <summary>One configured gardening need and one possible cast in offline
/// replay. The caller supplies named observations and a simulated receipt.</summary>
internal sealed class W101GardeningCareVisit
{
    internal const string CastAction = "wizard101.gardening.care-selected-plant";
    private readonly string _plantId, _needId, _spellId;
    private readonly int _maximumCost;
    private readonly RoutineRunner _runner;

    internal W101GardeningCareVisit(RoutineBinding binding, string plantId, string needId, string spellId, int maximumCost)
    {
        OperationModules.CheckId(plantId);
        OperationModules.CheckId(needId);
        OperationModules.CheckId(spellId);
        if (maximumCost <= 0) throw new ArgumentOutOfRangeException(nameof(maximumCost));
        _plantId = plantId;
        _needId = needId;
        _spellId = spellId;
        _maximumCost = maximumCost;
        var graph = new RoutineGraph(1, "w101-gardening-care", "wizard101", "need", 30000, 1, ["Loading"],
        [
            new("need", [new("cast-one", "CareReady", CastAction, ["NeedCleared"], "done", 12000,
                RequiresControl: true, RequiresOutcomeBinding: true)]),
            new("done", [], "NeedCleared")
        ]);
        _runner = new(graph, binding, new HashSet<string>(StringComparer.Ordinal) { CastAction });
    }

    internal RoutineDecision Observe(W101GardeningObservation observation)
    {
        var sameNeed = observation.PlantId == _plantId && observation.NeedId == _needId;
        var affordable = observation.ObservedCost is > 0 && observation.ObservedCost <= _maximumCost &&
            observation.Energy >= observation.ObservedCost;
        var ready = sameNeed && observation.NeedPresent == true && observation.SelectedSpellId == _spellId &&
            observation.CooldownActive == false && affordable;
        var scene = observation.Loading ? "Loading" : !sameNeed ? "Unknown" :
            observation.NeedPresent == false ? "NeedCleared" : ready ? "CareReady" : "CareUnavailable";
        return _runner.Observe(observation.Frame with { Scene = scene });
    }

    internal void RecordReceipt(RoutineReceipt receipt) => _runner.RecordReceipt(receipt);
}
