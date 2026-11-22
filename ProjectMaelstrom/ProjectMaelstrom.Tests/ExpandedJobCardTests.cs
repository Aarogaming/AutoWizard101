using System;
using System.Collections.Generic;
using System.IO;
using System.Text.Json;
using System.Threading;
using System.Threading.Tasks;
using ProjectMaelstrom.Utilities;
using Xunit;

namespace ProjectMaelstrom.Tests;

public class ExpandedJobCardTests
{
    [Fact]
    public void BossGauntletFarmCard_OperatesWithZeroEnergy_GatedOnlyByBackpackAndHealth()
    {
        var farmCard = new BossGauntletFarmCard
        {
            TargetDungeon = "Vestrilund/HalfangCave",
            MinimumHealthRatio = 0.30,
            MinimumManaRatio = 0.20
        };

        Assert.Equal("job.boss-gauntlet-farm", farmCard.Id);
        Assert.Equal(40, farmCard.Priority);

        // Player has ZERO Energy, but has bag space (30/80) and healthy HP/Mana
        var zeroEnergySnapshot = new WizardSessionSnapshot(
            HealthRatio: 1.0,
            ManaRatio: 0.8,
            PotionsAvailable: 3,
            BackpackCount: 30,
            BackpackCapacity: 80,
            InCombat: false,
            InDialogue: false,
            CurrentZoneCode: "VESTRILUND",
            EnergyAvailable: 0); // 0 Energy!

        var context = new JobExecutionContext(zeroEnergySnapshot);

        // Boss farming should trigger freely even with 0 Energy!
        Assert.True(farmCard.ShouldTrigger(context));

        // When backpack fills up (80/80), farming stops
        var fullBagContext = new JobExecutionContext(zeroEnergySnapshot with { BackpackCount = 80 });
        Assert.False(farmCard.ShouldTrigger(fullBagContext));

        // When in combat, out-of-combat farm card yields to ActiveCombatCard
        var inCombatContext = new JobExecutionContext(zeroEnergySnapshot with { InCombat = true });
        Assert.False(farmCard.ShouldTrigger(inCombatContext));
    }

    [Fact]
    public void BazaarProcurementCard_SnipesReagentsAndTCs_WithoutConsumingEnergy()
    {
        var bazaarCard = new BazaarProcurementCard
        {
            ProcurementType = "Both",
            TargetItems = ["Diamond", "Aethyr Ore", "Empower", "Aftershock"],
            MaxSpendGold = 200000
        };

        Assert.Equal("job.bazaar-procurement", bazaarCard.Id);
        Assert.Equal(25, bazaarCard.Priority);
        Assert.Equal(4, bazaarCard.TargetItems.Count);

        var snapshot = new WizardSessionSnapshot(
            HealthRatio: 1.0,
            ManaRatio: 1.0,
            PotionsAvailable: 3,
            BackpackCount: 20,
            BackpackCapacity: 80,
            InCombat: false,
            InDialogue: false,
            CurrentZoneCode: "BAZAAR",
            EnergyAvailable: 0);

        var context = new JobExecutionContext(snapshot);
        Assert.True(bazaarCard.ShouldTrigger(context));

        // Backpack full prevents procurement
        var fullBagContext = new JobExecutionContext(snapshot with { BackpackCount = 80 });
        Assert.False(bazaarCard.ShouldTrigger(fullBagContext));
    }

    [Fact]
    public void GardeningCareCard_StrictlyGatedByEnergy()
    {
        var gardenCard = new GardeningCareCard
        {
            MinEnergyRequired = 25,
            TargetCrop = "Couch Potatoes"
        };

        Assert.Equal("job.gardening-care", gardenCard.Id);
        Assert.Equal(15, gardenCard.Priority);

        // 10 Energy < 25 required -> Insufficient funds, does not trigger
        var lowEnergyContext = new JobExecutionContext(new WizardSessionSnapshot(
            HealthRatio: 1.0, ManaRatio: 1.0, PotionsAvailable: 3,
            BackpackCount: 10, BackpackCapacity: 80, InCombat: false, InDialogue: false,
            CurrentZoneCode: "BARN_FARM", EnergyAvailable: 10));

        Assert.False(gardenCard.ShouldTrigger(lowEnergyContext));

        // 35 Energy >= 25 required -> Triggers!
        var sufficientEnergyContext = new JobExecutionContext(new WizardSessionSnapshot(
            HealthRatio: 1.0, ManaRatio: 1.0, PotionsAvailable: 3,
            BackpackCount: 10, BackpackCapacity: 80, InCombat: false, InDialogue: false,
            CurrentZoneCode: "BARN_FARM", EnergyAvailable: 35));

        Assert.True(gardenCard.ShouldTrigger(sufficientEnergyContext));
    }

