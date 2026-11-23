using System.Diagnostics;
using System.Globalization;
using System.Text.Json;
using ProjectMaelstrom.Utilities.Capture;

namespace ProjectMaelstrom.Utilities;

/// <summary>One Fire Dragon input in a named, already-started solo duel.
/// Retains damage observations separately from a proved spell outcome.</summary>
internal static class W101SoloCastPilot
{
    internal const string Id = "w101.solo-cast-pilot";
    private const uint FireDragon = 921541606;
    internal sealed record Read(long StatesObservedUtcTicks, W101CombatUiContext CombatContext);
    private sealed record Cast(Read Sample, uint SpellId, RectangleF ScreenFraction, Rectangle ClientBounds);

    private static Read? Latest(string path)
    {
        if (!File.Exists(path)) return null;
        using var file = new FileStream(path, FileMode.Open, FileAccess.Read, FileShare.ReadWrite);
        if (file.Length > 4 * 1024 * 1024) throw new InvalidDataException("Cast pilot trace exceeds its budget.");
        using var reader = new StreamReader(file);
        var all = reader.ReadToEnd();
        var end = all.LastIndexOf('\n');
        if (end < 1) return null;
        foreach (var line in all[..end].Split('\n', StringSplitOptions.RemoveEmptyEntries).Reverse())
        {
            using var json = JsonDocument.Parse(line);
            var node = json.RootElement;
            if (node.GetProperty("kind").GetString() == "loading")
            {
                if (node.GetProperty("loading").ValueKind != JsonValueKind.False) return null;
                continue;
            }
            if (node.GetProperty("kind").GetString() != "tree" || !node.GetProperty("complete").GetBoolean() ||
                node.GetProperty("combatContext").ValueKind != JsonValueKind.Object) return null;
            return node.Deserialize<Read>(WizwalkerOperation.Json);
        }
        return null;
    }

    internal static bool NamedSolo(Read sample, string wizard, string duel)
    {
        var combat = sample.CombatContext;
        if (combat is not { DuelCandidates: { Status: "matched", DuelId: var current, ParticipantOwnerIds.Length: 3 },
                FieldCandidates.Participants: { Length: 3 } members } || current != duel ||
            !W101CombatRuntime.ValidCandidates(combat)) return false;
        var self = members.SingleOrDefault(member => member.OwnerId == wizard && member.IsPlayer);
        return self is { Health: > 0 } && members.Where(member => member.OwnerId != wizard)
            .All(member => !member.IsPlayer && member.TeamId != self.TeamId && member.Health is not null);
    }

    private static Cast? Bind(Read sample, string wizard, string duel, Bitmap image, long capturedUtcTicks,
        Rectangle relativeClient, Action<string> record)
    {
        if (!NamedSolo(sample, wizard, duel) || sample.CombatContext.FieldCandidates!.Participants.Any(member => member.Health is not > 0))
        { record("solo-enemies-or-wizard-unconfirmed"); return null; }
        var hand = W101CombatHandPlacement.Read(image);
        var joined = W101CombatCoachBinding.Bind(sample.CombatContext, hand, image.Size, wizard, "live-pilot",
            "", sample.StatesObservedUtcTicks / TimeSpan.TicksPerMillisecond, capturedUtcTicks / TimeSpan.TicksPerMillisecond);
        if (joined.Frame is null) { record(joined.State + ":" + hand.State); return null; }
        var cards = sample.CombatContext.FieldCandidates.Cards;
        var qualified = cards.Where(card => card is { TemplateId: FireDragon, TemplateName: "Fire Dragon", CastableCandidate: true,
            GrayedCandidate: false, CheckedCandidate: false, Treasure: false, EnchantmentId: 0 } &&
            card.Effects is [{ EffectType: 1, Parameter: > 0, Target: 5 }, { EffectType: 76, Parameter: > 0, Target: 5 }])
            .Select(card => "spell:" + card.SpellId.ToString(CultureInfo.InvariantCulture)).ToHashSet(StringComparer.Ordinal);
        var card = joined.Cards.FirstOrDefault(card => card.Enabled && qualified.Contains(card.SubjectId));
        if (card is null) { record("enabled-fire-dragon-unavailable"); return null; }
        var marker = hand.Cards.Single(box => box.SlotFromRight == card.SlotFromRight).Bounds;
        if (!relativeClient.Contains(marker)) { record("card-outside-client"); return null; }
        record("fire-dragon-slot-confirmed");
        var instance = uint.Parse(card.SubjectId.AsSpan(6), CultureInfo.InvariantCulture);
        return new(sample, instance, new((float)(marker.X - relativeClient.X) / relativeClient.Width,
            (float)(marker.Y - relativeClient.Y) / relativeClient.Height, (float)marker.Width / relativeClient.Width,
            (float)marker.Height / relativeClient.Height), relativeClient);
    }

