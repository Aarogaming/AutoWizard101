using System.Drawing.Imaging;
using System.Globalization;
using System.Runtime.InteropServices;
using System.Security.Cryptography;
using System.Text.Json;
using System.Text.Json.Serialization;
using System.Text.RegularExpressions;

namespace ProjectMaelstrom.Utilities;

/// <summary>One level-one group from a fresh preview. Pixel matching is in Rust;
/// the fairgrounds scheduler retains input, focus, cleanup and outcome ownership.</summary>
internal sealed class W101ConjurationMatch : IDisposable
{
    private const int DescriptorBytes = 3072;
    private const int Hidden = 1;
    private const int PreviewRecoveryMs = 26000;
    private const int PreviewRecoverySamples = 230;
    private const string ProfileId = "bastion-conjuration-preview-multiple-reference-v1";
    private static readonly Size ReferenceSize = new(1280, 690);
    private static readonly Rectangle[] Grid = Enumerable.Range(0, 42)
        .Select(index => new Rectangle(534 + index % 7 * 42, 240 + index / 7 * 42, 30, 30)).ToArray();
    private static readonly int[] CenterIndices = [16, 17, 18, 23, 24, 25, 30, 31, 32];
    private static readonly Rectangle[] Slots = CenterIndices.Select(index => Grid[index]).ToArray();

    [UnmanagedFunctionPointer(CallingConvention.Cdecl)]
    private delegate int Describe([In] byte[] rgb, [Out] byte[] descriptor);
    [UnmanagedFunctionPointer(CallingConvention.Cdecl)]
    private delegate int Rank([In] byte[] descriptor, [In] byte[] gallery, [In] byte[] labels, nuint count);
    [UnmanagedFunctionPointer(CallingConvention.Cdecl)]
    private delegate int Same([In] byte[] first, [In] byte[] second);

    private readonly nint _library;
    private readonly Describe _describe;
    private readonly Rank _rank;
    private readonly Same _same;
    private readonly Same _group;
    private readonly byte[] _gallery;
    private readonly byte[] _labels;
    private readonly string[] _identities;
    private readonly byte[][] _cardBacks;
    private byte[][]? _emptyTiles;
    private readonly TileSample?[] _tiles = new TileSample?[Grid.Length];
    private readonly byte[]?[] _slotBacks = new byte[Grid.Length][];
    private sealed record TileSample(byte[] Pixels, byte[] Descriptor, int Label);

    private W101ConjurationMatch(nint library, Describe describe, Rank rank, Same same, Same group,
        byte[] gallery, byte[] labels, string[] identities)
    {
        _library = library;
        _describe = describe;
        _rank = rank;
        _same = same;
        _group = group;
        _gallery = gallery;
        _labels = labels;
        _identities = identities;
        _cardBacks = Enumerable.Range(0, labels.Length).Where(index => labels[index] == Hidden)
            .Select(index => gallery[(index * DescriptorBytes)..((index + 1) * DescriptorBytes)]).ToArray();
    }

    internal static W101ConjurationMatch Load(string libraryPath, string profilePath)
    {
        var library = NativeLibrary.Load(libraryPath);
        try
        {
            var describe = NativeLibrary.GetExport(library, "maelstrom_conjuration_descriptor_v1");
            var rank = NativeLibrary.GetExport(library, "maelstrom_conjuration_rank_v1");
            var same = NativeLibrary.GetExport(library, "maelstrom_conjuration_same_v1");
            var group = NativeLibrary.GetExport(library, "maelstrom_conjuration_group_v1");
            var encode = Marshal.GetDelegateForFunctionPointer<Describe>(describe);
            using var document = JsonDocument.Parse(ReadBounded(profilePath, 128 * 1024));
            var root = document.RootElement;
            var profile = root.GetProperty("profile");
            var manifest = root.GetProperty("references");
            if (profile.GetProperty("profile_id").GetString() != ProfileId ||
                profile.GetProperty("schema_version").GetInt32() != 1)
                throw new InvalidDataException("The level-one Conjuration profile is required.");
            var gallery = new List<byte>();
            var labels = new List<byte>();
            var identities = new List<string> { "unknown", "hidden" };
            var references = profile.GetProperty("references");
            if (references.GetArrayLength() is < 2 or > 64)
                throw new InvalidDataException("The Conjuration gallery is outside its size budget.");
            var folder = Path.GetDirectoryName(profilePath)!;
            foreach (var reference in references.EnumerateArray())
            {
                var state = reference.GetProperty("state").GetString();
                var identity = state switch
                {
                    "hidden" => "hidden",
                    "face_up" => reference.GetProperty("identity").GetString(),
                    _ => null
                };
                if (identity is not { Length: > 0 and <= 32 } || !identity.All(char.IsAsciiLetter) ||
                    identity == "unknown" || state == "face_up" && identity == "hidden")
                    throw new InvalidDataException("Invalid Conjuration template label.");
                if (!identities.Contains(identity)) identities.Add(identity);
                var entry = manifest.GetProperty(reference.GetProperty("key").GetString()!);
                var relative = entry.GetProperty("image").GetString()!;
                var path = Path.GetFullPath(relative, folder);
                if (Path.IsPathRooted(relative) || !path.StartsWith(folder + Path.DirectorySeparatorChar, StringComparison.OrdinalIgnoreCase) ||
                    !Path.GetExtension(path).Equals(".png", StringComparison.OrdinalIgnoreCase))
                    throw new InvalidDataException("Invalid Conjuration template path.");
                var bytes = ReadBounded(path, 64 * 1024);
                if (!Convert.ToHexString(SHA256.HashData(bytes)).Equals(entry.GetProperty("sha256").GetString(), StringComparison.OrdinalIgnoreCase))
                    throw new InvalidDataException("Conjuration template content changed.");
                using var stream = new MemoryStream(bytes, writable: false);
                using var bitmap = new Bitmap(stream);
                if (bitmap.Size != new Size(30, 30))
                    throw new InvalidDataException("Conjuration templates must be 30 by 30 pixels.");
                var descriptor = new byte[DescriptorBytes];
                if (encode(ReadPatch(bitmap, new Rectangle(Point.Empty, bitmap.Size)), descriptor) != 0)
                    throw new InvalidDataException("Rust could not encode a Conjuration template.");
                gallery.AddRange(descriptor);
                labels.Add((byte)identities.IndexOf(identity));
            }
            if (!labels.Contains((byte)Hidden) || identities.Count < 3)
                throw new InvalidDataException("Conjuration templates need card backs and faces.");
            return new(library, encode, Marshal.GetDelegateForFunctionPointer<Rank>(rank),
                Marshal.GetDelegateForFunctionPointer<Same>(same), Marshal.GetDelegateForFunctionPointer<Same>(group),
                gallery.ToArray(), labels.ToArray(), identities.ToArray());
        }
        catch
        {
            NativeLibrary.Free(library);
            throw;
        }
    }

    private static byte[] ReadBounded(string path, int maximum)
    {
        using var file = File.OpenRead(path);
        if (file.Length is <= 0 || file.Length > maximum)
            throw new InvalidDataException("Conjuration evidence exceeds its read budget.");
        var bytes = new byte[checked((int)file.Length)];
        file.ReadExactly(bytes);
        return bytes;
    }

    private static byte[] ReadPatch(Bitmap bitmap, Rectangle area)
    {
        var rgb = new byte[2700];
        var row = new byte[120];
        var data = bitmap.LockBits(area, ImageLockMode.ReadOnly, PixelFormat.Format32bppArgb);
        try
        {
            for (int y = 0; y < 30; y++)
            {
                Marshal.Copy(data.Scan0 + data.Stride * y, row, 0, row.Length);
                for (int x = 0; x < 30; x++)
                {
                    var index = (y * 30 + x) * 3;
                    rgb[index] = row[x * 4 + 2];
                    rgb[index + 1] = row[x * 4 + 1];
                    rgb[index + 2] = row[x * 4];
                }
            }
        }
        finally { bitmap.UnlockBits(data); }
        return rgb;
    }

