using System.Drawing.Imaging;
using System.Globalization;
using System.Security.Cryptography;
using System.Text.Json;
using System.Text.RegularExpressions;

namespace ProjectMaelstrom.Utilities;

/// <summary>One visual inspection through the same input owner used by the deck.</summary>
internal static class W101InspectCurrentWizard
{
    internal const string Id = "w101.inspect-current-wizard";
    internal const string Shortcut = "--Inspect-Current-Wizard";
    private const string ExpectedSetting = "expectedWizard";
    private static readonly Size ReviewedGeometry = new(2544, 1372);
    private static readonly ModuleAction OpenOptions = new("game.open-menu", "keyboard-pulse", "ESCAPE", 40, "outside-menu-command");

    internal sealed record Sheet(string? Name, int Level);
    private sealed record Observation(ModuleVisualFrame Frame, string Scene, Sheet? Sheet = null, RectangleF? Idle = null, Rectangle? AdvancedTab = null);

    internal static JobRoutine Card(Func<WizwalkerTarget?>? selected, Func<W101UiTreeResult?>? evidence = null)
    {
        string? Block() => selected?.Invoke() is { } target && target.IsCurrent() ? null : "Connect the current Wizard101 window first.";
        JobFacts? ReadWindow() => selected?.Invoke() is { } target && target.IsCurrent()
            ? new("wizard101", W101QuestStep.TargetBinding(target), DateTime.UtcNow, [], "selected-window-identity") : null;
        return new(new(Id, "Inspect Current Wizard", "W101 Operations", "cards", "wizard101",
            "Visual inspection at the Mini Game Sigil", selected is not null, true,
            [new(ExpectedSetting, "Expected wizard (optional)", "text"),
                new("inspection", "Character sheet", "choice:identity,full", false, "identity")],
            "Start in native Idle at the Mini Game Sigil. Read the character sheet, close it, and verify Idle again."),
            card => { ValidateName(card.Settings?.GetValueOrDefault(ExpectedSetting)); Full(card); },
            (card, _) => Prepare(selected?.Invoke() ?? throw new InvalidOperationException("Connect the current Wizard101 window first."),
                card.Settings?.GetValueOrDefault(ExpectedSetting), false, Full(card), evidence), (_, _) => Block(), WindowEvidence: ReadWindow);
    }

    private static bool Full(JobCardSpec card) => card.Settings?.GetValueOrDefault("inspection") switch
    {
        null or "identity" => false, "full" => true, _ => throw new InvalidDataException("Choose identity or full inspection.")
    };

    private static string? ValidateName(string? name)
    {
        if (string.IsNullOrWhiteSpace(name)) return null;
        if (name.Length > 64 || name.Any(ch => !char.IsAsciiLetter(ch) && ch is not (' ' or '-' or '\'')))
            throw new InvalidDataException("Enter the exact displayed wizard name, up to 64 characters.");
        return string.Join(' ', name.Split(' ', StringSplitOptions.RemoveEmptyEntries));
    }

    internal static PreparedDeckJob Prepare(WizwalkerTarget target, string? expectedName) => Prepare(target, expectedName, false);

    private static PreparedDeckJob Prepare(WizwalkerTarget target, string? expectedName, bool restoreIdle, bool full = false, Func<W101UiTreeResult?>? evidence = null)
    {
        expectedName = ValidateName(expectedName);
        var request = new OperationRequest(Guid.NewGuid().ToString("N"), Id, "w101-inspect-current-wizard-v1",
            full ? 180 : 60, true, FormattableString.Invariant($"pid-{target.ProcessId}-start-{target.StartedUtcTicks}"),
            new Dictionary<string, string> { [target.ImagePath] = target.ImageSha256 }, PersistentFocusWait: true);
        return new(request, (owner, token) => InspectAsync(owner, target, expectedName, restoreIdle, full, evidence, token));
    }

