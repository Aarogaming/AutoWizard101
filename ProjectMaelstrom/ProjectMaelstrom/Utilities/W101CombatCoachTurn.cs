namespace ProjectMaelstrom.Utilities;

/// <summary>The request context comes from the trusted turn model. The result is the Rust response to that request.</summary>
internal sealed record W101CombatCoachExchange(W101CoachContext RequestContext, W101CoachResult Result);

/// <summary>Adapts combat advice to the existing turn and battle runners.
/// Client bounds and action acknowledgments still come from the trusted combat observer.</summary>
internal static class W101CombatCoachTurn
{
    internal static W101CombatTurnRuntime Connect(W101CombatTurnRuntime runtime,
        Func<W101CombatSnapshot, CancellationToken, Task<W101CombatCoachExchange?>> evaluate) =>
        runtime with
        {
            Plan = async (snapshot, token) =>
            {
                var exchange = await evaluate(snapshot, token).ConfigureAwait(false);
                token.ThrowIfCancellationRequested();
                return Resolve(snapshot, exchange, runtime.UtcTicks());
            }
        };

    internal static W101CombatTurnPlan? Resolve(W101CombatSnapshot read, W101CombatCoachExchange? exchange, long nowUtcTicks)
    {
        if (read is not { Phase: W101CombatPhase.Planning, CleanupConfirmed: true, SelectedCardSubjectId: null,
                Round: > 0, ObservedUtcTicks: > 0, Controls.Length: > 0 and <= 32 } ||
            nowUtcTicks < read.ObservedUtcTicks ||
            nowUtcTicks - read.ObservedUtcTicks > TimeSpan.FromMilliseconds(1500).Ticks ||
            !Text(read.Id) || !Text(read.EncounterId) || !Text(read.PlayerSubjectId) ||
            exchange is not { RequestContext: { } context, Result: { SchemaVersion: 1, Suggestion: { Target: { } target } suggestion } } ||
            context != suggestion.Context || context.SnapshotId != read.Id || context.EncounterId != read.EncounterId ||
            context.Round != read.Round || context.ObservedMs < 0 || !Text(context.WizardId) ||
            suggestion.ActorSubjectId != read.PlayerSubjectId || !Text(suggestion.CardSubjectId))
            return null;

        var controls = new Dictionary<string, W101CombatControl>(StringComparer.Ordinal);
        foreach (var control in read.Controls)
        {
            if (control is null || !Text(control.SubjectId) || !controls.TryAdd(control.SubjectId, control))
                return null;
        }
        if (controls.GetValueOrDefault(suggestion.ActorSubjectId) is not { Role: W101CombatControlRole.Self, Alive: true, Enabled: true } ||
            controls.GetValueOrDefault(suggestion.CardSubjectId) is not { Role: W101CombatControlRole.Card, Enabled: true })
            return null;
        if (target.Kind == "all_enemies")
            return target.SubjectId is null && controls.Values.Any(control =>
                control is { Role: W101CombatControlRole.Enemy, Alive: true, Enabled: true })
                ? new(read.Id, W101CombatPlanKind.Card, suggestion.CardSubjectId)
                : null;
        if (!Text(target.SubjectId) || controls.GetValueOrDefault(target.SubjectId!) is not { Alive: true, Enabled: true } targetControl)
            return null;

        var targetMatches = target.Kind switch
        {
            "enemy" => targetControl.Role == W101CombatControlRole.Enemy && targetControl.SubjectId != read.PlayerSubjectId,
            "caster" => targetControl.Role == W101CombatControlRole.Self && targetControl.SubjectId == read.PlayerSubjectId,
            _ => false
        };
        return targetMatches ? new(read.Id, W101CombatPlanKind.Card, suggestion.CardSubjectId, targetControl.SubjectId) : null;
    }

    private static bool Text(string? value) => value is { Length: > 0 and <= 128 } &&
        !string.IsNullOrWhiteSpace(value) && !value.Any(char.IsControl);
}
