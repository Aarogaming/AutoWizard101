using System.Text.Json;
using ProjectMaelstrom.Utilities;

namespace ProjectMaelstrom.Tests;

public sealed class W101PotionsEvidenceTests
{
    private const long Tick = TimeSpan.TicksPerMillisecond;
    private const long Dispatch = 20000 * Tick;
    private const long Release = Dispatch + 40 * Tick;
    private const long Now = Release + 400 * Tick;
    private const string Visit = "potion-visit";
    private static readonly string Wizard = new('c', 64);
    private static readonly WizwalkerTarget Target = new(10, 11, 12, "WizardGraphicalClient", "fixture.exe",
        "d410a2463e7ff0e221d6d11ca10fa53de265abd17cacfba211f9eeca8ec8511a");
    private static readonly RoutineDecision Proposal = new("wait-for-vitals", "action-proposed", "potion-proposal", W101PotionsEvidence.ActionId);
    private static readonly RoutineReceipt Receipt = new("potion-proposal", W101PotionsEvidence.ActionId, 40, true, true);

    [Theory]
    [InlineData(1, 0)]
    [InlineData(3.25, 2.25)]
    [InlineData(2.1f, 1.1f)]
    public void ConfirmsExactlyOneUsableFlaskAndFullVitals(double beforeCharge, double afterCharge) =>
        Assert.True(Verify(Before(beforeCharge), After(afterCharge)));

    [Theory]
    [InlineData(3.25, 1.25)]
    [InlineData(3.25, 2.00)]
    [InlineData(3.25, 3.25)]
    [InlineData(3.25, 2.249)]
    [InlineData(3, 1.999999)]
    [InlineData(0.8, 0)]
    [InlineData(4.1, 3.1)]
    [InlineData(double.NaN, 2.25)]
    [InlineData(3.25, double.PositiveInfinity)]
    public void DeclinesUnconfirmedOrInvalidChargeChanges(double beforeCharge, double afterCharge) =>
        Assert.False(Verify(Before(beforeCharge), After(afterCharge)));

    [Fact]
    public void DeclinesStaleFutureAndPreReleaseObservations()
    {
        var before = Before();
        var after = After();
        Assert.False(Verify(before with { StatesObservedUtcTicks = Dispatch - 2001 * Tick }, after));
        Assert.False(Verify(before with { Flask = before.Flask with { ObservedUtcTicks = Dispatch + 1 } }, after));
        Assert.False(Verify(before, after with { StatesObservedUtcTicks = Release }));
        Assert.False(Verify(before, after with { Flask = after.Flask with { ObservedUtcTicks = Release - 1 } }));
        Assert.False(Verify(before, after with { Flask = after.Flask with { ObservedUtcTicks = Now + 1 } }));
        Assert.False(W101PotionsEvidence.Verify(before, after, Proposal, Receipt, Dispatch, Dispatch - 1, Now));
        Assert.False(W101PotionsEvidence.Verify(before, after, Proposal, Receipt, Dispatch, Release, Now + 2000 * Tick));
    }

    [Fact]
    public void DeclinesUnboundOrInexactEvidence()
    {
        var before = Before();
        var after = After();
        foreach (var wrong in new[]
        {
            after.Flask with { WizardId = new('d', 64) },
            after.Flask with { WizardId = null },
            after.Flask with { WizardId = new('z', 64) },
            after.Flask with { Target = Target with { Handle = 40 } },
            after.Flask with { Target = Target with { StartedUtcTicks = 40 } },
            after.Flask with { Capacity = 5 },
            after.Flask with { Capacity = null },
            after.Flask with { VisitId = "another-visit" },
            after.Flask with { Source = "tiny-hud-upright-bottles" },
            after.Flask with { Exact = false }
        })
            Assert.False(Verify(before, after with { Flask = wrong }));
    }

    [Fact]
    public void RequiresALivingWizardWithAKnownDeficitAndExactStableFullVitals()
    {
        var before = Before();
        var after = After();
        Assert.False(Verify(before with { Health = after.Health, Mana = after.Mana }, after));
        Assert.False(Verify(before with { Health = before.Health with { Current = 0 } }, after));
        Assert.False(Verify(before, after with { Health = after.Health with { Current = 99 } }));
        Assert.False(Verify(before, after with { Health = new(101, 101) }));
        Assert.False(Verify(before, after with { Mana = new(99.999, 100) }));
        Assert.False(Verify(before, after with { Mana = new(100, double.NaN) }));
    }

