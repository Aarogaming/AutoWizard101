using System.Text.Json;
using ProjectMaelstrom.Utilities.Capture;

namespace ProjectMaelstrom.Utilities;

/// <summary>The Sea Chicken teaching visit starts from Luke's observed deck entrance.
/// Movement needs a same-build paired planning receipt and fresh independent deck evidence.</summary>
internal static class W101SeaChickenInterior
{
    internal const string Zone = "Polaris/Interiors/Z01_I01_PirateShip01";
    internal const string LukeOwner = "1688849862594384";
    internal const string LukeSubject = "b16fcb8638392b6ff1c69d140c9ba56c9c651cb578bf5e970daf63bd3e393560";
    private static readonly W101PosePoint Entrance = new(4470.89746, 4180.7627, 410.682);
    private const double Facing = 4.7756;
    private static bool State(W101UiTreeResult read, string key, bool value) =>
        read.States.GetValueOrDefault(key) == value && read.StableStates.GetValueOrDefault(key) == value;
    private static bool Clear(W101UiTreeResult read) => read.Loading == false && read.CleanupConfirmed && read.HookRestored &&
        read.CombatContext is { PlanningVisible: false, HandVisible: false, Controls.Length: 0, DuelCandidates: null, DuelContinuityCandidate: null }
        && State(read, "menu", false) && State(read, "dialogue", false);
    private static bool NearEntrance(W101PosePoint p) => Dist(p, Entrance) < 3 && Math.Abs(p.Z - Entrance.Z) < 2;
    private static double Dist(W101PosePoint a, W101PosePoint b) => Math.Sqrt(Math.Pow(a.X - b.X, 2) + Math.Pow(a.Y - b.Y, 2));

    internal static bool IsRecoveryLanding(W101UiTreeResult read, string expectedWizardOwnerId)
    {
        if (expectedWizardOwnerId != LukeOwner || !Clear(read) || read.PoseCandidate is not { Position: { } p } pose ||
            !Fresh(read)) return false;
        if (W101LiveBattleInterior.CharacterInZone(pose, "Housing/CardPromo/GS_Fantasy_Castle") == LukeSubject) return true;
        return W101LiveBattleInterior.CharacterInZone(pose, "Khrysalis/KR_Z00_Hub") == LukeSubject &&
            (W101LiveBattleReturn.IsDefeatLanding(p) || (W101LiveBattleReturn.IsNearMinigameApproach(p) &&
            State(read, "interactionPrompt", true) && W101NavigationPrompt.Matches(read.StableInteractionTitle, "Mini Game Sigil")));
    }

    private static bool Fresh(W101UiTreeResult read)
    {
        var now = DateTime.UtcNow.Ticks;
        return now - read.StatesObservedUtcTicks is >= 0 and <= TimeSpan.TicksPerSecond * 4 &&
            read.PoseCandidate != null && W101UiTreeOperation.ValidPose(read.PoseCandidate, true, now);
    }

    internal static bool PlanningEvidence(string? path, WizwalkerTarget target, string wizard, out string reason)
    {
        reason = "same-build-paired-planning-evidence-required";
        if (path == null || !File.Exists(path)) return false;
        try
        {
            var snap = JsonSerializer.Deserialize<W101CombatSnapshot>(GameExperiments.BoundedBytes(path, 1_000_000), WizwalkerOperation.Json);
            if (snap is not { Phase: W101CombatPhase.Planning, CleanupConfirmed: true, Round: > 0, Controls.Length: > 0 } ||
                snap.Target == null || snap.Target.ImageSha256 != target.ImageSha256 || snap.PlayerSubjectId != wizard) return false;
            var enemies = snap.Controls.Where(c => c.Role == W101CombatControlRole.Enemy).Select(c => c.SubjectId).ToHashSet();
            var cardIds = snap.Controls.Where(c => c.Role == W101CombatControlRole.Card && c.Enabled).Select(c => c.SubjectId).ToHashSet();
            if (cardIds.Count == 0) { reason = "paired-hand-has-no-enabled-cards"; return false; }
            foreach (var folder in Directory.EnumerateDirectories(Path.GetDirectoryName(Path.GetFullPath(path))!, "live-combat-read-*").Take(128))
            {
                var result = Path.Combine(folder, "ui-result.json");
                var trace = Path.Combine(folder, "ui-observations.jsonl");
                if (!File.Exists(result) || !File.Exists(trace) || new FileInfo(trace).Length > 4_000_000) continue;
                var worker = JsonSerializer.Deserialize<W101UiTreeResult>(GameExperiments.BoundedBytes(result, W101UiTreeOperation.MaximumResultBytes), WizwalkerOperation.Json);
                if (worker is null || worker.Target != snap.Target || !worker.CleanupConfirmed || !worker.HookRestored) continue;
                foreach (var line in File.ReadLines(trace))
                {
                    using var row = JsonDocument.Parse(line);
                    var node = row.RootElement;
                    if (!node.TryGetProperty("statesObservedUtcTicks", out var time) || time.GetInt64() != snap.ObservedUtcTicks ||
                        !node.TryGetProperty("combatContext", out var raw)) continue;
                    var c = raw.Deserialize<W101CombatUiContext>(WizwalkerOperation.Json);
                    if (c is not { PlanningVisible: true, HandVisible: true, DuelCandidates: { Status: "matched" } duel,
                        FieldCandidates: { } fields } || !W101CombatRuntime.ValidCandidates(c) || duel.DuelId != snap.EncounterId || duel.Round != snap.Round ||
                        fields.Participants.FirstOrDefault(p => p.IsPlayer && p.OwnerId == wizard && p.Health > 0) is not { } self ||
                        !fields.Participants.Any(p => !p.IsPlayer && p.TeamId != self.TeamId && p.Health > 0 && enemies.Contains(p.OwnerId)) ||
                        !fields.Cards.Any(k => k.CastableCandidate && cardIds.Contains($"spell:{k.SpellId}"))) continue;
                    reason = $"paired-hand-confirmed-{fields.Cards.Length}-cards-{fields.Participants.Length}-participants";
                    return true;
                }
            }
            reason = "paired-target-duel-hand-and-wizard-unconfirmed";
        }
        catch (Exception error) when (error is IOException or InvalidDataException or UnauthorizedAccessException or JsonException or InvalidOperationException)
        { reason = "planning-evidence-unreadable"; }
        return false;
    }