    internal sealed record PreviewFrame(double Stamp, int[] Slots, [property: JsonIgnore] byte[][]? Appearance = null,
        int[]? ChangedSlots = null);

    internal PreviewFrame Inspect(Bitmap reduced, double stamp, bool fullGrid = false)
    {
        if (reduced.Size != ReferenceSize) return new(stamp, []);
        var slots = fullGrid ? Grid : Slots;
        var appearance = new byte[slots.Length][];
        var labels = new int[slots.Length];
        var changed = new List<int>();
        for (var slot = 0; slot < slots.Length; slot++)
        {
            var gridIndex = fullGrid ? slot : CenterIndices[slot];
            var pixels = ReadPatch(reduced, slots[slot]);
            var cached = _tiles[gridIndex];
            if (cached is not null && pixels.AsSpan().SequenceEqual(cached.Pixels))
            {
                appearance[slot] = cached.Descriptor;
                labels[slot] = cached.Label;
                continue;
            }
            var descriptor = new byte[DescriptorBytes];
            if (_describe(pixels, descriptor) != 0) return new(stamp, []);
            appearance[slot] = descriptor;
            if (fullGrid && cached is not null && _same(cached.Descriptor, descriptor) == 0) changed.Add(slot);
            // An empty tile is a stronger assertion than similar artwork.
            // The loose artwork comparison can confuse tan card faces with
            // the carved board background.
            labels[slot] = fullGrid && _emptyTiles is not null && _emptyTiles.Any(tile => _same(tile, descriptor) != 0)
                ? 0 : _rank(descriptor, _gallery, _labels, (nuint)_labels.Length);
            // The edge columns can render the same back a little darker or
            // shifted. Two frozen back examples must agree on the fallback.
            if (fullGrid)
            {
                if (labels[slot] == Hidden) _slotBacks[gridIndex] = descriptor;
                else if (labels[slot] < 0 && (_slotBacks[gridIndex] is { } localBack && _same(localBack, descriptor) != 0 ||
                    _cardBacks.Where(back => _group(back, descriptor) != 0).Take(2).Count() == 2)) labels[slot] = Hidden;
            }
            _tiles[gridIndex] = new(pixels, descriptor, labels[slot]);
        }
        if (fullGrid && _emptyTiles is null && CenterIndices.Count(index => labels[index] == Hidden) >= 6)
        {
            var outside = Enumerable.Range(0, slots.Length).Except(CenterIndices).ToArray();
            if (outside.All(slot => labels[slot] != Hidden) &&
                outside.Count(slot => _group(appearance[outside[0]], appearance[slot]) != 0) >= 24)
                _emptyTiles = outside.Select(index => appearance[index]).ToArray();
            if (_emptyTiles is not null)
            {
                Array.Clear(_tiles);
                foreach (var slot in outside) labels[slot] = 0;
            }
        }
        return new(stamp, labels, appearance, fullGrid ? changed.ToArray() : null);
    }

    internal static (int First, int Second, int Label)? SelectPair(IEnumerable<PreviewFrame> frames)
    {
        var seen = new int[Slots.Length];
        var cards = new bool[Slots.Length];
        var anchors = new PreviewFrame?[Slots.Length];
        PreviewFrame? previous = null;
        foreach (var frame in frames)
        {
            if (frame.Slots.Length != Slots.Length || !double.IsFinite(frame.Stamp) ||
                previous is not null && frame.Stamp <= previous.Stamp) return null;
            for (int index = 0; index < Slots.Length; index++)
            {
                var label = frame.Slots[index];
                if (!ConfirmPreview(ref anchors[index], frame, index, eligible: label > 0)) continue;
                cards[index] = true;
                if (label == Hidden) continue;
                if (seen[index] == 0) seen[index] = label;
                else if (seen[index] != label) seen[index] = -1;
            }
            previous = frame;
        }
        if (cards.Any(card => !card) || seen.Any(id => id < 0)) return null;
        var pairs = seen.Select((id, slot) => (id, slot)).Where(card => card.id > Hidden)
            .GroupBy(card => card.id).Where(group => group.Count() == 2).OrderBy(group => group.First().slot);
        foreach (var pair in pairs)
            return (pair.First().slot, pair.Last().slot, pair.Key);
        return null;
    }

    private static bool ConfirmPreview(ref PreviewFrame? anchor, PreviewFrame frame, int slot, bool eligible,
        Func<byte[], byte[], bool>? same = null)
    {
        if (!eligible) { anchor = null; return false; }
        if (anchor is null || frame.Stamp - anchor.Stamp > 700 || anchor.Slots[slot] != frame.Slots[slot] ||
            same is not null && !ReferenceEquals(anchor.Appearance![slot], frame.Appearance![slot]) &&
            !same(anchor.Appearance[slot], frame.Appearance[slot]))
        {
            anchor = frame;
            return false;
        }
        if (frame.Stamp - anchor.Stamp < 50) return false;
        anchor = frame;
        return true;
    }

    internal sealed record MatchGroup(int[] Slots, byte[][] Appearances, bool Deduced = false, bool Hypothesis = false);
    internal sealed record FaceEvidence(byte[] Descriptor, int Votes);
    internal sealed record StudyPlan(int[] Active, IReadOnlyList<MatchGroup> Groups,
        IReadOnlyDictionary<int, FaceEvidence[]> Candidates);

    internal static StudyPlan? BuildBacksOnlyPlan(PreviewFrame first, PreviewFrame second, int slotCount)
    {
        if (first.Slots.Length != slotCount || second.Slots.Length != slotCount ||
            !double.IsFinite(first.Stamp) || !double.IsFinite(second.Stamp) ||
            second.Stamp - first.Stamp is < 50 or > 1200 ||
            !first.Slots.AsSpan().SequenceEqual(second.Slots) || second.Slots.Any(slot => slot is not (0 or Hidden))) return null;
        var active = Enumerable.Range(0, slotCount).Where(slot => second.Slots[slot] == Hidden).ToArray();
        return active.Length < 2 ? null : new(active, [], active.ToDictionary(slot => slot, _ => Array.Empty<FaceEvidence>()));
    }

    internal static MatchGroup? SelectAppearanceGroup(IReadOnlyList<PreviewFrame> frames,
        Func<byte[], byte[], bool> same, Func<byte[], byte[], bool>? group = null) =>
        SelectAppearanceGroups(frames, Slots.Length, same, group ?? same, requireAll: false).FirstOrDefault();

    internal static IReadOnlyList<MatchGroup> SelectAppearanceGroups(IReadOnlyList<PreviewFrame> frames, int slotCount,
        Func<byte[], byte[], bool> same, Func<byte[], byte[], bool> group, bool requireAll) =>
        BuildStudyPlan(frames, slotCount, same, group, false) is { } plan &&
            (!requireAll || plan.Groups.Sum(item => item.Slots.Length) == plan.Active.Length) ? plan.Groups : [];

