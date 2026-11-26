namespace ProjectMaelstrom.Utilities;

internal enum W101JournalRecoveryScene { Unknown, World, Map }

/// <summary>Explicit C → verified profile → close C → Q. Uses screenshots,
/// no game-memory observer, and the shared input lease for the menu pulses.</summary>
internal static class W101QuestJournalVisit
{
    internal static readonly ModuleAction OpenJournal = new("game.quest-journal", "keyboard-pulse", "Q", 40, "w101.quest-journal");
    internal static readonly ModuleAction ToggleMap = new("game.toggle-map-overlay", "keyboard-pulse", "N", 40, "w101.map-overlay");
    internal static readonly ModuleAction TurnForRead = new("game.turn-left", "keyboard-pulse", "A", 60, "w101.navigation");
    internal const string Id = "w101.quest-journal";

    internal static WizardProfile? Identify(PetDanceMenuText text, IReadOnlyList<WizardProfile> profiles)
    {
        var matches = profiles.Where(profile => W101CharacterOperation.StatsMatch(text, profile)).Take(2).ToArray();
        return matches.Length == 1 ? matches[0] : null;
    }

    internal static async Task<PetDanceMenuText> ReadIdentityTextAsync(Bitmap image, PetDanceMenuText text,
        PetDanceMenuOcr reader, CancellationToken token)
    {
        var size = text.ImageSize;
        var levelRow = new RectangleF(size.Width * .2f, size.Height * .12f, size.Width * .42f, size.Height * .2f);
        _ = PetDancePostGameClassifier.Classify(text, out var words);
        if (PetDancePostGameClassifier.UniquePhrase(words, ["LEVEL"], levelRow) is not { } level) return text;

        // The saved character panel places the yellow school title one stripe
        // below the level. Size the rescue from the observed level label.
        var band = Rectangle.FromLTRB((int)Math.Floor(level.Left - level.Height * 5f),
            (int)Math.Floor(level.Bottom + level.Height), (int)Math.Ceiling(level.Right + level.Height * 8f),
            (int)Math.Ceiling(level.Bottom + level.Height * 3.5f));
        band.Intersect(new Rectangle(Point.Empty, size));
        if (band.Width < 1 || band.Height < 1 || image.Size != size) return text;
        var rescue = await reader.ReadRegionAsync(image, band, 4, token, PetDanceTextContrast.YellowText).ConfigureAwait(false);
        var novel = rescue.Where(word => W101CharacterOperation.IsSchoolTitle(word.Text) &&
            words.All(existing => !existing.Text.Equals(word.Text.Trim(), StringComparison.OrdinalIgnoreCase)));
        return text with { Words = [.. text.Words, .. novel] };
    }

    internal static bool JournalHeading(IEnumerable<string> lines) => lines.Any(line =>
        line.Trim().Equals("Quests", StringComparison.OrdinalIgnoreCase) ||
        line.Trim().Equals("Quest Journal", StringComparison.OrdinalIgnoreCase));

    internal static bool FindHudVisible(W101FindPointer catalog, IEnumerable<string> lines)
    {
        foreach (var line in lines)
        {
            var intent = W101QuestIntent.Parse(line);
            if (intent.Action != W101QuestIntentAction.Find || intent.Item is not { } item) continue;
            bool Matches(string label) => item.Equals(label, StringComparison.OrdinalIgnoreCase) ||
                item.Equals($"the {label}", StringComparison.OrdinalIgnoreCase);
            // An OCR misspelling can still establish a readable HUD. Exact area
            // lookup is a separate requirement before showing a catalog pin.
            if (catalog.Quests.Any(quest => Matches(quest.Item) || Matches(quest.Title))) return true;
        }
        return false;
    }

    internal static bool CanOpenFromWorld(W101FindPointer catalog, IEnumerable<string> hud,
        IEnumerable<string> screenLabels, PetDanceMenuText frameText, WizardProfile wizard) =>
        FindHudVisible(catalog, hud) && RecoveryScene(screenLabels, objectiveVisible: true) == W101JournalRecoveryScene.World &&
        !W101CharacterOperation.StatsPanelMayBeOpen(frameText, wizard);

