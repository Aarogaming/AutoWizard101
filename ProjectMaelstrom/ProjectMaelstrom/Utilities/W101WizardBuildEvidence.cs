using System.Buffers.Binary;
using System.Globalization;
using System.Security.Cryptography;
using System.Text.Json;

namespace ProjectMaelstrom.Utilities;

internal sealed record W101WizardBuildBackend(W101WizardSubject Subject, int Level, int Gold,
    IReadOnlyDictionary<string, JsonElement> Resources, string SourceRunId, string? CombatOwnerId);

/// <summary>ItemId identifies the equipped instance. ItemStateSha256 covers its modifiers.
/// A present slot with both fields null is observed empty.</summary>
internal sealed record W101GearSlot(string Slot, string? ItemId, string? ItemStateSha256);
internal sealed record W101GearObservation(WizwalkerTarget Target, W101WizardSubject Subject,
    long ObservedUtcTicks, string EvidenceSha256, W101GearSlot[] Slots);
internal sealed record W101BoundGear(string LoadoutSha256, W101GearSlot[] Slots, long BeforeUtcTicks,
    long AfterUtcTicks, string BeforeEvidenceSha256, string AfterEvidenceSha256);

/// <summary>Joins already observed evidence. The screen's per-school totals remain separately sourced.</summary>
internal static class W101WizardBuildEvidence
{
    private static readonly string[] SlotNames =
        ["amulet", "athame", "boots", "deck", "hat", "mount", "pet", "ring", "robe", "wand"];

    private static bool Digest(string? value) => value is { Length: 64 } && value.All(Uri.IsHexDigit);
    private static bool Fresh(long observation, long at) =>
        observation > 0 && observation <= at && at - observation <= TimeSpan.FromSeconds(2).Ticks;

    internal static W101WizardBuildBackend? Read(W101UiTreeResult? reading, WizwalkerTarget expectedTarget,
        long sheetUtcTicks, int sheetLevel)
    {
        if (reading is null || reading.Target != expectedTarget || !Fresh(reading.StatesObservedUtcTicks, sheetUtcTicks) ||
            string.IsNullOrWhiteSpace(reading.RunId)) return null;
        var facts = new Dictionary<string, JsonElement>();
        var subject = W101WizardFacts.AddObserved(facts, reading, sheetUtcTicks);
        if (subject is null || facts["wizard.level"].GetInt32() != sheetLevel ||
            reading.WizardSubject is { } other && !W101WizardFacts.SameSubject(other, subject)) return null;
        var resources = new Dictionary<string, JsonElement>();
        W101ResourceFacts.Add(resources, reading.Resources, reading.StatesObservedUtcTicks);
        string? combatOwner = null;
        if (reading.CombatContext is { DuelCandidates: { Status: "matched" } duel, FieldCandidates: { } fields } &&
            W101UiTreeOperation.ValidCombatContext(reading, true, sheetUtcTicks))
        {
            var matches = fields.Participants.Where(p => p.IsPlayer && duel.ParticipantOwnerIds.Contains(p.OwnerId) &&
                MatchesCombatOwner(subject.VerifiedCharacterId, p.OwnerId)).ToArray();
            if (matches.Length == 1) combatOwner = matches[0].OwnerId;
        }
        return new(subject, sheetLevel, facts["gold.current"].GetInt32(), resources, reading.RunId, combatOwner);
    }

    /// <summary>Reproduces the character-key domain and byte order of tools/w101_identity.py.</summary>
    internal static bool MatchesCombatOwner(string? characterKey, string? ownerId)
    {
        if (!Digest(characterKey) || !ulong.TryParse(ownerId, NumberStyles.None, CultureInfo.InvariantCulture, out var number)
            || number == 0 || number.ToString(CultureInfo.InvariantCulture) != ownerId) return false;
        ReadOnlySpan<byte> domain = "maelstrom.w101.character-id.v1\0"u8;
        Span<byte> payload = stackalloc byte[domain.Length + sizeof(ulong)];
        domain.CopyTo(payload);
        BinaryPrimitives.WriteUInt64LittleEndian(payload[domain.Length..], number);
        return Convert.ToHexString(SHA256.HashData(payload)).Equals(characterKey, StringComparison.OrdinalIgnoreCase);
    }

    /// <summary>Pairs two complete externally observed loadouts around both photographed pages.
    /// The reported evidence references remain available for independent replay.</summary>
    internal static W101BoundGear? BindGear(WizwalkerTarget target, W101WizardSubject subject, long mainUtcTicks,
        long advancedUtcTicks, W101GearObservation? before, W101GearObservation? after)
    {
        if (before is null || after is null || !W101WizardFacts.ValidSubject(subject) ||
            !Digest(subject.VerifiedCharacterId) || !Digest(target.ImageSha256) || target.Handle <= 0 || target.ProcessId <= 0 ||
            target.StartedUtcTicks != subject.Generation || before.Target != target || after.Target != target ||
            !W101WizardFacts.SameSubject(subject, before.Subject) || !W101WizardFacts.SameSubject(subject, after.Subject) ||
            !Fresh(before.Subject.ObservedUtcTicks, before.ObservedUtcTicks) || !Fresh(after.Subject.ObservedUtcTicks, after.ObservedUtcTicks) ||
            !Fresh(before.ObservedUtcTicks, Math.Min(mainUtcTicks, advancedUtcTicks)) ||
            !Fresh(Math.Max(mainUtcTicks, advancedUtcTicks), after.ObservedUtcTicks) ||
            before.ObservedUtcTicks >= after.ObservedUtcTicks || !Digest(before.EvidenceSha256) || !Digest(after.EvidenceSha256)) return null;
        var first = Normalize(before.Slots);
        var last = Normalize(after.Slots);
        if (first is null || last is null || !first.SequenceEqual(last)) return null;
        var hash = Convert.ToHexString(SHA256.HashData(JsonSerializer.SerializeToUtf8Bytes(first))).ToLowerInvariant();
        return new(hash, first, before.ObservedUtcTicks, after.ObservedUtcTicks, before.EvidenceSha256, after.EvidenceSha256);
    }

    private static W101GearSlot[]? Normalize(W101GearSlot[]? rows)
    {
        if (rows is null || rows.Length != SlotNames.Length || rows.Any(row => row is null)) return null;
        var ordered = rows.OrderBy(row => row.Slot, StringComparer.Ordinal).ToArray();
        for (var i = 0; i < ordered.Length; i++)
        {
            var row = ordered[i];
            if (row.Slot != SlotNames[i]) return null;
            if (row.ItemId is null && row.ItemStateSha256 is null) continue;
            if (string.IsNullOrWhiteSpace(row.ItemId) || row.ItemId.Length > 128 || row.ItemId != row.ItemId.Trim() ||
                row.ItemId.Any(char.IsControl) || !Digest(row.ItemStateSha256)) return null;
            ordered[i] = row with { ItemStateSha256 = row.ItemStateSha256!.ToLowerInvariant() };
        }
        var populated = ordered.Where(row => row.ItemId is not null).Select(row => row.ItemId).ToArray();
        return populated.Distinct(StringComparer.Ordinal).Count() == populated.Length ? ordered : null;
    }
}
