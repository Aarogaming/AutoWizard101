using System.Drawing;
using System.Drawing.Imaging;
using System.Runtime.InteropServices;
using ProjectMaelstrom.Data;
using ProjectMaelstrom.Routing;

namespace ProjectMaelstrom.Utilities;

internal sealed record AdapterSummary(
    string GameId,
    string PackRevision,
    IReadOnlyList<string> InheritsSkills,
    int RoiCount,
    int SensorCount,
    IReadOnlyList<string> VerifiedActions,
    IReadOnlyList<string> CandidateActions,
    IReadOnlyList<string> DeckIds,
    string Directory,
    bool Active);

/// <summary>
/// Discovers <c>games/&lt;id&gt;/</c> adapter skeletons on disk, tracks the active
/// adapter, and attaches its sensors, verified bindings, and capabilities to
/// <see cref="MaelstromDataHub"/> and <see cref="MaelstromCapabilityRegistry"/>.
/// </summary>
internal sealed class GameAdapterRegistry
{
    private readonly Dictionary<string, GameAdapterSkeleton> _adapters = new(StringComparer.OrdinalIgnoreCase);
    private readonly Dictionary<string, string> _errors = new(StringComparer.OrdinalIgnoreCase);
    private Func<SubDeckEntry, AdapterControlBinding, CancellationToken, Task<int>>? _activeLeafExecutor;

    internal string? GamesDirectory { get; private set; }
    internal string? ActiveGameId { get; private set; }
    internal IReadOnlyDictionary<string, GameAdapterSkeleton> Adapters => _adapters;
    internal IReadOnlyDictionary<string, string> DiscoveryErrors => _errors;

    internal static string? ResolveGamesDirectory(string? explicitDirectory = null)
    {
        if (!string.IsNullOrWhiteSpace(explicitDirectory))
        {
            string full = Path.GetFullPath(explicitDirectory);
            return Directory.Exists(full) ? full : null;
        }

        string? workspace = ToolIntegrationService.FindWorkspace(Environment.CurrentDirectory)
            ?? ToolIntegrationService.FindWorkspace(AppContext.BaseDirectory);
        if (!string.IsNullOrWhiteSpace(workspace))
        {
            string candidate = Path.Combine(workspace, "games");
            if (Directory.Exists(candidate))
                return candidate;
        }

        string appGames = Path.Combine(AppContext.BaseDirectory, "games");
        if (Directory.Exists(appGames))
            return appGames;

        string? dataRoot = Environment.GetEnvironmentVariable("MAELSTROM_DATA_ROOT");
        if (!string.IsNullOrWhiteSpace(dataRoot))
        {
            string dataGames = Path.Combine(Path.GetFullPath(dataRoot), "games");
            if (Directory.Exists(dataGames))
                return dataGames;
        }

        return null;
    }

    internal int Discover(string? explicitGamesDirectory = null)
    {
        _adapters.Clear();
        _errors.Clear();
        GamesDirectory = ResolveGamesDirectory(explicitGamesDirectory);
        if (GamesDirectory is null || !Directory.Exists(GamesDirectory))
            return 0;

        foreach (string dir in Directory.EnumerateDirectories(GamesDirectory).OrderBy(d => d, StringComparer.OrdinalIgnoreCase))
        {
            string manifestPath = Path.Combine(dir, "manifest.json");
            if (!File.Exists(manifestPath))
                continue;

            try
            {
                var skeleton = GameAdapterSkeleton.LoadFromDirectory(dir);
                _adapters[skeleton.GameId] = skeleton;
            }
            catch (Exception ex) when (ex is IOException or InvalidDataException or System.Text.Json.JsonException or ArgumentException)
            {
                _errors[Path.GetFileName(dir)] = ex.Message;
            }
        }

        return _adapters.Count;
    }

    internal IReadOnlyList<AdapterSummary> ListSummaries() =>
        _adapters.Values
            .OrderBy(a => a.GameId, StringComparer.OrdinalIgnoreCase)
            .Select(ToSummary)
            .ToArray();