    [Fact]
    public void PetSnackFeedingCard_GatedBySnackEnergy()
    {
        var snackCard = new PetSnackFeedingCard
        {
            MinEnergyRequired = 2,
            TargetAttribute = "Strength"
        };

        Assert.Equal("job.pet-snack-feeding", snackCard.Id);
        Assert.Equal(32, snackCard.Priority);

        var noEnergyContext = new JobExecutionContext(new WizardSessionSnapshot(
            HealthRatio: 1.0, ManaRatio: 1.0, PotionsAvailable: 3,
            BackpackCount: 10, BackpackCapacity: 80, InCombat: false, InDialogue: false,
            CurrentZoneCode: "PET_PAVILION", EnergyAvailable: 0));

        Assert.False(snackCard.ShouldTrigger(noEnergyContext));

        var hasEnergyContext = new JobExecutionContext(new WizardSessionSnapshot(
            HealthRatio: 1.0, ManaRatio: 1.0, PotionsAvailable: 3,
            BackpackCount: 10, BackpackCapacity: 80, InCombat: false, InDialogue: false,
            CurrentZoneCode: "PET_PAVILION", EnergyAvailable: 4));

        Assert.True(snackCard.ShouldTrigger(hasEnergyContext));
    }

    [Fact]
    public async Task EmergencyPotionTC_SideDeckInterrupt_TriggersOnCriticalThresholds()
    {
        var potionTc = new EmergencyPotionTC
        {
            HealthCriticalThreshold = 0.25,
            ManaCriticalThreshold = 0.10
        };

        Assert.Equal("tc.emergency-potion", potionTc.Id);
        Assert.Equal(2, potionTc.Priority);

        // Healthy context: does not trigger
        var healthyContext = new JobExecutionContext(new WizardSessionSnapshot(
            HealthRatio: 0.80, ManaRatio: 0.50, PotionsAvailable: 2,
            BackpackCount: 10, BackpackCapacity: 80, InCombat: false, InDialogue: false,
            CurrentZoneCode: "COMMONS", EnergyAvailable: 50));

        Assert.False(potionTc.ShouldTrigger(healthyContext));

        // Critical health context (20% HP) with potions: Triggers!
        var criticalHpContext = new JobExecutionContext(new WizardSessionSnapshot(
            HealthRatio: 0.20, ManaRatio: 0.50, PotionsAvailable: 2,
            BackpackCount: 10, BackpackCapacity: 80, InCombat: false, InDialogue: false,
            CurrentZoneCode: "COMMONS", EnergyAvailable: 50));

        Assert.True(potionTc.ShouldTrigger(criticalHpContext));

        var status = await potionTc.ExecuteAsync(criticalHpContext, CancellationToken.None);
        Assert.Equal(JobCardStatus.Unsupported, status);

        // Critical health but ZERO potions available: Cannot trigger (insufficient funds)
        var zeroPotionsContext = new JobExecutionContext(new WizardSessionSnapshot(
            HealthRatio: 0.20, ManaRatio: 0.50, PotionsAvailable: 0,
            BackpackCount: 10, BackpackCapacity: 80, InCombat: false, InDialogue: false,
            CurrentZoneCode: "COMMONS", EnergyAvailable: 50));

        Assert.False(potionTc.ShouldTrigger(zeroPotionsContext));
    }

