using System.Diagnostics;
using System.Text.Json;

namespace ProjectMaelstrom.Utilities;

/// <summary>One forward approach to a deliberately selected encounter. The
/// combat observer is owned by the same scheduler lease as the movement.</summary>
internal static class W101CombatEntry
{
    private const string Id = "w101.combat-entry";
    private const string Version = "w101-solo-cast-pilot-v1";
    internal const string StandaloneEntryBlocked = "Combat entry requires a live Battle runner that can take the encounter through its outcome and recovery.";
    private const int MaximumPulses = 12;
    internal sealed record Sample(long UtcTicks, bool Outside, bool NativeIdle, bool MenuOnly, bool CombatVisible, int? PlanningRound);

    internal static Sample? ParseLine(string line, Sample? previous)
    {
        using var json = JsonDocument.Parse(line);
        var node = json.RootElement;
        if (!node.TryGetProperty("kind", out var kind)) return null;
        if (kind.GetString() == "loading")
            return node.TryGetProperty("loading", out var loading) && loading.ValueKind == JsonValueKind.False ? previous : null;
        if (kind.GetString() != "tree" || !node.GetProperty("complete").GetBoolean() ||
            node.GetProperty("combatContext").ValueKind != JsonValueKind.Object)
            return null;
        var context = node.GetProperty("combatContext").Deserialize<W101CombatUiContext>(WizwalkerOperation.Json);
        if (context is not { SchemaVersion: 1, PlanningVisible: not null, HandVisible: not null, Controls: not null }) return null;
        var combat = context.PlanningVisible == true || context.HandVisible == true ||
            context.Controls.Any(control => control?.Kind == "combatant-container");
        var states = node.GetProperty("states");
        var unblocked = !combat && states.GetProperty("menu").ValueKind == JsonValueKind.False &&
            states.GetProperty("dialogue").ValueKind == JsonValueKind.False;
        var round = context is { HandVisible: true, DuelCandidates: { Status: "matched", Phase: "planning", Round: > 0 } duel } &&
            context.Controls.All(control => control is not null) &&
            W101CombatRuntime.ValidCandidates(context) ? duel.Round : null;
        return new(node.GetProperty("statesObservedUtcTicks").GetInt64(),
            unblocked && states.GetProperty("nativeIdle").ValueKind == JsonValueKind.False,
            unblocked && states.GetProperty("nativeIdle").ValueKind == JsonValueKind.True,
            !combat && states.GetProperty("menu").ValueKind == JsonValueKind.True &&
            states.GetProperty("dialogue").ValueKind == JsonValueKind.False, combat, round);
    }

    private static Sample? ReadTrace(string path)
    {
        if (!File.Exists(path)) return null;
        using var stream = new FileStream(path, FileMode.Open, FileAccess.Read, FileShare.ReadWrite);
        if (stream.Length > 4 * 1024 * 1024) throw new InvalidDataException("Combat entry trace exceeds its budget.");
        using var reader = new StreamReader(stream);
        var text = reader.ReadToEnd();
        var end = text.LastIndexOf('\n');
        if (end < 0) return null;
        Sample? result = null;
        foreach (var line in text[..end].Split('\n', StringSplitOptions.RemoveEmptyEntries))
            result = ParseLine(line, result);
        return result;
    }

    private static bool Fresh(Sample? current, long now) => current is { UtcTicks: > 0 } &&
        now - current.UtcTicks is >= 0 and <= 20_000_000;

    internal static bool CanMove(Sample? current, bool firstPulse, bool visibleIdle, double imageAgeMs, long now) =>
        Fresh(current, now) && (current!.Outside ||
            firstPulse && (current.NativeIdle || current.MenuOnly && visibleIdle && imageAgeMs is >= 0 and <= 4000));

    internal static bool GraphicsOptions(Size size, IReadOnlyList<PetDanceMenuWord> words)
    {
        var panel = RectangleF.FromLTRB(size.Width * .32f, size.Height * .18f, size.Width * .68f, size.Height * .59f);
        RectangleF? Single(string label) => words.Where(word => panel.Contains(word.Bounds) &&
            string.Concat(word.Text.Where(char.IsLetter)).Equals(label, StringComparison.OrdinalIgnoreCase)).ToArray() is [var word]
            ? word.Bounds : null;
        return Single("GRAPHICS") is { } heading && Single("RESOLUTION") is { } resolution &&
            Single("FULLSCREEN") is { } fullscreen && heading.Bottom < resolution.Top &&
            resolution.Bottom < fullscreen.Top && Math.Abs(resolution.Left - fullscreen.Left) <= size.Width * .03f;
    }