    internal static int ForwardMilliseconds(W101PosePoint p, double yaw)
    {
        var x = p.X - Entrance.X;
        var y = p.Y - Entrance.Y;
        var along = -Math.Sin(Facing) * x - Math.Cos(Facing) * y;
        var lateral = Math.Cos(Facing) * x - Math.Sin(Facing) * y;
        if (!double.IsFinite(along) || !double.IsFinite(lateral) || !double.IsFinite(p.Z) || !double.IsFinite(yaw) ||
            along < -3 || along > 640 || Math.Abs(lateral) > 26 || Math.Abs(p.Z - Entrance.Z) > 9 ||
            Math.Abs(HeadingFeedback.Wrap(yaw - Facing)) > .09) return 0;
        return 90;
    }

    private static async Task<W101UiTreeResult?> ReadAsync(OperationContext child, WizwalkerTarget target, WizwalkerLaunch launch, int index, CancellationToken token)
    {
        try
        {
            return await W101UiTreeOperation.ReadOwnedAsync(child, target, launch, index, token, includePoseContext: true, includeCombatContext: true).ConfigureAwait(false);
        }
        catch (W101UiObservationUnavailableException)
        {
            return null;
        }
    }

    internal static async Task<OperationOutcome> ApproachAsync(OperationContext owner, WizwalkerTarget target,
        WizwalkerLaunch launch, W101ControlScope scope, string wizardOwnerId, CancellationToken token, string? planningEvidencePath = null)
    {
        var folder = Directory.CreateDirectory(Path.Combine(owner.Directory, "ship-approach")).FullName;
        var child = owner with { Directory = folder };
        var path = Path.Combine(folder, "approach.json"); var steps = new List<object>();
        string preflight = "unchecked";
        OperationOutcome Done(OperationState state, string reason)
        {
            GameExperiments.WriteAtomic(path, new { state, reason, preflight, steps });
            return new(owner.Input?.RecoveryRequired == true ? OperationState.CleanupFailed : state, reason, [path]);
        }
        bool Ready() => scope.Ready() && target.IsCurrent() && owner.Request.WritesGame && !owner.Request.DelegatedInput &&
            owner.Request.Target == ModuleOwnedInput.TargetId(target.Window) && owner.Input is { CanDispatch: true } && ReferenceEquals(owner.Input, GameInputLease.Current);
        if (wizardOwnerId != LukeOwner) return Done(OperationState.Interrupted, "ship-teaching-anchor-wizard-unconfirmed");
        var qualified = PlanningEvidence(planningEvidencePath, target, wizardOwnerId, out preflight);
        W101PosePoint? previous = null;
        var ocr = new PetDanceMenuOcr();
        for (var index = 0; index < 24; index++)
        {
            if (!Ready() && !await scope.ResumeWithCountdownAsync(Path.Combine(folder, $"resume-{index}"), token).ConfigureAwait(false))
                return Done(OperationState.Interrupted, "ship-control-paused");
            var read = await ReadAsync(child, target, launch, index, token).ConfigureAwait(false);
            if (read is null || read.Target != target || read.RunId != owner.Request.Id || !read.CleanupConfirmed || !read.HookRestored || read.Loading != false) continue;
            if (read.PoseCandidate is not { Position: { } point, YawRadians: { } yaw } pose || !Fresh(read) ||
                W101LiveBattleInterior.CharacterInZone(pose, Zone) != LukeSubject) continue;
            if (read.CombatContext is { DuelCandidates: { Status: "matched" } duel } combat && W101CombatRuntime.ValidCandidates(combat) &&
                duel.ParticipantOwnerIds.Contains(wizardOwnerId)) return Done(OperationState.Completed, "ship-duel-observed-keys-released");
            if (!qualified) return Done(OperationState.Interrupted, preflight);
            if (!Clear(read)) continue;
            if (previous is null && !NearEntrance(point) || previous is { } p && (point.X <= p.X + 1 || Dist(p, point) > 175))
                return Done(OperationState.Unknown, "ship-approach-progress-unconfirmed");
            int duration = ForwardMilliseconds(point, yaw);
            if (duration == 0) return Done(OperationState.Unknown, "ship-lane-or-heading-changed");
            if (!Ready() || !W101CombatShimmerLive.TryBounds(target.Window, out _, out var bounds)) continue;
            using var frame = CaptureProvider.Default.CaptureRegion(bounds);
            using var view = frame.Clone(new Rectangle(frame.Width / 4, frame.Height / 8, frame.Width / 2, frame.Height / 3), frame.PixelFormat);
            var label = string.Join(" ", (await ocr.ReadRegionAsync(view, new Rectangle(Point.Empty, view.Size), 2, token).ConfigureAwait(false)).Select(word => word.Text));
            if (!label.Contains("SEA CHICKEN PIRATE", StringComparison.OrdinalIgnoreCase)) continue;
            bool Current() => Ready() && Fresh(read) && Clear(read);
            var action = new ModuleAction("game.move-forward", "keyboard-pulse", "W", duration, "w101.navigation");
            var proposal = new ModuleDecision(owner.Request.Operation, "ship-approach", "verified-deck-heading-and-pirate", Guid.NewGuid().ToString("N"), action.ActionId, action);
            var receipt = await W101NavigationInput.DispatchAsync(proposal, child, owner.Request.Target, Current,
                (key, up) => W101NavigationInput.Send(target, key, up), FrameTimeline.TimestampMs, token, Ready).ConfigureAwait(false);
            steps.Add(new { point, yaw, duration, receipt });
            if (!receipt.InputReleased) return Done(OperationState.CleanupFailed, "ship-forward-release-unconfirmed");
            if (receipt.Accepted) previous = point;
        }
        return Done(OperationState.Unknown, "ship-approach-needs-current-observation");
    }

