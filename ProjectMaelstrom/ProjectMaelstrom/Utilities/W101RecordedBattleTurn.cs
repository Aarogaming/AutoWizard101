using System.Security.Cryptography;
using System.Text.Json;

namespace ProjectMaelstrom.Utilities;

/// <summary>Recheck a Battle turn from its ordered receipts and original snapshots. The replay has no actuator.</summary>
internal static class W101RecordedBattleTurn
{
    internal sealed record Review(string? Encounter, int? Round, string? Wizard, string? Card,
        bool Released, bool NextHand, string? Terminal, string? Action, bool Conflict, bool TurnVerified,
        long? DispatchSnapshotTicks, long? NextHandTicks);

    internal static PreparedDeckJob Prepare(string directory)
    {
        var manifest = Path.Combine(directory, "combat-turn.json");
        var bytes = GameExperiments.BoundedBytes(manifest, 1_000_000);
        var digest = Convert.ToHexString(SHA256.HashData(bytes)).ToLowerInvariant();
        var pins = new Dictionary<string, string> { [manifest] = digest };
        return new(new(Guid.NewGuid().ToString("N"), "w101.battle-replay", "1", 30, false, "saved-combat", pins),
            (context, token) =>
            {
                token.ThrowIfCancellationRequested();
                var sources = new Dictionary<string, string> { ["combat-turn.json"] = digest };
                var remaining = 16_000_000 - bytes.Length;
                JsonElement Load(string filename)
                {
                    token.ThrowIfCancellationRequested();
                    var data = GameExperiments.BoundedBytes(Path.Combine(directory, filename), Math.Min(1_000_000, remaining));
                    remaining -= data.Length;
                    sources.Add(filename, Convert.ToHexString(SHA256.HashData(data)).ToLowerInvariant());
                    using var json = JsonDocument.Parse(data);
                    return json.RootElement.Clone();
                }

                using var recorded = JsonDocument.Parse(bytes);
                var turn = recorded.RootElement;
                var review = Evaluate(turn, name => Load(name).Deserialize<W101CombatSnapshot>() ??
                    throw new InvalidDataException("Missing recorded snapshot."));
                var comparison = CompareHands(directory, turn.GetProperty("target").Deserialize<WizwalkerTarget>()!, review, Load);
                var path = Path.Combine(context.Directory, "battle-coach-replay.json");
                GameExperiments.WriteAtomic(path, new { recordedTurn = review, handComparison = comparison, sources, dispatches = 0, liveQualified = false });
                return Task.FromResult(OperationOutcome.Completed("Reviewed the recorded Battle turn.", path));
            });
    }