    internal static async Task<bool> ReadGraphicsOptionsAsync(Bitmap image, CancellationToken token)
    {
        using var limit = CancellationTokenSource.CreateLinkedTokenSource(token);
        limit.CancelAfter(TimeSpan.FromSeconds(3));
        var panel = Rectangle.FromLTRB(image.Width * 32 / 100, image.Height * 18 / 100,
            image.Width * 68 / 100, image.Height * 59 / 100);
        var words = await MaelstromVision.ReadTextRegionAsync(image, panel, 2, limit.Token,
                pixels => PetDanceMenuOcrContrast.Apply(pixels, PetDanceTextContrast.BlackInk))
            .ConfigureAwait(false);
        return GraphicsOptions(image.Size, words);
    }

    internal static bool MatchesReviewedGraphics(Bitmap frame, Bitmap reviewed)
    {
        if (frame.Size != reviewed.Size) return false;
        // Opaque label patches only. Values, buttons and the world behind the menu can change.
        RectangleF[] regions = [new(.452f, .227f, .075f, .03f), new(.359f, .361f, .105f, .03f),
            new(.359f, .404f, .105f, .03f)];
        for (var index = 0; index < regions.Length; index++)
        {
            var region = regions[index];
            var bounds = Rectangle.Round(new(region.X * frame.Width, region.Y * frame.Height,
                region.Width * frame.Width, region.Height * frame.Height));
            int dark = 0, light = 0, difference = 0, compared = 0;
            for (var y = bounds.Top; y < bounds.Bottom; y += 3)
                for (var x = bounds.Left; x < bounds.Right; x += 3)
                {
                    var a = frame.GetPixel(x, y);
                    var b = reviewed.GetPixel(x, y);
                    if (b.R < 70 && b.G < 70 && b.B < 70) dark++;
                    if (b.R > 150 && b.G > 115) light++;
                    if (Math.Abs(a.R - b.R) + Math.Abs(a.G - b.G) + Math.Abs(a.B - b.B) > 50) difference++;
                    compared++;
                }
            // The top plaque borders the animated foreground. The two interior labels must be much closer.
            if (compared < 100 || dark * 20 < compared || light * 4 < compared ||
                (double)difference / compared > (index == 0 ? .12 : .05))
                return false;
        }
        return true;
    }

    internal static async Task<bool> RunSoloPilotAsync(GameWindow window, string workspace, string output,
        string? soloWizard, string? soloDuel)
    {
        if (string.IsNullOrWhiteSpace(soloWizard) || string.IsNullOrWhiteSpace(soloDuel))
            throw new InvalidOperationException(StandaloneEntryBlocked);
        if (Directory.Exists(output) || File.Exists(output)) throw new IOException("Choose a new solo cast folder.");
        var target = WizwalkerTarget.FromWindow(window);
        var launch = WizwalkerLaunch.FromWorkspace(workspace) with { Worker = Path.Combine(workspace, "tools", "w101_ui_tree.py") };
        var admitted = W101NavigationProbe.Prepare(new(target, true), launch, true, "W", 300).Request;
        var pins = admitted.Pins.ToDictionary(pair => pair.Key, pair => pair.Value, StringComparer.OrdinalIgnoreCase);
        foreach (var (name, hash) in new[] { ("w101_combat_reader.py", W101CombatRuntime.FieldReaderSha256),
            ("w101_duel_reader.py", W101CombatRuntime.DuelReaderSha256) })
        {
            var path = Path.GetFullPath(Path.Combine(workspace, "tools", name));
            if (GameExperiments.Digest(path) != hash) throw new InvalidDataException("The reviewed combat reader changed.");
            pins[path] = hash;
        }
        var request = admitted with { Operation = W101SoloCastPilot.Id,
            Version = Version, TimeoutSeconds = 90, Pins = pins, PersistentFocusWait = true };
        await using var scheduler = new OperationScheduler(output);
        var result = await scheduler.Submit(request, (context, token) =>
            W101SoloCastPilot.RunOwnedAsync(context, target, launch, soloWizard, soloDuel, token))
            .Completion.ConfigureAwait(false);
        GameExperiments.WriteAtomic(Path.Combine(output, "entry-receipt.json"), result);
        return result.State == OperationState.Completed;
    }

