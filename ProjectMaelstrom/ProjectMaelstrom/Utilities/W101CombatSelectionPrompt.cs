namespace ProjectMaelstrom.Utilities;

/// <summary>A positive instruction read from the frame paired with this wizard's planning observation.</summary>
internal sealed record W101CombatSelectionPrompt(string Mode, string Duel, int Round, string Wizard,
    long TreeUtcTicks, long FrameUtcTicks)
{
    internal const string Choose = "select-discard", Enchant = "enchant-target", Target = "combatant-target";
    internal const long MaximumSkewTicks = 150 * TimeSpan.TicksPerMillisecond;

    internal static W101CombatSelectionPrompt? Pair(string? mode, W101CombatUiContext context, string wizard,
        long treeTicks, long frameTicks)
    {
        if (mode is not (Choose or Enchant or Target) || treeTicks <= 0 || frameTicks <= 0 ||
            Math.Abs(frameTicks - treeTicks) > MaximumSkewTicks ||
            context is not { PlanningVisible: true, HandVisible: true, DuelCandidates:
                { Status: "matched", Phase: "planning", DuelId: { Length: > 0 } duel, Round: > 0 } turn,
                FieldCandidates.Participants: { } players } ||
            !turn.ParticipantOwnerIds.Contains(wizard, StringComparer.Ordinal) ||
            players.Count(player => player.IsPlayer && player.OwnerId == wizard && !player.HealthHidden && player.Health > 0) != 1)
            return null;
        return new(mode, duel, turn.Round.Value, wizard, treeTicks, frameTicks);
    }

    internal static bool CanChoose(W101CombatUiContext context)
    {
        if (context.FieldCandidates is not { SelectedCard: null, Cards.Length: > 0 } fields ||
            fields.Cards.Any(card => card.CheckedCandidate == true)) return false;
        if (context.ScreenPrompt is { } prompt)
            return prompt.Mode == Choose && context.DuelCandidates is { } duel &&
                duel.DuelId == prompt.Duel && duel.Round == prompt.Round;
        return fields.Cards.All(card => card.CheckedCandidate == false);
    }
}