    [Fact]
    public void RequiresAReceiptForTheExactProposedReleasedAction()
    {
        foreach (var invalid in new[]
        {
            Receipt with { Accepted = false }, Receipt with { InputReleased = false }, Receipt with { TimeMs = double.NaN },
            Receipt with { ProposalId = "old-potion-proposal" }, Receipt with { ActionId = "deck.w101.potions" }
        })
            Assert.False(W101PotionsEvidence.Verify(Before(), After(), Proposal, invalid, Dispatch, Release, Now));
    }

    [Fact]
    public void OnlyProjectsFreshOwnedAndCorrelatedResourceReadings()
    {
        var reading = Reading();
        var evidence = Assert.IsType<W101PotionsObservation>(W101PotionsEvidence.ReadObservation(reading, Target, Visit, Dispatch));
        Assert.Equal(Before().Flask, evidence.Flask);
        Assert.Equal(Before().Health, evidence.Health);
        Assert.Equal(Before().Mana, evidence.Mana);
        Assert.Equal(Before().StatesObservedUtcTicks, evidence.StatesObservedUtcTicks);
        foreach (var invalid in new[]
        {
            reading with { RunId = "another-visit" }, reading with { Target = Target with { Handle = 2 } },
            reading with { Loading = null }, reading with { CleanupConfirmed = false }, reading with { HookRestored = false },
            reading with { ResourceCandidate = null }, reading with { TreeSamples = 1 },
            reading with { Resources = reading.Resources! with { Source = "unqualified" } },
            reading with { Resources = reading.Resources! with { CurrentValues = new() { ["health"] = 39, ["mana"] = 70, ["potions"] = 3.25 } } }
        })
            Assert.Null(W101PotionsEvidence.ReadObservation(invalid, Target, Visit, Dispatch));
    }

    private static bool Verify(W101PotionsObservation before, W101PotionsObservation after) =>
        W101PotionsEvidence.Verify(before, after, Proposal, Receipt, Dispatch, Release, Now);

    private static W101PotionsObservation Before(double charge = 3.25) =>
        new(new(Target, Dispatch - 100 * Tick, charge, 4, Wizard, VisitId: Visit), new(40, 100), new(70, 100), Dispatch - 150 * Tick);

    private static W101PotionsObservation After(double charge = 2.25) =>
        new(new(Target, Release + 100 * Tick, charge, 4, Wizard, VisitId: Visit), new(100, 100), new(100, 100), Release + 70 * Tick);

    private static W101UiTreeResult Reading()
    {
        var stamp = Dispatch - 100 * Tick;
        return new(1, Visit, W101UiTreeOperation.Version, WizwalkerOperation.SourceSha256, Target,
            "observed", "fixture", false, [], stamp, Dispatch - 150 * Tick, 100, true, true, 0, 2, 0, [],
            Resources: new("observed", stamp, new() { ["health"] = new(40, 100), ["mana"] = new(70, 100), ["potions"] = new(3.25, 4) },
                new() { ["health"] = 40, ["mana"] = 70, ["potions"] = 3.25 }, "hud-controls-and-correlated-stats"),
            ResourceCandidate: JsonSerializer.SerializeToElement(new
            {
                status = "candidate",
                layout = "d410-property-registration-candidate",
                observedUtcTicks = stamp,
                wizardIdentity = new { status = "observed", source = "client-object-registry-v1", characterKey = Wizard, statsMatched = true, readCalls = 24, readBytes = 384 },
                namedFields = new[]
                {
                    new { name = "m_currentGold", quality = "candidate", value = 1L, offset = 116, dataType = "int32" },
                    new { name = "m_referenceLevel", quality = "candidate", value = 10L, offset = 324, dataType = "int32" },
                    new { name = "m_schoolID", quality = "candidate", value = 78318724L, offset = 328, dataType = "uint32" }
                }
            }));
    }
}
