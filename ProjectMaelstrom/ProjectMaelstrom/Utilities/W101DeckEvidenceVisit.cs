using System.Security.Cryptography;
using System.Text;
using System.Text.Json;
using ProjectMaelstrom.Utilities.Capture;

namespace ProjectMaelstrom.Utilities;

/// <summary>Captures the spellbook under the visit's existing owner. The
/// resulting picture is evidence for review, with no deck selection or combat input.</summary>
internal static class W101DeckEvidenceVisit
{
    internal const string Id = "w101.deck-evidence";
    internal static readonly ModuleAction ToggleDeck = new("game.toggle-spell-deck", "keyboard-pulse", "P", 40, "w101.spellbook.deck");
    internal enum BookState { Unknown, Closed, Open }

    internal static async Task<OperationOutcome> RunAsync(OperationContext owner, WizwalkerTarget target,
        WizwalkerLaunch launch, W101ControlScope scope, string characterKey, CancellationToken token)
    {
        var geometry = WindowObserver.GetCaptureSize(target.Window);
        var report = Path.Combine(owner.Directory, "deck-evidence.json");
        var artifacts = new List<string> { report };
        RoutineReceipt? opened = null, closed = null;
        string? imageSha256 = null;
        string? frameIssue = null;
        var bookClosed = false;
        var nativeIdleVerified = false;
        OperationOutcome Result(OperationState state, string reason)
        {
            GameExperiments.WriteAtomic(report, new { schemaVersion = 1, operationId = owner.Request.Id, reason,
                opened, closed, imageSha256, frameIssue, bookClosed, nativeIdleVerified, equippedDeckVerified = false });
            return new(state, reason, [.. artifacts]);
        }

        string? startingZone = null;
        bool Fresh(W101UiTreeResult read) => scope.Ready() && read is
        {
            Status: "observed", Loading: false, HookRestored: true, CleanupConfirmed: true,
            PoseCandidate: { Position: not null },
            CombatContext: { PlanningVisible: false, HandVisible: false, Controls.Length: 0, DuelCandidates: null, DuelContinuityCandidate: null }
        } && read.StableStates.GetValueOrDefault("dialogue") == false &&
            read.StableStates.GetValueOrDefault("menu") == false &&
            DateTime.UtcNow.Ticks - read.StatesObservedUtcTicks is >= 0 and <= 3 * TimeSpan.TicksPerSecond &&
            W101UiTreeOperation.ValidPose(read.PoseCandidate, true, DateTime.UtcNow.Ticks) &&
            read.PoseCandidate.ZoneCandidate is { ValueKind: JsonValueKind.Object } zone &&
            zone.TryGetProperty("zoneName", out var name) && name.ValueKind == JsonValueKind.String &&
            name.GetString() is { Length: > 0 } currentZone && (startingZone == null || currentZone == startingZone) &&
            W101LiveBattleInterior.CharacterInZone(read.PoseCandidate, currentZone) == characterKey;

        var index = 0;
        async Task<(W101UiTreeResult Read, BookState Book)?> ObserveAsync(BookState expected)
        {
            for (var attempt = 0; attempt < 3; attempt++)
            {
                if (!scope.Ready() && !await scope.ResumeWithCountdownAsync(
                    Path.Combine(owner.Directory, $"deck-resume-{index:D2}"), token).ConfigureAwait(false)) return null;
                var current = index++;
                W101UiTreeResult read;
                try
                {
                    read = await W101UiTreeOperation.ReadOwnedAsync(owner, target, launch, current, token,
                        includePoseContext: true, includeCombatContext: true).ConfigureAwait(false);
                }
                catch (W101UiObservationUnavailableException) { continue; }
                if (!Fresh(read)) continue;
                var trace = Path.Combine(owner.Directory, $"read-{current:D2}", "ui-observations.jsonl");
                using var lines = new StringReader(Encoding.UTF8.GetString(GameExperiments.BoundedBytes(trace, 1_000_000)));
                var book = ObserveBook(lines);
                if (book == expected) return (read, book);
            }
            return null;
        }

        Task<RoutineReceipt> PressAsync(W101UiTreeResult read, string stage) => W101ModuleInput.DispatchAsync(
            new(Id, stage, "verified-book-state", Guid.NewGuid().ToString("N"), ToggleDeck.ActionId, ToggleDeck),
            owner, () => Fresh(read), (key, release) => W101ModuleInput.Send(target, key, release),
            FrameTimeline.TimestampMs, token, scope.Ready);

        var idleRuntime = W101IdleCycleOperation.CreateRuntime(target, launch, scope, geometry);
        OperationContext Phase(string name) => owner with { Directory = Directory.CreateDirectory(Path.Combine(owner.Directory, name)).FullName,
            Request = owner.Request with { Id = Guid.NewGuid().ToString("N") } };
        async Task<OperationOutcome> RestoreIdleAsync()
        {
            bookClosed = await ObserveAsync(BookState.Closed).ConfigureAwait(false) is not null;
            if (!bookClosed) return Result(OperationState.Interrupted, "spellbook-close-unverified-idle-pending");
            var outcome = await W101IdleCycleOperation.RunConfirmedIdleAsync(Phase("idle"), target, idleRuntime, token).ConfigureAwait(false);
            artifacts.AddRange(outcome.Artifacts);
            nativeIdleVerified = outcome.State == OperationState.Completed;
            return Result(nativeIdleVerified && imageSha256 is null ? OperationState.Unknown : outcome.State,
                nativeIdleVerified ? imageSha256 is null ? "idle-verified-deck-frame-unavailable" : "deck-frame-saved-and-idle-verified" : outcome.Message);
        }

        if (await ObserveAsync(BookState.Closed).ConfigureAwait(false) is not { } before ||
            !(before.Read.StableStates.GetValueOrDefault("nativeIdle") == true || before.Read.StableInteractionTitle == "Mini Game Sigil"))
            return Result(OperationState.Interrupted, "verified-current-wizard-idle-or-sigil-and-closed-spellbook-required");
        startingZone = before.Read.PoseCandidate!.ZoneCandidate!.Value.GetProperty("zoneName").GetString();
        opened = await PressAsync(before.Read, "open-deck").ConfigureAwait(false);
        if (!opened.InputReleased) return Result(OperationState.CleanupFailed, "deck-open-release-unverified");

        if (await ObserveAsync(BookState.Open).ConfigureAwait(false) is { } book)
        {
            try
            {
                // Like Idle menu recovery, sample the visible window after the
                // verified tree change. Window capture can retain an earlier Idle frame.
                token.ThrowIfCancellationRequested();
                if (!Fresh(book.Read) || !W101CombatShimmerLive.TryBounds(target.Window, out var window, out var client) || window.Size != geometry)
                    throw new InvalidOperationException("Current spellbook capture geometry is unavailable.");
                using var bitmap = CaptureProvider.Default.CaptureRegion(window);
                if (bitmap.Size != geometry || !Fresh(book.Read) ||
                    !W101CombatShimmerLive.TryBounds(target.Window, out var afterWindow, out var afterClient) ||
                    afterWindow != window || afterClient != client)
                    throw new InvalidOperationException("The spellbook target changed during capture.");
                var path = Path.Combine(owner.Directory, "spell-deck.png");
                using var encoded = new MemoryStream();
                bitmap.Save(encoded, System.Drawing.Imaging.ImageFormat.Png);
                if (encoded.Length > W101MenuRecognition.MaximumPngBytes) throw new InvalidDataException("Deck capture exceeded the image budget.");
                var png = encoded.ToArray();
                await File.WriteAllBytesAsync(path, png, token).ConfigureAwait(false);
                artifacts.Add(path);
                var ocr = new PetDanceMenuOcr();
                var words = await ocr.ReadAsync(bitmap, token).ConfigureAwait(false);
                var source = "foreground-window-region";
                var sha = Convert.ToHexString(SHA256.HashData(png)).ToLowerInvariant();
                var deckCaption = HasOpenDeckCaption(words);
                var evidence = Path.Combine(owner.Directory, "deck-frame-ocr.json");
                GameExperiments.WriteAtomic(evidence, new
                {
                    source,
                    imageSha256 = sha,
                    deckCaption,
                    words,
                    characterKey,
                    clientBuild = target.ImageSha256,
                    observationRunId = book.Read.RunId,
                    candidateOnly = true
                });
                artifacts.Add(evidence);
                if (deckCaption) imageSha256 = sha;
                else frameIssue = "no-deck-caption-observed";
            }
            catch (Exception error) when (error is IOException or InvalidOperationException or System.ComponentModel.Win32Exception or System.Runtime.InteropServices.COMException)
            {
                frameIssue = error.GetType().Name;
            }
            if (!Fresh(book.Read) && await ObserveAsync(BookState.Open).ConfigureAwait(false) is { } refreshed)
                book = refreshed;
            closed = await PressAsync(book.Read, "close-deck").ConfigureAwait(false);
            if (!closed.InputReleased) return Result(OperationState.CleanupFailed, "deck-close-release-unverified");
        }

        return await RestoreIdleAsync().ConfigureAwait(false);
    }