    internal static StudyPlan? BuildStudyPlan(IReadOnlyList<PreviewFrame> frames, int slotCount,
        Func<byte[], byte[], bool> same, Func<byte[], byte[], bool> group, bool permitUnresolved)
    {
        var hadBack = new bool[slotCount];
        var hadEmpty = new bool[slotCount];
        var faces = new List<FaceEvidence>[slotCount];
        var anchors = new PreviewFrame?[slotCount];
        for (var i = 0; i < faces.Length; i++) faces[i] = [];
        PreviewFrame? previous = null;
        foreach (var frame in frames)
        {
            if (frame.Slots.Length != slotCount || frame.Appearance?.Length != slotCount || !double.IsFinite(frame.Stamp) ||
                previous is not null && frame.Stamp <= previous.Stamp) return null;
            var currentBacks = frame.Slots.Count(label => label == Hidden);
            var retainedBacks = previous is null ? currentBacks :
                frame.Slots.Where((label, index) => label == Hidden && previous.Slots[index] == Hidden).Count();
            for (var index = 0; index < slotCount; index++)
            {
                var label = frame.Slots[index];
                var faceUp = label is not (0 or Hidden);
                // An overlapping row transition resets continuity for faces.
                if (faceUp && retainedBacks < 4) anchors[index] = null;
                if (!ConfirmPreview(ref anchors[index], frame, index, !faceUp || currentBacks >= 4, faceUp ? same : null))
                    continue;
                if (label == Hidden) { hadBack[index] = true; continue; }
                if (label == 0) { hadEmpty[index] = true; continue; }

                var face = frame.Appearance[index];
                var existing = faces[index].FindIndex(reference => same(reference.Descriptor, face));
                if (existing < 0) faces[index].Add(new(face, 1));
                else
                {
                    var reference = faces[index][existing];
                    faces[index][existing] = reference with { Votes = reference.Votes + 1 };
                }
            }
            previous = frame;
        }
        var qualified = new Dictionary<int, byte[]>();
        var candidates = new Dictionary<int, FaceEvidence[]>();
        var active = new List<int>();
        for (var slot = 0; slot < faces.Length; slot++)
        {
            if (!hadBack[slot] && hadEmpty[slot] && faces[slot].Count == 0) continue;
            if (!hadBack[slot] || hadEmpty[slot]) return null;
            active.Add(slot);
            var sorted = faces[slot].OrderByDescending(face => face.Votes).Take(2).ToArray();
            candidates[slot] = sorted;
            if (sorted.Length == 0 || sorted.Length == 2 && sorted[0].Votes <= sorted[1].Votes + 1)
            {
                if (permitUnresolved) continue;
                return null;
            }
            qualified[slot] = sorted[0].Descriptor;
        }
        var entries = qualified.Keys.ToArray();
        var similar = new bool[slotCount, slotCount];
        for (var i = 0; i < entries.Length; i++)
        {
            var first = entries[i];
            similar[first, first] = true;
            for (var j = i + 1; j < entries.Length; j++)
            {
                var second = entries[j];
                similar[first, second] = similar[second, first] = group(qualified[first], qualified[second]);
            }
        }
        var groups = new List<MatchGroup>();
        foreach (var first in entries)
        {
            var matches = entries.Where(slot => similar[first, slot]).ToArray();
            if (matches.Length is >= 2 and <= 8 && matches[0] == first &&
                matches.All(left => entries.All(right => similar[left, right] == similar[first, right])))
                groups.Add(new(matches, matches.Select(slot => qualified[slot]).ToArray()));
        }
        return new(active.ToArray(), groups, candidates);
    }

    internal static MatchGroup? DeduceFinalPair(IEnumerable<int> remaining, IReadOnlyList<int> freshSlots, int verifiedMatches)
    {
        var pair = remaining.Order().Take(3).ToArray();
        return verifiedMatches > 0 && pair is [var first, var second] && first != second &&
            pair.All(slot => slot >= 0 && slot < freshSlots.Count && freshSlots[slot] == Hidden)
            ? new(pair, [], Deduced: true) : null;
    }

    internal static MatchGroup? RankRemainingGroup(StudyPlan plan, IEnumerable<int> remaining, IReadOnlyList<int> freshSlots,
        Func<byte[], byte[], bool> similar, IReadOnlyList<int[]>? failedGroups = null)
    {
        var slots = remaining.Order().ToArray();
        if (slots.Length < 3 || slots.Any(slot => slot < 0 || slot >= freshSlots.Count || freshSlots[slot] != Hidden)) return null;
        var options = new List<(MatchGroup Group, int Votes)>();
        foreach (var slot in slots)
            foreach (var seed in plan.Candidates[slot])
            {
                var proposed = slots.Select(candidate => (slot: candidate, evidence: plan.Candidates[candidate]
                    .FirstOrDefault(face => similar(seed.Descriptor, face.Descriptor))))
                    .Where(item => item.evidence is not null).ToArray();
                if (proposed.Length is < 2 or > 8 || proposed[0].slot != slot ||
                    !proposed.All(a => proposed.All(b => similar(a.evidence!.Descriptor, b.evidence!.Descriptor)))) continue;
                var picks = proposed.Select(item => item.slot).ToArray();
                if (failedGroups?.Any(failed => failed.Length == picks.Length && failed.All(picks.Contains)) == true) continue;
                var support = proposed.Min(item => item.evidence!.Votes);
                options.Add((new(picks, proposed.Select(item => item.evidence!.Descriptor).ToArray(), Hypothesis: true), support));
            }
        foreach (var option in options.OrderByDescending(item => item.Votes))
            if (option.Votes > 0 && !options.Any(other => other.Group.Slots.Intersect(option.Group.Slots).Any() &&
                !other.Group.Slots.SequenceEqual(option.Group.Slots) && other.Votes >= option.Votes - 1))
                return option.Group;
        return null;
    }

    internal static bool VerifiedMatchScore(int level, int score, int? observedLevel, int? observedScore,
        int selected, int active, bool cleared) => selected >= 2 && observedScore > score &&
        (observedLevel == level && cleared || observedLevel == level + 1 && selected == active);

    internal static bool IsNextLevel(int level, int score, int? observedLevel, int? observedScore) =>
        observedLevel == level + 1 && observedScore >= score;

    internal static bool ShouldStopAtLevel(int? stopLevel, int level, int score, int? observedLevel, int? observedScore,
        int minimumStopScore = 0, int? maximumStopLevel = null) => stopLevel is { } stop &&
        IsNextLevel(level, score, observedLevel, observedScore) && (maximumStopLevel is { } maximum
            ? observedLevel >= stop && (observedScore >= minimumStopScore || observedLevel >= maximum)
            : observedLevel == stop);

    internal static int? FindMatchContinuation(StudyPlan plan, IEnumerable<int> remaining, byte[] revealed,
        Func<byte[], byte[], bool> similar, bool lastGroup)
    {
        var slots = remaining.Order().ToArray();
        if (lastGroup && slots.Length == 1) return slots[0];
        var ranked = slots.Select(slot => (Slot: slot, Match: plan.Candidates[slot]
                .FirstOrDefault(face => similar(revealed, face.Descriptor))))
            .Where(item => item.Match is { Votes: > 0 }).OrderByDescending(item => item.Match!.Votes).ToArray();
        return ranked.Length > 0 && ranked.Skip(1).All(other => other.Match!.Votes + 1 < ranked[0].Match!.Votes ||
            similar(other.Match.Descriptor, ranked[0].Match!.Descriptor))
            ? ranked[0].Slot : null;
    }

    internal static int? SelectProbeSlot(StudyPlan plan, IEnumerable<int> remaining, IReadOnlyList<int> slots,
        IReadOnlySet<int> probed)
    {
        foreach (var slot in remaining.Where(slot => slot >= 0 && slot < slots.Count &&
            slots[slot] == Hidden && !probed.Contains(slot)).OrderBy(slot => plan.Candidates[slot].Length).ThenBy(slot => slot))
            return slot;
        return null;
    }

    internal sealed record BoardFrame(PreviewFrame Board, int? Score, int? Level, bool Result = false, string? Footer = null)
    {
        [JsonIgnore] internal double Stamp => Board.Stamp;
        [JsonIgnore] internal int[] Slots => Board.Slots;
    }

    internal static bool ShowsNextRound(int level, BoardFrame? frame) =>
        frame is { Result: false } && frame.Level == level + 1 && frame.Slots.Any(slot => slot != 0);