    [Fact]
    public void TowerShieldWatchdog_ValidatesTelemetryIntegrity()
    {
        var shield = new TowerShieldWatchdog();
        Assert.Equal("shield.tower-shield", shield.Id);
        Assert.Equal(0, shield.Priority);

        var validContext = new JobExecutionContext(new WizardSessionSnapshot(
            HealthRatio: 0.90, ManaRatio: 0.90, PotionsAvailable: 1,
            BackpackCount: 10, BackpackCapacity: 80, InCombat: false, InDialogue: false,
            CurrentZoneCode: "COMMONS", EnergyAvailable: 50));

        // Healthy snapshot -> does not trigger safety abort
        Assert.False(shield.ShouldTrigger(validContext));

        // Corrupted telemetry (HealthRatio > 1.0) -> triggers safety abort!
        var corruptedContext = new JobExecutionContext(new WizardSessionSnapshot(
            HealthRatio: 2.50, ManaRatio: 0.90, PotionsAvailable: 1,
            BackpackCount: 10, BackpackCapacity: 80, InCombat: false, InDialogue: false,
            CurrentZoneCode: "COMMONS", EnergyAvailable: 50));

        Assert.True(shield.ShouldTrigger(corruptedContext));
    }

    [Fact]
    public async Task BackpackFullBazaarCard_YieldsWhenInventoryFactsIndicateNotFull()
    {
        var card = new BackpackFullBazaarCard();
        var snapshot = new WizardSessionSnapshot(
            HealthRatio: 1.0, ManaRatio: 1.0, PotionsAvailable: 3,
            BackpackCount: 80, BackpackCapacity: 80, InCombat: false, InDialogue: false,
            CurrentZoneCode: "COMMONS", EnergyAvailable: 50);

        using var notFullDoc = JsonDocument.Parse("false");
        var facts = new Dictionary<string, JsonElement>
        {
            ["inventory.full"] = notFullDoc.RootElement
        };
        var context = new JobExecutionContext(snapshot, Facts: facts);

        Assert.False(card.ShouldTrigger(context));
        var status = await card.ExecuteAsync(context, CancellationToken.None);
        Assert.Equal(JobCardStatus.YieldedToIdle, status);

        using var countDoc = JsonDocument.Parse("45");
        using var capDoc = JsonDocument.Parse("150");
        var facts2 = new Dictionary<string, JsonElement>
        {
            ["inventory"] = countDoc.RootElement,
            ["inventory.capacity"] = capDoc.RootElement
        };
        var context2 = new JobExecutionContext(snapshot, Facts: facts2);

        Assert.False(card.ShouldTrigger(context2));
        var status2 = await card.ExecuteAsync(context2, CancellationToken.None);
        Assert.Equal(JobCardStatus.YieldedToIdle, status2);
    }

    [Fact]
    public void BackpackFullBazaarCard_TriggersWhenInventoryFactsIndicateFull()
    {
        var card = new BackpackFullBazaarCard();
        var snapshot = new WizardSessionSnapshot(
            HealthRatio: 1.0, ManaRatio: 1.0, PotionsAvailable: 3,
            BackpackCount: 20, BackpackCapacity: 80, InCombat: false, InDialogue: false,
            CurrentZoneCode: "COMMONS", EnergyAvailable: 50);

        using var fullDoc = JsonDocument.Parse("true");
        var facts = new Dictionary<string, JsonElement>
        {
            ["inventory.full"] = fullDoc.RootElement
        };
        var context = new JobExecutionContext(snapshot, Facts: facts);

        Assert.True(card.ShouldTrigger(context));
    }

    [Fact]
    public void PotionMotionRefillCard_TriggersWhenPotionsEmpty_AndYieldsInCombat()
    {
        var card = new PotionMotionRefillCard();
        Assert.Equal("job.potion-motion-refill", card.Id);
        Assert.Equal("Minigames", card.Category);
        Assert.Equal(12, card.Priority);
        Assert.Equal("w101.minigame.potion-motion", card.MappedRoutineId);

        var emptyPotionsSnapshot = new WizardSessionSnapshot(
            HealthRatio: 1.0, ManaRatio: 0.5, PotionsAvailable: 0,
            BackpackCount: 10, BackpackCapacity: 80, InCombat: false, InDialogue: false,
            CurrentZoneCode: "FAIRGROUNDS", EnergyAvailable: 50);

        var context = new JobExecutionContext(emptyPotionsSnapshot);
        Assert.True(card.ShouldTrigger(context));

        // When player has potions (>0), does not trigger
        var hasPotionsContext = new JobExecutionContext(emptyPotionsSnapshot with { PotionsAvailable = 1 });
        Assert.False(card.ShouldTrigger(hasPotionsContext));

        // When in combat, yields
        var inCombatContext = new JobExecutionContext(emptyPotionsSnapshot with { InCombat = true });
        Assert.False(card.ShouldTrigger(inCombatContext));

        // Respects telemetry facts
        using var zeroPotionsDoc = JsonDocument.Parse("0");
        var facts = new Dictionary<string, JsonElement> { ["potions"] = zeroPotionsDoc.RootElement };
        var factContext = new JobExecutionContext(emptyPotionsSnapshot with { PotionsAvailable = 2 }, Facts: facts);
        Assert.True(card.ShouldTrigger(factContext));
    }

