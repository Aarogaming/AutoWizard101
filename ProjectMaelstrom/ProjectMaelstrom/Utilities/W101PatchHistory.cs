using System.Globalization;
using System.Security.Cryptography;
using System.Text;
using System.Text.Json;
using System.Text.RegularExpressions;
using System.Xml;
using System.Xml.Linq;

namespace ProjectMaelstrom.Utilities;

internal sealed record W101PatchFile(string Path, long Bytes, long ModifiedUtcTicks, string? Sha256);
internal sealed record W101InstallSnapshot(int Version, DateTime ObservedUtc, W101PatchFile[] Files, SortedDictionary<string, string> VideoSettings);
internal sealed record W101PatchDifference(string Path, string Change, string Evidence);
internal sealed record W101PatchReport(bool Baseline, bool SettingsChanged, W101PatchDifference[] Changes, W101InstallSnapshot Snapshot, string SnapshotPath);

/// <summary>Reads known installed files and persists dated snapshots in Maelstrom data only.</summary>
internal static class W101PatchHistory
{
    private const string ClientPath = "Bin/WizardGraphicalClient.exe";
    private const string SettingsPath = "Bin/config.xml";
    private const int MaxFiles = 16384;
    private const int MaxSmallBytes = 256 * 1024;
    private const int MaxExecutableBytes = 128 * 1024 * 1024;
    private static readonly string[] Fingerprints = [ClientPath, "Wizard101.exe", "PlayWizard101.exe", "LocalPackagesList.txt",
        "PatchClient/BankA/WizardLauncher.exe", "PatchClient/BankB/WizardLauncher.exe",
        "PatchClient/BankA/Configurator.exe", "PatchClient/BankB/Configurator.exe"];

    internal static string FindInstall() => WizardLauncher.FindClient() is { } launcher && Path.GetDirectoryName(launcher) is { } install
        ? install : throw new InvalidOperationException("Wizard101 installation was not found.");

    internal static void RequireExternalOutput(string installRoot, string output)
    {
        var target = Path.GetFullPath(output);
        if (Inside(Path.GetFullPath(installRoot), target))
            throw new InvalidOperationException("Store Patch History outside the Wizard101 installation.");
        RejectReparsePoints(target);
    }

    internal static W101PatchReport Record(string installRoot, string dataRoot, CancellationToken token = default)
    {
        var install = Path.TrimEndingDirectorySeparator(Path.GetFullPath(installRoot));
        var destination = Path.TrimEndingDirectorySeparator(Path.GetFullPath(dataRoot));
        RejectReparsePoints(install);
        RequireExternalOutput(install, destination);
        var key = Convert.ToHexString(SHA256.HashData(Encoding.UTF8.GetBytes(install.ToUpperInvariant())));
        var history = Path.Combine(destination, "patch-history", key[..24]);
        RejectReparsePoints(history);
        Directory.CreateDirectory(history);
        var leasePath = Path.Combine(history, ".scan.lock");
        RejectReparsePoints(leasePath, history);
        using var lease = new FileStream(leasePath, FileMode.OpenOrCreate, FileAccess.ReadWrite, FileShare.None);
        var previousPath = Directory.EnumerateFiles(history, "*.json")
            .Where(path => Regex.IsMatch(Path.GetFileName(path), @"\A[0-9]{21}-[a-f0-9]{32}\.json\z", RegexOptions.CultureInvariant))
            .OrderByDescending(path => path, StringComparer.Ordinal).FirstOrDefault();
        var previous = previousPath is null ? null : Load(previousPath);
        var current = ReadInstallation(install, token);
        var changes = previous is null ? [] : Compare(previous.Files, current.Files);
        var settingsChanged = previous is not null && !previous.VideoSettings.SequenceEqual(current.VideoSettings);
        if (previousPath is not null && changes.Length == 0 && !settingsChanged)
            return new(false, false, changes, current, previousPath);
        token.ThrowIfCancellationRequested();
        var path = Path.Combine(history, $"{current.ObservedUtc:yyyyMMddHHmmssfffffff}-{Guid.NewGuid():N}.json");
        GameExperiments.WriteAtomic(path, current);
        return new(previous is null, settingsChanged, changes, current, path);
    }

