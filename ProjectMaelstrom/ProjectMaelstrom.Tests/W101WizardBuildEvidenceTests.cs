using System.Text.Json;
using ProjectMaelstrom.Utilities;

namespace ProjectMaelstrom.Tests;

public sealed class W101WizardBuildEvidenceTests
{
    private const long Stamp = 638000000000000000;
    private const string Key = "49887749766705b2439170ad454bbac3c1fd80939bd1687354622b5ee4260b79";
    private static readonly WizwalkerTarget Target = new(1, 2, 3, "WizardGraphicalClient", "fixture.exe",
        "d410a2463e7ff0e221d6d11ca10fa53de265abd17cacfba211f9eeca8ec8511a");
    private static readonly W101WizardSubject Subject = new(Key[..32], "character:" + Key[..12], "Fire", 3, Stamp, Key);

    private static W101UiTreeResult Reading() => new(1, "backend-test", "fixture", "fixture", Target,
        "observed", "fixture", false, [], Stamp, Stamp, 1000, true, true, 2, 2, 0, [],
        Resources: new("observed", Stamp, new(), new() { ["health"] = 5154, ["mana"] = 508 }),
        ResourceCandidate: JsonSerializer.SerializeToElement(new
        {
            status = "candidate",
            layout = "d410-property-registration-candidate",
            observedUtcTicks = Stamp,
            wizardIdentity = new { status = "observed", source = "client-object-registry-v1", characterKey = Key, statsMatched = true, readCalls = 24, readBytes = 384 },
            namedFields = new[] {
                new { name = "m_currentGold", quality = "candidate", value = 183567, offset = 116, dataType = "int32" },
                new { name = "m_referenceLevel", quality = "candidate", value = 108, offset = 324, dataType = "int32" },
                new { name = "m_schoolID", quality = "candidate", value = 2343174, offset = 328, dataType = "uint32" }
            }
        }));

    [Fact]
    public void ImportsQualifiedBackendFieldsAndKeepsOwnerNamespacesSeparate()
    {
        var reading = Reading();
        var evidence = W101WizardBuildEvidence.Read(reading, Target, Stamp, 108);
        Assert.NotNull(evidence);
        Assert.Equal(Subject, evidence.Subject);
        Assert.Equal(183567, evidence.Gold);
        Assert.Equal(5154, evidence.Resources["health"].GetDouble());
        Assert.Equal(2, evidence.Resources.Count);
        Assert.Null(evidence.CombatOwnerId);
        Assert.True(W101WizardBuildEvidence.MatchesCombatOwner(Key, "1688849862594384"));
        Assert.False(W101WizardBuildEvidence.MatchesCombatOwner(Key, "1688849862594383"));
        Assert.False(W101WizardBuildEvidence.MatchesCombatOwner(Key, "01688849862594384"));
        Assert.Null(W101WizardBuildEvidence.Read(reading, Target, Stamp - 1, 108));
        Assert.Null(W101WizardBuildEvidence.Read(reading, Target, Stamp + TimeSpan.FromSeconds(3).Ticks, 108));
        Assert.Null(W101WizardBuildEvidence.Read(reading, Target, Stamp, 107));
        Assert.Null(W101WizardBuildEvidence.Read(reading, Target with { ProcessId = 12 }, Stamp, 108));
        Assert.Null(W101WizardBuildEvidence.Read(reading with { WizardSubject = Subject with { Generation = 17 } }, Target, Stamp, 108));
    }

    [Fact]
    public void ACharacterSwapCannotCombinePageEvidenceOrRetainThePreviousProfile()
    {
        var luke = W101WizardBuildEvidence.Read(Reading(), Target, Stamp, 108)!;
        var otherKey = new string('e', 64);
        var other = luke with { Subject = Subject with { VerifiedCharacterId = otherKey, ProfileId = otherKey[..32] } };
        Assert.Same(luke, W101FullWizardProfile.JoinPages(luke, luke));
        Assert.Throws<InvalidDataException>(() => W101FullWizardProfile.JoinPages(luke, other));
        Assert.Null(W101FullWizardProfile.JoinPages(luke, null));
        Assert.Same(other, W101FullWizardProfile.JoinPages(other, other));
        Assert.Throws<InvalidDataException>(() => W101FullWizardProfile.JoinPages(other, luke));
        Assert.Same(luke, W101FullWizardProfile.JoinPages(luke, luke));
    }

    private static W101GearObservation Gear(long tick)
    {
        string[] slots = ["wand", "hat", "robe", "pet", "mount", "deck", "boots", "amulet", "athame", "ring"];
        return new(Target, Subject with { ObservedUtcTicks = tick }, tick, new string('b', 64),
            slots.Select(slot => slot == "wand" ? new W101GearSlot(slot, "instance-15", new string('c', 64)) :
                new W101GearSlot(slot, null, null)).ToArray());
    }

    [Fact]
    public void BothPagesMustFallInsideMatchingCompleteGearObservations()
    {
        var before = Gear(Stamp);
        var after = Gear(Stamp + TimeSpan.FromSeconds(4).Ticks);
        var start = before.ObservedUtcTicks + 1;
        var end = after.ObservedUtcTicks - 1;
        W101BoundGear? Bind(W101GearObservation? latter) =>
            W101WizardBuildEvidence.BindGear(Target, Subject, start, end, before, latter);
        var actual = Bind(after with { Slots = after.Slots.Reverse().ToArray() });
        Assert.NotNull(actual);
        Assert.Equal(10, actual.Slots.Length);
        Assert.Equal(64, actual.LoadoutSha256.Length);
        Assert.Equal(before.ObservedUtcTicks, actual.BeforeUtcTicks);
        Assert.Equal(after.EvidenceSha256, actual.AfterEvidenceSha256);
        Assert.Null(Bind(null));
        Assert.Null(Bind(after with { Slots = after.Slots.Skip(1).ToArray() }));
        Assert.Null(Bind(after with { Slots = after.Slots.Select(s => s.Slot == "wand" ? s with { ItemStateSha256 = Key } : s).ToArray() }));
        Assert.Null(Bind(after with { Slots = after.Slots.Select(s => s.Slot == "wand" ? s with { Slot = "hat" } : s).ToArray() }));
        Assert.Null(Bind(after with { Subject = Subject with { VerifiedCharacterId = new string('d', 64) } }));
        Assert.Null(Bind(after with { Target = Target with { Handle = 99 } }));
        Assert.Null(Bind(after with { ObservedUtcTicks = end - 1 }));
        Assert.Null(Bind(after with { ObservedUtcTicks = end + TimeSpan.FromSeconds(3).Ticks }));
    }
}