    [Fact]
    public void FairgroundsRefillCard_TriggersWhenLowManaAndZeroPotions()
    {
        var card = new FairgroundsRefillCard();
        Assert.Equal("job.fairgrounds-refill", card.Id);
        Assert.Equal("Minigames", card.Category);
        Assert.Equal(14, card.Priority);
        Assert.Equal("w101.minigame.sorcery-stones", card.MappedRoutineId);

        var lowManaSnapshot = new WizardSessionSnapshot(
            HealthRatio: 1.0, ManaRatio: 0.15, PotionsAvailable: 0,
            BackpackCount: 10, BackpackCapacity: 80, InCombat: false, InDialogue: false,
            CurrentZoneCode: "COMMONS", EnergyAvailable: 50);

        var context = new JobExecutionContext(lowManaSnapshot);
        Assert.True(card.ShouldTrigger(context));

        // When mana is sufficient (>= 0.25), does not trigger
        var healthyManaContext = new JobExecutionContext(lowManaSnapshot with { ManaRatio = 0.50 });
        Assert.False(card.ShouldTrigger(healthyManaContext));

        // When player has potions available, minigame refill yields to potion consumption
        var hasPotionsContext = new JobExecutionContext(lowManaSnapshot with { PotionsAvailable = 1 });
        Assert.False(card.ShouldTrigger(hasPotionsContext));

        // Respects telemetry facts
        using var factManaDoc = JsonDocument.Parse("0.10");
        using var factPotionsDoc = JsonDocument.Parse("0");
        var facts = new Dictionary<string, JsonElement>
        {
            ["mana.ratio"] = factManaDoc.RootElement,
            ["potions"] = factPotionsDoc.RootElement
        };
        var factContext = new JobExecutionContext(lowManaSnapshot with { ManaRatio = 0.80, PotionsAvailable = 2 }, Facts: facts);
        Assert.True(card.ShouldTrigger(factContext));
    }