    internal static bool ConfirmsNextRound(int level, BoardFrame first, BoardFrame? second) =>
        ShowsNextRound(level, first) && ShowsNextRound(level, second) && first.Slots.Length == second!.Slots.Length &&
        second.Stamp - first.Stamp is >= 50 and <= 700;

    internal static bool IsLoneProbeFace(BoardFrame? frame, IReadOnlySet<int> active, int slot, int level, int score) =>
        frame is { Result: false } && frame.Level == level && (frame.Score is null || frame.Score == score) && active.Contains(slot) &&
        active.All(index => index >= 0 && index < frame.Slots.Length &&
            (index == slot ? frame.Slots[index] is not (0 or Hidden) : frame.Slots[index] == Hidden));

    private static bool AllRemainingBacks(BoardFrame? frame, IReadOnlySet<int> active, int level, int score) =>
        frame is { Result: false } && frame.Level == level && (frame.Score is null || frame.Score == score) && active.Count > 0 &&
        active.All(slot => (uint)slot < (uint)frame.Slots.Length && frame.Slots[slot] == Hidden);

    internal static bool ConfirmsProbeReset(BoardFrame? first, BoardFrame? second, IReadOnlySet<int> active, int level, int score) =>
        AllRemainingBacks(first, active, level, score) && AllRemainingBacks(second, active, level, score) &&
        second!.Stamp - first!.Stamp is >= 50 and <= 700;

    internal static bool NeedsPeerClearSample(BoardFrame? frame, IReadOnlySet<int> selected, int level, int score) =>
        frame is { Result: false } && frame.Level == level && frame.Score > score &&
        selected.All(slot => (uint)slot < (uint)frame.Slots.Length && frame.Slots[slot] <= 0) &&
        selected.Count(slot => frame.Slots[slot] == 0) >= 2 && selected.Any(slot => frame.Slots[slot] < 0);

    internal static bool ConfirmsBoardClear(BoardFrame? previous, BoardFrame? current,
        IReadOnlySet<int> selected, IReadOnlySet<int> active, int level)
    {
        if (previous is null || current is null || previous.Result || current.Result ||
            previous.Level != level || current.Level != level || current.Stamp - previous.Stamp is not (>= 50 and <= 700) ||
            previous.Slots.Length != current.Slots.Length || selected.Count < 2 || !selected.IsSubsetOf(active)) return false;

        // Preserve the last numeric reading. Two matching board reads prove the
        // selected cards cleared, even when the score could not be read.
        return active.All(slot => (uint)slot < (uint)current.Slots.Length &&
            current.Slots[slot] == (selected.Contains(slot) ? 0 : Hidden) && current.Slots[slot] == previous.Slots[slot]);
    }

    internal static byte[]? ConfirmLoneProbeFace(BoardFrame? before, BoardFrame? after, IReadOnlySet<int> active,
        int slot, int level, int score, Func<byte[], byte[], bool> same)
    {
        if (!IsLoneProbeFace(before, active, slot, level, score) || !IsLoneProbeFace(after, active, slot, level, score) ||
            after!.Stamp - before!.Stamp is < 50 or > 700 || before.Board.Appearance is not { } previous ||
            after.Board.Appearance is not { } current || slot >= previous.Length || slot >= current.Length ||
            previous[slot] is not { } first || current[slot] is not { } second) return null;
        return same(first, second) ? second : null;
    }

    internal bool ConfirmsClearedByPeers(BoardFrame? previous, BoardFrame current, IReadOnlySet<int> selected, int slot)
    {
        if (previous is null || previous.Result || current.Result || current.Level is null || current.Score is null ||
            previous.Level != current.Level || previous.Score != current.Score || current.Stamp - previous.Stamp is not (>= 50 and <= 700) ||
            previous.Slots.Length != current.Slots.Length || previous.Board.Appearance is not { } oldPixels ||
            current.Board.Appearance is not { } newPixels || oldPixels.Length != current.Slots.Length ||
            newPixels.Length != current.Slots.Length || (uint)slot >= (uint)current.Slots.Length || !selected.Contains(slot) ||
            previous.Slots[slot] >= 0 || current.Slots[slot] >= 0 ||
            oldPixels[slot] is not { Length: DescriptorBytes } || newPixels[slot] is not { Length: DescriptorBytes } ||
            _same(oldPixels[slot], newPixels[slot]) == 0) return false;

        // Slot backgrounds can be shifted relative to the original blank
        // gallery. Compare only with already-cleared peers from this match.
        return selected.Where(peer => peer != slot && (uint)peer < (uint)current.Slots.Length &&
            previous.Slots[peer] == 0 && current.Slots[peer] == 0 &&
            NearBlank(oldPixels[slot], oldPixels[peer]) && NearBlank(newPixels[slot], newPixels[peer])).Take(2).Count() == 2;

        bool NearBlank(byte[] sample, byte[] peer)
        {
            if (peer is not { Length: DescriptorBytes } || _group(sample, peer) == 0) return false;
            int difference = 0;
            for (int index = 0; index < DescriptorBytes; index++) difference += Math.Abs(sample[index] - peer[index]);
            return difference <= 16 * DescriptorBytes;
        }
    }

    private sealed record FlipTiming(int Level, int Slot, double CueMs, double RequestMs, double ReceiptMs,
        bool Released, double? FirstObservedMs = null, double? VerifiedMatchMs = null);

    internal static async Task<(StudyPlan? Plan, BoardFrame? Boundary, BoardFrame? ReadyBoard)> RecoverStudyAsync(int level,
        int slots, double after, Func<double, Task<BoardFrame?>> read, Func<bool> canObserve,
        Func<BoardFrame, bool> fresh, Action<PreviewFrame> remember, int maximumSamples = 16, Func<Task>? pace = null,
        Func<double>? activeClock = null)
    {
        var deadline = activeClock?.Invoke() + PreviewRecoveryMs;
        bool WithinRecovery() => canObserve() && (activeClock is null || activeClock() < deadline);
        BoardFrame? previous = null;
        for (int attempt = 0; attempt < maximumSamples && WithinRecovery(); attempt++)
        {
            if (attempt > 0 && pace is not null) await pace().ConfigureAwait(false);
            if (!WithinRecovery()) break;
            var frame = await read(after).ConfigureAwait(false);
            if (frame is null) continue;
            if (!double.IsFinite(frame.Stamp) || frame.Stamp <= after || !fresh(frame)) continue;
            after = frame.Stamp;
            if (frame.Result || ShowsNextRound(level, frame)) return (null, frame, null);
            if (frame.Level != level)
            {
                previous = null;
                continue;
            }
            remember(frame.Board);
            if (previous is not null && previous.Slots.AsSpan().SequenceEqual(frame.Slots))
            {
                if (BuildBacksOnlyPlan(previous.Board, frame.Board, slots) is { } backs) return (backs, null, frame);
                if (frame.Stamp - previous.Stamp < 50) continue;
            }
            previous = frame;
        }
        return (null, null, null);
    }

    internal static (int? Score, int? Level) ParseScore(string line)
    {
        // Windows OCR can space out a large number and confuse round or
        // vertical glyphs. Normalize only inside the anchored numeric fields.
        var match = Regex.Match(line, @"^\s*Score\s*:?\s*([0-9oIl|, ]{1,18})\s+Level\s*:?\s*([0-9oIl| ]{1,5})\s*$",
            RegexOptions.IgnoreCase | RegexOptions.CultureInvariant);
        static int? Digits(string text, int maximum)
        {
            var normalized = string.Concat(text.Where(symbol => symbol is not (' ' or ','))
                .Select(symbol => symbol switch { 'o' or 'O' => '0', 'I' or 'i' or 'l' or 'L' or '|' => '1', _ => symbol }));
            return normalized.Length <= maximum && int.TryParse(normalized, NumberStyles.None, CultureInfo.InvariantCulture,
                out var value) ? value : null;
        }
        if (!match.Success)
        {
            var levelOnly = Regex.Match(line, @"^\s*Level\s*:?\s*([0-9oIl| ]{1,5})\s*$",
                RegexOptions.IgnoreCase | RegexOptions.CultureInvariant);
            var observed = Digits(levelOnly.Groups[1].Value, 2);
            return (null, observed is > 0 ? observed : null);
        }
        var score = Digits(match.Groups[1].Value, 8);
        var level = Digits(match.Groups[2].Value, 2);
        return level is > 0 ? (score, level) : (null, null);
    }