    internal AdapterSummary Select(
        string gameId,
        MaelstromDataHub hub,
        MaelstromCapabilityRegistry registry,
        Func<(byte[] Bgra, int Width, int Height)?>? frameSource = null,
        Func<string, byte[], int, int, RectangleF, double>? barGaugeReader = null,
        Func<string, byte[], int, int, RectangleF, string?>? ocrReader = null,
        Func<byte, byte, byte, bool>? defaultBarPredicate = null,
        Func<SubDeckEntry, AdapterControlBinding, CancellationToken, Task<int>>? leafExecutor = null)
    {
        ArgumentException.ThrowIfNullOrWhiteSpace(gameId);
        ArgumentNullException.ThrowIfNull(hub);
        ArgumentNullException.ThrowIfNull(registry);

        if (!_adapters.TryGetValue(gameId, out var skeleton))
            throw new KeyNotFoundException($"Game adapter '{gameId}' was not discovered in '{GamesDirectory ?? "<none>"}'.");

        skeleton.AttachToHost(hub, registry, frameSource, barGaugeReader, ocrReader, defaultBarPredicate);
        ActiveGameId = skeleton.GameId;
        _activeLeafExecutor = leafExecutor;
        return ToSummary(skeleton);
    }

    internal JobRoutine[] BuildRoutinesForActive(
        Func<SubDeckEntry, AdapterControlBinding, CancellationToken, Task<int>>? leafExecutor = null) =>
        ActiveGameId is not null && _adapters.TryGetValue(ActiveGameId, out var skeleton)
            ? skeleton.BuildJobRoutines(leafExecutor ?? _activeLeafExecutor)
            : [];

    internal object Inspect(string? gameId = null)
    {
        var skeleton = GetOrThrow(gameId);

        return new
        {
            summary = ToSummary(skeleton),
            archetype = skeleton.Archetype,
            engineCompat = skeleton.EngineCompat,
            gameBuildFingerprint = skeleton.GameBuildFingerprint,
            defaultReversibility = skeleton.DefaultReversibility.ToString(),
            keepOutSemantics = skeleton.KeepOutSemantics.ToArray(),
            rois = skeleton.Rois.ToDictionary(
                kv => kv.Key,
                kv => new { x = kv.Value.X, y = kv.Value.Y, width = kv.Value.Width, height = kv.Value.Height }),
            sensors = skeleton.Sensors.Values.Select(s => new
            {
                factId = s.FactId,
                kind = s.Kind,
                roiKey = s.RoiKey,
                orientation = s.Orientation,
                minConfidence = s.MinConfidence,
            }).ToArray(),
            bindings = skeleton.Manifest.Bindings.Values.Select(b => new
            {
                action = b.SemanticAction,
                inputKind = b.Active.InputKind,
                inputToken = b.Active.InputToken,
                revision = b.Active.Revision,
                status = b.Active.Status.ToString(),
                dependentCards = b.DependentCards.Order(StringComparer.Ordinal).ToArray(),
            }).ToArray(),
            decks = skeleton.Decks.Values.Select(d => new
            {
                deckId = d.DeckId,
                title = d.Title,
                entryCount = d.Entries.Count,
            }).ToArray(),
        };
    }

    internal AdapterSummary PinRoi(string? gameId, string roiKey, RectangleF bounds, bool save = true)
    {
        var skeleton = GetOrThrow(gameId);
        skeleton.PinRoi(roiKey, bounds);
        if (save) skeleton.Save();
        return ToSummary(skeleton);
    }

    internal AdapterSummary PinSensor(
        string? gameId,
        string factId,
        string kind,
        string roiKey,
        string orientation = "horizontal",
        double? minConfidence = null,
        bool save = true)
    {
        var skeleton = GetOrThrow(gameId);
        skeleton.PinSensor(factId, kind, roiKey, orientation, minConfidence);
        if (save) skeleton.Save();
        return ToSummary(skeleton);
    }

