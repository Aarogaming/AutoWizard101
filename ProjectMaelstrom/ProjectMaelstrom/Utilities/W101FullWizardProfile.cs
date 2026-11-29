using System.Security.Cryptography;

namespace ProjectMaelstrom.Utilities;

/// <summary>Builds a new screenshot-backed profile. Optional capture receipts must identify these exact images.</summary>
internal static class W101FullWizardProfile
{
    internal sealed record Capture(string MainSha256, string AdvancedSha256, WizwalkerTarget Target,
        long MainUtcTicks, long AdvancedUtcTicks, W101UiTreeResult? MainObservation, W101UiTreeResult? AdvancedObservation,
        W101GearObservation? GearBefore, W101GearObservation? GearAfter);

    internal static W101WizardBuildBackend? JoinPages(W101WizardBuildBackend? first, W101WizardBuildBackend? second)
    {
        if (first is null || second is null) return null;
        if (!W101WizardFacts.SameSubject(first.Subject, second.Subject))
            throw new InvalidDataException("The wizard changed between the two pages. Capture both pages again.");
        return second;
    }

    internal static async Task<W101FullStatSheet.Profile> FromFilesAsync(string mainPath, string advancedPath,
        string output, CancellationToken token, WizwalkerTarget? target = null, long mainTicks = 0, long advancedTicks = 0,
        W101UiTreeResult? mainEvidence = null, W101UiTreeResult? advancedEvidence = null, string? expectedName = null,
        Capture? capture = null)
    {
        var first = GameExperiments.BoundedBytes(mainPath, 32_000_000);
        var second = GameExperiments.BoundedBytes(advancedPath, 32_000_000);
        var mainHash = Convert.ToHexString(SHA256.HashData(first));
        var advancedHash = Convert.ToHexString(SHA256.HashData(second));
        if (capture is not null)
        {
            if (!mainHash.Equals(capture.MainSha256, StringComparison.OrdinalIgnoreCase) ||
                !advancedHash.Equals(capture.AdvancedSha256, StringComparison.OrdinalIgnoreCase) ||
                capture.MainUtcTicks <= 0 || capture.AdvancedUtcTicks < capture.MainUtcTicks)
                throw new InvalidDataException("The capture receipt does not match these character-sheet pages.");
            target = capture.Target;
            mainTicks = capture.MainUtcTicks;
            advancedTicks = capture.AdvancedUtcTicks;
            mainEvidence = capture.MainObservation;
            advancedEvidence = capture.AdvancedObservation;
        }
        using var mainStream = new MemoryStream(first);
        using var advancedStream = new MemoryStream(second);
        using var main = new Bitmap(mainStream);
        using var advanced = new Bitmap(advancedStream);
        var sheet = await W101FullStatSheet.ReadAsync(main, advanced, new PetDanceMenuOcr(), token).ConfigureAwait(false);
        if (expectedName is not null && !sheet.Name.Equals(expectedName, StringComparison.OrdinalIgnoreCase))
            throw new InvalidDataException($"The pages show {sheet.Name}. Expected {expectedName}.");
        var a = target is null ? null : W101WizardBuildEvidence.Read(mainEvidence, target, mainTicks, sheet.Level);
        var b = target is null ? null : W101WizardBuildEvidence.Read(advancedEvidence, target, advancedTicks, sheet.Level);
        var backend = JoinPages(a, b);
        var gear = backend is null || target is null ? null : W101WizardBuildEvidence.BindGear(target, backend.Subject,
            mainTicks, advancedTicks, capture?.GearBefore, capture?.GearAfter);
        if (capture is { GearBefore: not null, GearAfter: not null } && gear is null)
            throw new InvalidDataException("Equipment observations do not verify the same wizard and loadout across both pages.");
        var schools = sheet.Schools.ToDictionary(pair => pair.Key, pair => new
        {
            damage_percent = pair.Value.DamagePercent, resistance_percent = pair.Value.ResistancePercent,
            accuracy_percent = pair.Value.AccuracyBonusPercent, critical_rating = pair.Value.CriticalRating,
            block_rating = pair.Value.BlockRating, armor_piercing_percent = pair.Value.ArmorPiercingPercent
        });
        var document = new
        {
            schemaVersion = 1, sheet.Name, sheet.Level, generatedUtc = DateTime.UtcNow,
            mainSha256 = mainHash, advancedSha256 = advancedHash,
            mainUtcTicks = mainTicks > 0 ? (long?)mainTicks : null, advancedUtcTicks = advancedTicks > 0 ? (long?)advancedTicks : null,
            backend, gearBinding = gear, qualification = gear is not null && backend?.CombatOwnerId is not null ? "bound" : "what-if-only",
            combat_profile = new { wizard_id = backend?.CombatOwnerId, gear_id = gear?.LoadoutSha256, schools,
                healing_in_percent = sheet.HealingInPercent, healing_out_percent = sheet.HealingOutPercent,
                stun_resistance_percent = sheet.StunResistancePercent }
        };
        output = Path.GetFullPath(output);
        var temp = output + "." + Guid.NewGuid().ToString("N") + ".tmp";
        try
        {
            token.ThrowIfCancellationRequested();
            GameExperiments.WriteNew(temp, document);
            File.Move(temp, output, false);
        }
        finally { if (File.Exists(temp)) File.Delete(temp); }
        return sheet;
    }
}