    internal static Review Evaluate(JsonElement turn, Func<string, W101CombatSnapshot> snapshot)
    {
        var events = turn.GetProperty("events");
        if (turn.GetProperty("schemaVersion").GetInt32() != 2 || events.GetArrayLength() > 1024)
            throw new InvalidDataException("Unsupported recorded Battle turn.");
        var target = turn.GetProperty("target").Deserialize<WizwalkerTarget>();
        var plan = turn.GetProperty("plan").Deserialize<W101CombatTurnPlan>();
        var openingId = turn.GetProperty("openingSnapshotId").GetString();
        W101CombatSnapshot? opening = null, current = null;
        W101CombatActionOutcome? outcome = null;
        string? terminal = null;
        long? releaseTime = null, dispatchSnapshotTicks = null, nextHandTicks = null;
        bool released = false, selectedForTarget = false, nextHand = false, conflict = false;
        var snapshots = 0;
        var ids = new HashSet<string>(StringComparer.Ordinal);
        foreach (var item in events.EnumerateArray())
        {
            switch (item.GetProperty("kind").GetString())
            {
                case "observation":
                    var name = item.GetProperty("file").GetString();
                    if (++snapshots > 128 || name != $"combat-observation-{snapshots:D3}.json")
                        throw new InvalidDataException("Invalid or out-of-order Battle observation file.");
                    var read = snapshot(name);
                    if (read.Target != target || read.Id != item.GetProperty("Id").GetString() || !ids.Add(read.Id) ||
                        read.ObservedUtcTicks <= 0 || current is not null && read.ObservedUtcTicks <= current.ObservedUtcTicks)
                        throw new InvalidDataException("Battle observation identity or timestamp mismatch.");
                    current = read;
                    if (read.Id == openingId && read.CleanupConfirmed && read.Phase == W101CombatPhase.Planning &&
                        read.Round > 0 && !string.IsNullOrWhiteSpace(read.EncounterId) && !string.IsNullOrWhiteSpace(read.PlayerSubjectId))
                        opening = read;
                    if (!read.CleanupConfirmed || opening is null || read.Phase is W101CombatPhase.Unknown or W101CombatPhase.Loading)
                        break;
                    if (read.PlayerSubjectId is null && read.EncounterId == opening.EncounterId &&
                        read.Phase is W101CombatPhase.Resolving or W101CombatPhase.Submitted) break;
                    if (read.EncounterId != opening.EncounterId || read.PlayerSubjectId != opening.PlayerSubjectId ||
                        read.Round != opening.Round && read.Round != opening.Round + 1)
                    {
                        conflict = true;
                        break;
                    }
                    if (read.Phase == W101CombatPhase.Planning && read.Round == opening.Round + 1 &&
                        read.Controls.Any(control => control.Role == W101CombatControlRole.Card))
                    {
                        nextHand = true;
                        nextHandTicks ??= read.ObservedUtcTicks;
                    }
                    if (read.Phase is W101CombatPhase.Victory or W101CombatPhase.Defeat)
                    {
                        var seen = read.Phase.ToString();
                        conflict |= terminal is not null && terminal != seen;
                        terminal = seen;
                    }
                    if (released && releaseTime is long acknowledged && plan is not null && read.ActionObserved is { } action &&
                        action.ObservedUtcTicks > acknowledged && action.ObservedUtcTicks <= read.ObservedUtcTicks &&
                        W101CombatTurnOperation.MatchesAction(action, opening, plan))
                    {
                        conflict |= outcome is not null && outcome != action.Outcome;
                        outcome = action.Outcome;
                    }
                    break;
                case "input-receipt" when opening is not null && current is not null && plan is not null:
                    var actionId = MatchingRelease(item, current, opening, plan);
                    if (actionId is null) break;
                    if (actionId == W101CombatTurnOperation.SelectCard && plan.TargetSubjectId is not null)
                    {
                        selectedForTarget = true;
                        break;
                    }
                    if (actionId == W101CombatTurnOperation.SelectTarget && !selectedForTarget) break;
                    conflict |= released || nextHand || terminal is not null;
                    released = true;
                    dispatchSnapshotTicks = current.ObservedUtcTicks;
                    // Historic receipts have only a monotonic input clock. It cannot be compared to UTC frame time.
                    if (item.TryGetProperty("releaseConfirmedUtcTicks", out var time) &&
                        time.TryGetInt64(out var ticks) && ticks >= current.ObservedUtcTicks) releaseTime = ticks;
                    break;
            }
        }
        return new(opening?.EncounterId, opening?.Round, opening?.PlayerSubjectId, plan?.ControlSubjectId, released,
            nextHand, terminal, conflict ? null : outcome?.ToString(), conflict,
            !conflict && released && outcome.HasValue && (nextHand || terminal is not null), dispatchSnapshotTicks, nextHandTicks);
    }

