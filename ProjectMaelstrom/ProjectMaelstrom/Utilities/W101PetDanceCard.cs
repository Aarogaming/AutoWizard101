using System.Globalization;
using System.Runtime.InteropServices;

namespace ProjectMaelstrom.Utilities;

/// <summary>Composes the reviewed W101 observer, control scope and Dance runtime for one deck job.</summary>
internal static class W101PetDanceCard
{
    internal static int MaximumEnergy(JobCardSpec card)
    {
        var text = card.Settings?.GetValueOrDefault("maxEnergy") ?? "0";
        if (!int.TryParse(text, NumberStyles.None, CultureInfo.InvariantCulture, out var value) || value is < 0 or > 999)
            throw new InvalidDataException("Dance energy cap must be a whole number from 0 to 999.");
        return value;
    }

    internal static string? Block(JobCardSpec card, bool enabled)
    {
        if (!enabled) return "Connect Wizard101 and explicitly enable the Dance visit.";
        if ((card.Settings?.GetValueOrDefault("level") ?? "1") != "1")
            return "This visit supports Wizard City level 1 only.";
        if (MaximumEnergy(card) == 0) return "Set a positive energy cap for one Dance visit.";
        if (card.Runs != 1 || card.AttemptLimit != 1) return "Set Dance to one run and one attempt for this visit.";
        return null;
    }

    internal static string? EnergyBlock(W101DanceEnergyCandidate? reading, int maximumEnergy, long now)
    {
        if (maximumEnergy is < 1 or > 999) return "entry-energy-cap-required";
        if (reading is null || reading.ObservedUtcTicks <= 0 || reading.ObservedUtcTicks > now ||
            now - reading.ObservedUtcTicks > TimeSpan.FromSeconds(5).Ticks)
            return "entry-energy-reading-unavailable-or-stale";
        if (reading.Cost <= 0 || reading.Current < 0) return "entry-energy-reading-invalid";
        if (reading.Cost > maximumEnergy) return "entry-energy-over-cap";
        return reading.Current < reading.Cost ? "entry-energy-insufficient" : null;
    }

    internal static bool MatchesReading(W101UiTreeResult reading, WizwalkerTarget target, string runId) =>
        reading.Target == target && reading.RunId == runId && reading.SchemaVersion == 1 &&
        reading.Operation == W101UiTreeOperation.Version && reading.SourceSha256 == WizwalkerOperation.SourceSha256 &&
        reading.Status == "observed" && reading.CleanupConfirmed && reading.HookRestored &&
        reading.Loading == false && reading.TreeSamples >= 2;