    [Fact]
    public async Task StandardJobCards_OnlineDispatch_WithGameInputLease_DispatchesOrYields()
    {
        var root = Path.Combine(Path.GetTempPath(), "maelstrom-card-test-" + Guid.NewGuid().ToString("N"));
        Directory.CreateDirectory(root);

        try
        {
            using var lease = GameInputLease.Acquire("test-lease", root);
            using var owner = GameInputLease.EnterScope(lease);

            var activeCombat = new ActiveCombatCard();
            var bossFarm = new BossGauntletFarmCard();
            var potionRefill = new PotionMotionRefillCard();
            var questCard = new QuestProgressionCard();
            var gardeningCard = new GardeningCareCard();

            // Scenario 1: Preconditions met and lease attached -> Dispatches JobCardStatus.Completed
            var combatSnapshot = new WizardSessionSnapshot(
                HealthRatio: 0.9, ManaRatio: 0.9, PotionsAvailable: 1,
                BackpackCount: 10, BackpackCapacity: 80, InCombat: true, InDialogue: false,
                CurrentZoneCode: "ARENA", EnergyAvailable: 50);
            var combatContext = new JobExecutionContext(combatSnapshot, Controller: lease);

            var combatResult = await activeCombat.ExecuteAsync(combatContext, CancellationToken.None);
            Assert.Equal(JobCardStatus.Completed, combatResult);

            // Out-of-combat cards with valid conditions
            var overworldSnapshot = new WizardSessionSnapshot(
                HealthRatio: 0.9, ManaRatio: 0.9, PotionsAvailable: 0,
                BackpackCount: 10, BackpackCapacity: 80, InCombat: false, InDialogue: false,
                CurrentZoneCode: "COMMONS", EnergyAvailable: 50);
            var overworldContext = new JobExecutionContext(overworldSnapshot, Controller: lease);

            var questResult = await questCard.ExecuteAsync(overworldContext, CancellationToken.None);
            Assert.Equal(JobCardStatus.Completed, questResult);

            var refillResult = await potionRefill.ExecuteAsync(overworldContext, CancellationToken.None);
            Assert.Equal(JobCardStatus.Completed, refillResult);

            var farmResult = await bossFarm.ExecuteAsync(overworldContext, CancellationToken.None);
            Assert.Equal(JobCardStatus.Completed, farmResult);

            var gardenResult = await gardeningCard.ExecuteAsync(overworldContext, CancellationToken.None);
            Assert.Equal(JobCardStatus.Completed, gardenResult);

            // Scenario 2: Preconditions NOT met -> Yields to idle even with lease attached
            var unreadyGardenContext = new JobExecutionContext(overworldSnapshot with { EnergyAvailable = 2 }, Controller: lease);
            var unreadyGardenResult = await gardeningCard.ExecuteAsync(unreadyGardenContext, CancellationToken.None);
            Assert.Equal(JobCardStatus.YieldedToIdle, unreadyGardenResult);

            var unreadyRefillContext = new JobExecutionContext(overworldSnapshot with { PotionsAvailable = 3 }, Controller: lease);
            var unreadyRefillResult = await potionRefill.ExecuteAsync(unreadyRefillContext, CancellationToken.None);
            Assert.Equal(JobCardStatus.YieldedToIdle, unreadyRefillResult);
        }
        finally
        {
            try { Directory.Delete(root, true); } catch { }
        }
    }

    [Fact]
    public async Task TowerShieldWatchdog_OnlineSafetyAbort_ExecutesCompletedWhenCorrupted()
    {
        var root = Path.Combine(Path.GetTempPath(), "maelstrom-shield-test-" + Guid.NewGuid().ToString("N"));
        Directory.CreateDirectory(root);

        try
        {
            using var lease = GameInputLease.Acquire("test-shield-lease", root);
            using var owner = GameInputLease.EnterScope(lease);

            var shield = new TowerShieldWatchdog();

            // Corrupted telemetry with controller attached -> Completed (safety abort signaled)
            var corruptedSnapshot = new WizardSessionSnapshot(
                HealthRatio: 2.5, ManaRatio: 0.9, PotionsAvailable: 1,
                BackpackCount: 10, BackpackCapacity: 80, InCombat: false, InDialogue: false,
                CurrentZoneCode: "COMMONS", EnergyAvailable: 50);
            var corruptedContext = new JobExecutionContext(corruptedSnapshot, Controller: lease);

            Assert.True(shield.ShouldTrigger(corruptedContext));
            var abortStatus = await shield.ExecuteAsync(corruptedContext, CancellationToken.None);
            Assert.Equal(JobCardStatus.Completed, abortStatus);

            // Corrupted telemetry without controller -> Unsupported
            var offlineCorruptedContext = new JobExecutionContext(corruptedSnapshot, Controller: null);
            var offlineStatus = await shield.ExecuteAsync(offlineCorruptedContext, CancellationToken.None);
            Assert.Equal(JobCardStatus.Unsupported, offlineStatus);

            // Healthy snapshot -> YieldsToIdle
            var healthySnapshot = new WizardSessionSnapshot(
                HealthRatio: 0.9, ManaRatio: 0.9, PotionsAvailable: 1,
                BackpackCount: 10, BackpackCapacity: 80, InCombat: false, InDialogue: false,
                CurrentZoneCode: "COMMONS", EnergyAvailable: 50);
            var healthyContext = new JobExecutionContext(healthySnapshot, Controller: lease);

            Assert.False(shield.ShouldTrigger(healthyContext));
            var healthyStatus = await shield.ExecuteAsync(healthyContext, CancellationToken.None);
            Assert.Equal(JobCardStatus.YieldedToIdle, healthyStatus);
        }
        finally
        {
            try { Directory.Delete(root, true); } catch { }
        }
    }
}
