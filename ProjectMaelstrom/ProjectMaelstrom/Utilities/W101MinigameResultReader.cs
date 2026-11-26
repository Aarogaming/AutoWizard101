using System.Diagnostics;
using System.Globalization;
using System.Text;

namespace ProjectMaelstrom.Utilities;

internal sealed record W101HostMinigameResult(string Game, int Score);

/// <summary>Reads only new post-game host events from the selected client's
/// local log. A host candidate supplies neither a click nor a verified reward.</summary>
internal sealed class W101MinigameResultReader : IDisposable
{
    private const string Marker = "Post-Minigame Interface loaded for ";
    private const string ScoreField = " with score = ";
    private const int MaximumReadBytes = 65536;
    private readonly FileStream _source;
    private readonly W101FairgroundsGame _game;
    private readonly Func<bool> _targetCurrent;
    private readonly bool _discardInitialPartial;
    private readonly long _start;

    private W101MinigameResultReader(FileStream stream, W101FairgroundsGame game, Func<bool> targetCurrent)
    {
        _source = stream;
        _game = game;
        _targetCurrent = targetCurrent;
        _start = stream.Length;
        if (_start > 0)
        {
            stream.Position = _start - 1;
            _discardInitialPartial = stream.ReadByte() != '\n';
        }
    }

    internal static W101MinigameResultReader? ForClient(WizwalkerTarget target, W101FairgroundsGame game) =>
        target.ProcessName == "WizardGraphicalClient" && Path.GetDirectoryName(target.ImagePath) is { Length: > 0 } folder
            ? Open(Path.Combine(folder, "WizardClient.log"), game, target.IsCurrent) : null;

    internal static W101MinigameResultReader? ForClient(GameWindow target, W101FairgroundsGame game)
    {
        if (target.ProcessName != "WizardGraphicalClient" || !GameWindows.IsCurrent(target)) return null;
        try
        {
            using var process = Process.GetProcessById(target.ProcessId);
            return Path.GetDirectoryName(process.MainModule?.FileName) is { Length: > 0 } folder
                ? Open(Path.Combine(folder, "WizardClient.log"), game, () => GameWindows.IsCurrent(target)) : null;
        }
        catch (Exception error) when (error is ArgumentException or InvalidOperationException or System.ComponentModel.Win32Exception) { return null; }
    }

    internal static W101MinigameResultReader? Open(string path, W101FairgroundsGame game, Func<bool> targetCurrent)
    {
        if (!targetCurrent()) return null;
        try
        {
            var stream = new FileStream(path, FileMode.Open, FileAccess.Read, FileShare.ReadWrite | FileShare.Delete);
            try { return new(stream, game, targetCurrent); }
            catch { stream.Dispose(); throw; }
        }
        catch (Exception error) when (error is IOException or UnauthorizedAccessException) { return null; }
    }

    internal W101HostMinigameResult? Read()
    {
        if (!_targetCurrent()) return null;
        try
        {
            var end = _source.Length;
            if (end <= _start) return null;
            var offset = Math.Max(_start, end - MaximumReadBytes);
            _source.Position = offset;
            var bytes = new byte[(int)(end - offset)];
            _source.ReadExactly(bytes);
            var first = offset > _start || _discardInitialPartial ? Array.IndexOf(bytes, (byte)'\n') + 1 : 0;
            if ((offset > _start || _discardInitialPartial) && first == 0) return null;
            var last = Array.LastIndexOf(bytes, (byte)'\n');
            if (last < first || !_targetCurrent()) return null;
            W101HostMinigameResult? result = null;
            foreach (var line in Encoding.UTF8.GetString(bytes, first, last - first).Split('\n'))
            {
                if (Parse(line, _game) is not { } candidate) continue;
                if (result is not null && result != candidate) return null;
                result = candidate;
            }
            return result;
        }
        catch (Exception error) when (error is IOException or UnauthorizedAccessException) { return null; }
    }

    internal static W101HostMinigameResult? Parse(string line, W101FairgroundsGame game)
    {
        var start = line.IndexOf(Marker, StringComparison.Ordinal);
        if (start is < 0 or > 128 || line.Length > 300) return null;
        var data = line.AsSpan(start + Marker.Length).TrimEnd();
        var divider = data.IndexOf(ScoreField, StringComparison.Ordinal);
        if (divider < 1) return null;
        var name = data[..divider];
        var alias = game.Id switch
        {
            "conjuration" => "concentration",
            "dueling-diego" => "Dueling_Diego",
            "sorcery-stones" => "Soblocks",
            _ => game.ScenePrefix
        };
        return (name.Equals(alias, StringComparison.OrdinalIgnoreCase) ||
                name.Equals(game.ScenePrefix, StringComparison.OrdinalIgnoreCase)) &&
                int.TryParse(data[(divider + ScoreField.Length)..], NumberStyles.None, CultureInfo.InvariantCulture, out var score)
            ? new(game.Id, score) : null;
    }

    internal static string? ResultControl(W101FairgroundsGame game, ModuleVisualRecognition? panel, bool rewardsSettled)
    {
        var expected = panel?.Scene == game.Scores ? game.Close.ControlId :
            panel?.Scene == game.Rewards && rewardsSettled ? game.ContinueRewards.ControlId : null;
        return expected is not null && panel!.Controls.Count(control => control.ControlId == expected &&
            ModuleRecognition.ValidBounds(control.Bounds, panel.Frame.Geometry)) == 1 ? expected : null;
    }

    internal static int? AgreedScoreIncrease(int? before, int? after, int? confirmation) =>
        before is >= 0 and <= 99999999 && after is >= 0 and <= 99999999 && after > before && after == confirmation ? after : null;

    public void Dispose() => _source.Dispose();
}
