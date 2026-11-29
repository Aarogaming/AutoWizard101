using System.Text.Json;

namespace ProjectMaelstrom.Utilities;

/// <summary>Advisory-only consumer of an owned UI-tree receipt. Has no actuator or deck dispatcher.</summary>
internal static class W101AdvisoryWatch
{
    private sealed record Pick(WizwalkerTarget Target, string Wizard, string Duel, int Round, uint Instance, uint[] Hand, long Ticks);
    private static Pick? _lastPick;

    internal static bool Paired(long tree, long frame) =>
        tree > 0 && frame >= tree && frame - tree <= 150 * TimeSpan.TicksPerMillisecond;

    internal static async Task PairWhileReadingAsync(Task worker, string directory, WizwalkerTarget target, CancellationToken token)
    {
        var trace = Path.Combine(directory, "ui-observations.jsonl");
        long length = -1;
        bool Ready() => !worker.IsCompleted && !token.IsCancellationRequested && GameWindows.IsCurrent(target.Window);
        try
        {
            while (Ready())
            {
                if (File.Exists(trace) && W101LiveBattleReading.Latest(trace, ref length, out _) is
                    { CombatContext: { PlanningVisible: true, HandVisible: true } } &&
                    W101CombatShimmerLive.TryBounds(target.Window, out var bounds, out _))
                {
                    using var capture = CancellationTokenSource.CreateLinkedTokenSource(token);
                    capture.CancelAfter(TimeSpan.FromSeconds(2));
                    var saved = await W101ModuleObserver.ReadCapturedFrameAsync(target, bounds.Size, Ready, (image, stamp, ct) =>
                    {
                        var frame = DateTime.UtcNow.Ticks - (long)((FrameTimeline.TimestampMs() - stamp) * TimeSpan.TicksPerMillisecond);
                        long frameTraceLength = -1;
                        var sample = W101LiveBattleReading.Latest(trace, ref frameTraceLength, out var loading);
                        if (sample is null || !Ready() || loading || !Paired(sample.StatesObservedUtcTicks, frame) ||
                            sample.CombatContext is not { PlanningVisible: true, HandVisible: true }) return Task.FromResult(false);
                        var slots = W101CombatHandPlacement.Read(image, advisory: true, readPrompt: true);
                        image.Save(Path.Combine(directory, "planning.png"), System.Drawing.Imaging.ImageFormat.Png);
                        var hand = sample.CombatContext;
                        var pick = Volatile.Read(ref _lastPick);
                        if (pick?.Target == target && sample.StatesObservedUtcTicks >= pick.Ticks &&
                            frame - pick.Ticks < TimeSpan.FromSeconds(10).Ticks &&
                            hand.DuelCandidates is { Status: "matched", Phase: "planning" } turn &&
                            turn.Round == pick.Round && turn.DuelId == pick.Duel &&
                            hand.FieldCandidates is { } fields && fields.Cards.Select(c => c.SpellId).Order().SequenceEqual(pick.Hand))
                        {
                            hand = hand with { ScreenPrompt = W101CombatSelectionPrompt.Pair(slots.SelectionMode, hand,
                                pick.Wizard, sample.StatesObservedUtcTicks, frame) };
                            var binding = W101CombatCoachBinding.Bind(hand, slots, image.Size, pick.Wizard,
                                sample.StatesObservedUtcTicks.ToString(), GameExperiments.Digest(Path.Combine(directory, "planning.png")),
                                sample.StatesObservedUtcTicks / 10000, frame / 10000, allowHover: true, recordedReview: true);
                            var card = binding.Cards.FirstOrDefault(c => c.Enabled && c.SubjectId == $"spell:{pick.Instance}");
                            if (card != null && binding.Cards.Length == pick.Hand.Length &&
                                W101CombatShimmerLive.TryBounds(target.Window, out var window, out var client) && window == bounds)
                                W101CombatShimmerLive.ShowBound(target.Window, window, client, stamp, slots, card.SlotFromRight,
                                    directory, pick.Instance);
                        }

                        GameExperiments.WriteAtomic(Path.Combine(directory, "planning-pair.json"),
                            new { target, frameUtcTicks = frame, sample, slots, source = "window-capture-and-ui-tree", dispatch = false });
                        return Task.FromResult(true);
                    }, capture.Token);
                    if (saved) return;
                }
                await Task.Delay(30, token);
            }
        }
        catch (OperationCanceledException) { }
        catch (Exception ex) when (ex is IOException or JsonException or InvalidOperationException or System.Runtime.InteropServices.ExternalException)
        {
            GameExperiments.WriteAtomic(Path.Combine(directory, "planning-pair-error.json"), new { error = ex.GetType().Name });
        }
    }

    internal static object Gap(W101UiTreeResult reading, string source)
    {
            var candidates = reading.CombatContext?.FieldCandidates;
            return new { state = "waiting-for-duel-and-card-evidence", source, reading.StatesObservedUtcTicks,
                build = reading.Target?.ImageSha256, layout = candidates?.LayoutId, cards = candidates?.Cards.Length,
                participants = candidates?.Participants.Length, round = reading.CombatContext?.DuelCandidates?.Round,
                rejected = candidates?.Rejected.GroupBy(r => new { r.Kind, r.Reason }).Select(g => new { g.Key.Kind, g.Key.Reason, count = g.Count() }),
                dispatch = false };
    }

    internal static async Task<object> ReviewAsync(WizwalkerTarget target, W101UiTreeResult reading, string directory, CancellationToken token)
    {
        var now = DateTime.UtcNow.Ticks;
        const string source = "reviewed-w101-ui-tree";
        object State(string state) => new { state, source, reading.StatesObservedUtcTicks };
        if (!JobDeckHost.ObservationReady(target, reading, now)) return State("waiting-for-fresh-live-observation");
        if (reading.CombatContext is not { PlanningVisible: true, HandVisible: true } hand)
            return State("waiting-for-planning-hand");
        if (!W101UiTreeOperation.ValidCombatContext(reading, true, now, advisory: true) ||
            hand.DuelCandidates is not { Status: "matched", Phase: "planning", DuelId: { Length: > 0 } duel, Round: > 0 } turn ||
            hand.FieldCandidates is not { Cards.Length: > 0 } fields)
        {
            var gap = Gap(reading, source);
            GameExperiments.WriteAtomic(Path.Combine(directory, "coach-report.json"), gap);
            return gap;
        }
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
        Volatile.Write(ref _lastPick, card is null ? null : new(target, self.OwnerId, duel, turn.Round.Value,
            card.SpellId, fields.Cards.Select(c => c.SpellId).Order().ToArray(), reading.StatesObservedUtcTicks));
        var result = new { state = card == null ? "advice-withheld" : "observed-hand-advice", source, reading.StatesObservedUtcTicks,
            duel, turn.Round, wizard = self.OwnerId, spell = card?.TemplateName, instance = card?.SpellId,
            target = card == null ? null : play?.Target, dispatch = false };
        GameExperiments.WriteAtomic(Path.Combine(directory, "coach-report.json"), result);
        return result;
    }
}