    internal static async Task<OperationOutcome> RunOwnedAsync(OperationContext owner, WizwalkerTarget target, WizwalkerLaunch launch,
        string wizard, string duel, CancellationToken token)
    {
        var report = Path.Combine(owner.Directory, "solo-cast.json");
        var directory = Path.Combine(owner.Directory, "cast-watch");
        Directory.CreateDirectory(directory);
        var trace = Path.Combine(directory, "ui-observations.jsonl");
        var size = GameWindows.ClientSize(target.Window);
        await using var scope = await W101ControlScope.CreateAsync(owner, target.Window, size, token, resumable: true).ConfigureAwait(false);
        var captureSize = WindowObserver.GetCaptureSize(target.Window);
        var watch = W101UiTreeOperation.WatchOwnedAsync(owner with { Directory = directory }, target, launch, token,
            includeCombatContext: true, durationSeconds: 60);
        var clock = Stopwatch.StartNew();
        Cast? chosen = null;
        RoutineReceipt? input = null;
        Read? after = null;
        OperationOutcome cleanup;
        var diagnostics = new Dictionary<string, int>(StringComparer.Ordinal);
        void Record(string reason) => diagnostics[reason] = diagnostics.GetValueOrDefault(reason) + 1;
        string reason = "fresh-enabled-fire-dragon-with-verified-geometry-unavailable";
        try
        {
            long attemptedSample = 0;
            while (!watch.IsCompleted && scope.Ready() && clock.Elapsed.TotalSeconds < 48 && input is null)
            {
                token.ThrowIfCancellationRequested();
                var sample = Latest(trace);
                if (sample is not null && sample.StatesObservedUtcTicks > attemptedSample &&
                    DateTime.UtcNow.Ticks - sample.StatesObservedUtcTicks is >= 0 and <= 1_500_000 &&
                    sample.CombatContext is { HandVisible: true, DuelCandidates.Phase: "planning" } &&
                    W101CombatShimmerLive.TryBounds(target.Window, out var window, out var client) &&
                    client.Size == size && window.Size == captureSize)
                {
                    attemptedSample = sample.StatesObservedUtcTicks;
                    var relative = new Rectangle(client.X - window.X, client.Y - window.Y, client.Width, client.Height);
                    using var bitmap = CaptureProvider.Default.CaptureRegion(window);
                    var frameUtc = DateTime.UtcNow.Ticks;
                    if (scope.Ready() && W101CombatShimmerLive.TryBounds(target.Window, out var afterWindow, out var afterClient) &&
                        afterWindow == window && afterClient == client)
                        chosen = Bind(sample, wizard, duel, bitmap, frameUtc, relative, Record);
                    else Record("foreground-changed-during-capture");
                    if (chosen is { } cast)
                    {
                        bool Ready() => scope.Ready() && DateTime.UtcNow.Ticks - sample.StatesObservedUtcTicks is >= 0 and <= 7_500_000 &&
                            W101CombatShimmerLive.TryBounds(target.Window, out var currentWindow, out var currentClient) &&
                            currentWindow == window && currentClient == client &&
                            Latest(trace)?.StatesObservedUtcTicks == sample.StatesObservedUtcTicks;
                        if (!Ready()) { Record("slot-became-stale-before-dispatch"); chosen = null; continue; }
                        var subject = $"spell:{cast.SpellId}";
                        var control = new W101CombatControl(subject, subject, W101CombatControlRole.Card, cast.ScreenFraction, true);
                        var dispatch = new W101CombatDispatch(Guid.NewGuid().ToString("N"), W101CombatTurnOperation.SelectCard,
                            $"sample:{sample.StatesObservedUtcTicks}", "verified-solo-client", control);
                        input = await W101CombatInput.ForAddressedWindow(target, dispatch.GeometryId, size, FrameTimeline.TimestampMs)
                            .DispatchAsync(dispatch, owner, Ready, token).ConfigureAwait(false);
                        reason = input.Accepted ? "fire-dragon-click-released-outcome-pending" : "fire-dragon-click-unconfirmed";
                    }
                }
                await Task.Delay(45, token).ConfigureAwait(false);
            }
            while (input is { Accepted: true, InputReleased: true } && chosen is { } cast &&
                !watch.IsCompleted && clock.Elapsed.TotalSeconds < 58)
            {
                var sample = Latest(trace);
                if (sample is not null && NamedSolo(sample, wizard, duel) &&
                    sample.CombatContext.DuelCandidates!.Round > cast.Sample.CombatContext.DuelCandidates!.Round)
                { after = sample; reason = "later-round-observed-after-fire-dragon-input"; break; }
                await Task.Delay(120, token).ConfigureAwait(false);
            }
        }
        finally
        {
            await File.WriteAllTextAsync(Path.Combine(directory, "stop.request"), "stop").ConfigureAwait(false);
            cleanup = await watch.ConfigureAwait(false);
        }
        var state = owner.Input?.RecoveryRequired == true || cleanup.State == OperationState.CleanupFailed
            ? OperationState.CleanupFailed : OperationState.Unknown;
        GameExperiments.WriteAtomic(report, new { schemaVersion = 1, duel, wizard, chosen, input, after, reason, diagnostics, cleanup, state });
        return new(state, reason, [report]);
    }
}