    internal static W101InstallSnapshot ReadInstallation(string install, CancellationToken token)
    {
        var before = Inventory(install, token);
        if (!before.Any(file => file.Path == ClientPath))
            throw new InvalidDataException("The Wizard101 graphical client was not found in the selected installation.");
        var settingsFile = SafePath(install, SettingsPath);
        var settingsBefore = File.Exists(settingsFile) ? Metadata(settingsFile) : ((long, long)?)null;
        var settings = settingsBefore is null ? new SortedDictionary<string, string>(StringComparer.Ordinal) : ReadVideoSettings(settingsFile);
        var checkedFiles = before.Select(item =>
        {
            token.ThrowIfCancellationRequested();
            var path = SafePath(install, item.Path);
            if (item.Path.EndsWith(".wad", StringComparison.OrdinalIgnoreCase)) return item;
            var limit = item.Path.EndsWith(".exe", StringComparison.OrdinalIgnoreCase) ? MaxExecutableBytes : MaxSmallBytes;
            using var stream = new FileStream(path, FileMode.Open, FileAccess.Read, FileShare.Read);
            if (stream.Length != item.Bytes || stream.Length > limit)
                throw new IOException("Files changed or exceeded the read limit while checking for patches.");
            return item with { Sha256 = Convert.ToHexString(SHA256.HashData(stream)).ToLowerInvariant() };
        }).ToArray();
        token.ThrowIfCancellationRequested();
        (long, long)? settingsAfter = File.Exists(settingsFile) ? Metadata(settingsFile) : null;
        if (!before.SequenceEqual(Inventory(install, token)) || settingsBefore != settingsAfter)
            throw new IOException("Wizard101 files changed while scanning. Run Patch History again once the launcher finishes.");
        return new(1, DateTime.UtcNow, checkedFiles, settings);
    }

    internal static W101PatchDifference[] Compare(W101PatchFile[] before, W101PatchFile[] after)
    {
        var old = before.ToDictionary(file => file.Path, StringComparer.OrdinalIgnoreCase);
        var current = after.ToDictionary(file => file.Path, StringComparer.OrdinalIgnoreCase);
        var changes = new List<W101PatchDifference>();
        foreach (var (path, file) in current)
        {
            if (!old.TryGetValue(path, out var previous)) changes.Add(new(path, "Added", "File presence"));
            else if (previous.Sha256 is not null && file.Sha256 is not null)
            {
                if (previous.Sha256 != file.Sha256) changes.Add(new(path, "Changed", "SHA-256"));
            }
            else if (previous.Bytes != file.Bytes || previous.ModifiedUtcTicks != file.ModifiedUtcTicks)
                changes.Add(new(path, "Changed", "File metadata"));
        }
        changes.AddRange(old.Keys.Where(path => !current.ContainsKey(path)).Select(path => new W101PatchDifference(path, "Removed", "File presence")));
        return changes.OrderBy(change => change.Path, StringComparer.OrdinalIgnoreCase).ToArray();
    }

