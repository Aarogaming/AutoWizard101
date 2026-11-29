using System.Drawing.Imaging;
using System.Text.Json;
using ProjectMaelstrom.Utilities.Capture;

namespace ProjectMaelstrom.Utilities;

/// <summary>Serial native combat observer. A frame is paired while its tree is live,
/// then the worker must restore the client before any snapshot can be acted on.</summary>
internal sealed class W101LiveBattleReading(WizwalkerTarget target, WizwalkerLaunch launch,
    string wizard, string geometryId, Size clientSize, Func<bool> ready, string? reviewer = null,
    W101LiveCombatOptions? combatOptions = null, W101BattleRescue.Encounter? rescue = null)
{
    private const long PairAgeTicks = TimeSpan.TicksPerMillisecond * 150;
    private const long SnapshotAgeTicks = TimeSpan.TicksPerSecond * 2;
    private readonly PetDanceMenuOcr _ocr = new();
    private W101CombatSnapshot? _anchor;
    private int _serial;
    private string? _planningDirectory;
    private (W101CombatSnapshot Opening, string Directory, W101CombatTurnPlan Choice)? _dispatchedChoice;
    private W101CombatUiContext? _planning;
    private string? _planningId;
    private W101CombatTurnPlan? _plan;
    private TargetingIntent? _targeting;
    private bool _fireCharmOutstanding;
    private (string Encounter, int Round)? _discarded;
    private (string Encounter, int Round)? _discardAttempted;
    private bool _observedEncounter;
    private bool _dispatchedInEncounter;

    internal (string? Encounter, int? Round) CurrentDuel => (_anchor?.EncounterId, _anchor?.Round);
    internal bool WorldGateAfterDuel { get; private set; }
    internal bool CanConfirmFlee { get; private set; }
    internal bool NeedsFlee(W101CombatSnapshot read) => _planningId == read.Id && _planning is { FieldCandidates: { } fields } &&
        fields.Participants.SingleOrDefault(participant => participant.OwnerId == wizard) is { Health: > 0, MaxHealth: > 0 } self &&
        self.Health <= self.MaxHealth * .45 && _targeting is null && Plan(read) is null;

    internal sealed record Sample(long StatesObservedUtcTicks, W101CombatUiContext? CombatContext);
    private sealed record TargetingIntent(string Encounter, int Round, string Card, string Target, RectangleF Bounds,
        RectangleF[] OtherCards, bool FireCharm, bool FireDamage, long SentUtcTicks);

    internal async Task<W101CombatSnapshot> ReadAsync(OperationContext owner, WizwalkerTarget current,
        int index, CancellationToken token)
    {
        if (current != target) throw new InvalidOperationException("The selected battle client changed.");
        var directory = Path.Combine(owner.Directory, $"live-combat-read-{++_serial:D3}");
        Directory.CreateDirectory(directory);
        var trace = Path.Combine(directory, "ui-observations.jsonl");
        var observation = W101UiTreeOperation.WatchOwnedAsync(owner with { Directory = directory }, target, launch, token,
            includeCombatContext: true, durationSeconds: 3);
        (W101CombatSnapshot Reading, W101CombatUiContext? Planning)? candidate = null;
        long lastLength = -1, lastTime = 0;
        var sawLoading = false;
        OperationOutcome cleanup;
        try
        {
            while (!observation.IsCompleted && ready())
            {
                token.ThrowIfCancellationRequested();
                if (File.Exists(trace))
                {
                    var sample = Latest(trace, ref lastLength, out var loading);
                    if (loading) { sawLoading = true; _anchor = null; candidate = null; }
                    if (sample is { StatesObservedUtcTicks: var stamp } && stamp > lastTime)
                    {
                        lastTime = stamp;
                        candidate = await PairAsync(sample, directory, token).ConfigureAwait(false);
                        if (candidate is { Reading.Phase: W101CombatPhase.Planning or W101CombatPhase.Targeting or W101CombatPhase.Victory } ||
                            rescue is not null && candidate is { Reading.Phase: W101CombatPhase.Resolving }) break;
                    }
                }
                await Task.Delay(35, token).ConfigureAwait(false);
            }
        }
        catch (OperationCanceledException) when (token.IsCancellationRequested)
        {
            // A timeout does not invalidate the restoration receipt below.
            candidate = null;
        }
        finally
        {
            if (!observation.IsCompleted) File.WriteAllText(Path.Combine(directory, "stop.request"), "stop");
            cleanup = await observation.ConfigureAwait(false);
        }

        // A cancellation requested by this reader can still provide a clean disconnect receipt.
        var cleanupPath = Path.Combine(directory, "ui-result.json");
        var worker = File.Exists(cleanupPath)
            ? JsonSerializer.Deserialize<W101UiTreeResult>(GameExperiments.BoundedBytes(cleanupPath,
                W101UiTreeOperation.MaximumResultBytes), WizwalkerOperation.Json) : null;
        if (cleanup.State == OperationState.CleanupFailed || worker is not { CleanupConfirmed: true, HookRestored: true } ||
            worker.Target != target || worker.RunId != owner.Request.Id || worker.Operation != W101UiTreeOperation.Version ||
            worker.SourceSha256 != WizwalkerOperation.SourceSha256)
            throw new InvalidDataException("Battle observation did not confirm restoration and disconnect.");
        if (worker.Loading == true) { sawLoading = true; _anchor = null; candidate = null; }
        var now = DateTime.UtcNow.Ticks;
        CanConfirmFlee = !sawLoading && worker is { Status: "observed", Loading: false, CombatContext: { } recovery } &&
            now - worker.StatesObservedUtcTicks is >= 0 and <= SnapshotAgeTicks &&
            CanConfirmFleeFor(recovery, wizard, _anchor?.EncounterId);
        WorldGateAfterDuel = _observedEncounter && worker is
        {
            Status: "observed", Loading: false, StableInteractionTitle: "World Gate",
            CombatContext: { PlanningVisible: false, HandVisible: false, Controls.Length: 0, DuelCandidates: null }
        } && W101UiTreeOperation.ValidInteractionTitle(worker, now);
        if (candidate is { } paired && ready() && now - paired.Reading.ObservedUtcTicks is >= 0 and <= SnapshotAgeTicks)
        {
            var reading = paired.Reading with { CleanupConfirmed = true };
            if (_dispatchedChoice is { } previous && reading.EncounterId == previous.Opening.EncounterId &&
                (reading.Phase is W101CombatPhase.Victory or W101CombatPhase.Defeat ||
                    reading.Phase == W101CombatPhase.Planning && reading.Round > previous.Opening.Round))
            {
                var observed = reading.ActionObserved;
                var matches = observed is not null && observed.ObservedUtcTicks >= previous.Opening.ObservedUtcTicks &&
                    observed.ObservedUtcTicks <= reading.ObservedUtcTicks &&
                    W101CombatTurnOperation.MatchesAction(observed, previous.Opening, previous.Choice);
                GameExperiments.WriteAtomic(Path.Combine(previous.Directory, "prediction-followup.json"), new
                {
                    previous.Opening.Id,
                    previous.Choice,
                    observedRound = reading.Round,
                    reading.Phase,
                    reading.ObservedUtcTicks,
                    participants = paired.Planning?.FieldCandidates?.Participants,
                    attributableAction = matches ? observed : null
                });
                _dispatchedChoice = null;
            }
            if (reading.Phase == W101CombatPhase.Planning)
            {
                if (_targeting is { } intent && (reading.EncounterId != intent.Encounter || reading.Round != intent.Round)) _targeting = null;
                _anchor = reading;
                _observedEncounter = true;
                _planningDirectory = directory;
                _planning = paired.Planning;
                _planningId = reading.Id;
            }
            else if (reading.Phase == W101CombatPhase.Victory)
                GameExperiments.WriteAtomic(Path.Combine(directory, "victory-evidence.json"), reading);
            return reading;
        }
        return new(Guid.NewGuid().ToString("N"), target, null, null, geometryId, now,
            sawLoading ? W101CombatPhase.Loading : W101CombatPhase.Unknown, [], CleanupConfirmed: true);
    }

    internal async Task<W101CombatTurnPlan?> PlanAsync(W101CombatSnapshot snapshot, CancellationToken token)
    {
        token.ThrowIfCancellationRequested();
        _plan = Plan(snapshot);
        if (_planningId != snapshot.Id || _planningDirectory is null || _planning is null ||
            snapshot.EncounterId is null || snapshot.Round is not int round) return _plan;
        var input = Path.Combine(_planningDirectory, "planning-input.json");
        GameExperiments.WriteAtomic(input, new { snapshot.Target, snapshot.ObservedUtcTicks, snapshot.CleanupConfirmed,
            CombatContext = _planning, SelectionPrompt = _planning.ScreenPrompt });
        var forecast = reviewer is null ? null : await W101BattlePrediction.ReadAsync(reviewer, input, token).ConfigureAwait(false);
        var context = new W101CoachContext(snapshot.Id, wizard, snapshot.EncounterId, round, snapshot.ObservedUtcTicks / TimeSpan.TicksPerMillisecond);
        var advice = forecast is { } value ? W101CombatPrediction.Decode(value, context, snapshot.ObservedUtcTicks)?.Suggestion : null;
        var native = _plan;
        _plan = W101BattlePrediction.Choose(snapshot, _planning, native, advice);
        GameExperiments.WriteAtomic(Path.Combine(_planningDirectory, "prediction-receipt.json"),
            new
            {
                snapshot.Id,
                snapshot.ObservedUtcTicks,
                context,
                forecast,
                native,
                chosen = _plan,
                forecastStatus = reviewer is null ? "reviewer-unavailable" : forecast is null ? "reviewer-no-result" :
                    advice is null ? "no-bound-advice" : "bound",
                dispatchVerified = false
            });
        return _plan;
    }

    internal W101CombatTurnPlan? Plan(W101CombatSnapshot snapshot)
    {
        if (snapshot.Id != _planningId || _planning is null)
            return null;
        bool discardedThisRound = snapshot.EncounterId is { } encounter &&
                                  snapshot.Round is { } round &&
                                  _discarded == (encounter, round);
        return W101LiveBattlePlanning.Plan(
                   snapshot,
                   _planning,
                   allowTargetedSelf: true,
                   _fireCharmOutstanding,
                   discardedThisRound,
                   allowTargetedEnemy: true)
               ?? W101LiveCombatFactAdapter.Plan(snapshot, _planning, wizard, combatOptions);
    }

    internal void RecordDispatch(W101CombatDispatch action, RoutineReceipt receipt)
    {
        if (!receipt.Accepted || !receipt.InputReleased || receipt.ProposalId != action.ProposalId || receipt.ActionId != action.ActionId) return;
        _dispatchedInEncounter = true;
        if (_planningDirectory is { } directory && _anchor is { } before && _plan is { } choice &&
            choice.SnapshotId == action.SnapshotId && before.Id == action.SnapshotId && choice.ControlSubjectId == action.Control.SubjectId)
        {
            GameExperiments.WriteAtomic(Path.Combine(directory, "prediction-dispatch.json"), new { action, receipt, choice });
            _dispatchedChoice = (before, directory, choice);
        }
        if (action.ActionId == W101CombatTurnOperation.SelectTarget && _targeting is { } targeted &&
            action.Control.SubjectId == targeted.Target)
        {
            _fireCharmOutstanding = targeted.FireCharm || _fireCharmOutstanding && !targeted.FireDamage;
            _targeting = null;
        }
        if (action.ActionId != W101CombatTurnOperation.SelectCard || _anchor is not { EncounterId: { } encounter, Round: { } round } opening ||
            opening.Id != action.SnapshotId || _plan is not { } plan || plan.SnapshotId != opening.Id ||
            plan.ControlSubjectId != action.Control.SubjectId || _planning?.FieldCandidates is not { } fields) return;
        if (plan.TargetSubjectId is { } targetId && fields.Cards.SingleOrDefault(card => CardId(card) == plan.ControlSubjectId) is { } selected)
            _targeting = new(encounter, round, plan.ControlSubjectId, targetId, action.Control.Bounds,
                opening.Controls.Where(control => control.Role == W101CombatControlRole.Card && control.SubjectId != plan.ControlSubjectId)
                    .Select(control => control.Bounds).ToArray(), W101LiveBattlePlanning.IsFireCharm(selected),
                W101LiveBattlePlanning.IsPowerLink(selected), DateTime.UtcNow.Ticks);
        else if (plan.TargetSubjectId is null) _fireCharmOutstanding = false;
    }

    internal W101CombatControl? DiscardCandidate(W101CombatSnapshot snapshot)
    {
        if (snapshot.Id != _planningId || snapshot is not { Phase: W101CombatPhase.Planning, CleanupConfirmed: true,
                EncounterId: { } encounter, Round: { } round, SelectedCardSubjectId: null } || snapshot.PlayerSubjectId != wizard ||
            _targeting is not null || _discardAttempted == (encounter, round) ||
            _planning is not { FieldCandidates: { } fields } || !W101CombatSelectionPrompt.CanChoose(_planning) ||
            Plan(snapshot) is not null ||
            fields.Participants.SingleOrDefault(participant => participant.OwnerId == wizard) is not { Health: > 0, MaxHealth: > 0 } self ||
            self.Health <= self.MaxHealth * .45) return null;
        var controls = snapshot.Controls.Where(c => c.Role == W101CombatControlRole.Card && c.Enabled).ToArray();
        var duplicate = W101LiveBattlePlanning.DuplicateUtility(_planning, wizard,
            id => controls.Count(c => c.SubjectId == FormattableString.Invariant($"spell:{id}")) == 1);
        if (duplicate is not null) return controls.Single(c => c.SubjectId == CardId(duplicate));
        return controls.FirstOrDefault(control =>
            fields.Cards.SingleOrDefault(card => CardId(card) == control.SubjectId) is { } candidate &&
            (fields.Rejected.Length == 0 || W101LiveBattlePlanning.LowImpactWand(candidate)) &&
            W101LiveBattlePlanning.CanCycle(candidate, fields.Cards, W101LiveBattlePlanning.AtPipCapacity(self)));
    }

    internal string[] HandSubjects(W101CombatSnapshot snapshot) => snapshot.Id == _planningId &&
        _planning?.FieldCandidates is { } fields ? fields.Cards.Select(CardId).ToArray() : [];

    internal void AcknowledgeDiscard(string encounter, int round) => _discarded = (encounter, round);
    internal void AttemptDiscard(string encounter, int round) => _discardAttempted = (encounter, round);

    internal static bool DiscardObserved(W101CombatSnapshot before, IReadOnlyList<string> oldHand,
        W101CombatSnapshot after, IReadOnlyList<string> newHand, string discarded) =>
        before is { Phase: W101CombatPhase.Planning, EncounterId: not null, Round: > 0, PlayerSubjectId: not null } &&
        after is { Phase: W101CombatPhase.Planning, CleanupConfirmed: true } && after.EncounterId == before.EncounterId &&
        after.PlayerSubjectId == before.PlayerSubjectId && after.Round == before.Round &&
        after.ObservedUtcTicks > before.ObservedUtcTicks && oldHand.Count > 1 && newHand.Count == oldHand.Count - 1 &&
        oldHand.Distinct(StringComparer.Ordinal).Count() == oldHand.Count && oldHand.Contains(discarded, StringComparer.Ordinal) &&
        !newHand.Contains(discarded, StringComparer.Ordinal) &&
        oldHand.Where(subject => subject != discarded).ToHashSet(StringComparer.Ordinal).SetEquals(newHand);

    internal bool VisibleDiscard(W101CombatSnapshot snapshot, W101CombatControl card)
    {
        if (!ready() || !W101CombatShimmerLive.TryBounds(target.Window, out var window, out var client) || client.Size != clientSize) return false;
        using var image = CaptureProvider.Default.CaptureRegion(window);
        var relative = new Rectangle(client.X - window.X, client.Y - window.Y, client.Width, client.Height);
        var bounds = Rectangle.Round(new RectangleF(relative.X + card.Bounds.X * relative.Width,
            relative.Y + card.Bounds.Y * relative.Height, card.Bounds.Width * relative.Width, card.Bounds.Height * relative.Height));
        return image.Size == window.Size && VisibleDiscardCue(image, relative, bounds) &&
            ready() && DateTime.UtcNow.Ticks - snapshot.ObservedUtcTicks is >= 0 and <= SnapshotAgeTicks &&
            W101CombatShimmerLive.TryBounds(target.Window, out var current, out var currentClient) && current == window && currentClient == client;
    }

    internal static bool VisibleDiscardCue(Bitmap image, Rectangle client, Rectangle expectedCard)
    {
        if (!new Rectangle(Point.Empty, image.Size).Contains(client) || !client.Contains(expectedCard) ||
            expectedCard is not { Width: > 0, Height: > 0 }) return false;
        // The calibrated hand reader requires the combined Select/Discard glyph
        // and button/slot geometry. Reapply it to the frame at dispatch time.
        var hand = W101CombatHandPlacement.Read(image);
        var expectedArea = expectedCard.Width * expectedCard.Height;
        return hand.State == "aligned" && hand.Cards.Count(card =>
        {
            var overlap = Rectangle.Intersect(expectedCard, card.Bounds);
            return overlap.Width * overlap.Height >= expectedArea * .80;
        }) == 1;
    }

    private static string CardId(W101CombatCardCandidate card) => FormattableString.Invariant($"spell:{card.SpellId}");

    internal static bool CanConfirmFleeFor(W101CombatUiContext context, string wizard, string? expectedDuel)
    {
        if (context is not
            {
                DuelCandidates: { Status: "matched", Phase: "planning", DuelId: { } duel },
                FieldCandidates.Participants: { Length: >= 2 } participants
            } ||
            expectedDuel is not null && duel != expectedDuel || !W101CombatRuntime.ValidCandidates(context) ||
            !context.DuelCandidates.ParticipantOwnerIds.ToHashSet(StringComparer.Ordinal).SetEquals(participants.Select(p => p.OwnerId)) ||
            participants.Where(p => p.IsPlayer).ToArray() is not [{ Health: > 0, MaxHealth: > 0 } player] ||
            player.OwnerId != wizard || participants.Any(p => p.OwnerId != wizard && p.TeamId == player.TeamId)) return false;
        return player.Health <= player.MaxHealth * .45;
    }

    private async Task<(W101CombatSnapshot Reading, W101CombatUiContext? Planning)?> PairAsync(Sample sample, string directory,
        CancellationToken token)
    {
        var context = sample.CombatContext;
        var stamp = sample.StatesObservedUtcTicks;
        var duel = context?.DuelCandidates ?? context?.DuelContinuityCandidate?.Duel;
        var expectedDuel = rescue?.Duel ?? _anchor?.EncounterId;
        if (duel is { Status: "matched" } && expectedDuel is not null && duel.DuelId != expectedDuel)
            throw new InvalidDataException("The combat observer identified a different duel.");
        if (DateTime.UtcNow.Ticks - stamp is < 0 or > PairAgeTicks || !ready() ||
            !W101CombatShimmerLive.TryBounds(target.Window, out var window, out var client) || client.Size != clientSize)
            return null;

        var relativeClient = new Rectangle(client.X - window.X, client.Y - window.Y, client.Width, client.Height);
        using var image = CaptureProvider.Default.CaptureRegion(window);
        var frameTicks = DateTime.UtcNow.Ticks;
        if (image.Size != window.Size || frameTicks - stamp is < 0 or > PairAgeTicks || !ready() ||
            !W101CombatShimmerLive.TryBounds(target.Window, out var afterWindow, out var afterClient) ||
            afterWindow != window || afterClient != client)
            return null;

        if ((_serial == 1 || _serial % 5 == 0) && !File.Exists(Path.Combine(directory, "paired.png")))
            image.Save(Path.Combine(directory, "paired.png"), ImageFormat.Png);

        if (rescue is not null && context?.DuelCandidates?.Phase == "planning" &&
            !W101BattleRescue.OwnsSoloHand(context, rescue.Wizard)) return null;
        if (!_dispatchedInEncounter && _targeting is null && rescue is not null && context is not null &&
            W101BattleRescue.PendingPhase(context, rescue, stamp) is { } pending)
            return (new(Guid.NewGuid().ToString("N"), target, rescue.Duel, duel?.Round is > 0 ? duel.Round : null,
                geometryId, stamp, pending, [], PlayerSubjectId: rescue.Wizard), null);

        if (context is { HandVisible: true, DuelCandidates.Phase: "planning" })
        {
            if (_targeting is { } intent && duel?.DuelId == intent.Encounter && duel.Round == intent.Round)
            {
                var targeted = await ReadTargetingAsync(context, intent, image, relativeClient, stamp, frameTicks, token).ConfigureAwait(false);
                if (targeted is not null && !File.Exists(Path.Combine(directory, "targeting.png")))
                    image.Save(Path.Combine(directory, "targeting.png"), ImageFormat.Png);
                return targeted is null ? null : (targeted, null);
            }
            var hand = W101CombatHandPlacement.Read(image, readPrompt: true);
            var prompt = W101CombatSelectionPrompt.Pair(hand.SelectionMode, context, wizard, stamp, frameTicks);
            if (prompt is { Mode: W101CombatSelectionPrompt.Enchant or W101CombatSelectionPrompt.Target })
                return (new(Guid.NewGuid().ToString("N"), target, prompt.Duel, prompt.Round, geometryId, stamp,
                    W101CombatPhase.Targeting, [], PlayerSubjectId: wizard), null);
            context = context with { ScreenPrompt = prompt };
            var planning = BindPlanning(target, geometryId, wizard, context, hand, image.Size,
                relativeClient, stamp, frameTicks);
            return planning is null ? null : (planning, context);
        }
        if (_anchor is not { Round: { } lastRound } prior || stamp < prior.ObservedUtcTicks ||
            stamp - prior.ObservedUtcTicks > TimeSpan.FromMinutes(2).Ticks)
            return null;
        bool matches = duel is { Status: "matched" } && duel.DuelId == prior.EncounterId &&
            duel.ParticipantOwnerIds.Contains(wizard, StringComparer.Ordinal) &&
            (context!.DuelCandidates is not null ? W101CombatRuntime.ValidCandidates(context) :
                W101CombatRuntime.ValidDuelContinuity(context, stamp));
        var round = matches && duel!.Round is { } knownRound && knownRound >= lastRound ? knownRound : lastRound;
        if (round <= lastRound + 1 && (duel is null || matches && duel is { Phase: "victory" or "ended" }) &&
            await W101LiveBattleResult.ReadAsync(image, _ocr, token).ConfigureAwait(false) == W101CombatPhase.Victory)
        {
            image.Save(Path.Combine(directory, "victory.png"), ImageFormat.Png);
            return (new(Guid.NewGuid().ToString("N"), target, prior.EncounterId, round, geometryId, stamp,
                W101CombatPhase.Victory, [], PlayerSubjectId: wizard), null);
        }
        if (matches && duel!.Phase is "pre-execution" or "execution" or "resolution" && round == lastRound)
        {
            return (new(Guid.NewGuid().ToString("N"), target, prior.EncounterId, round, geometryId, stamp,
                W101CombatPhase.Resolving, [], PlayerSubjectId: wizard), null);
        }
        return null;
    }

    private async Task<W101CombatSnapshot?> ReadTargetingAsync(W101CombatUiContext context, TargetingIntent intent,
        Bitmap image, Rectangle client, long stamp, long frameTicks, CancellationToken token)
    {
        if (frameTicks - intent.SentUtcTicks is < 0 or > TimeSpan.TicksPerSecond * 32 ||
            context is not
            {
                DuelCandidates: { Status: "matched", Phase: "planning", DuelId: { } encounter, Round: { } round } duel,
                FieldCandidates: { } fields
            } || encounter != intent.Encounter || round != intent.Round ||
            !W101CombatRuntime.ValidCandidates(context) || !duel.ParticipantOwnerIds.ToHashSet(StringComparer.Ordinal)
                .SetEquals(fields.Participants.Select(participant => participant.OwnerId)) ||
            fields.Participants.Where(participant => participant.IsPlayer).ToArray() is not [{ Health: > 0 } self] ||
            self.OwnerId != wizard || fields.Cards.Count(card => CardId(card) == intent.Card) != 1) return null;
        var livingHostiles = fields.Participants.Where(participant => participant.Health > 0 && participant.OwnerId != wizard &&
            participant.TeamId != self.TeamId).ToArray();
        var aimedAtSelf = intent.Target == wizard;
        if (!aimedAtSelf && (livingHostiles is not [var hostile] || hostile.OwnerId != intent.Target)) return null;

        Rectangle Pixels(RectangleF box) => Rectangle.Round(new RectangleF(client.X + box.X * client.Width, client.Y + box.Y * client.Height,
            box.Width * client.Width, box.Height * client.Height));
        var visual = await W101LiveBattleTargetVisuals.ReadAsync(image, client, Pixels(intent.Bounds), _ocr, token,
            intent.OtherCards.Select(Pixels).ToArray()).ConfigureAwait(false);
        var point = aimedAtSelf ? visual?.SelfBody : visual?.EnemyBody is not null
            ? await ReadEnemyHealthTargetAsync(context, livingHostiles[0], image, client, _ocr, token).ConfigureAwait(false) : null;
        if (point is not { } body || !client.Contains(body)) return null;
        var control = new W101CombatControl(intent.Target, intent.Target,
            aimedAtSelf ? W101CombatControlRole.Self : W101CombatControlRole.Enemy,
            new((body.X - client.X - 2f) / client.Width, (body.Y - client.Y - 2f) / client.Height,
                4f / client.Width, 4f / client.Height), Enabled: true, Alive: true);
        return new(Guid.NewGuid().ToString("N"), target, encounter, round, geometryId, stamp,
            W101CombatPhase.Targeting, [control], SelectedCardSubjectId: intent.Card, PlayerSubjectId: wizard);
    }

    internal static Task<Point?> ReadEnemyHealthTargetAsync(W101CombatUiContext context, W101CombatParticipantCandidate enemy,
        Bitmap image, Rectangle client, PetDanceMenuOcr ocr, CancellationToken token)
    {
        if (enemy is not { IsPlayer: false, Health: > 0, MaxHealth: > 0 }) return Task.FromResult<Point?>(null);
        var plan = context.Controls.SingleOrDefault(control => control is { Kind: "planning-container", Visible: true });
        var seat = context.Controls.SingleOrDefault(control => control.Index == enemy.ControlIndex && control.Visible == true);
        if (!RelativeSeat(plan?.RawRectangle, seat?.RawRectangle, out var bounds) ||
            context.Controls.Where(control => control is { Name: "Health", Kind: "combatant-label", Visible: true, Enabled: true } &&
                control.CombatantIndex == enemy.ControlIndex).ToArray() is not [{ DisplayedHealth: { } label }] ||
            label.Replace(",", "", StringComparison.Ordinal) != FormattableString.Invariant($"{enemy.Health}/{enemy.MaxHealth}"))
            return Task.FromResult<Point?>(null);
        return W101LiveBattleTargetVisuals.ReadHealthLabelAsync(image, client, bounds, enemy.Health.Value, enemy.MaxHealth.Value, ocr, token);
    }

    internal static W101CombatSnapshot? BindPlanning(WizwalkerTarget target, string geometryId, string wizard,
        W101CombatUiContext context, W101VisibleHand hand, Size size, Rectangle client, long treeTicks, long frameTicks)
    {
        if (treeTicks <= 0 || frameTicks <= 0 || Math.Abs(frameTicks - treeTicks) > PairAgeTicks ||
            !new Rectangle(Point.Empty, size).Contains(client) || client.Width <= 0 || client.Height <= 0 ||
            context is not
            {
                DuelCandidates: { Status: "matched", Phase: "planning", Round: > 0 } duel,
                FieldCandidates.Participants: { Length: >= 2 and <= 5 } participants
            } ||
            !W101CombatRuntime.ValidCandidates(context) ||
            participants.SingleOrDefault(p => p.OwnerId == wizard) is not { IsPlayer: true, Health: > 0 } player ||
            participants.Any(p => p.OwnerId != wizard && (p.IsPlayer || p.TeamId == player.TeamId || p.Health is null)) ||
            !duel.ParticipantOwnerIds.ToHashSet(StringComparer.Ordinal).SetEquals(participants.Select(p => p.OwnerId)))
            return null;

        var id = Guid.NewGuid().ToString("N");
        var binding = W101CombatCoachBinding.Bind(context, hand, size, wizard, id, "",
            treeTicks / TimeSpan.TicksPerMillisecond, frameTicks / TimeSpan.TicksPerMillisecond, allowPartial: true);
        if (binding.Frame is null) return null;

        RectangleF Normalize(Rectangle pixel) => new((float)(pixel.X - client.X) / client.Width,
            (float)(pixel.Y - client.Y) / client.Height, (float)pixel.Width / client.Width, (float)pixel.Height / client.Height);
        var controls = new List<W101CombatControl>();
        // Roster positions only corroborate the living wizard. This scope never clicks a combatant.
        var plan = context.Controls.SingleOrDefault(c => c.Kind == "planning-container" && c.Visible == true);
        var self = context.Controls.Single(c => c.Index == player.ControlIndex);
        if (!RelativeSeat(plan?.RawRectangle, self.RawRectangle, out var bounds)) return null;
        controls.Add(new(wizard, wizard, W101CombatControlRole.Self, bounds, Enabled: false, Alive: true));
        foreach (var enemy in participants.Where(participant => participant.OwnerId != wizard && participant.Health > 0))
        {
            var seat = context.Controls.Single(control => control.Index == enemy.ControlIndex);
            if (RelativeSeat(plan?.RawRectangle, seat.RawRectangle, out var enemyBounds))
                controls.Add(new(enemy.OwnerId, enemy.OwnerId, W101CombatControlRole.Enemy, enemyBounds, Enabled: false, Alive: true));
        }
        foreach (var card in binding.Cards)
        {
            var pixel = hand.Cards.Single(c => c.SlotFromRight == card.SlotFromRight).Bounds;
            if (!client.Contains(pixel)) return null;
            controls.Add(new(card.SubjectId, card.SubjectId, W101CombatControlRole.Card, Normalize(pixel), card.Enabled));
        }
        if (hand.Pass is { Width: > 0, Height: > 0 } pass && client.Contains(pass) &&
            context.Controls.Count(c => c is { Name: "Focus", Kind: "button-candidate", Visible: true, Enabled: true }) == 1)
            controls.Add(new("pass", "pass", W101CombatControlRole.Pass, Normalize(pass), Enabled: true));
        if (hand.Flee is { Width: > 0, Height: > 0 } flee && client.Contains(flee) &&
            context.Controls.Count(c => c is { Name: "Flee", Kind: "button-candidate", Visible: true, Enabled: true }) == 1)
            controls.Add(new("flee", "flee", W101CombatControlRole.Flee, Normalize(flee), Enabled: true));
        return new(id, target, duel.DuelId, duel.Round, geometryId, treeTicks, W101CombatPhase.Planning,
            controls.ToArray(), PlayerSubjectId: wizard);
    }

    private static bool RelativeSeat(int[]? field, int[]? seat, out RectangleF normalized)
    {
        normalized = default;
        if (field is not [var x, var y, var r, var b] || seat is not [var sx, var sy, var sr, var sb] ||
            r <= x || b <= y || sx < x || sy < y || sr > r || sb > b || sr <= sx || sb <= sy) return false;
        normalized = RectangleF.FromLTRB((float)(sx - x) / (r - x), (float)(sy - y) / (b - y),
            (float)(sr - x) / (r - x), (float)(sb - y) / (b - y));
        return true;
    }

    internal static Sample? Latest(string path, ref long previousLength, out bool loading)
    {
        loading = false;
        using var stream = new FileStream(path, FileMode.Open, FileAccess.Read, FileShare.ReadWrite);
        if (stream.Length > 4 * 1024 * 1024) throw new InvalidDataException("Battle observation exceeds its trace budget.");
        if (stream.Length == previousLength) return null;
        previousLength = stream.Length;
        using var reader = new StreamReader(stream);
        var text = reader.ReadToEnd();
        var end = text.LastIndexOf('\n');
        if (end < 1) return null;
        foreach (var line in text[..end].Split('\n', StringSplitOptions.RemoveEmptyEntries).Reverse())
        {
            using var json = JsonDocument.Parse(line);
            var item = json.RootElement;
            switch (item.GetProperty("kind").GetString())
            {
                case "loading":
                    if (item.GetProperty("loading").ValueKind == JsonValueKind.False) continue;
                    loading = true;
                    return null;
                case "tree":
                    return item.GetProperty("complete").ValueKind == JsonValueKind.True
                        ? item.Deserialize<Sample>(WizwalkerOperation.Json) : null;
            }
        }
        return null;
    }
}