    internal static PreparedDeckJob Prepare(WizwalkerSession session, WizwalkerLaunch launch, JobCardSpec card)
    {
        if (Block(card, session.Enabled) is { } blocked) throw new InvalidOperationException(blocked);
        var target = session.Target;
        var observed = W101IdleCycleOperation.Prepare(session, launch, true).Request;
        var client = GameWindows.ClientSize(target.Window);
        var geometry = WindowObserver.GetCaptureSize(target.Window);
        if (geometry != PetDanceLevelSelectionVision.QualifiedGeometry)
            throw new InvalidOperationException("Dance requires the reviewed 1282×760 window capture geometry.");
        var preset = PetDancePreset.Load(AppContext.BaseDirectory);
        var workspace = Directory.GetParent(Path.GetDirectoryName(launch.Worker)!)!.FullName;
        var fixture = Path.Combine(workspace, "ProjectMaelstrom", "ProjectMaelstrom.Tests", "TestData", "PetDance");
        var pins = new Dictionary<string, string>(observed.Pins, StringComparer.OrdinalIgnoreCase)
        {
            [preset.ProfilePath] = GameExperiments.Digest(preset.ProfilePath)
        };
        Bitmap Reference(string name, string digest)
        {
            var path = Path.Combine(fixture, name);
            var bytes = GameExperiments.BoundedBytes(path, 65536);
            if (!Convert.ToHexString(System.Security.Cryptography.SHA256.HashData(bytes)).Equals(digest, StringComparison.OrdinalIgnoreCase))
                throw new InvalidDataException("Reviewed Dance entry reference changed.");
            pins[path] = digest.ToLowerInvariant();
            return PetDanceEntryImageReview.Decode(bytes);
        }
        using var unselected = Reference("Selection/unselected.png", "494ED1A3814AA7A1E88DB9E64B4CF86E08998FA2E4EB9ABBAFFE19080738CD89");
        using var selected = Reference("Selection/selected-away.png", "69EABA30B29F7CA16D021C1C7EA48EF18BEAE1F4ED25DE1BAD775A3193A987DD");
        using var disabled = Reference("Entry/play-disabled.png", "BD6D2C7E35F571E0EE8399FE053E571F038E6257404CB974BC7B41C0A2F92950");
        using var enabled = Reference("Entry/play-enabled.png", "E3E400358D7338883210E6B792D77BB5150D1C0447689FEDC6E736E487875B8F");
        var selection = new PetDanceLevelSelectionVision(unselected, selected);
        var play = new PetDancePlayButtonVision(disabled, enabled);
        var options = new PetDanceVisitOptions(observed.Target!, geometry, Guid.NewGuid().ToString("N"), PetDanceArena.WizardCity, true);
        var cap = MaximumEnergy(card);
        return PetDanceScheduledVisit.PrepareOwned(options, pins, async (context, token) =>
        {
            if (WindowObserver.GetCaptureSize(target.Window) != geometry)
                throw new InvalidOperationException("Dance window capture geometry changed before admission.");
            var scope = await W101ControlScope.CreateAsync(context, target.Window, client, token).ConfigureAwait(false);
            try
            {
                return new PetDanceProductionRuntime(target.Window, options, preset.ProfilePath,
                    Path.Combine(context.Directory, "specialist"), scope.Tag, selection, play,
                    menuInput: null, monitor: null, controlPermission: scope.Ready, audioComparisonPath: null,
                    readFrame: null, readOcr: null, runSpecialist: null, ownedScope: scope, maximumEnergy: cap,
                    readSigil: async (owner, ct) =>
                    {
                        var reading = await W101UiTreeOperation.ReadOwnedAsync(owner, target, launch, 20, ct).ConfigureAwait(false);
                        return MatchesReading(reading, target, owner.Request.Id) &&
                            W101UiTreeOperation.ValidInteractionTitle(reading, DateTime.UtcNow.Ticks) &&
                            string.Equals(reading.StableInteractionTitle, "Dance Game", StringComparison.OrdinalIgnoreCase)
                            ? reading.StatesObservedUtcTicks : null;
                    },
                    readEnergy: async (owner, ct) =>
                    {
                        var reading = await W101UiTreeOperation.ReadOwnedAsync(owner, target, launch, 21, ct,
                            includePoseContext: false, includeDanceEntryContext: true).ConfigureAwait(false);
                        return MatchesReading(reading, target, owner.Request.Id)
                            ? W101DanceEntryContext.ReadEnergyCandidate(reading.DanceEntryContext, true, reading, DateTime.UtcNow.Ticks) : null;
                    },
                    pointerAway: () => PointerAway(target.Window, geometry), clientGeometry: client);
            }
            catch
            {
                await scope.DisposeAsync().ConfigureAwait(false);
                throw;
            }
        });
    }

    private static bool PointerAway(GameWindow target, Size capture)
    {
        if (!GetCursorPos(out var point) ||
            DwmGetWindowAttribute(target.Handle, 9, out var bounds, Marshal.SizeOf<NativeRectangle>()) != 0 ||
            new Size(bounds.Right - bounds.Left, bounds.Bottom - bounds.Top) != capture)
            return false;
        return !PetDanceLevelSelectionVision.QualifiedControlBounds.Contains(point.X - bounds.Left, point.Y - bounds.Top);
    }

    [StructLayout(LayoutKind.Sequential)] private struct NativePoint { public int X, Y; }
    [DllImport("user32.dll")] private static extern bool GetCursorPos(out NativePoint point);
    [StructLayout(LayoutKind.Sequential)] private struct NativeRectangle { public int Left; public int Top; public int Right; public int Bottom; }
    [DllImport("dwmapi.dll")] private static extern int DwmGetWindowAttribute(nint window, int attribute, out NativeRectangle value, int size);
}