    internal static bool HasDeckPageCaption(PetDanceMenuText text)
    {
        var frame = text.ImageSize;
        // A deck that fills the viewport puts its title against the top edge.
        var header = new RectangleF(frame.Width * .32f, 0, frame.Width * .36f, frame.Height * .35f);
        var words = text.Words.Select(word => word with { Text = word.Text.ToUpperInvariant() }).ToArray();
        return PetDancePostGameClassifier.UniquePhrase(words, ["SPELL", "DECK"], header) is not null;
    }

    // Called only for a deck page independently observed open in the UI tree.
    // Native Idle can cover the book title while the preset name remains visible.
    internal static bool HasOpenDeckCaption(PetDanceMenuText text)
    {
        if (HasDeckPageCaption(text)) return true;
        var size = text.ImageSize;
        var words = text.Words.Select(word => word with { Text = word.Text.TrimEnd('.', '…').ToUpperInvariant() }).ToArray();
        return PetDancePostGameClassifier.UniquePhrase(words, ["YOU", "ARE", "IDLE"],
            new(0, 0, size.Width, size.Height * .2f)) is not null &&
            PetDancePostGameClassifier.UniquePhrase(words, ["BOSS", "DECK"],
                new(0, 0, size.Width * .5f, size.Height * .4f)) is not null;
    }