    internal AdapterSummary PinAction(
        string? gameId,
        string semanticAction,
        string inputKind,
        string inputToken,
        string provenance = "EmpiricalLiveObservation",
        bool verified = false,
        string[]? dependentCards = null,
        bool save = true)
    {
        var skeleton = GetOrThrow(gameId);
        skeleton.PinAction(semanticAction, inputKind, inputToken, provenance, verified, dependentCards ?? []);
        if (save) skeleton.Save();
        return ToSummary(skeleton);
    }

    internal AdapterSummary PromoteAction(string? gameId, string semanticAction, bool save = true)
    {
        var skeleton = GetOrThrow(gameId);
        skeleton.PromoteAction(semanticAction);
        if (save) skeleton.Save();
        return ToSummary(skeleton);
    }

    internal object TestSensorFromImage(string? gameId, string imagePath, MaelstromDataHub hub)
    {
        ArgumentException.ThrowIfNullOrWhiteSpace(imagePath);
        ArgumentNullException.ThrowIfNull(hub);
        string fullPath = Path.GetFullPath(imagePath);
        if (!File.Exists(fullPath))
            throw new FileNotFoundException("Sensor test image not found.", fullPath);

        var skeleton = GetOrThrow(gameId);
        using var loaded = new Bitmap(fullPath);
        using var bgraBmp = loaded.PixelFormat == PixelFormat.Format32bppArgb
            ? (Bitmap)loaded.Clone()
            : loaded.Clone(new Rectangle(0, 0, loaded.Width, loaded.Height), PixelFormat.Format32bppArgb);
        var data = bgraBmp.LockBits(
            new Rectangle(0, 0, bgraBmp.Width, bgraBmp.Height),
            ImageLockMode.ReadOnly,
            PixelFormat.Format32bppArgb);
        byte[] bytes;
        try
        {
            int stride = Math.Abs(data.Stride);
            bytes = new byte[bgraBmp.Width * bgraBmp.Height * 4];
            int rowBytes = bgraBmp.Width * 4;
            for (int y = 0; y < bgraBmp.Height; y++)
            {
                nint src = data.Scan0 + y * data.Stride;
                Marshal.Copy(src, bytes, y * rowBytes, rowBytes);
            }
        }
        finally
        {
            bgraBmp.UnlockBits(data);
        }

        var borrow = skeleton.EvaluateFrame(bytes, bgraBmp.Width, bgraBmp.Height, hub, fullPath);
        return new
        {
            gameId = skeleton.GameId,
            imagePath = fullPath,
            width = bgraBmp.Width,
            height = bgraBmp.Height,
            facts = borrow.LatestFacts?.Values,
        };
    }

    private GameAdapterSkeleton GetOrThrow(string? gameId)
    {
        string target = string.IsNullOrWhiteSpace(gameId)
            ? (ActiveGameId ?? throw new InvalidOperationException("No active game adapter is selected."))
            : gameId;

        if (!_adapters.TryGetValue(target, out var skeleton))
            throw new KeyNotFoundException($"Game adapter '{target}' was not found.");
        return skeleton;
    }

    private AdapterSummary ToSummary(GameAdapterSkeleton skeleton)
    {
        var verified = new List<string>();
        var candidate = new List<string>();
        foreach (var slot in skeleton.Manifest.Bindings.Values.OrderBy(b => b.SemanticAction, StringComparer.Ordinal))
        {
            if (slot.Active.Status == AdapterBindingStatus.Verified)
                verified.Add(slot.SemanticAction);
            else
                candidate.Add(slot.SemanticAction);
        }

        return new AdapterSummary(
            GameId: skeleton.GameId,
            PackRevision: skeleton.PackRevision,
            InheritsSkills: skeleton.Manifest.InheritsSkills,
            RoiCount: skeleton.Rois.Count,
            SensorCount: skeleton.Sensors.Count,
            VerifiedActions: verified,
            CandidateActions: candidate,
            DeckIds: skeleton.Decks.Keys.Order(StringComparer.Ordinal).ToArray(),
            Directory: skeleton.GameDirectory,
            Active: string.Equals(ActiveGameId, skeleton.GameId, StringComparison.OrdinalIgnoreCase));
    }
}