    internal async Task RunAsync(WizwalkerTarget target, Size geometry, string directory, List<PreviewFrame> frames, Func<bool> ready,
        PetDanceMenuInput menu, CancellationToken token,
        Func<int, double, CancellationToken, Task<List<PreviewFrame>>>? captureNext = null,
        Func<string, CancellationToken, Task<bool>>? resume = null, int? stopLevel = null, double afterPlay = -1,
        int minimumStopScore = 0, int? maximumStopLevel = null)
    {
        var report = Path.Combine(directory, "conjuration-match.json");
        var receipts = new List<PetDanceMenuReceipt>();
        var flipTiming = new List<FlipTiming>();
        var snapshots = new PetDanceSnapshotWriter();
        var observed = new List<BoardFrame>();
        string reason = "preview-insufficient";
        bool verified = false;
        bool resultReached = false;
        string? identity = null;
        int[] group = [];
        var rounds = new List<object>();
        var recoveredLevels = new List<object>();
        var probes = new List<object>();
        var probeRecoveries = new List<object>();
        var fullGame = captureNext is not null;
        var layout = fullGame ? Grid : Slots;
        var level = 1;
        var score = 0;
        var lastObservation = frames.Count > 0 ? Math.Max(afterPlay, frames[^1].Stamp) : afterPlay;
        var resumeIndex = 0;
        double resumeWaitMs = 0;
        var probeClicks = 0;
        var resumeBlocked = false;
        StopLevelVerified = null;
        MatchVerified = false;
        NaturalResultReached = false;
        bool CanObserve() => !token.IsCancellationRequested && !resumeBlocked && StopLevelVerified is null &&
            (ready() || resume is not null);
        try
        {
            await using var capture = new W101ModuleObserver.FrameReader(target, geometry, ready);
            var ocr = new PetDanceMenuOcr();
            int readsWithoutFooter = 0;
            async Task<bool> RecoverWindow()
            {
                var waitStarted = FrameTimeline.TimestampMs();
                await capture.DisposeAsync().ConfigureAwait(false);
                if (resume is null || !await resume($"conjuration-play-{++resumeIndex}", token).ConfigureAwait(false))
                {
                    resumeBlocked = true;
                    return false;
                }
                resumeWaitMs += FrameTimeline.TimestampMs() - waitStarted;
                return true;
            }
            async Task<BoardFrame?> Read(double after)
            {
                if (!ready() && !await RecoverWindow().ConfigureAwait(false)) return null;
                if (!ready()) return null;
                BoardFrame frame;
                try
                {
                    frame = await capture.ReadAsync(async (bitmap, stamp, ct) =>
                    {
                        var width = Math.Min(1280, geometry.Width);
                        using var reduced = new Bitmap(bitmap, new Size(width, width * geometry.Height / geometry.Width));
                        var current = Inspect(reduced, stamp, fullGame);
                        if (current.Slots.Length == 0) return new BoardFrame(current, null, null);
                        var footer = await ocr.ReadRegionAsync(reduced, new Rectangle(530, 514, 214, 29), 3, ct).ConfigureAwait(false);
                        var footerText = string.Join(" ", footer.OrderBy(word => word.Bounds.Left).Select(word => word.Text));
                        var stats = ParseScore(footerText);
                        var scoresVisible = false;
                        if (fullGame && stats.Level is null && ++readsWithoutFooter % 3 == 0)
                        {
                            var text = await ocr.ReadAsync(reduced, ct).ConfigureAwait(false);
                            scoresVisible = W101ConjurationInstructions.FindScoresClose(reduced,
                                text.Words.Select(word => word with { Text = word.Text.ToUpperInvariant() }).ToArray()) is not null;
                            if (!scoresVisible && text.Words.Any(word => word.Text.Equals("CONTINUE", StringComparison.OrdinalIgnoreCase)))
                            {
                                var rewards = await W101ConjurationInstructions.ReadRewardsWordsAsync(ocr, reduced, ct).ConfigureAwait(false);
                                scoresVisible = W101ConjurationInstructions.FindRewardsContinue(reduced, rewards) is not null;
                            }
                        }
                        if (stats.Level is not null) readsWithoutFooter = 0;
                        if (observed.Count < 60 || scoresVisible)
                            snapshots.TrySave(reduced, Path.Combine(directory, $"conjuration-match-{observed.Count:D2}.png"));
                        else if (observed.Count % 4 == 0)
                            snapshots.TrySave(reduced, Path.Combine(directory, $"conjuration-recent-{observed.Count / 4 % 6}.png"));
                        return new BoardFrame(current, stats.Score, stats.Level, scoresVisible,
                            footerText[..Math.Min(100, footerText.Length)]);
                    }, token, after).ConfigureAwait(false);
                }
                catch (Exception error) when (error is W101CaptureLayoutChangedException or W101ModuleReadinessChangedException &&
                    resume is not null && !token.IsCancellationRequested && GameInputLease.Current?.RecoveryRequired != true)
                {
                    _ = await RecoverWindow().ConfigureAwait(false);
                    return null;
                }
                catch (Exception error) when (error is InvalidOperationException or OperationCanceledException &&
                    !token.IsCancellationRequested && GameInputLease.Current?.RecoveryRequired != true)
                {
                    return null;
                }
                observed.Add(frame with { Board = frame.Board with { Appearance = null } });
                if (frame.Stamp <= after || frame.Slots.Length != layout.Length || !Fresh(frame)) return null;
                lastObservation = frame.Stamp;
                if (flipTiming.Count > 0 && flipTiming[^1] is { Released: true, FirstObservedMs: null } last &&
                    frame.Level == last.Level && frame.Stamp > last.ReceiptMs)
                    flipTiming[^1] = last with { FirstObservedMs = frame.Stamp };
                if (ShouldStopAtLevel(stopLevel, level, score, frame.Level, frame.Score, minimumStopScore, maximumStopLevel))
                    StopLevelVerified = new(frame.Level!.Value, frame.Score!.Value, frame.Stamp);
                return frame;
            }

            async Task<BoardFrame?> WaitForBoundary()
            {
                if (!fullGame) return null;
                for (var attempt = 0; attempt < 65 && CanObserve(); attempt++)
                {
                    var candidate = await Read(lastObservation).ConfigureAwait(false);
                    if (candidate is { Result: true } || ShowsNextRound(level, candidate))
                        return candidate;
                    await Task.Delay(750, token).ConfigureAwait(false);
                }
                return null;
            }

            bool Fresh(BoardFrame frame)
            {
                var now = FrameTimeline.TimestampMs();
                return ready() && frame.Stamp <= now && now - frame.Stamp <= ModuleRecognition.MaximumAgeMs;
            }

            async Task<bool> Flip(int slot, BoardFrame evidence)
            {
                if (StopLevelVerified is not null) return false;
                var patch = layout[slot];
                var sx = geometry.Width / (float)ReferenceSize.Width;
                var sy = geometry.Height / (float)ReferenceSize.Height;
                var bounds = new RectangleF(patch.X * sx, patch.Y * sy, patch.Width * sx, patch.Height * sy);
                var plan = new PetDancePostGamePlan(PetDanceLifecycleAction.ConjurationFlip, true, "fresh-conjuration-slot", bounds);
                var request = FrameTimeline.TimestampMs();
                var receipt = await menu.DispatchAsync(plan, target.Window, geometry, () => Fresh(evidence), token, ready).ConfigureAwait(false);
                var released = receipt is { Accepted: true, InputReleased: true };
                flipTiming.Add(new(level, slot, evidence.Stamp, request, FrameTimeline.TimestampMs(), released));
                receipts.Add(receipt);
                return released;
            }

            void NoteMatch(BoardFrame frame)
            {
                if (flipTiming.Count > 0 && flipTiming[^1] is { Released: true } last &&
                    frame.Stamp > last.ReceiptMs)
                {
                    flipTiming[^1] = last with { VerifiedMatchMs = frame.Stamp };
                    OperationPerformance.Observe(OperationTimingStage.InputReceiptToVerifiedOutcome, last.ReceiptMs, frame.Stamp);
                }
            }

            async Task<(BoardFrame Frame, int[] Matched)?> Probe(StudyPlan plan, HashSet<int> active, BoardFrame? before,
                HashSet<int> probed, Dictionary<int, FaceEvidence[]> knowledge, int[]? prefix = null,
                HashSet<int>? reserved = null)
            {
                var probeLimit = Math.Clamp(plan.Active.Length * 2, 12, 48);
                var selected = prefix?.ToList() ?? [];
                if (before is null || before.Level != level || before.Result ||
                    !active.All(slot => selected.Contains(slot) || before.Slots[slot] == Hidden) || probeClicks >= probeLimit)
                    return null;
                var basis = before.Score ?? score;
                var current = before;
                var firstFace = selected.Count > 0 ? before.Board.Appearance?[selected[0]] : null;
                if (selected.Count > 0 && firstFace is null) return null;
                while (probeClicks < probeLimit && selected.Count < 6)
                {
                    var eligible = active.Where(slot => !selected.Contains(slot) && current.Slots[slot] == Hidden &&
                        reserved?.Contains(slot) != true).ToArray();
                    var guess = firstFace is null ? null : FindMatchContinuation(plan, eligible, firstFace,
                        (left, right) => _group(left, right) != 0, lastGroup: reserved is null || reserved.Count == 0);
                    guess ??= SelectProbeSlot(plan, eligible, current.Slots, probed);
                    if (guess is not { } slot) return null;
                    probeClicks++;
                    if (!await Flip(slot, current).ConfigureAwait(false)) return null;
                    probed.Add(slot);
                    selected.Add(slot);
                    var dispatched = FrameTimeline.TimestampMs();
                    byte[]? previousFace = null;
                    double previousStamp = -1;
                    byte[]? learned = null;
                    BoardFrame? observedFrame = null;
                    BoardFrame? previousFrame = null;
                    var selectedSlots = selected.ToHashSet();
                    for (int attempt = 0; attempt < 7 && CanObserve(); attempt++)
                    {
                        var frame = await Read(dispatched).ConfigureAwait(false);
                        if (frame is { Result: true }) return (frame, []);
                        if (frame is not null &&
                            (ConfirmsBoardClear(previousFrame, frame, selectedSlots, active, level) ||
                            VerifiedMatchScore(level, basis, frame.Level, frame.Score, selected.Count, active.Count,
                                selected.All(item => frame.Slots[item] == 0 ||
                                    frame.Slots[item] != Hidden && frame.Board.Appearance is { } cells &&
                                    _emptyTiles is not null && _emptyTiles.Any(tile => _group(tile, cells[item]) != 0) &&
                                    knowledge[item].All(face => _group(face.Descriptor, cells[item]) == 0)))))
                        {
                            NoteMatch(frame);
                            probes.Add(new { level, slot, dispatched, outcome = "verified-match" });
                            return (frame, selected.ToArray());
                        }
                        previousFrame = frame;
                        if (frame?.Level != level)
                        {
                            await Task.Delay(100, token).ConfigureAwait(false);
                            continue;
                        }
                        observedFrame = frame;
                        if (frame.Slots[slot] is not (0 or Hidden) && frame.Board.Appearance is { } appearance &&
                            active.All(item => selected.Contains(item) || frame.Slots[item] == Hidden))
                        {
                            var face = appearance[slot];
                            if (previousFace is not null && frame.Stamp - previousStamp is >= 50 and <= 700 && _same(previousFace, face) != 0)
                            {
                                learned = face;
                                knowledge[slot] = [new(face, 3)];
                                break;
                            }
                            previousFace = face;
                            previousStamp = frame.Stamp;
                        }
                        if (selected.Count > 1 && active.All(item => frame.Slots[item] == Hidden)) break;
                        await Task.Delay(100, token).ConfigureAwait(false);
                    }
                    probes.Add(new { level, slot, dispatched, outcome = learned is null ? "unverified-reveal" : "learned-face" });
                    if (observedFrame is null) return null;
                    if (learned is null || firstFace is not null && _group(firstFace, learned) == 0)
                    {
                        // A click can arrive just as the prior mismatch resets,
                        // leaving the latest owned selection face up on its own.
                        BoardFrame? candidate = IsLoneProbeFace(observedFrame, active, slot, level, basis) ? observedFrame : null;
                        BoardFrame? backCandidate = AllRemainingBacks(observedFrame, active, level, basis) ? observedFrame : null;
                        bool adopted = false;
                        for (int attempt = 0; attempt < 6 && CanObserve(); attempt++)
                        {
                            await Task.Delay(120, token).ConfigureAwait(false);
                            var reset = await Read(dispatched).ConfigureAwait(false);
                            if (reset is { Result: true } || ShowsNextRound(level, reset))
                                return (reset!, []);
                            if (ConfirmsProbeReset(backCandidate, reset, active, level, basis)) return (reset!, []);
                            backCandidate = AllRemainingBacks(reset, active, level, basis) ? reset : null;
                            if (ConfirmLoneProbeFace(candidate, reset, active, slot, level, basis,
                                (left, right) => _same(left, right) != 0) is { } recovered)
                            {
                                selected = [slot];
                                firstFace = recovered;
                                knowledge[slot] = [new(recovered, 3)];
                                current = reset!;
                                probeRecoveries.Add(new { level, slot, current.Stamp, outcome = "adopted-lone-owned-selection" });
                                adopted = true;
                                break;
                            }
                            if (candidate is null || reset is { } newer && newer.Stamp - candidate.Stamp >= 50)
                                candidate = IsLoneProbeFace(reset, active, slot, level, basis) ? reset : null;
                        }
                        if (adopted) continue;
                        probeRecoveries.Add(new { level, slot, outcome = "mismatch-reset-unverified" });
                        return null;
                    }
                    firstFace ??= learned;
                    current = observedFrame;
                }
                return null;
            }

            async Task<(BoardFrame Frame, int[] Revealed)?> PlayGroup(MatchGroup match, HashSet<int> active,
                StudyPlan plan, HashSet<int> reserved, HashSet<int> probed, Dictionary<int, FaceEvidence[]> knowledge,
                BoardFrame? startingEvidence = null)
            {
                byte[]? deducedAppearance = null;
                double deducedAt = -1;
                var continuations = 0;
                bool Revealed(BoardFrame frame, int slot) =>
                    frame.Slots[slot] is not (0 or Hidden) && frame.Board.Appearance is { } pixels &&
                        (match.Deduced ? StableDeduced(frame, pixels[slot]) :
                            _group(pixels[slot], match.Appearances[Array.IndexOf(match.Slots, slot)]) != 0);
                bool StableDeduced(BoardFrame frame, byte[] sample)
                {
                    if (deducedAppearance is not null && frame.Stamp - deducedAt is >= 50 and <= 700 &&
                        _same(sample, deducedAppearance) != 0) return true;
                    deducedAppearance = sample;
                    deducedAt = frame.Stamp;
                    return false;
                }
                bool SameRound(BoardFrame? frame) => frame is { Result: false } && frame.Level == level && (fullGame || frame.Score >= score);
                var first = match.Slots[0];
                // Other rows can still be fading during the preview. Only the
                // clicked slot needs to be independently readable this frame.
                bool CanStart(BoardFrame? frame) => SameRound(frame) &&
                    (match.Deduced ? active.All(slot => frame!.Slots[slot] == Hidden) :
                        frame!.Slots[first] == Hidden || Revealed(frame, first));

                reason = "no-fresh-board";
                var before = startingEvidence is { } confirmed && Fresh(confirmed)
                    ? confirmed : await Read(lastObservation).ConfigureAwait(false);
                for (int attempt = 0; attempt < 4 && CanObserve() && !CanStart(before); attempt++)
                {
                    await Task.Delay(120, token).ConfigureAwait(false);
                    before = await Read(lastObservation).ConfigureAwait(false);
                }
                if (!CanStart(before)) return null;
                score = before!.Score ?? score;

                reason = "first-click-rejected";
                if (!await Flip(first, before).ConfigureAwait(false)) return null;
                var dispatched = FrameTimeline.TimestampMs();
                var seen = await Read(dispatched).ConfigureAwait(false);
                for (int selected = 1; selected <= match.Slots.Length; selected++)
                {
                    var revealed = match.Slots.Take(selected).ToHashSet();
                    bool RevealedAsExpected(BoardFrame? frame) => SameRound(frame) &&
                        active.All(slot => revealed.Contains(slot) ? Revealed(frame!, slot) : frame!.Slots[slot] == Hidden);
                    bool Expected(BoardFrame? frame) => selected < match.Slots.Length && RevealedAsExpected(frame);
                    bool Cleared(BoardFrame frame, int slot) => frame.Slots[slot] == 0 ||
                        frame.Slots[slot] != Hidden && frame.Board.Appearance is { } pixels &&
                        _emptyTiles is not null && _emptyTiles.Any(tile => _group(tile, pixels[slot]) != 0) &&
                        (match.Deduced ? deducedAppearance is not null && _group(deducedAppearance, pixels[slot]) == 0 :
                            !Revealed(frame, slot));
                    BoardFrame? previous = null;
                    bool Matched(BoardFrame? frame) => fullGame && ConfirmsBoardClear(previous, frame, revealed, active, level) ||
                        frame is not null &&
                        VerifiedMatchScore(level, score, frame.Level, frame.Score, selected, active.Count,
                            revealed.All(slot => fullGame ? Cleared(frame, slot) || ConfirmsClearedByPeers(previous, frame, revealed, slot) :
                                frame.Slots[slot] != Hidden));

                    reason = selected == match.Slots.Length ? "positive-score-unverified" : $"reveal-{selected}-unverified";
                    for (int attempt = 0; attempt < 4 && CanObserve() && !Expected(seen) && !Matched(seen); attempt++)
                    {
                        await Task.Delay(120, token).ConfigureAwait(false);
                        previous = seen;
                        seen = await Read(dispatched).ConfigureAwait(false);
                    }
                    if (fullGame && selected == match.Slots.Length && NeedsPeerClearSample(seen, revealed, level, score) &&
                        !Matched(seen) && CanObserve())
                    {
                        previous = seen;
                        await Task.Delay(80, token).ConfigureAwait(false);
                        seen = await Read(previous!.Stamp).ConfigureAwait(false);
                    }
                    if (Matched(seen))
                    {
                        NoteMatch(seen!);
                        return (seen!, match.Slots.Take(selected).ToArray());
                    }
                    if (!Expected(seen))
                    {
                        if (!fullGame || match.Deduced || selected != match.Slots.Length || continuations >= 3 ||
                            !RevealedAsExpected(seen) || seen!.Board.Appearance is not { } artwork)
                            return null;
                        var unresolved = active.Where(slot => !revealed.Contains(slot) && !reserved.Contains(slot));
                        var face = artwork[first];
                        var extra = FindMatchContinuation(plan, unresolved, face, (left, right) => _group(left, right) != 0,
                            lastGroup: reserved.Count == 0);
                        if (extra is null)
                            return await Probe(plan, active, seen, probed, knowledge, match.Slots.Take(selected).ToArray(), reserved)
                                .ConfigureAwait(false);
                        match = match with { Slots = [.. match.Slots, extra.Value], Appearances = [.. match.Appearances, face] };
                        group = match.Slots;
                        identity = "continued-from-confirmed-reveal";
                        continuations++;
                    }
                    score = seen!.Score ?? score;
                    reason = $"click-{selected + 1}-rejected";
                    if (!await Flip(match.Slots[selected], seen).ConfigureAwait(false)) return null;
                    dispatched = FrameTimeline.TimestampMs();
                    seen = await Read(dispatched).ConfigureAwait(false);
                }
                return null;
            }

            var preview = frames;
            async Task<bool> Advance(BoardFrame? boundary, bool cleared)
            {
                if (StopLevelVerified is not null) return false;
                if (captureNext is not null && ShowsNextRound(level, boundary) &&
                    !IsNextLevel(level, score, boundary!.Level, boundary.Score))
                {
                    // A new level without a score needs a second fresh board read before starting its plan.
                    var previous = boundary!;
                    boundary = null;
                    for (int attempt = 0; attempt < 8 && CanObserve(); attempt++)
                    {
                        await Task.Delay(90, token).ConfigureAwait(false);
                        var next = await Read(lastObservation).ConfigureAwait(false);
                        if (next is { Result: true } || ConfirmsNextRound(level, previous, next))
                        {
                            boundary = next;
                            break;
                        }
                        if (ShowsNextRound(level, next)) previous = next!;
                    }
                }
                if (boundary is { Result: true })
                {
                    resultReached = true;
                    reason = cleared ? "natural-result-after-cleared-levels" : reason + "-then-natural-result";
                    return false;
                }
                if (captureNext is null || !ShowsNextRound(level, boundary)) return false;
                if (!cleared)
                    recoveredLevels.Add(new { level, nextLevel = boundary!.Level, nextScore = boundary.Score, reason });
                level = boundary!.Level!.Value;
                score = boundary.Score ?? score;
                await capture.DisposeAsync().ConfigureAwait(false);
                preview = await captureNext(level, boundary.Stamp, token).ConfigureAwait(false);
                if (preview.Count > 0) lastObservation = preview[^1].Stamp;
                return true;
            }
            while (CanObserve())
            {
                StudyPlan? Plan() => BuildStudyPlan(preview, layout.Length,
                    (left, right) => _same(left, right) != 0, (left, right) => _group(left, right) != 0, permitUnresolved: fullGame);
                var plan = Plan();
                BoardFrame? recoveredBoundary = null;
                BoardFrame? recoveredBoard = null;
                if (fullGame)
                {
                    // Higher rounds can flash their rows for many seconds before
                    // the whole board becomes playable. Keep observing that phase.
                    var recovered = await RecoverStudyAsync(level, layout.Length, lastObservation, Read,
                        CanObserve, Fresh, preview.Add, PreviewRecoverySamples, () => Task.Delay(75, token),
                        () => FrameTimeline.TimestampMs() - resumeWaitMs).ConfigureAwait(false);
                    recoveredBoundary = recovered.Boundary;
                    recoveredBoard = recovered.ReadyBoard;
                    plan = Plan();
                    if (recovered.Plan is { } backs &&
                        (plan is null || !plan.Active.AsSpan().SequenceEqual(backs.Active))) plan = backs;
                }
                if (plan is null || plan.Groups.Count == 0 && (!fullGame || plan.Active.Length == 0) ||
                    recoveredBoundary is not null || fullGame && recoveredBoard is null)
                {
                    reason = "preview-insufficient";
                    if (await Advance(recoveredBoundary ?? await WaitForBoundary().ConfigureAwait(false), cleared: false).ConfigureAwait(false))
                        continue;
                    return;
                }
                var active = plan.Active.ToHashSet();
                var knowledge = plan.Candidates.ToDictionary(entry => entry.Key, entry => entry.Value);
                plan = plan with { Candidates = knowledge };
                var probed = new HashSet<int>();
                probeClicks = 0;
                var known = fullGame ? null : SelectPair(preview);
                BoardFrame? outcome = null;
                var pending = new Queue<MatchGroup>(plan.Groups);
                var matchedGroups = new List<int[]>();
                var failedGroups = new List<int[]>();
                var hypotheses = 0;
                while (active.Count > 0)
                {
                    if (!pending.TryDequeue(out var match))
                    {
                        reason = "remaining-artwork-unresolved";
                        // The last agreeing frame can be the end of a brief
                        // window between preview flashes. Use it while fresh.
                        var current = recoveredBoard is { } confirmed && Fresh(confirmed)
                            ? confirmed : await Read(lastObservation).ConfigureAwait(false);
                        recoveredBoard = null;
                        if (fullGame)
                        {
                            for (int attempt = 0; attempt < 16 && CanObserve() && current is not { Result: true } &&
                                !ShowsNextRound(level, current) &&
                                (current?.Level != level ||
                                    !active.All(slot => current.Slots[slot] == Hidden)); attempt++)
                            {
                                await Task.Delay(70, token).ConfigureAwait(false);
                                current = await Read(lastObservation).ConfigureAwait(false);
                            }
                        }
                        var inferred = current?.Level == level && (fullGame || current.Score >= score)
                            ? DeduceFinalPair(active, current.Slots, matchedGroups.Count) ??
                                (hypotheses < 2 ? RankRemainingGroup(plan, active, current.Slots,
                                    (left, right) => _group(left, right) != 0, failedGroups) : null) : null;
                        if (inferred is null)
                        {
                            if (fullGame && await Probe(plan, active, current, probed, knowledge).ConfigureAwait(false) is { } explored)
                            {
                                outcome = explored.Frame;
                                if (explored.Frame.Result) break;
                                if (explored.Frame.Score is { } probeScore) score = probeScore;
                                if (explored.Matched.Length > 0)
                                {
                                    verified = true;
                                    active.ExceptWith(explored.Matched);
                                    matchedGroups.Add(explored.Matched);
                                    hypotheses = 0;
                                }
                                continue;
                            }
                            outcome = current is { Result: true } || ShowsNextRound(level, current)
                                ? current : await WaitForBoundary().ConfigureAwait(false);
                            break;
                        }
                        if (inferred.Hypothesis) hypotheses++;
                        match = inferred;
                    }
                    group = match.Slots;
                    identity = match.Deduced ? "deduced-final-pair" : match.Hypothesis ? "supported-alternative" :
                        known is { } pair && group.SequenceEqual([pair.First, pair.Second])
                        ? _identities[pair.Label] : "preview-artwork";
                    var beforeGroup = receipts.Count;
                    var played = await PlayGroup(match, active, plan, pending.SelectMany(item => item.Slots).ToHashSet(),
                        probed, knowledge, recoveredBoard).ConfigureAwait(false);
                    recoveredBoard = null;
                    if (played?.Frame is { Result: true } ended)
                    {
                        outcome = ended;
                        break;
                    }
                    if (played is null || played.Value.Frame.Score is null && played.Value.Revealed.Length == 0)
                    {
                        if (fullGame && active.Count > 2 && receipts.Count > beforeGroup &&
                            receipts[^1] is { Accepted: true, InputReleased: true })
                        {
                            BoardFrame? previousReset = null;
                            for (int attempt = 0; attempt < 8 && CanObserve(); attempt++)
                            {
                                var reset = await Read(lastObservation).ConfigureAwait(false);
                                if (reset is { Result: true } || ShowsNextRound(level, reset))
                                {
                                    outcome = reset;
                                    break;
                                }
                                if (ConfirmsProbeReset(previousReset, reset, active, level, score))
                                {
                                    recoveredBoard = reset;
                                    failedGroups.Add(match.Slots);
                                    probeRecoveries.Add(new { level, group = match.Slots, outcome = "verified-mismatch-reset" });
                                    break;
                                }
                                previousReset = AllRemainingBacks(reset, active, level, score) ? reset : null;
                                await Task.Delay(120, token).ConfigureAwait(false);
                            }
                            if (recoveredBoard is not null) continue;
                        }
                        outcome = outcome is { Result: true } || ShowsNextRound(level, outcome)
                            ? outcome : await WaitForBoundary().ConfigureAwait(false);
                        break;
                    }
                    outcome = played.Value.Frame;
                    var scoreAdvanced = outcome.Score > score;
                    score = outcome.Score ?? score;
                    if (played.Value.Revealed.Length == 0) continue;
                    verified = true;
                    reason = scoreAdvanced ? "positive-score-after-match" : "verified-board-clear";
                    var matched = played.Value.Revealed;
                    active.ExceptWith(matched);
                    matchedGroups.Add(matched);
                    hypotheses = 0;
                    if (!fullGame) return;
                    var unplayed = match.Slots.Length - matched.Length;
                    if (unplayed > 1)
                        pending.Enqueue(new(match.Slots[^unplayed..], match.Appearances[^unplayed..], Hypothesis: match.Hypothesis));
                }
                if (active.Count != 0)
                {
                    if (await Advance(outcome, cleared: false).ConfigureAwait(false)) continue;
                    return;
                }
                rounds.Add(new { level, score = outcome?.Score, lastKnownScore = score, groups = matchedGroups });
                reason = "next-level-unverified";
                for (int attempt = 0; attempt < 15 && CanObserve() && outcome is not { Result: true } &&
                    !ShowsNextRound(level, outcome); attempt++)
                {
                    await Task.Delay(220, token).ConfigureAwait(false);
                    outcome = await Read(lastObservation).ConfigureAwait(false);
                }
                if (!await Advance(outcome, cleared: true).ConfigureAwait(false)) return;
            }
        }
        catch (Exception error) when (!ready() && error is IOException or InvalidOperationException)
        {
            reason = "focus-paused";
        }
        finally
        {
            if (StopLevelVerified is not null) reason = "quick-refill-level-reached";
            await snapshots.CompleteAsync().WaitAsync(TimeSpan.FromSeconds(3)).ConfigureAwait(false);
            var responseTiming = new
            {
                cueToRequest = TimingDistribution.Create(flipTiming.Select(item => item.RequestMs - item.CueMs).ToArray()),
                requestToReceipt = TimingDistribution.Create(flipTiming.Where(item => item.Released)
                    .Select(item => item.ReceiptMs - item.RequestMs).ToArray()),
                receiptToObserved = TimingDistribution.Create(flipTiming.Where(item => item.FirstObservedMs.HasValue)
                    .Select(item => item.FirstObservedMs!.Value - item.ReceiptMs).ToArray()),
                receiptToVerifiedMatch = TimingDistribution.Create(flipTiming.Where(item => item.VerifiedMatchMs.HasValue)
                    .Select(item => item.VerifiedMatchMs!.Value - item.ReceiptMs).ToArray())
            };
            GameExperiments.WriteAtomic(report, new { verified, resultReached, reason, identity, group, rounds, recoveredLevels,
                probes, probeRecoveries, frames, receipts, observed, stopLevel = StopLevelVerified, flipTiming, responseTiming,
                snapshots = new { snapshots.Saved, snapshots.Skipped, snapshots.Error } });
            MatchVerified = verified;
            NaturalResultReached = resultReached;
        }
    }

    internal sealed record LevelStop(int Level, int Score, double CapturedMs);
    internal LevelStop? StopLevelVerified { get; private set; }
    internal bool MatchVerified { get; private set; }
    internal bool NaturalResultReached { get; private set; }

    public void Dispose() => NativeLibrary.Free(_library);
}