    internal static BookState ObserveBook(TextReader lines)
    {
        BookState previous = BookState.Unknown, current = BookState.Unknown;
        while (lines.ReadLine() is { } line)
        {
            using var json = JsonDocument.Parse(line);
            var tree = json.RootElement;
            if (!tree.TryGetProperty("kind", out var kind) || kind.GetString() != "tree") continue;
            previous = current;
            current = tree.TryGetProperty("complete", out var complete) && complete.ValueKind == JsonValueKind.True &&
                tree.TryGetProperty("nodes", out var nodes) ? ReadBookTree(nodes) : BookState.Unknown;
        }
        return previous == current ? current : BookState.Unknown;
    }

    private static BookState ReadBookTree(JsonElement nodes)
    {
        int? Find(string name, int? parent)
        {
            var matches = nodes.EnumerateArray().Where(node => node.GetProperty("name").GetString() == name &&
                node.GetProperty("visible").ValueKind == JsonValueKind.True && node.GetProperty("enabled").ValueKind == JsonValueKind.True &&
                (parent is { } value ? node.GetProperty("parent").ValueKind == JsonValueKind.Number &&
                    node.GetProperty("parent").GetInt32() == value : node.GetProperty("parent").ValueKind == JsonValueKind.Null)).ToArray();
            return matches is [var match] ? match.GetProperty("index").GetInt32() : null;
        }
        if (Find("Root", null) is not { } root || Find("WorldView", root) is not { } world || Find("windowHUD", world) is null)
            return BookState.Unknown;
        if (!nodes.EnumerateArray().Any(node => node.GetProperty("name").GetString() == "DeckConfiguration" &&
            node.GetProperty("visible").ValueKind == JsonValueKind.True)) return BookState.Closed;
        return Find("DeckConfiguration", world) is { } book && Find("Deck", book) is not null && Find("Close_Button", book) is not null
            ? BookState.Open : BookState.Unknown;
    }
}