    internal static async Task<bool> RunShortcutAsync(string[] args)
    {
        var full = args.ElementAtOrDefault(1) == "--full";
        if (full && args.ElementAtOrDefault(2) == "--screens")
        {
            if (args.Length is not (6 or 7)) throw new ArgumentException("Supply main.png advanced.png new-profile.json [capture-receipt.json].");
            await W101FullWizardProfile.FromFilesAsync(args[3], args[4], args[5], CancellationToken.None,
                capture: args.Length == 7 ? GameExperiments.Read<W101FullWizardProfile.Capture>(args[6]) : null).ConfigureAwait(false);
            return true;
        }
        if (full) args = [args[0], .. args.Skip(2)];
        var restoreIdle = !full && args.Length == 7 && args[5] == "--restore-idle";
        if (args.Length < 5 || args.Length > 6 && !restoreIdle || !long.TryParse(args[1], NumberStyles.None, CultureInfo.InvariantCulture, out var handle) ||
            !int.TryParse(args[2], NumberStyles.None, CultureInfo.InvariantCulture, out var pid) ||
            !long.TryParse(args[3], NumberStyles.None, CultureInfo.InvariantCulture, out var started))
            throw new ArgumentException($"Use {Shortcut} <window> <pid> <start ticks> <new output folder> [expected wizard].");
        var window = GameWindows.Read((nint)handle);
        if (window is null || window.ProcessId != pid || window.StartedUtcTicks != started)
            throw new InvalidOperationException("The selected Wizard101 window changed.");
        var root = Path.GetFullPath(args[4]);
        if (Directory.Exists(root) || File.Exists(root)) throw new IOException("Choose a new inspection output folder.");
        var target = WizwalkerTarget.FromWindow(window);
        var job = Prepare(target, args.Length == 6 ? args[5] : null, restoreIdle, full);
        if (restoreIdle)
        {
            var prior = JsonSerializer.Deserialize<OperationReceipt>(GameExperiments.BoundedBytes(args[6], 65536));
            if (prior?.State != OperationState.CleanupFailed || prior.Request.Operation != Id || prior.Request.Target != job.Request.Target ||
                !string.Equals(prior.Request.Pins.GetValueOrDefault(target.ImagePath), target.ImageSha256, StringComparison.OrdinalIgnoreCase))
                throw new InvalidOperationException("Idle recovery needs a failed inspection receipt for this exact client.");
        }
        await using var scheduler = new OperationScheduler(root);
        var ticket = scheduler.Submit(job.Request, job.Execute);
        while (!ticket.Completion.IsCompleted)
        {
            if (File.Exists(Path.Combine(root, "stop.request"))) ticket.Cancel();
            await Task.WhenAny(ticket.Completion, Task.Delay(100)).ConfigureAwait(false);
        }
        var receipt = await ticket.Completion.ConfigureAwait(false);
        GameExperiments.WriteNew(Path.Combine(root, "inspection-receipt.json"), receipt);
        return receipt.State == OperationState.Completed;
    }

    internal static async Task<Sheet?> ReadSheetAsync(Bitmap image, PetDanceMenuOcr ocr, CancellationToken token)
    {
        if (!SupportsCapture(image.Size)) return null;
        async Task<IReadOnlyList<PetDanceMenuWord>> ReadRegion(Rectangle reference, int scale, PetDanceTextContrast contrast, bool widen = false)
        {
            var region = Rectangle.FromLTRB(reference.Left * image.Width / ReviewedGeometry.Width,
                reference.Top * image.Height / ReviewedGeometry.Height, reference.Right * image.Width / ReviewedGeometry.Width,
                reference.Bottom * image.Height / ReviewedGeometry.Height);
            if (widen) region.Inflate(region.Width / 8, region.Height / 8);
            return await ocr.ReadRegionAsync(image, Rectangle.Intersect(region, new(Point.Empty, image.Size)), scale, token, contrast, 8).ConfigureAwait(false);
        }
        async Task<bool> ReadLabel(string label, Rectangle reference, int scale)
        {
            bool ContainsLabel(IReadOnlyList<PetDanceMenuWord> words) => words.Any(word => word.Text.Equals(label, StringComparison.OrdinalIgnoreCase));
            return ContainsLabel(await ReadRegion(reference, scale, PetDanceTextContrast.BlackInk).ConfigureAwait(false)) ||
                ContainsLabel(await ReadRegion(reference, scale + 1, PetDanceTextContrast.DarkText, widen: true).ConfigureAwait(false)) ||
                ContainsLabel(await ReadRegion(reference, 2, PetDanceTextContrast.Color, widen: true).ConfigureAwait(false));
        }
        if (!await ReadLabel("HEALTH", new(926, 522, 94, 26), 3).ConfigureAwait(false) ||
            !await ReadLabel("DAMAGE", new(1269, 491, 393, 59), 2).ConfigureAwait(false)) return null;
        var levelArea = new Rectangle(918, 397, 235, 31);
        static MatchCollection Levels(IReadOnlyList<PetDanceMenuWord> words) =>
            Regex.Matches(string.Join(' ', words.Select(word => word.Text)), @"\bLEVEL\s+([1-9][0-9]{0,2})\b", RegexOptions.IgnoreCase);
        var levels = Levels(await ReadRegion(levelArea, 3, PetDanceTextContrast.YellowText).ConfigureAwait(false));
        if (levels.Count != 1)
            levels = Levels(await ReadRegion(levelArea, 3, PetDanceTextContrast.Color, widen: true).ConfigureAwait(false));
        if (levels.Count != 1)
            levels = Levels(await ReadRegion(levelArea, 2, PetDanceTextContrast.Color).ConfigureAwait(false));
        if (levels.Count != 1) return null;
        var header = await ReadRegion(new(1000, 323, 544, 34), 2, PetDanceTextContrast.BlackInk).ConfigureAwait(false);
        var name = string.Join(' ', header.OrderBy(word => word.Bounds.Left).Select(word => word.Text));
        var verifiedName = Regex.IsMatch(name, @"\A[A-Za-z][A-Za-z'\-]{1,24}(?: [A-Za-z][A-Za-z'\-]{1,24}){0,3}\z")
            ? name : null;
        return new(verifiedName, int.Parse(levels[0].Groups[1].Value, CultureInfo.InvariantCulture));
    }