    // Exact tree timestamps are the join keys written by the capture service. HP differences span
    // the whole round, including allied actions and previously scheduled effects.
    private static object? CompareHands(string directory, WizwalkerTarget target, Review turn, Func<string, JsonElement> load)
    {
        if (turn.Conflict || turn.DispatchSnapshotTicks is null || turn.NextHandTicks is null) return null;
        var windows = Directory.EnumerateDirectories(directory, "live-combat-read-*").Take(129).ToArray();
        if (windows.Length > 128) throw new InvalidDataException("Too many observer windows for one Battle turn.");
        W101CombatFieldCandidates? before = null, after = null;
        foreach (var window in windows)
        {
            if ((File.GetAttributes(window) & FileAttributes.ReparsePoint) != 0) throw new InvalidDataException("Linked observer window.");
            var path = Path.Combine(window, "ui-result.json");
            if (!File.Exists(path)) continue;
            var raw = load(Path.GetRelativePath(directory, path));
            long ticks = raw.GetProperty("StatesObservedUtcTicks").GetInt64();
            if (ticks != turn.DispatchSnapshotTicks && ticks != turn.NextHandTicks) continue;
            var seen = raw.Deserialize<W101UiTreeResult>();
            // A paired reader stops its watcher after the frame arrives. A cancelled watch can
            // therefore contain a valid last tree with independently confirmed cleanup.
            if (seen is not { Status: "observed" or "cancelled", TreeSamples: > 0, HookRestored: true, CleanupConfirmed: true, Loading: false,
                CombatContext: { PlanningVisible: true, HandVisible: true, DuelCandidates: { Status: "matched", Phase: "planning" } duel,
                    FieldCandidates: { Rejected: not null } fields } } || seen.Target != target || duel.DuelId != turn.Encounter ||
                duel.Round != (ticks == turn.DispatchSnapshotTicks ? turn.Round : turn.Round + 1) ||
                fields.Rejected.Any(r => r.Kind != "card") ||
                fields.Participants.Count(p => p.IsPlayer && p.OwnerId == turn.Wizard) != 1 ||
                fields.Participants.Select(p => p.OwnerId).Distinct().Count() != fields.Participants.Length ||
                duel.ParticipantOwnerIds.Length != fields.Participants.Length ||
                !fields.Participants.Select(p => p.OwnerId).ToHashSet().SetEquals(duel.ParticipantOwnerIds)) return null;
            if (ticks == turn.DispatchSnapshotTicks && before is null) before = fields;
            else if (ticks == turn.NextHandTicks && after is null) after = fields;
            else return null;
        }
        if (before is null || after is null ||
            before.Cards.Where(c => $"spell:{c.SpellId}" == turn.Card).ToArray() is not [var selected] ||
            before.Rejected.Any(r => r.ControlIndex == selected.ControlIndex) ||
            !before.Participants.Select(p => (p.OwnerId, p.TeamId, p.IsPlayer)).ToHashSet()
                .SetEquals(after.Participants.Select(p => (p.OwnerId, p.TeamId, p.IsPlayer)))) return null;
        return new
        {
            selected.TemplateName, selected.TemplateId, selected.SpellId,
            instanceInNextHand = after.Cards.Any(c => c.SpellId == selected.SpellId) ? true :
                after.Rejected.Length == 0 ? false : (bool?)null,
            unreadCardControls = after.Rejected.Select(r => r.ControlIndex).Distinct().Count(),
            health = before.Participants.Select(p => new
            {
                p.OwnerId, p.TeamId, before = p.HealthHidden ? null : p.Health,
                after = after.Participants.Single(a => a.OwnerId == p.OwnerId) is { HealthHidden: false } next ? next.Health : null
            }).ToArray(),
            healthChangeAttribution = (string?)null
        };
    }

    private static string? MatchingRelease(JsonElement item, W101CombatSnapshot current, W101CombatSnapshot opening,
        W101CombatTurnPlan plan)
    {
        var dispatch = item.GetProperty("action").Deserialize<W101CombatDispatch>();
        var receipt = item.GetProperty("receipt").Deserialize<RoutineReceipt>();
        if (dispatch is null || receipt is not { Accepted: true, InputReleased: true } ||
            string.IsNullOrWhiteSpace(dispatch.ProposalId) || dispatch.ProposalId != receipt.ProposalId ||
            dispatch.ActionId != receipt.ActionId || plan.SnapshotId != opening.Id || !current.CleanupConfirmed ||
            current.EncounterId != opening.EncounterId || current.PlayerSubjectId != opening.PlayerSubjectId ||
            current.Round != opening.Round || dispatch.SnapshotId != current.Id || dispatch.GeometryId != current.GeometryId ||
            !current.Controls.Any(c => c == dispatch.Control && (c.Enabled || plan.Kind == W101CombatPlanKind.Discard))) return null;
        bool matched = (plan.Kind, dispatch.ActionId) switch
        {
            (W101CombatPlanKind.Card, W101CombatTurnOperation.SelectTarget) => current.Phase == W101CombatPhase.Targeting &&
                current.SelectedCardSubjectId == plan.ControlSubjectId && dispatch.Control.Role is W101CombatControlRole.Self or W101CombatControlRole.Enemy &&
                dispatch.Control.Alive == true && dispatch.Control.SubjectId == plan.TargetSubjectId,
            (W101CombatPlanKind.Card, W101CombatTurnOperation.SelectCard) => current.Phase == W101CombatPhase.Planning &&
                dispatch.Control.Role == W101CombatControlRole.Card && dispatch.Control.SubjectId == plan.ControlSubjectId,
            (W101CombatPlanKind.Pass, W101CombatTurnOperation.Pass) => current.Phase == W101CombatPhase.Planning &&
                dispatch.Control.Role == W101CombatControlRole.Pass && dispatch.Control.SubjectId == plan.ControlSubjectId,
            (W101CombatPlanKind.Discard, W101CombatTurnOperation.DiscardCard) => current.Phase == W101CombatPhase.Planning &&
                dispatch.Control.Role == W101CombatControlRole.Card && dispatch.Control.SubjectId == plan.ControlSubjectId,
            _ => false
        };
        return matched ? dispatch.ActionId : null;
    }
}