    internal static W101JournalRecoveryScene RecoveryScene(IEnumerable<string> lines, bool objectiveVisible)
    {
        var labels = lines.Select(line => line.Trim()).ToHashSet(StringComparer.OrdinalIgnoreCase);
        if (JournalHeading(labels) || labels.Contains("Monstrology Tome") || labels.Contains("Crown Shop"))
            return W101JournalRecoveryScene.Unknown;
        if (labels.Contains("Zone Map") || labels.Contains("World Map"))
            return W101JournalRecoveryScene.Map;
        if (labels.Contains("Map")) return W101JournalRecoveryScene.Unknown;
        return objectiveVisible || labels.Contains("You are Idle") ? W101JournalRecoveryScene.World : W101JournalRecoveryScene.Unknown;
    }

    internal static async Task<T?> RecoverReadAsync<T>(T start, Func<T, bool> readable, Func<T, bool> world,
        Func<T, bool> map, Func<ModuleAction, T, Task<bool>> pulse, Func<Task<T>> observe) where T : class
    {
        var frame = start;
        for (int attempt = 0; attempt < 2; attempt++)
        {
            if (!world(frame)) return null;
            if (readable(frame)) return frame;
            if (!await pulse(ToggleMap, frame).ConfigureAwait(false)) return null;
            var opened = await observe().ConfigureAwait(false);
            if (!map(opened) || !await pulse(ToggleMap, opened).ConfigureAwait(false)) return null;
            frame = await observe().ConfigureAwait(false);
            if (!world(frame)) return null;
            if (readable(frame)) return frame;
            if (attempt != 0 || !await pulse(TurnForRead, frame).ConfigureAwait(false)) return null;
            frame = await observe().ConfigureAwait(false);
        }
        return null;
    }

    private sealed record ReadFrame(W101ModuleImage Image, bool Readable, W101JournalRecoveryScene Scene);