    private static bool SupportsCapture(Size size) => size.Width is >= 960 and <= 3840 && size.Height is >= 540 and <= 2160 &&
        Math.Abs((double)size.Width / size.Height - (double)ReviewedGeometry.Width / ReviewedGeometry.Height) <= .12;

    private static async Task<OperationOutcome> InspectAsync(OperationContext owner, WizwalkerTarget target,
        string? expectedName, bool restoreIdle, bool full, Func<W101UiTreeResult?>? evidence, CancellationToken token)
    {
        var geometry = WindowObserver.GetCaptureSize(target.Window);
        if (!(full ? geometry.Width is >= 960 and <= 3840 && geometry.Height is >= 540 and <= 2160 && geometry.Width > geometry.Height : SupportsCapture(geometry))) return new(OperationState.Failed, "The character-sheet capture is outside the supported aspect ratio or size.", []);
        var ocr = new PetDanceMenuOcr();
        await ocr.PrepareAsync(token).ConfigureAwait(false);
        await using var scope = await W101ControlScope.CreateAsync(owner, target.Window, GameWindows.ClientSize(target.Window),
            token, activateWhenQuiet: true).ConfigureAwait(false);
        var binding = new RoutineBinding(W101QuestStep.TargetBinding(target), $"capture-{geometry.Width}x{geometry.Height}", owner.Request.Id);
        var imagePath = Path.Combine(owner.Directory, "character-sheet.png");
        var reportPath = Path.Combine(owner.Directory, "current-wizard.json");
        var receipts = new List<RoutineReceipt>();
        PetDanceMenuReceipt? idleClick = null;
        Sheet? identity = null;
        var advancedPath = Path.Combine(owner.Directory, "character-sheet-advanced.png");
        var fullPath = Path.Combine(owner.Directory, "wizard-build.json");
        long mainTicks = 0, advancedTicks = 0;
        W101UiTreeResult? mainEvidence = null, advancedEvidence = null;
        bool idleConfirmed = false;
        var after = double.NegativeInfinity;
        var resumeCount = 0;

        OperationOutcome End(OperationState state, string message)
        {
            GameExperiments.WriteAtomic(reportPath, new { schemaVersion = 1, source = "visible-character-sheet", identity,
                target.ImageSha256, expectedName, idleConfirmed, receipts, idleClick, message });
            return new(state, message, new[] { reportPath, imagePath, advancedPath, fullPath }.Where(File.Exists).ToArray());
        }

        async Task<Observation?> ObserveAsync(string wanted, int refreshMs = 2500, string? waitForChangeFrom = null)
        {
            // Close the borrowed window capture before the next input or focus change.
            var refreshUntil = FrameTimeline.TimestampMs() + refreshMs;
            do
            {
                token.ThrowIfCancellationRequested();
                Observation observation;
                try
                {
                    await using var reader = new W101ModuleObserver.FrameReader(target, geometry, scope.Ready);
                    observation = await reader.ReadAsync(async (bitmap, stamp, ct) =>
                    {
                        var time = DateTime.UtcNow.Ticks;
                        using var data = new MemoryStream();
                        bitmap.Save(data, ImageFormat.Png);
                        var frame = new ModuleVisualFrame(Convert.ToHexString(SHA256.HashData(data.GetBuffer().AsSpan(0, (int)data.Length))),
                            stamp, geometry, binding, "local-windows-ocr");
                        if (full && wanted is ("CharacterSheet" or "AdvancedSheet" or "Cleanup"))
                        {
                            var advanced = wanted == "AdvancedSheet" || wanted == "Cleanup" &&
                                await W101FullStatSheet.LocateAsync(bitmap, true, ct).ConfigureAwait(false) is not null;
                            if (await W101FullStatSheet.LocateAsync(bitmap, advanced, ct).ConfigureAwait(false) is { } tab)
                            {
                                if (wanted != "Cleanup")
                                {
                                    await File.WriteAllBytesAsync(advanced ? advancedPath : imagePath, data.ToArray(), ct).ConfigureAwait(false);
                                    if (advanced) { advancedTicks = time; advancedEvidence = evidence?.Invoke(); }
                                    else { mainTicks = time; mainEvidence = evidence?.Invoke(); }
                                }
                                return new Observation(frame, advanced ? "AdvancedSheet" : "CharacterSheet", AdvancedTab: tab);
                            }
                        }
                        if (!full && wanted is ("CharacterSheet" or "Cleanup") && await ReadSheetAsync(bitmap, ocr, ct).ConfigureAwait(false) is { } sheet)
                        {
                            if (wanted == "CharacterSheet") await File.WriteAllBytesAsync(imagePath, data.ToArray(), ct).ConfigureAwait(false);
                            return new Observation(frame, "CharacterSheet", sheet);
                        }
                        if (wanted is "NativeIdle" or "Cleanup" &&
                            await W101MenuRecognition.ReadFairgroundsIdleAsync(bitmap, frame, ct).ConfigureAwait(false) is not null)
                            return new Observation(frame, "NativeIdle");
                        if (wanted == "Cleanup")
                        {
                            var menu = await W101MenuRecognition.ReadOptionsIdleAsync(bitmap, frame, ct).ConfigureAwait(false);
                            if (menu.Scene == "MenuObserved") return new Observation(frame, "Options",
                                Idle: menu.Controls.SingleOrDefault(control => control.ControlId == "game-menu.idle")?.Bounds);
                        }
                        if (wanted != "Cleanup") return new Observation(frame, "Unknown");
                        var scene = await W101MenuRecognition.ReadCapturedBitmapAsync(bitmap, frame, ct).ConfigureAwait(false);
                        return new Observation(frame, scene.VisualFacts.Contains(W101MenuRecognition.FairgroundsPromptFact) ? scene.Scene : "Unknown");
                    }, token, after).ConfigureAwait(false);
                }
                catch (W101FrameUnavailableException) { continue; }
                catch (W101ModuleReadinessChangedException) when (scope.CanWaitForFocus())
                {
                    if (!await scope.ResumeWithCountdownAsync(Path.Combine(owner.Directory, $"resume-{++resumeCount:D2}"), token,
                        () => WindowObserver.GetCaptureSize(target.Window) == geometry).ConfigureAwait(false)) return null;
                    refreshUntil = FrameTimeline.TimestampMs() + refreshMs;
                    continue;
                }
                if (observation.Frame.CapturedMs <= after) continue;
                after = observation.Frame.CapturedMs;
                if (observation.Scene != waitForChangeFrom && (observation.Scene == wanted ||
                    (wanted == "Cleanup" && (observation.Scene is "NativeIdle" or "CharacterSheet" or "AdvancedSheet" or "OutsideCandidate" || observation.Idle.HasValue))))
                    return observation;
                await Task.Delay(180, token).ConfigureAwait(false);
            } while (FrameTimeline.TimestampMs() < refreshUntil);
            return null;
        }

        bool Ready(Observation observed) => scope.Ready() && FrameTimeline.TimestampMs() - observed.Frame.CapturedMs is >= 0 and <= 2500;

        async Task<bool> PressAsync(ModuleAction action, Observation observed)
        {
            var decision = new ModuleDecision(Id, observed.Scene, "verified-inspection-transition", Guid.NewGuid().ToString("N"), action.ActionId, action);
            var receipt = await W101ModuleInput.DispatchAsync(decision, owner, () => Ready(observed),
                (key, release) => W101ModuleInput.Send(target, key, release), FrameTimeline.TimestampMs, token, scope.Ready).ConfigureAwait(false);
            receipts.Add(receipt);
            after = receipt.TimeMs;
            return receipt.Accepted && receipt.InputReleased;
        }

        try
        {
            if (!restoreIdle)
            {
                var start = await ObserveAsync("NativeIdle").ConfigureAwait(false);
                if (start is null) return End(OperationState.Failed, "Start at the Mini Game Sigil in native Idle.");
                await PressAsync(W101CharacterOperation.CharacterInfo, start).ConfigureAwait(false);
                if (!receipts[^1].InputReleased) return End(OperationState.CleanupFailed, "Character sheet key release was not verified.");
                var first = await ObserveAsync("CharacterSheet").ConfigureAwait(false);
                var second = first is null ? null : await ObserveAsync("CharacterSheet").ConfigureAwait(false);
                if (full && second?.AdvancedTab is { } tab)
                {
                    var click = await new PetDanceMenuInput(scope.Tag).DispatchAsync(new(PetDanceLifecycleAction.InspectAdvancedStats,
                        true, "observed-character-stat-tab", tab), target.Window, geometry, () => Ready(second), token, scope.Ready).ConfigureAwait(false);
                    if (!click.InputReleased) return End(OperationState.CleanupFailed, "Stat tab click release was not confirmed.");
                    after = FrameTimeline.TimestampMs();
                    if (click.Accepted) await ObserveAsync("AdvancedSheet", 15000).ConfigureAwait(false);
                }
                if (first?.Sheet is { Name: not null } a && second?.Sheet is { } b &&
                    a.Level == b.Level && string.Equals(a.Name, b.Name, StringComparison.OrdinalIgnoreCase)) identity = a;
            }

            string? transitionFrom = null;
            while (!token.IsCancellationRequested && owner.Input is { CanDispatch: true })
            {
                var current = await ObserveAsync("Cleanup", 15000, transitionFrom).ConfigureAwait(false);
                if (current?.Scene == "NativeIdle")
                {
                    idleConfirmed = await ObserveAsync("NativeIdle", 15000).ConfigureAwait(false) is not null;
                    if (idleConfirmed) break;
                }
                else if (current?.Scene is ("CharacterSheet" or "AdvancedSheet") && !restoreIdle)
                {
                    transitionFrom = await PressAsync(W101CharacterOperation.CharacterInfo, current).ConfigureAwait(false) ? current.Scene : null;
                    continue;
                }
                else if (current?.Scene == "OutsideCandidate")
                {
                    transitionFrom = await PressAsync(OpenOptions, current).ConfigureAwait(false) ? current.Scene : null;
                    continue;
                }
                else if (current?.Idle is { } button)
                {
                    idleClick = await new PetDanceMenuInput(scope.Tag).DispatchAsync(
                        new(PetDanceLifecycleAction.SelectIdle, true, "verified-options-idle", button), target.Window, geometry,
                        () => Ready(current), token, scope.Ready).ConfigureAwait(false);
                    after = FrameTimeline.TimestampMs();
                    transitionFrom = idleClick.Accepted ? current.Scene : null;
                    if (!idleClick.InputReleased) break;
                    continue;
                }
                if (!await scope.WaitForIdleRetryAsync(owner.Directory, token).ConfigureAwait(false)) break;
                transitionFrom = null;
            }
            if (!idleConfirmed) return End(OperationState.CleanupFailed, "The original native Idle state still needs verification.");
            if (restoreIdle) return End(OperationState.Completed, idleClick?.Accepted == true ? "Native Idle restored and verified twice." : "Native Idle was already active and verified twice.");
            if (full)
            {
                if (!File.Exists(advancedPath)) return End(OperationState.Unknown, "Native Idle verified; advanced page was not confirmed.");
                var profile = await W101FullWizardProfile.FromFilesAsync(imagePath, advancedPath, fullPath, token,
                    target, mainTicks, advancedTicks, mainEvidence, advancedEvidence, expectedName).ConfigureAwait(false);
                identity = new(profile.Name, profile.Level);
            }
            if (identity?.Name is not { } name) return End(OperationState.Unknown, "Native Idle verified. The wizard name remains uncertain.");
            if (expectedName is not null && !name.Equals(expectedName, StringComparison.OrdinalIgnoreCase))
                return End(OperationState.Failed, $"The sheet read {name}, not the expected wizard. Native Idle verified.");
            return End(OperationState.Completed, $"{name}, level {identity.Level}. Native Idle verified.");
        }
        catch (InvalidDataException error) when (idleConfirmed)
        {
            return End(OperationState.Unknown, $"Native Idle verified. {error.Message}");
        }
        catch (Exception error) when (error is IOException or InvalidOperationException or OperationCanceledException)
        {
            return End(receipts.Count == 0 ? OperationState.Failed : OperationState.CleanupFailed, error.Message);
        }
    }
}
