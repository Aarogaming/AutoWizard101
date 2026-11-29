using System.Text.Json;

namespace ProjectMaelstrom.Utilities;

/// <summary>Entrance and landing requested by a dungeon visit. Battle ownership uses the street encounter binder.</summary>
internal sealed record W101DungeonEntryCard(string Prompt, string Interior)
{
    internal static W101DungeonEntryCard Load(string workspace)
    {
        var path = Path.Combine(workspace, "games", "w101", "cards", "twofaces-lair.json");
        var card = JsonSerializer.Deserialize<JobCardSpec>(File.ReadAllText(path), JsonSerializerOptions.Web);
        if (card?.RoutineId != W101LiveBattleVisit.Id || card.Settings is not { } settings ||
            !settings.TryGetValue("destination", out var prompt) || string.IsNullOrWhiteSpace(prompt) ||
            !settings.TryGetValue("interiorZone", out var interior) || interior != W101LiveBattleInterior.Zone)
            throw new InvalidDataException("The dungeon card requires a named entrance and a supported interior route.");
        return new(prompt, interior);
    }

    internal bool AtEntrance(WizwalkerTarget target, string runId, W101UiTreeResult read, long now) =>
        read.Loading == false && W101InteractOnce.PromptMatches(target, runId, read, Prompt, now);

    /// <summary>A combat read can follow a separate pose read from this visit. Both must still be fresh.</summary>
    internal W101BattleRescue.Encounter? MatchDuel(WizwalkerTarget target, string owner, W101UiTreeResult read,
        W101UiTreeResult? landing, long now)
    {
        if (read.PoseCandidate is not null) landing = read;
        if (read.Target != target || read.Status != "observed" || read.Loading != false ||
            !read.HookRestored || !read.CleanupConfirmed || read.CombatContext is not { } combat ||
            landing is not { Status: "observed", CleanupConfirmed: true, HookRestored: true, Loading: false,
                PoseCandidate: { Status: "candidate" } pose } || landing.Target != target ||
            read.StatesObservedUtcTicks < landing.StatesObservedUtcTicks ||
            !W101UiTreeOperation.ValidPose(pose, true, now) ||
            W101LiveBattleInterior.CharacterInZone(pose, Interior) is not { } key ||
            !W101UiTreeOperation.ValidCombatContext(read, true, now)) return null;
        if (W101WizardBuildEvidence.MatchesCombatOwner(key, owner)) return W101BattleRescue.Match(combat, key);

        // Some builds expose distinct actor and duel identifiers. Bind the hand only
        // within this co-observed solo encounter. Never cache an alias between them.
        if (read.PoseCandidate is null || combat is not { PlanningVisible: true, HandVisible: true,
                DuelCandidates: { Status: "matched", Phase: "planning", DuelId: { Length: > 0 } duel },
                FieldCandidates.Cards.Length: > 0 } || !W101BattleRescue.OwnsSoloHand(combat, owner))
            return null;
        return new(duel, owner);
    }
}