    internal static async Task<OperationOutcome> FinishAsync(OperationContext owner, WizwalkerTarget target,
        WizwalkerLaunch launch, W101ControlScope scope, string wizardOwnerId, bool victoryVerified, CancellationToken token)
    {
        var folder = Directory.CreateDirectory(Path.Combine(owner.Directory, "ship-settle")).FullName;
        var child = owner with { Directory = folder };
        bool Safe(W101UiTreeResult read) => read.Target == target && read.RunId == owner.Request.Id && (IsRecoveryLanding(read, wizardOwnerId) ||
            victoryVerified && wizardOwnerId == LukeOwner && Clear(read) && Fresh(read) &&
            read.PoseCandidate is { Position: { } p } pose && NearEntrance(p) && W101LiveBattleInterior.CharacterInZone(pose, Zone) == LukeSubject);
        W101PosePoint? previous = null;
        string? previousZone = null;
        for (int n = 0; n < 12; n++)
        {
            if (!scope.Ready() && !await scope.ResumeWithCountdownAsync(Path.Combine(folder, $"resume-{n}"), token).ConfigureAwait(false)) break;
            var read = await ReadAsync(child, target, launch, n, token).ConfigureAwait(false);
            if (read is null || !Safe(read)) { previous = null; continue; }
            var point = read.PoseCandidate!.Position!;
            var zone = read.PoseCandidate.ZoneCandidate!.Value.GetProperty("zoneName").GetString();
            if (previous != null && previousZone == zone && Dist(previous, point) <= 2 && Math.Abs(previous.Z - point.Z) <= 2)
            {
                var runtime = W101IdleCycleOperation.CreateRuntime(target, launch, scope, WindowObserver.GetCaptureSize(target.Window));
                var idle = await W101IdleCycleOperation.RunConfirmedIdleAsync(owner with { Directory = Directory.CreateDirectory(Path.Combine(folder, "idle")).FullName }, target, runtime, token).ConfigureAwait(false);
                if (idle.State != OperationState.Completed) return idle;
                var final = await W101UiTreeOperation.ReadOwnedAsync(child, target, launch, n + 1, token, includePoseContext: true, includeCombatContext: true).ConfigureAwait(false);
                if (Safe(final) && State(final, "nativeIdle", true) && final.PoseCandidate!.ZoneCandidate!.Value.GetProperty("zoneName").GetString() == zone)
                    return new(OperationState.Completed, "ship-visit-safe-landing-native-idle-verified", [folder, .. idle.Artifacts]);
                break;
            }
            previous = point; previousZone = zone;
        }
        return new(OperationState.Unknown, "ship-visit-awaiting-verified-safe-landing", [folder]);
    }
}