    internal static PreparedDeckJob Prepare(WizwalkerTarget target, string selection, bool enabled, bool recoverRead = false)
    {
        if (!enabled) throw new InvalidOperationException("Explicitly enable the C and Q journal operation.");
        var files = Directory.Exists(selection) ? Directory.EnumerateFiles(selection, "*.json").Take(65).ToArray() : [selection];
        if (files.Length is < 1 or > 64) throw new InvalidDataException("Choose one wizard profile or a folder of up to 64 profiles.");
        var profiles = files.Select(WizardProfileStore.Load).ToArray();
        var request = new OperationRequest(Guid.NewGuid().ToString("N"), Id, "visual-profile-then-journal-v2", recoverRead ? 55 : 30, true,
            "pid-" + target.ProcessId + "-start-" + target.StartedUtcTicks, new Dictionary<string, string>());
        return new(request, async (context, token) =>
        {
            var window = target.Window;
            // This operation is input-capable only when deliberately invoked via
            // the scheduler. The passive pointer never calls it.
            await using var scope = await W101ControlScope.CreateAsync(context, window, GameWindows.ClientSize(window), token).ConfigureAwait(false);
            var geometry = WindowObserver.GetCaptureSize(window);
            var catalog = W101FindPointer.Bundled();
            var path = Path.Combine(context.Directory, "quest-journal.json");
            var reader = new PetDanceMenuOcr();
            var receipts = new List<RoutineReceipt>();
            W101ModuleImage? recognized = null;
            PetDanceMenuText? recognizedText = null;
            string? disconnectEvidence = null;
            async Task<W101ModuleImage> Capture()
            {
                if (!scope.Ready())
                {
                    // Every call here is between released pulses. Keep the
                    // shared focus budget and acquire a fresh frame after notice.
                    if (!await scope.WaitForFocusAsync(token).ConfigureAwait(false))
                        throw new InvalidOperationException("Journal observation stopped after focus or ownership changed.");
                    await ActionStartNotice.ShowAsync(window, scope.Ready, false, token,
                        pauseAllowed: () => W101ControlScope.FocusWaitAllowed(scope.InspectReadiness()),
                        pauseBudget: () => context.FocusBudget?.Pause()).ConfigureAwait(false);
                }
                return await W101ModuleObserver.CaptureAsync(target, geometry, scope.Ready, token).ConfigureAwait(false);
            }
            async Task<PetDanceMenuText> Stats(W101ModuleImage image)
            {
                if (ReferenceEquals(recognized, image) && recognizedText is { } cached) return cached;
                using var bytes = new MemoryStream(image.Png);
                using var bitmap = new Bitmap(bytes);
                recognizedText = await reader.ReadAsync(bitmap, token).ConfigureAwait(false);
                recognized = image;
                return recognizedText;
            }
            async Task<PetDanceMenuText> IdentityText(W101ModuleImage image)
            {
                var text = await Stats(image).ConfigureAwait(false);
                if (Identify(text, profiles) is not null) return text;
                using var bytes = new MemoryStream(image.Png);
                using var bitmap = new Bitmap(bytes);
                return await ReadIdentityTextAsync(bitmap, text, reader, token).ConfigureAwait(false);
            }
            async Task<bool> Disconnected(W101ModuleImage image)
            {
                if (disconnectEvidence is not null) return true;
                if (!W101DisconnectDialog.IsVisible(await Stats(image).ConfigureAwait(false))) return false;
                disconnectEvidence = Path.Combine(context.Directory, "journal-disconnected.png");
                await File.WriteAllBytesAsync(disconnectEvidence, image.Png, token).ConfigureAwait(false);
                return true;
            }
            async Task<string[]> Lines(W101ModuleImage image, bool hud = false)
            {
                using var bytes = new MemoryStream(image.Png);
                using var bitmap = new Bitmap(bytes);
                return await (hud ? W101FindPointerForm.ReadFindHudAsync(bitmap, catalog) :
                    W101FindPointerForm.ReadQuestLinesAsync(bitmap)).ConfigureAwait(false);
            }
            async Task<string[]> SaveFindHud(W101ModuleImage image, string stage)
            {
                var lines = await Lines(image, hud: true).ConfigureAwait(false);
                await File.WriteAllBytesAsync(Path.Combine(context.Directory, stage + ".png"), image.Png, token).ConfigureAwait(false);
                GameExperiments.WriteAtomic(Path.Combine(context.Directory, stage + ".json"), new { lines });
                return lines;
            }
            bool Fresh(W101ModuleImage image) => scope.Ready() && FrameTimeline.TimestampMs() - image.CapturedMs is >= 0 and <= 2500;
            async Task<bool> Pulse(ModuleAction action, W101ModuleImage before)
            {
                if (await Disconnected(before).ConfigureAwait(false)) return false;
                var proposal = new ModuleDecision("quest-journal", "journal", "verified-menu-step",
                    Guid.NewGuid().ToString("N"), action.ActionId, action);
                var receipt = action == TurnForRead
                    ? await W101NavigationInput.DispatchAsync(proposal, context, request.Target, () => Fresh(before),
                        (key, up) => W101NavigationInput.Send(target, key, up), FrameTimeline.TimestampMs, token, scope.Ready).ConfigureAwait(false)
                    : await W101ModuleInput.DispatchAsync(proposal, context, () => Fresh(before),
                        (key, up) => W101ModuleInput.Send(target, key, up), FrameTimeline.TimestampMs, token, scope.Ready).ConfigureAwait(false);
                receipts.Add(receipt);
                if (!receipt.Accepted || !receipt.InputReleased) return false;
                await Task.Delay(500, token).ConfigureAwait(false);
                return true;
            }
            OperationOutcome Finish(string status, WizardProfile? wizard = null, string[]? journal = null)
            {
                if (disconnectEvidence is not null) status = "Wizard101 showed an inactivity disconnect. Journal visit stopped for user review.";
                GameExperiments.WriteAtomic(path, new
                {
                    status, wizard = wizard is null ? null : new { wizard.Id, wizard.Name, wizard.School }, receipts,
                    journal, find = journal is null ? null : catalog.FromShownText(journal), visiblePageOnly = true, disconnectEvidence
                });
                return new(receipts.Any(receipt => !receipt.InputReleased) ? OperationState.CleanupFailed :
                    journal is not null && disconnectEvidence is null ? OperationState.Completed : OperationState.Failed, status,
                    disconnectEvidence is null ? [path] : [path, disconnectEvidence]);
            }

            async Task<ReadFrame> ClassifyReadFrame(W101ModuleImage image, string? saveStage = null)
            {
                if (await Disconnected(image).ConfigureAwait(false)) return new(image, false, W101JournalRecoveryScene.Unknown);
                var hud = saveStage is null
                    ? await Lines(image, hud: true).ConfigureAwait(false)
                    : await SaveFindHud(image, saveStage).ConfigureAwait(false);
                var labels = await Lines(image).ConfigureAwait(false);
                var objective = FindHudVisible(catalog, hud);
                return new(image, objective, RecoveryScene(labels, objective));
            }

            var current = await ClassifyReadFrame(await Capture().ConfigureAwait(false), "preflight-hud").ConfigureAwait(false);
            if (current.Scene != W101JournalRecoveryScene.World)
                return Finish("A clear world view was not confirmed. No character or journal key sent.");
            if (!current.Readable && recoverRead)
            {
                var recovered = await RecoverReadAsync(current,
                    frame => frame.Readable,
                    frame => frame.Scene == W101JournalRecoveryScene.World && Fresh(frame.Image),
                    frame => frame.Scene == W101JournalRecoveryScene.Map && Fresh(frame.Image),
                    (action, frame) => Pulse(action, frame.Image),
                    async () => await ClassifyReadFrame(await Capture().ConfigureAwait(false)).ConfigureAwait(false)).ConfigureAwait(false);
                if (recovered is null) return Finish("Map-read recovery could not verify a readable world view.");
                current = recovered;
            }
            var world = current.Image;
            if (!current.Readable || !Fresh(world))
                return Finish("The visible Find objective was not confirmed. No character or journal key sent.");
            if (!await Pulse(W101CharacterOperation.CharacterInfo, world).ConfigureAwait(false))
                return Finish("Character menu key was not confirmed.");
            var first = await Capture().ConfigureAwait(false);
            if (await Disconnected(first).ConfigureAwait(false)) return Finish("Character observation stopped.");
            var stats = await IdentityText(first).ConfigureAwait(false);
            await File.WriteAllBytesAsync(Path.Combine(context.Directory, "character-page.png"), first.Png, token).ConfigureAwait(false);
            GameExperiments.WriteAtomic(Path.Combine(context.Directory, "character-ocr.json"), stats);
            var candidate = Identify(stats, profiles);
            if (candidate is null) return Finish("Active wizard did not match one stored profile. Q withheld.");
            var second = await Capture().ConfigureAwait(false);
            if (await Disconnected(second).ConfigureAwait(false)) return Finish("Character confirmation stopped.", candidate);
            if (Identify(await IdentityText(second).ConfigureAwait(false), profiles) != candidate || second.CapturedMs <= first.CapturedMs || !Fresh(second))
                return Finish("Wizard identity did not repeat. Q withheld.");
            if (!await Pulse(W101CharacterOperation.CharacterInfo, second).ConfigureAwait(false))
                return Finish("Character menu close key was not confirmed.", candidate);
            var closed = await Capture().ConfigureAwait(false);
            if (await Disconnected(closed).ConfigureAwait(false)) return Finish("Return to the world stopped.", candidate);
            var closedHud = await SaveFindHud(closed, "closed-character-hud").ConfigureAwait(false);
            var closedLabels = await Lines(closed).ConfigureAwait(false);
            if (!CanOpenFromWorld(catalog, closedHud, closedLabels, await Stats(closed).ConfigureAwait(false), candidate) || !Fresh(closed))
                return Finish("Could not confirm a clear view of the objective after closing the character panel. Q withheld.", candidate);
            if (!await Pulse(OpenJournal, closed).ConfigureAwait(false))
                return Finish("Quest journal key was not confirmed.", candidate);
            var open = await Capture().ConfigureAwait(false);
            if (await Disconnected(open).ConfigureAwait(false)) return Finish("Journal observation stopped.", candidate);
            var journal = await Lines(open).ConfigureAwait(false);
            await File.WriteAllBytesAsync(Path.Combine(context.Directory, "journal-page.png"), open.Png, token).ConfigureAwait(false);
            GameExperiments.WriteAtomic(Path.Combine(context.Directory, "journal-ocr.json"), new { lines = journal });
            return JournalHeading(journal) && Fresh(open)
                ? Finish("Active wizard verified and visible journal page read.", candidate, journal)
                : Finish("The journal heading was not confirmed. No further keys sent.", candidate);
        });
    }
}