    internal static SortedDictionary<string, string> ReadVideoSettings(string path)
    {
        var output = new SortedDictionary<string, string>(StringComparer.Ordinal);
        var bytes = GameExperiments.BoundedBytes(path, MaxSmallBytes);
        using var xml = XmlReader.Create(new MemoryStream(bytes), new XmlReaderSettings { DtdProcessing = DtdProcessing.Prohibit, XmlResolver = null, MaxCharactersInDocument = MaxSmallBytes });
        var video = XDocument.Load(xml).Root?.Element("VideoSettings")?.Element("RECORD");
        if (video is null) return output;
        foreach (var name in new[] { "Resolution", "IsFullscreen", "UISize", "UIScale", "RefreshRate", "BitDepth", "Brightness", "ShadowDetail", "EquipTextureDetail", "ParticleScale", "BloomActive" })
        {
            var values = video.Elements(name).Take(2).ToArray();
            if (values.Length != 1 || values[0].HasElements) continue;
            var value = values[0].Value.Trim();
            var valid = name switch
            {
                "Resolution" => Regex.IsMatch(value, @"\A[1-9][0-9]{2,4}x[1-9][0-9]{2,4}\z", RegexOptions.CultureInvariant),
                "EquipTextureDetail" => value is "Low" or "Medium" or "High" or "Ultra",
                "IsFullscreen" or "BloomActive" => value is "0" or "1",
                "UIScale" or "Brightness" or "ParticleScale" => double.TryParse(value, NumberStyles.AllowDecimalPoint,
                    CultureInfo.InvariantCulture, out var number) && double.IsFinite(number) && number is >= 0 and <= 1000,
                _ => int.TryParse(value, NumberStyles.None, CultureInfo.InvariantCulture, out var integer) && integer is >= 0 and <= 1000
            };
            if (valid) output.Add(name, value);
        }
        return output;
    }

    private static W101InstallSnapshot Load(string path)
    {
        RejectReparsePoints(path);
        var snapshot = JsonSerializer.Deserialize<W101InstallSnapshot>(GameExperiments.BoundedBytes(path, 8 * 1024 * 1024), GameExperiments.Json);
        return snapshot is { Version: 1, Files.Length: > 0 and <= MaxFiles, VideoSettings: not null } &&
            snapshot.Files.All(file => file is { Path.Length: > 0 and <= 240, Bytes: >= 0 })
            ? snapshot : throw new InvalidDataException("The latest Patch History snapshot is invalid.");
    }

    private static W101PatchFile[] Inventory(string install, CancellationToken token)
    {
        var files = new List<W101PatchFile>();
        void Add(string relative)
        {
            token.ThrowIfCancellationRequested();
            var path = SafePath(install, relative);
            if (!File.Exists(path)) return;
            if (files.Count == MaxFiles) throw new InvalidDataException("Wizard101 patch inventory exceeded its file limit.");
            var (length, modified) = Metadata(path);
            files.Add(new(relative, length, modified, null));
        }
        void AddFolder(string relative, string filter)
        {
            var folder = SafePath(install, relative);
            if (!Directory.Exists(folder)) return;
            foreach (var path in Directory.EnumerateFiles(folder, filter, SearchOption.TopDirectoryOnly))
                Add(relative + "/" + Path.GetFileName(path));
        }
        foreach (var item in Fingerprints) Add(item);
        AddFolder("Bin", "MG_*.dll");
        AddFolder("PatchInfo", "CRC_*.dat");
        AddFolder("Data/GameData", "*.wad");
        return files.OrderBy(item => item.Path, StringComparer.OrdinalIgnoreCase).ToArray();
    }

    private static (long, long) Metadata(string path)
    {
        var file = new FileInfo(path);
        return (file.Length, file.LastWriteTimeUtc.Ticks);
    }

    private static string SafePath(string root, string relative)
    {
        var path = Path.GetFullPath(relative, root);
        if (!Inside(root, path)) throw new InvalidDataException("Invalid installed file path.");
        RejectReparsePoints(path, root);
        return path;
    }

    private static void RejectReparsePoints(string path, string? stop = null)
    {
        for (string? item = path; item is not null && !string.Equals(item, stop, StringComparison.OrdinalIgnoreCase);
            item = Path.GetDirectoryName(item))
        {
            if ((File.Exists(item) || Directory.Exists(item)) && File.GetAttributes(item).HasFlag(FileAttributes.ReparsePoint))
                throw new InvalidDataException("Patch History requires local paths without filesystem links.");
        }
    }

    private static bool Inside(string root, string path)
    {
        var relative = Path.GetRelativePath(root, path);
        return relative != ".." && !relative.StartsWith(".." + Path.DirectorySeparatorChar, StringComparison.Ordinal) &&
            !Path.IsPathFullyQualified(relative);
    }
}