    /// <summary>Approach stage for a live battle owner that will continue through outcome and recovery.
    /// Standalone CLI admission is closed while that owner is unavailable.</summary>
    internal static async Task<OperationOutcome> RunOwnedApproachAsync(OperationContext owner, WizwalkerTarget target,
        WizwalkerLaunch launch, string objective, string? reviewedGraphics, CancellationToken token)
    {
        var path = Path.Combine(owner.Directory, "combat-entry.json");
        var pulses = new List<RoutineReceipt>();
        RoutineReceipt? closedOptions = null;
        bool foregroundWakePulse = false;
        OperationOutcome? observer = null;
        Sample? sample = null;
        Sample? lastSample = null;
        int? round = null;
        bool combatSeen = false;
        var reason = "combat-entry-incomplete";
        OperationOutcome Report()
        {
            var state = owner.Input?.RecoveryRequired == true || observer?.State == OperationState.CleanupFailed
                ? OperationState.CleanupFailed : token.IsCancellationRequested ? OperationState.Cancelled :
                round is not null && pulses.All(pulse => pulse.InputReleased) ? OperationState.Completed : OperationState.Unknown;
            GameExperiments.WriteAtomic(path, new { schemaVersion = 1, reason, state, objective,
                pulses, closedOptions, foregroundWakePulse, combatSeen, round, lastSample, observer, castInputSent = false });
            return new(state, reason, [path]);
        }

        var clientSize = GameWindows.ClientSize(target.Window);
        await using var scope = await W101ControlScope.CreateAsync(owner, target.Window, clientSize,
            token, resumable: true).ConfigureAwait(false);
        var keyboard = new WindowsDodgeKeySink(scope.Tag);
        var geometry = WindowObserver.GetCaptureSize(target.Window);
        var binding = new RoutineBinding(owner.Request.Target, $"capture-{geometry.Width}x{geometry.Height}", Id + "." + owner.Request.Id);
        var opening = await W101ModuleObserver.ReadAsync(owner, target, launch, 0, binding, geometry, scope.Ready, token).ConfigureAwait(false);
        var first = opening.Sample.Reading;
        var confirmedIdlePixels = opening.Recognition is { Scene: "NativeIdle", Frame.TextOrigin: "local-windows-ocr", Controls.Length: 0 };
        if (first is not { Status: "observed", Loading: false, CleanupConfirmed: true, HookRestored: true } ||
            first.StableQuestContext?.ObjectiveText != objective || first.StableStates.GetValueOrDefault("nativeIdle") is null ||
            first.StableStates.GetValueOrDefault("dialogue") != false || first.StableStates.GetValueOrDefault("menu") is null)
        { reason = "starting-overworld-or-quest-unconfirmed"; return Report(); }

        if (first.StableStates.GetValueOrDefault("menu") == true && !confirmedIdlePixels)
        {
            using var reference = reviewedGraphics is null ? null : new Bitmap(reviewedGraphics);
            var menu = await W101ModuleObserver.ReadCapturedFrameAsync(target, geometry, scope.Ready, async (bitmap, stamp, ct) =>
                (Recognized: reference is not null && MatchesReviewedGraphics(bitmap, reference) ||
                    await ReadGraphicsOptionsAsync(bitmap, ct).ConfigureAwait(false), Stamp: stamp), token).ConfigureAwait(false);
            bool CloseReady() => menu.Recognized && FrameTimeline.TimestampMs() - menu.Stamp is >= 0 and <= 1500 && scope.Ready();
            if (!CloseReady()) { reason = "open-options-not-visually-confirmed"; return Report(); }
            var close = W101IdleCycle.CloseMenu;
            var decision = new ModuleDecision(Id, "close-options", "graphics-options-confirmed", Guid.NewGuid().ToString("N"), close.ActionId, close);
            closedOptions = await W101ModuleInput.DispatchAsync(decision, owner, CloseReady,
                (key, release) => W101ModuleInput.Send(target, key, release), FrameTimeline.TimestampMs, token, scope.Ready).ConfigureAwait(false);
            if (closedOptions is not { Accepted: true, InputReleased: true })
            { reason = "close-options-delivery-unconfirmed"; return Report(); }
        }

        var directory = Path.Combine(owner.Directory, "combat-watch");
        Directory.CreateDirectory(directory);
        var trace = Path.Combine(directory, "ui-observations.jsonl");
        var watch = W101UiTreeOperation.WatchOwnedAsync(owner with { Directory = directory }, target, launch, token, includeCombatContext: true);
        var clock = Stopwatch.StartNew();
        Task<RoutineReceipt>? moving = null;
        bool approachInterrupted = false;
        long lastPressRead = 0;
        bool MovementReady(bool allowIdle)
        {
            var current = Volatile.Read(ref sample);
            var videoAge = FrameTimeline.TimestampMs() - opening.Recognition.Frame.CapturedMs;
            return scope.Ready() && CanMove(current, allowIdle, confirmedIdlePixels, videoAge, DateTime.UtcNow.Ticks);
        }
        try
        {
            while (clock.Elapsed.TotalSeconds < 25 && !watch.IsCompleted)
            {
                token.ThrowIfCancellationRequested();
                var current = ReadTrace(trace);
                Volatile.Write(ref sample, current);
                lastSample = current;
                var fresh = Fresh(current, DateTime.UtcNow.Ticks);
                if (fresh && current!.CombatVisible) combatSeen = true;
                if (lastPressRead != 0 && (!fresh ||
                    current!.UtcTicks > lastPressRead && current is not { Outside: true } and not { NativeIdle: true }))
                    approachInterrupted = true;
                if (moving is { IsCompleted: true })
                {
                    var receipt = await moving.ConfigureAwait(false);
                    pulses.Add(receipt);
                    moving = null;
                    if (!receipt.InputReleased) { reason = "forward-release-unconfirmed"; break; }
                    if (!receipt.Accepted && !combatSeen && !scope.CanWaitForFocus())
                    { reason = "movement-interrupted"; break; }
                }
                if (moving is null && fresh && current!.PlanningRound is { } planningRound)
                { round = planningRound; reason = "combat-planning-observed-movement-released"; break; }
                var firstPulse = lastPressRead == 0;
                if (moving is null && !combatSeen && !approachInterrupted && pulses.Count < MaximumPulses &&
                    current is { UtcTicks: var stamp } && stamp > lastPressRead && MovementReady(firstPulse))
                {
                    lastPressRead = stamp;
                    var action = new ModuleAction("game.move-forward", "keyboard-pulse", "W", 300, "w101.navigation");
                    var choice = new ModuleDecision(Id, "approach", "fresh-overworld", Guid.NewGuid().ToString("N"), action.ActionId, action);
                    bool foregroundPressAttempted = false;
                    bool Send(string key, bool release)
                    {
                        if (release)
                        {
                            if (foregroundPressAttempted) keyboard.KeyUp(key);
                        }
                        else
                        {
                            if (!MovementReady(firstPulse) || !keyboard.Ready(target.Window, clientSize)) return false;
                            foregroundPressAttempted = true;
                            keyboard.KeyDown(key);
                            foregroundWakePulse |= firstPulse && !current.Outside;
                        }
                        return true;
                    }
                    moving = W101NavigationInput.DispatchAsync(choice, owner, owner.Request.Target, () => MovementReady(firstPulse),
                        Send, FrameTimeline.TimestampMs, token);
                }
                if (!scope.Ready() && !scope.CanWaitForFocus()) { reason = "control-interrupted"; break; }
                await Task.Delay(85, token).ConfigureAwait(false);
            }
        }
        finally
        {
            Volatile.Write(ref sample, null);
            try { if (moving is not null) pulses.Add(await moving.ConfigureAwait(false)); }
            finally
            {
                await File.WriteAllTextAsync(Path.Combine(directory, "stop.request"), "stop").ConfigureAwait(false);
                observer = await watch.ConfigureAwait(false);
            }
        }
        if (reason == "combat-entry-incomplete")
            reason = combatSeen ? "combat-seen-planning-hand-unconfirmed" :
                pulses.Count == 0 ? "forward-input-not-admitted" :
                lastSample?.MenuOnly == true ? "forward-released-menu-state-persists" : "forward-released-combat-not-observed";
        return Report();
    }
}
